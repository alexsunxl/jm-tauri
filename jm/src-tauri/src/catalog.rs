use crate::api_client::{api_get_encrypted, api_get_encrypted_with_query, api_post_encrypted};
use crate::api_protocol::{
    api_error, cookie_header, decode_resp_data, md5_hex, ApiEnvelope, JM_APP_TOKEN_SECRET_DEFAULT,
    JM_APP_VERSION, JM_HEADER_VER,
};
use crate::cancellation::CancelRegistry;
use crate::domain_pool::{api_base_candidates, remember_api_base};
use crate::http_client::{http_client, should_retry_body, should_retry_error, should_retry_status};
use crate::reader_network::cancelable;
use std::collections::HashMap;

#[tauri::command]
pub(crate) async fn api_latest(
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_get_encrypted("/latest", page, cookies).await
}

#[tauri::command]
pub(crate) async fn api_promote(
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_get_encrypted("/promote", page, cookies).await
}

#[tauri::command]
pub(crate) async fn api_history(
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_get_encrypted("/watch_list", page, cookies).await
}

#[tauri::command]
pub(crate) async fn api_daily(
    user_id: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let query = format!("user_id={}", user_id);
    api_get_encrypted_with_query("/daily", Some(query), cookies).await
}

#[tauri::command]
pub(crate) async fn api_daily_check(
    user_id: String,
    daily_id: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_post_encrypted(
        "/daily_chk",
        &[
            ("user_id", user_id.as_str()),
            ("daily_id", daily_id.as_str()),
        ],
        cookies,
    )
    .await
}

#[tauri::command]
pub(crate) async fn api_comments(
    aid: String,
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let aid_trim = aid.trim();
    let page_trim = page.trim();
    let page_val = if page_trim.is_empty() { "1" } else { page_trim };
    let query = format!(
        "mode=manhua&aid={}&page={}",
        urlencoding::encode(aid_trim),
        urlencoding::encode(page_val)
    );
    api_get_encrypted_with_query("/forum", Some(query), cookies).await
}

#[tauri::command]
pub(crate) async fn api_comment_send(
    aid: String,
    comment: String,
    comment_id: Option<String>,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let cid = comment_id.unwrap_or_default();
    let mut form = vec![("comment", comment.as_str()), ("aid", aid.as_str())];
    if !cid.trim().is_empty() {
        form.push(("comment_id", cid.as_str()));
    }
    api_post_encrypted("/comment", &form, cookies).await
}

#[tauri::command]
pub(crate) async fn api_categories(
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_get_encrypted_with_query("/categories", None, cookies).await
}

#[tauri::command]
pub(crate) async fn api_category_search(
    category: String,
    page: String,
    sort: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let mut params: Vec<(String, String)> = Vec::new();
    if let Ok(p) = page.parse::<i64>() {
        if p > 1 {
            params.push(("page".to_string(), p.to_string()));
        }
    }
    if !sort.trim().is_empty() {
        params.push(("o".to_string(), sort));
    }
    if !category.trim().is_empty() {
        params.push(("c".to_string(), category));
    }

    let query = if params.is_empty() {
        None
    } else {
        Some(
            params
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&"),
        )
    };

    api_get_encrypted_with_query("/categories/filter", query, cookies).await
}

#[tauri::command]
pub(crate) async fn api_search(
    webview: tauri::Webview,
    request_id: String,
    search_query: String,
    sort: String,
    page: String,
    tags_only: Option<bool>,
    cookies: HashMap<String, String>,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<serde_json::Value, String> {
    let key = search_cancel_key(webview.label(), &request_id);
    let token = registry.token_for(&key);
    cancelable(
        search_remote(
            search_query,
            sort,
            page,
            tags_only.unwrap_or(false),
            cookies,
        ),
        Some(&token),
    )
    .await?
}

fn search_cancel_key(webview_label: &str, request_id: &str) -> String {
    format!("search:{webview_label}:{request_id}")
}

#[tauri::command]
pub(crate) fn api_search_cancel(
    webview: tauri::Webview,
    request_id: String,
    registry: tauri::State<'_, CancelRegistry>,
) {
    registry.cancel(&search_cancel_key(webview.label(), &request_id));
}

async fn search_remote(
    search_query: String,
    sort: String,
    page: String,
    tags_only: bool,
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
        let mut url = format!(
            "{}/search/?search_query={}&o={}",
            base.trim_end_matches('/'),
            urlencoding::encode(&search_query),
            urlencoding::encode(&sort)
        );
        if page.trim() != "1" && !page.trim().is_empty() {
            url.push_str(&format!("&page={}", urlencoding::encode(page.trim())));
        }
        if tags_only {
            url.push_str("&main_tag=3");
        }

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
                    logl!("[tauri][search] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][search] retry base={} status={}", base, status);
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
            logl!("[tauri][search] retry base={} body_hint", base);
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
                "[tauri][search] error http_status={} api_code={} base={:?} msg={:?}",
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
        return serde_json::from_str(&decrypted)
            .map_err(|e| format!("parse decrypted json failed: {e}"));
    }

    Err(last_err.unwrap_or_else(|| "request failed".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_cancellation_is_scoped_and_works_before_the_request_starts() {
        tauri::async_runtime::block_on(async {
            let registry = CancelRegistry::default();
            let old = search_cancel_key("main", "page-2");
            registry.cancel(&old);
            let old_token = registry.token_for(&old);
            assert_eq!(
                cancelable(async { 2 }, Some(&old_token)).await,
                Err("cancelled".into())
            );

            let next_token = registry.token_for(&search_cancel_key("main", "page-3"));
            let other_window = registry.token_for(&search_cancel_key("other", "page-2"));
            assert_eq!(cancelable(async { 3 }, Some(&next_token)).await, Ok(3));
            assert_eq!(cancelable(async { 2 }, Some(&other_window)).await, Ok(2));
        });
    }
}
