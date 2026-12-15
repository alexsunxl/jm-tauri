use aes::Aes256;
use base64::Engine as _;
use cipher::{block_padding::NoPadding, BlockDecryptMut, KeyInit};
use serde::Deserialize;
use std::collections::HashMap;

pub(crate) const JM_HEADER_VER: &str = "1.7.5";
pub(crate) const JM_APP_VERSION: &str = "2.0.6";

pub(crate) const JM_APP_DATA_SECRET_DEFAULT: &str = "185Hcomic3PAPP7R";
pub(crate) const JM_APP_TOKEN_SECRET_DEFAULT: &str = "18comicAPP";
pub(crate) const JM_APP_TOKEN_SECRET_2_DEFAULT: &str = "18comicAPPContent";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiEnvelope {
    pub(crate) code: i64,
    #[serde(default)]
    pub(crate) error_msg: String,
    #[serde(default)]
    pub(crate) message: String,
    pub(crate) data: serde_json::Value,
}

pub(crate) fn md5_hex(input: &str) -> String {
    format!("{:x}", md5::compute(input.as_bytes()))
}

pub(crate) fn unpad_like_python(mut data: Vec<u8>) -> Vec<u8> {
    if data.is_empty() {
        return data;
    }
    let pad = *data.last().unwrap() as usize;
    let new_len = data.len().saturating_sub(pad);
    data.truncate(new_len);
    data
}

fn preview_bytes_hex(bytes: &[u8], limit: usize) -> String {
    let mut out = String::new();
    let n = bytes.len().min(limit);
    for (i, b) in bytes[..n].iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn looks_like_json_utf8(s: &str) -> bool {
    let trimmed = s.trim_start_matches(['\u{0000}', ' ', '\n', '\r', '\t']);
    trimmed.starts_with('{') || trimmed.starts_with('[')
}

pub(crate) fn decode_resp_data(data_b64: &str, ts: i64) -> Result<String, String> {
    let debug = std::env::var("JM_DEBUG_LOGIN").ok().as_deref() == Some("1");

    let secret =
        std::env::var("JM_APP_DATA_SECRET").unwrap_or_else(|_| JM_APP_DATA_SECRET_DEFAULT.into());

    let key = md5_hex(&format!("{ts}{secret}")).into_bytes(); // jmcomic: md5hex(...).encode('utf-8')

    let mut ciphertext = base64::engine::general_purpose::STANDARD
        .decode(data_b64)
        .map_err(|e| format!("base64 decode failed: {e}"))?;

    type Aes256EcbDec = ecb::Decryptor<Aes256>;
    let cipher =
        Aes256EcbDec::new_from_slice(&key).map_err(|e| format!("cipher init failed: {e}"))?;

    let decrypted_padded = cipher
        .decrypt_padded_mut::<NoPadding>(&mut ciphertext)
        .map_err(|e| format!("decrypt failed: {e}"))?
        .to_vec();

    let decrypted = unpad_like_python(decrypted_padded);
    if debug {
        logl!(
            "[tauri][login][decrypt] secret={:?} key_len={} decrypted_len={} hex_preview={}",
            secret,
            key.len(),
            decrypted.len(),
            preview_bytes_hex(&decrypted, 32)
        );
    }

    let s = String::from_utf8(decrypted).map_err(|e| format!("utf8 decode failed: {e}"))?;
    if !looks_like_json_utf8(&s) {
        return Err("decoded text is not json-like".into());
    }
    Ok(s)
}

pub(crate) fn cookie_header(cookies: &HashMap<String, String>) -> String {
    cookies
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

pub(crate) fn is_auth_expired_api_error(api_code: i64, msg: &str) -> bool {
    if matches!(api_code, 401 | 403) {
        return true;
    }

    let lower = msg.to_ascii_lowercase();
    if lower.contains("login")
        && (lower.contains("required")
            || lower.contains("invalid")
            || lower.contains("expired")
            || lower.contains("please"))
    {
        return true;
    }
    if lower.contains("token") && (lower.contains("invalid") || lower.contains("expired")) {
        return true;
    }

    let compact = msg
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>();
    let has_login_word =
        compact.contains("登录") || compact.contains("登入") || compact.contains("登錄");
    has_login_word
        && (compact.contains("请先")
            || compact.contains("請先")
            || compact.contains("未")
            || compact.contains("无效")
            || compact.contains("無效")
            || compact.contains("失效")
            || compact.contains("过期")
            || compact.contains("過期"))
}

pub(crate) fn api_error(
    status: reqwest::StatusCode,
    api_code: i64,
    msg: impl AsRef<str>,
) -> String {
    let msg = msg.as_ref();
    let effective_status =
        if matches!(status.as_u16(), 401 | 403) || is_auth_expired_api_error(api_code, msg) {
            401
        } else {
            status.as_u16()
        };
    format!(
        "HTTP_STATUS={};API_CODE={};{}",
        effective_status, api_code, msg
    )
}

pub(crate) fn chapter_page_count(chapter: &serde_json::Value) -> Option<u64> {
    let count = chapter
        .get("images")?
        .as_array()?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .count() as u64;
    (count > 0).then_some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_chinese_auth_expired_messages() {
        assert!(is_auth_expired_api_error(200, "请先登录"));
        assert!(is_auth_expired_api_error(200, "登录态无效"));
        assert!(is_auth_expired_api_error(200, "登入已失效"));
    }

    #[test]
    fn detects_english_auth_expired_messages() {
        assert!(is_auth_expired_api_error(200, "login required"));
        assert!(is_auth_expired_api_error(200, "token expired"));
        assert!(is_auth_expired_api_error(401, "whatever"));
    }

    #[test]
    fn api_error_normalizes_auth_expired_to_401() {
        let err = api_error(reqwest::StatusCode::OK, 200, "请先登录");
        assert!(err.starts_with("HTTP_STATUS=401;API_CODE=200;"));
    }

    #[test]
    fn api_error_keeps_non_auth_business_errors_at_original_status() {
        let err = api_error(reqwest::StatusCode::OK, 5001, "comic not found");
        assert!(err.starts_with("HTTP_STATUS=200;API_CODE=5001;"));
    }

    #[test]
    fn page_count_requires_a_nonempty_chapter_image_list() {
        let photos: Vec<_> = (1..=59).map(|page| format!("{page:05}.jpg")).collect();
        let chapter = serde_json::json!({ "id": 1496233, "series": [], "images": photos });
        assert_eq!(chapter_page_count(&chapter), Some(59));
        assert_eq!(chapter_page_count(&serde_json::json!({})), None);
        assert_eq!(
            chapter_page_count(&serde_json::json!({ "images": [] })),
            None
        );
        assert_eq!(
            chapter_page_count(&serde_json::json!({ "images": [null, "  ", 0] })),
            None
        );
    }
}
