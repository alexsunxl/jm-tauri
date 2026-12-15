use crate::album_tags;
use crate::api_protocol::{
    api_error, cookie_header, decode_resp_data, md5_hex, ApiEnvelope, JM_APP_TOKEN_SECRET_DEFAULT,
    JM_APP_VERSION, JM_HEADER_VER,
};
use crate::domain_pool::{api_base_candidates, remember_api_base};
use crate::http_client::{http_client, should_retry_body, should_retry_error, should_retry_status};
use crate::now_unix_ms;
use crate::storage::read_latest_tree;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LatestChapterEntry {
    pub(crate) aid: String,
    pub(crate) latest_chapter_id: String,
    pub(crate) latest_chapter_sort: Option<String>,
    pub(crate) updated_at: i64,
}

pub(crate) fn parse_series_latest(
    series: &[serde_json::Value],
) -> Option<(String, Option<String>)> {
    let mut items: Vec<(usize, Option<f64>, String, Option<String>)> = Vec::new();
    for (idx, item) in series.iter().enumerate() {
        let id = item
            .get("id")
            .map(|v| v.to_string().trim_matches('"').to_string())
            .unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let sort_raw = item.get("sort");
        let sort_str = sort_raw
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .or_else(|| sort_raw.and_then(|v| v.as_i64().map(|n| n.to_string())))
            .or_else(|| sort_raw.and_then(|v| v.as_f64().map(|n| n.to_string())));
        let sort_num = sort_raw
            .and_then(|v| v.as_f64())
            .or_else(|| sort_raw.and_then(|v| v.as_i64().map(|n| n as f64)))
            .or_else(|| sort_raw.and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok())));
        items.push((idx, sort_num, id, sort_str));
    }
    if items.len() <= 1 {
        return None;
    }
    items.sort_by(|a, b| match (a.1, b.1) {
        (Some(sa), Some(sb)) => sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => a.0.cmp(&b.0),
    });
    let last = items.pop()?;
    Some((last.2, last.3))
}

#[tauri::command]
pub(crate) async fn api_album(
    id: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("system time error: {e}"))?
        .as_secs() as i64;

    let token_secret =
        std::env::var("JM_APP_TOKEN_SECRET").unwrap_or_else(|_| JM_APP_TOKEN_SECRET_DEFAULT.into());
    let token = md5_hex(&format!("{ts}{token_secret}"));
    let tokenparam = format!("{ts},{JM_HEADER_VER}");

    let client = http_client()?;
    let candidates = api_base_candidates();
    let mut last_err = None;

    for (pos, base) in candidates.iter().enumerate() {
        let url = format!("{}/album/?comicName=&id={}", base.trim_end_matches('/'), id);

        let resp = match client
            .get(&url)
            .header("tokenparam", tokenparam.clone())
            .header("token", token.clone())
            .header(
                "user-agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43",
            )
            .header("accept-encoding", "identity")
            .header("version", JM_APP_VERSION)
            .header(reqwest::header::COOKIE, cookie_header(&cookies))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("request failed: {e}");
                last_err = Some(msg.clone());
                if should_retry_error(&e) && pos + 1 < candidates.len() {
                    logl!("[tauri][album] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][album] retry base={} status={}", base, status);
            continue;
        }

        let body_bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("failed reading response body: {e}"))?;

        let body_preview = String::from_utf8_lossy(&body_bytes)
            .chars()
            .take(300)
            .collect::<String>();
        if should_retry_body(&body_preview) && pos + 1 < candidates.len() {
            let msg = "body indicates invalid domain".to_string();
            last_err = Some(msg.clone());
            logl!("[tauri][album] retry base={} body_hint", base);
            continue;
        }

        let env: ApiEnvelope = serde_json::from_slice(&body_bytes).map_err(|e| {
            format!(
                "invalid json response: status={status}, err={e}, body_preview={:?}",
                body_preview
            )
        })?;

        if env.code != 200 {
            let msg = if !env.error_msg.is_empty() {
                env.error_msg
            } else if !env.message.is_empty() {
                env.message
            } else {
                format!("request failed, code={}, http_status={}", env.code, status)
            };
            logl!(
                "[tauri][album] error http_status={} api_code={} base={:?} msg={:?}",
                status,
                env.code,
                base,
                msg
            );
            return Err(api_error(status, env.code, msg));
        }

        let encrypted = env
            .data
            .as_str()
            .ok_or_else(|| format!("unexpected data type: {}", env.data))?;
        let decrypted = decode_resp_data(encrypted, ts)?;
        remember_api_base(base);
        let album: serde_json::Value = serde_json::from_str(&decrypted)
            .map_err(|e| format!("parse decrypted json failed: {e}"))?;
        if let Some(series) = album.get("series").and_then(|v| v.as_array()) {
            if let Ok(tree) = read_latest_tree() {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                if let Some((latest_id, latest_sort)) = parse_series_latest(series) {
                    let entry = LatestChapterEntry {
                        aid: id.clone(),
                        latest_chapter_id: latest_id,
                        latest_chapter_sort: latest_sort,
                        updated_at: now,
                    };
                    if let Ok(val) = serde_json::to_vec(&entry) {
                        let _ = tree.insert(id.as_bytes(), val);
                        let _ = tree.flush();
                    }
                } else {
                    let _ = tree.remove(id.as_bytes());
                    let _ = tree.flush();
                }
            }
        }
        if let Ok(cache) = album_tags::AlbumTagCache::open() {
            let _ = cache.store_album(&id, &album, now_unix_ms());
        }
        return Ok(album);
    }

    Err(last_err.unwrap_or_else(|| "request failed".to_string()))
}
