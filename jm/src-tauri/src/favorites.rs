use crate::api_client::{
    api_get_encrypted_with_query, api_post_encrypted, TAGS_FAVORITE_PATH, TAGS_FAVORITE_UPDATE_PATH,
};
use crate::api_protocol::{
    api_error, cookie_header, decode_resp_data, md5_hex, ApiEnvelope, JM_APP_TOKEN_SECRET_DEFAULT,
    JM_APP_VERSION, JM_HEADER_VER,
};
use crate::domain_pool::{api_base_candidates, remember_api_base};
use crate::http_client::{http_client, should_retry_body, should_retry_error, should_retry_status};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[tauri::command]
pub(crate) async fn api_favorites(
    page: String,
    sort: String,
    folder_id: String,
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
        let url = format!(
            "{}/favorite/?page={}&folder_id={}&o={}",
            base.trim_end_matches('/'),
            page,
            folder_id,
            sort
        );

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
                    logl!("[tauri][fav] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][fav] retry base={} status={}", base, status);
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
            logl!("[tauri][fav] retry base={} body_hint", base);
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
                "[tauri][fav] error http_status={} api_code={} base={:?} msg={:?}",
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

#[derive(Deserialize, Serialize)]
pub(crate) struct OnlineFavoriteTag {
    tag: String,
    #[serde(default, rename(serialize = "updatedAt"))]
    updated_at: Option<String>,
}

#[derive(Deserialize)]
struct OnlineFavoriteTags {
    list: Vec<OnlineFavoriteTag>,
}

fn require_tag_session(cookies: &HashMap<String, String>) -> Result<(), String> {
    if cookies.is_empty() {
        return Err(api_error(
            reqwest::StatusCode::UNAUTHORIZED,
            401,
            "请先登录",
        ));
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn api_online_favorite_tags(
    cookies: HashMap<String, String>,
) -> Result<Vec<OnlineFavoriteTag>, String> {
    require_tag_session(&cookies)?;
    let data = api_get_encrypted_with_query(TAGS_FAVORITE_PATH, None, cookies).await?;
    let tags: OnlineFavoriteTags =
        serde_json::from_value(data).map_err(|error| format!("无法读取收藏标签列表：{error}"))?;
    let mut seen = std::collections::HashSet::new();
    Ok(tags
        .list
        .into_iter()
        .filter_map(|mut entry| {
            entry.tag = entry.tag.trim().to_string();
            (!entry.tag.is_empty() && seen.insert(entry.tag.clone())).then_some(entry)
        })
        .collect())
}

#[tauri::command]
pub(crate) async fn api_online_favorite_tag_set(
    tag: String,
    favorite: bool,
    cookies: HashMap<String, String>,
) -> Result<(), String> {
    require_tag_session(&cookies)?;
    let tag = tag.trim();
    if tag.is_empty() || tag.contains(',') {
        return Err("标签为空或含有接口不支持的逗号".to_string());
    }
    let operation = if favorite { "add" } else { "remove" };
    let data = api_post_encrypted(
        TAGS_FAVORITE_UPDATE_PATH,
        &[("type", operation), ("tags", tag)],
        cookies,
    )
    .await?;
    if data.get("status").and_then(serde_json::Value::as_str) == Some("ok") {
        return Ok(());
    }
    Err(data
        .get("msg")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("服务器未确认收藏操作")
        .to_string())
}

#[tauri::command]
pub(crate) async fn api_favorite_toggle(
    aid: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_post_encrypted("/favorite", &[("aid", aid.as_str())], cookies).await
}

#[tauri::command]
pub(crate) async fn api_favorite_folder_add(
    name: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_post_encrypted(
        "/favorite_folder",
        &[("folder_name", name.as_str()), ("type", "add")],
        cookies,
    )
    .await
}

#[tauri::command]
pub(crate) async fn api_favorite_folder_del(
    folder_id: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_post_encrypted(
        "/favorite_folder",
        &[("folder_id", folder_id.as_str()), ("type", "del")],
        cookies,
    )
    .await
}

#[tauri::command]
pub(crate) async fn api_favorite_folder_move(
    aid: String,
    folder_id: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_post_encrypted(
        "/favorite_folder",
        &[
            ("folder_id", folder_id.as_str()),
            ("type", "move"),
            ("aid", aid.as_str()),
        ],
        cookies,
    )
    .await
}
