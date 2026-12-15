use crate::api_protocol::{
    decode_resp_data, md5_hex, JM_APP_TOKEN_SECRET_DEFAULT, JM_APP_VERSION, JM_HEADER_VER,
};
use crate::config::save_session_cookies;
use crate::domain_pool::{api_base_candidates, remember_api_base};
use crate::http_client::{http_client, should_retry_body, should_retry_error, should_retry_status};
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiLoginResponse {
    code: i64,
    #[serde(default)]
    error_msg: String,
    #[serde(default)]
    message: String,
    data: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct ApiUserInfo {
    uid: serde_json::Value,
    username: String,
    #[serde(rename = "level_name")]
    level_name: String,
    #[serde(deserialize_with = "de_i64")]
    level: i64,
    #[serde(deserialize_with = "de_i64")]
    coin: i64,
    #[serde(default)]
    gender: String,
    #[serde(rename = "album_favorites")]
    #[serde(deserialize_with = "de_i64")]
    favorites: i64,
    #[serde(rename = "album_favorites_max")]
    #[serde(deserialize_with = "de_i64")]
    can_favorites: i64,
    #[serde(default, deserialize_with = "de_i64_default")]
    exp: i64,
    #[serde(rename = "nextLevelExp", default, deserialize_with = "de_i64_default")]
    next_level_exp: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoginResult {
    user: ApiUserInfo,
    cookies: HashMap<String, String>,
}

fn de_i64<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Number(n) => n
            .as_i64()
            .ok_or_else(|| serde::de::Error::custom("number out of range for i64")),
        serde_json::Value::String(s) => s
            .parse::<i64>()
            .map_err(|_| serde::de::Error::custom("invalid i64 string")),
        serde_json::Value::Null => Err(serde::de::Error::custom("null where i64 expected")),
        other => Err(serde::de::Error::custom(format!(
            "invalid type for i64: {other}"
        ))),
    }
}

fn de_i64_default<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Null => Ok(0),
        serde_json::Value::Number(n) => n
            .as_i64()
            .ok_or_else(|| serde::de::Error::custom("number out of range for i64")),
        serde_json::Value::String(s) => s
            .parse::<i64>()
            .map_err(|_| serde::de::Error::custom("invalid i64 string")),
        other => Err(serde::de::Error::custom(format!(
            "invalid type for i64: {other}"
        ))),
    }
}

#[tauri::command]
pub(crate) async fn login(username: String, password: String) -> Result<LoginResult, String> {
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
        let url = format!("{}/login", base.trim_end_matches('/'));

        let resp = match client
            .post(&url)
            .header("tokenparam", tokenparam.clone())
            .header("token", token.clone())
            .header("user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43")
            .header("accept-encoding", "identity")
            .header("version", JM_APP_VERSION)
            .form(&[("username", username.as_str()), ("password", password.as_str())])
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("request failed: {e}");
                last_err = Some(msg.clone());
                if should_retry_error(&e) && pos + 1 < candidates.len() {
                    logl!("[tauri][login] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        let headers = resp.headers().clone();

        let mut cookies = HashMap::new();
        for c in resp.cookies() {
            cookies.insert(c.name().to_string(), c.value().to_string());
        }

        let body_bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("failed reading response body: {e}"))?;

        let body_preview = String::from_utf8_lossy(&body_bytes)
            .chars()
            .take(500)
            .collect::<String>();

        logl!(
            "[tauri][login] status={} url={} content-type={:?} content-encoding={:?} body_len={} body_preview={:?}",
            status,
            url,
            headers.get(reqwest::header::CONTENT_TYPE),
            headers.get(reqwest::header::CONTENT_ENCODING),
            body_bytes.len(),
            body_preview
        );

        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][login] retry base={} status={}", base, status);
            continue;
        }
        if should_retry_body(&body_preview) && pos + 1 < candidates.len() {
            let msg = "body indicates invalid domain".to_string();
            last_err = Some(msg.clone());
            logl!("[tauri][login] retry base={} body_hint", base);
            continue;
        }

        let body: ApiLoginResponse = serde_json::from_slice(&body_bytes).map_err(|e| {
            format!(
                "invalid json response: status={status}, err={e}, body_preview={:?}",
                body_preview
            )
        })?;

        if body.code != 200 {
            let msg = if !body.error_msg.is_empty() {
                body.error_msg
            } else if !body.message.is_empty() {
                body.message
            } else {
                format!("login failed, code={}", body.code)
            };
            return Err(msg);
        }

        let data_b64 = body
            .data
            .ok_or_else(|| "missing response data".to_string())?;
        let decrypted = decode_resp_data(&data_b64, ts)?;
        let user: ApiUserInfo =
            serde_json::from_str(&decrypted).map_err(|e| format!("parse user data failed: {e}"))?;

        remember_api_base(base);
        if let Err(e) = save_session_cookies(cookies.clone()) {
            logl!("[tauri][login] save cookies failed: {e}");
        }
        return Ok(LoginResult { user, cookies });
    }

    Err(last_err.unwrap_or_else(|| "login failed".to_string()))
}
