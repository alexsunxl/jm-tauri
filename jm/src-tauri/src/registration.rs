use crate::config::current_socks_proxy;
use base64::Engine as _;
use std::sync::{Arc, OnceLock};

static REGISTER_COOKIE_JAR: OnceLock<Arc<reqwest::cookie::Jar>> = OnceLock::new();

const JM_WEB_BASE_DEFAULT: &str = "https://18-comicblade.art";

fn register_cookie_jar() -> Arc<reqwest::cookie::Jar> {
    REGISTER_COOKIE_JAR
        .get_or_init(|| Arc::new(reqwest::cookie::Jar::default()))
        .clone()
}

fn register_client() -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder().cookie_provider(register_cookie_jar());
    if let Some(p) = current_socks_proxy() {
        if !p.trim().is_empty() {
            builder = builder
                .proxy(reqwest::Proxy::all(&p).map_err(|e| format!("invalid proxy url: {e}"))?);
        }
    }
    builder
        .build()
        .map_err(|e| format!("create http client failed: {e}"))
}

fn web_base_from_opt(web_base: Option<String>) -> String {
    if let Some(raw) = web_base {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        {
            return trimmed.trim_end_matches('/').to_string();
        }
    }
    std::env::var("JM_WEB_BASE").unwrap_or_else(|_| JM_WEB_BASE_DEFAULT.to_string())
}

fn parse_toastr_message(html: &str) -> (bool, String) {
    let find_msg = |needle: &str| -> Option<String> {
        let start = html.find(needle)? + needle.len();
        let tail = &html[start..];
        let end = tail.find("\")")?;
        Some(tail[..end].to_string())
    };

    if let Some(msg) = find_msg("toastr['success'](\"") {
        return (true, msg);
    }
    if let Some(msg) = find_msg("toastr['error'](\"") {
        return (false, msg);
    }
    (false, String::new())
}

fn normalize_verify_url(input: &str, base_override: Option<String>) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let base = web_base_from_opt(base_override);
    let base_host = base
        .split("://")
        .nth(1)
        .and_then(|s| s.split('/').next())
        .unwrap_or("");
    if base_host.is_empty() {
        return trimmed.to_string();
    }

    if let Some(host) = trimmed
        .split("://")
        .nth(1)
        .and_then(|s| s.split('/').next())
    {
        if !host.is_empty() && host != base_host {
            return trimmed.replace(host, base_host);
        }
    }
    trimmed.to_string()
}

#[tauri::command]
pub(crate) async fn api_register_captcha(web_base: Option<String>) -> Result<String, String> {
    let base = web_base_from_opt(web_base);
    let url = format!("{}/captcha", base.trim_end_matches('/'));
    let referer = format!("{}/signup", base.trim_end_matches('/'));

    let client = register_client()?;
    let resp = client
        .get(&url)
        .header("user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43")
        .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7")
        .header("accept-language", "zh-CN,zh;q=0.9")
        .header("accept-encoding", "identity")
        .header(reqwest::header::REFERER, referer)
        .send()
        .await
        .map_err(|e| format!("captcha request failed: {e}"))?;

    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("read captcha failed: {e}"))?;
    if !status.is_success() {
        return Err(format!("captcha http status {}", status.as_u16()));
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[tauri::command]
pub(crate) async fn api_register(
    username: String,
    email: String,
    password: String,
    verification: String,
    gender: String,
    web_base: Option<String>,
) -> Result<serde_json::Value, String> {
    let base = web_base_from_opt(web_base);
    let url = format!("{}/signup", base.trim_end_matches('/'));

    let gender = if gender.eq_ignore_ascii_case("female") {
        "Female"
    } else {
        "Male"
    };

    let client = register_client()?;
    let resp = client
        .post(&url)
        .header("user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43")
        .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7")
        .header("accept-language", "zh-CN,zh;q=0.9")
        .header("accept-encoding", "identity")
        .form(&[
            ("username", username.as_str()),
            ("password", password.as_str()),
            ("email", email.as_str()),
            ("verification", verification.as_str()),
            ("password_confirm", password.as_str()),
            ("gender", gender),
            ("age", "on"),
            ("terms", "on"),
            ("submit_signup", ""),
        ])
        .send()
        .await
        .map_err(|e| format!("register request failed: {e}"))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("read register response failed: {e}"))?;
    let (ok, msg) = parse_toastr_message(&text);

    if ok {
        return Ok(serde_json::json!({ "ok": true, "message": msg }));
    }

    if status.is_redirection() && msg.is_empty() {
        return Ok(serde_json::json!({ "ok": true, "message": "" }));
    }

    if status != reqwest::StatusCode::OK && msg.is_empty() {
        return Err(format!("register http status {}", status.as_u16()));
    }

    Ok(serde_json::json!({ "ok": false, "message": msg }))
}

#[tauri::command]
pub(crate) async fn api_register_verify(
    email: String,
    web_base: Option<String>,
) -> Result<serde_json::Value, String> {
    let base = web_base_from_opt(web_base);
    let url = format!("{}/confirm", base.trim_end_matches('/'));

    let client = register_client()?;
    let resp = client
        .post(&url)
        .header("user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43")
        .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7")
        .header("accept-language", "zh-CN,zh;q=0.9")
        .header("accept-encoding", "identity")
        .form(&[("email", email.as_str()), ("submit_confirm", "發送EMAIL")])
        .send()
        .await
        .map_err(|e| format!("verify mail request failed: {e}"))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("read verify mail response failed: {e}"))?;
    let (ok, msg) = parse_toastr_message(&text);

    if ok {
        return Ok(serde_json::json!({ "ok": true, "message": msg }));
    }
    if status.is_redirection() && msg.is_empty() {
        return Ok(serde_json::json!({ "ok": true, "message": "" }));
    }
    if status != reqwest::StatusCode::OK && msg.is_empty() {
        return Err(format!("verify mail http status {}", status.as_u16()));
    }
    Ok(serde_json::json!({ "ok": false, "message": msg }))
}

#[tauri::command]
pub(crate) async fn api_reset_password(
    email: String,
    web_base: Option<String>,
) -> Result<serde_json::Value, String> {
    let base = web_base_from_opt(web_base);
    let url = format!("{}/lost", base.trim_end_matches('/'));

    let client = register_client()?;
    let resp = client
        .post(&url)
        .header("user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43")
        .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7")
        .header("accept-language", "zh-CN,zh;q=0.9")
        .header("accept-encoding", "identity")
        .form(&[("email", email.as_str()), ("submit_lost", "恢復密碼")])
        .send()
        .await
        .map_err(|e| format!("reset password request failed: {e}"))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("read reset response failed: {e}"))?;
    let (ok, msg) = parse_toastr_message(&text);

    if ok {
        return Ok(serde_json::json!({ "ok": true, "message": msg }));
    }
    if status.is_redirection() && msg.is_empty() {
        return Ok(serde_json::json!({ "ok": true, "message": "" }));
    }
    if status != reqwest::StatusCode::OK && msg.is_empty() {
        return Err(format!("reset password http status {}", status.as_u16()));
    }
    Ok(serde_json::json!({ "ok": false, "message": msg }))
}

#[tauri::command]
pub(crate) async fn api_verify_mail(
    url: String,
    web_base: Option<String>,
) -> Result<serde_json::Value, String> {
    let url = normalize_verify_url(&url, web_base);
    if url.is_empty() {
        return Err("empty verify url".to_string());
    }

    let client = register_client()?;
    let resp = client
        .get(&url)
        .header("user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43")
        .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7")
        .header("accept-language", "zh-CN,zh;q=0.9")
        .header("accept-encoding", "identity")
        .send()
        .await
        .map_err(|e| format!("verify url request failed: {e}"))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("read verify url response failed: {e}"))?;
    let (ok, msg) = parse_toastr_message(&text);

    if ok {
        return Ok(serde_json::json!({ "ok": true, "message": msg }));
    }
    if status.is_redirection() && msg.is_empty() {
        return Ok(serde_json::json!({ "ok": true, "message": "" }));
    }
    if status != reqwest::StatusCode::OK && msg.is_empty() {
        return Err(format!("verify url http status {}", status.as_u16()));
    }
    Ok(serde_json::json!({ "ok": false, "message": msg }))
}
