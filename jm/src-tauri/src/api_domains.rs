use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::api_protocol::{
    api_error, chapter_page_count, cookie_header, decode_resp_data, is_auth_expired_api_error,
    md5_hex, ApiEnvelope, JM_APP_TOKEN_SECRET_DEFAULT, JM_APP_VERSION, JM_HEADER_VER,
};
use crate::now_unix_ms;

pub(crate) const STATE_CHANGED: &str = "api-domain-state-changed";
const PROBE_CHAPTER: &str = "1496233";
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const CHECK_TTL: Duration = Duration::from_secs(600);
const READING_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CheckKind {
    Latest,
    Reading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CheckStatus {
    Ok,
    Timeout,
    Network,
    Http,
    Session,
    Api,
    Invalid,
    EmptyImages,
}

pub(crate) struct RequestFailure {
    pub status: CheckStatus,
    pub http_status: Option<u16>,
    pub message: String,
}

impl RequestFailure {
    fn new(status: CheckStatus, http_status: Option<u16>, message: impl Into<String>) -> Self {
        Self {
            status,
            http_status,
            message: message.into(),
        }
    }

    fn network(error: reqwest::Error) -> Self {
        let status = if error.is_timeout() {
            CheckStatus::Timeout
        } else {
            CheckStatus::Network
        };
        Self::new(status, None, error.without_url().to_string())
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DomainCheck {
    pub base: String,
    kind: CheckKind,
    status: CheckStatus,
    ms: u64,
    http_status: Option<u16>,
    checked_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadingRoute {
    pub base: String,
    pub fallback_from: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsState {
    pub bases: Vec<String>,
    pub preferred: Option<String>,
    pub last_reading: Option<ReadingRoute>,
    pub checks: Vec<DomainCheck>,
}

#[derive(Default)]
pub(crate) struct ReadingDomains {
    last_reading: Option<ReadingRoute>,
    checks: HashMap<(String, CheckKind), (DomainCheck, Instant)>,
    failures: HashMap<String, (String, Instant)>,
    cooldowns: HashMap<String, Instant>,
}

impl ReadingDomains {
    pub fn settings(&self, bases: Vec<String>, preferred: Option<String>) -> SettingsState {
        let checks = self
            .checks
            .values()
            .filter(|(check, _)| bases.contains(&check.base))
            .map(|(check, _)| check.clone())
            .collect();
        SettingsState {
            bases,
            preferred,
            last_reading: self.last_reading.clone(),
            checks,
        }
    }

    pub fn retain(&mut self, bases: &[String]) {
        self.checks.retain(|(base, _), _| bases.contains(base));
        self.failures.retain(|base, _| bases.contains(base));
        self.cooldowns.retain(|base, _| bases.contains(base));
    }

    pub fn candidates(
        &self,
        mut bases: Vec<String>,
        preferred: Option<&str>,
        now: Instant,
    ) -> Vec<String> {
        bases.sort_by_cached_key(|base| {
            if self.cooldowns.get(base).is_some_and(|until| now < *until) {
                return (5, 0);
            }
            if preferred == Some(base.as_str()) {
                return (0, 0);
            }
            match self.checks.get(&(base.clone(), CheckKind::Reading)) {
                Some((check, at)) if now.saturating_duration_since(*at) < CHECK_TTL => {
                    match check.status {
                        CheckStatus::Ok => return (1, check.ms),
                        CheckStatus::Session => {}
                        _ => return (4, 0),
                    }
                }
                _ => {}
            }
            if self
                .last_reading
                .as_ref()
                .is_some_and(|last| last.base == *base)
            {
                (2, 0)
            } else {
                (3, 0)
            }
        });
        bases
    }

    pub fn record_check(&mut self, check: DomainCheck, now: Instant) {
        if check.kind == CheckKind::Reading && check.status == CheckStatus::Ok {
            self.cooldowns.remove(&check.base);
            self.failures.remove(&check.base);
        }
        self.checks
            .insert((check.base.clone(), check.kind), (check, now));
    }

    pub fn confirm_reading(
        &mut self,
        chapter: &str,
        base: &str,
        failed_bases: &[String],
        route: Option<ReadingRoute>,
        now: Instant,
    ) -> bool {
        self.cooldowns.remove(base);
        if self.failures.get(base).is_some_and(|(id, _)| id == chapter) {
            self.failures.remove(base);
        }
        // A failure only counts if another domain served the same chapter.
        for failed in failed_bases {
            if self.failures.get(failed).is_some_and(|(id, at)| {
                id != chapter && now.saturating_duration_since(*at) < READING_COOLDOWN
            }) {
                self.cooldowns
                    .insert(failed.clone(), now + READING_COOLDOWN);
                self.failures.remove(failed);
            } else {
                self.failures
                    .insert(failed.clone(), (chapter.to_owned(), now));
            }
        }
        if let Some(route) = route {
            if self.last_reading.as_ref() != Some(&route) {
                self.last_reading = Some(route);
                return true;
            }
        }
        false
    }
}

async fn request_json(
    client: &reqwest::Client,
    url: &str,
    cookies: &HashMap<String, String>,
) -> Result<(Value, u16), RequestFailure> {
    let ts = now_unix_ms() / 1000;
    let secret =
        std::env::var("JM_APP_TOKEN_SECRET").unwrap_or_else(|_| JM_APP_TOKEN_SECRET_DEFAULT.into());
    let response = client
        .get(url)
        .timeout(REQUEST_TIMEOUT)
        .header("tokenparam", format!("{ts},{JM_HEADER_VER}"))
        .header("token", md5_hex(&format!("{ts}{secret}")))
        .header(
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43",
        )
        .header("accept-encoding", "identity")
        .header("version", JM_APP_VERSION)
        .header(reqwest::header::COOKIE, cookie_header(cookies))
        .send()
        .await
        .map_err(RequestFailure::network)?;
    let status = response.status();
    let http = Some(status.as_u16());
    if !status.is_success() {
        let kind = if status == reqwest::StatusCode::UNAUTHORIZED {
            CheckStatus::Session
        } else {
            CheckStatus::Http
        };
        return Err(RequestFailure::new(kind, http, format!("HTTP {status}")));
    }

    let bytes = response.bytes().await.map_err(RequestFailure::network)?;
    let invalid = |message: String| RequestFailure::new(CheckStatus::Invalid, http, message);
    let envelope: ApiEnvelope = serde_json::from_slice(&bytes)
        .map_err(|error| invalid(format!("返回格式错误：{error}")))?;
    if envelope.code != 200 {
        let message = if envelope.error_msg.is_empty() {
            envelope.message
        } else {
            envelope.error_msg
        };
        let kind = if is_auth_expired_api_error(envelope.code, &message) {
            CheckStatus::Session
        } else {
            CheckStatus::Api
        };
        return Err(RequestFailure::new(
            kind,
            http,
            api_error(status, envelope.code, message),
        ));
    }
    let encrypted = envelope
        .data
        .as_str()
        .ok_or_else(|| invalid("缺少加密数据".into()))?;
    let decoded = decode_resp_data(encrypted, ts).map_err(invalid)?;
    let value = serde_json::from_str(&decoded).map_err(|error| invalid(error.to_string()))?;
    Ok((value, status.as_u16()))
}

pub(crate) async fn request_chapter(
    client: &reqwest::Client,
    base: &str,
    id: &str,
    cookies: &HashMap<String, String>,
) -> Result<(Value, u16), RequestFailure> {
    let url = format!(
        "{}/chapter/?comicName=&skip=&id={}",
        base.trim_end_matches('/'),
        urlencoding::encode(id)
    );
    let (chapter, status) = request_json(client, &url, cookies).await?;
    if chapter_page_count(&chapter).is_none() {
        return Err(RequestFailure::new(
            CheckStatus::EmptyImages,
            Some(status),
            format!("章节 {id} 未返回可用的图片列表"),
        ));
    }
    Ok((chapter, status))
}

fn latest_has_list(data: &Value) -> bool {
    if let Some(items) = data.as_array() {
        return items.is_empty() || items.iter().any(Value::is_object);
    }
    ["content", "list", "data", "albums", "items", "results"]
        .into_iter()
        .filter_map(|key| data.get(key))
        .any(latest_has_list)
}

pub(crate) async fn check_domain(
    client: &reqwest::Client,
    base: String,
    kind: CheckKind,
) -> DomainCheck {
    let start = Instant::now();
    let cookies = HashMap::new();
    let result = match kind {
        CheckKind::Latest => {
            let url = format!("{}/latest/?page=0", base.trim_end_matches('/'));
            request_json(client, &url, &cookies)
                .await
                .and_then(|(data, status)| {
                    if latest_has_list(&data) {
                        Ok((data, status))
                    } else {
                        Err(RequestFailure::new(
                            CheckStatus::Invalid,
                            Some(status),
                            "更新列表格式错误",
                        ))
                    }
                })
        }
        CheckKind::Reading => request_chapter(client, &base, PROBE_CHAPTER, &cookies).await,
    };
    let (status, http_status) = match result {
        Ok((_, status)) => (CheckStatus::Ok, Some(status)),
        Err(error) => (error.status, error.http_status),
    };
    DomainCheck {
        base,
        kind,
        status,
        ms: start.elapsed().as_millis() as u64,
        http_status,
        checked_at: now_unix_ms(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(base: &str, kind: CheckKind, status: CheckStatus, ms: u64) -> DomainCheck {
        DomainCheck {
            base: base.into(),
            kind,
            status,
            ms,
            http_status: Some(200),
            checked_at: 1,
        }
    }

    #[test]
    fn automatic_reading_ranks_valid_images_before_latency() {
        let now = Instant::now();
        let bases = vec!["fast".into(), "slow".into(), "untested".into()];
        let mut state = ReadingDomains::default();
        state.record_check(check("fast", CheckKind::Latest, CheckStatus::Ok, 20), now);
        state.record_check(
            check("fast", CheckKind::Reading, CheckStatus::EmptyImages, 25),
            now,
        );
        state.record_check(check("slow", CheckKind::Reading, CheckStatus::Ok, 180), now);

        assert_eq!(
            state.candidates(bases.clone(), None, now),
            ["slow", "untested", "fast"]
        );
        assert_eq!(
            state.candidates(bases.clone(), Some("fast"), now)[0],
            "fast"
        );
        assert_eq!(state.candidates(bases, None, now + CHECK_TTL)[0], "fast");
    }

    #[test]
    fn cooldown_requires_distinct_confirmed_failures_and_keeps_manual_preference() {
        let now = Instant::now();
        let bases = vec!["preferred".into(), "working".into()];
        let failed = &["preferred".to_owned()];
        let mut state = ReadingDomains::default();
        state.confirm_reading("1", "working", failed, None, now);
        state.confirm_reading("1", "working", failed, None, now);
        assert_eq!(
            state.candidates(bases.clone(), Some("preferred"), now)[0],
            "preferred"
        );

        let route = ReadingRoute {
            base: "working".into(),
            fallback_from: Some("preferred".into()),
        };
        assert!(state.confirm_reading("2", "working", failed, Some(route.clone()), now));
        assert_eq!(
            state.candidates(bases.clone(), Some("preferred"), now)[0],
            "working"
        );

        let settings = state.settings(bases.clone(), Some("preferred".into()));
        assert_eq!(settings.preferred.as_deref(), Some("preferred"));
        assert_eq!(settings.last_reading, Some(route));
        assert_eq!(
            state.candidates(bases.clone(), Some("preferred"), now + READING_COOLDOWN)[0],
            "preferred"
        );

        state.record_check(
            check("preferred", CheckKind::Reading, CheckStatus::Ok, 120),
            now,
        );
        assert_eq!(
            state.candidates(bases, Some("preferred"), now)[0],
            "preferred"
        );
    }

    #[test]
    fn latest_data_must_contain_a_list_of_records() {
        assert!(latest_has_list(
            &serde_json::json!({ "data": { "content": [{ "id": 1 }] } })
        ));
        assert!(latest_has_list(&serde_json::json!({ "list": [] })));
        assert!(!latest_has_list(&serde_json::json!({ "list": "OK" })));
        assert!(!latest_has_list(
            &serde_json::json!({ "content": ["unexpected"] })
        ));
    }
}
