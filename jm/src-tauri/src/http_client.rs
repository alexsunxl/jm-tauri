use crate::config::current_socks_proxy;

fn http_client_builder() -> Result<reqwest::ClientBuilder, String> {
    let mut builder = reqwest::Client::builder();
    if let Some(p) = current_socks_proxy() {
        if !p.trim().is_empty() {
            builder = builder
                .proxy(reqwest::Proxy::all(&p).map_err(|e| format!("invalid proxy url: {e}"))?);
        }
    }
    Ok(builder)
}

pub(crate) fn http_client() -> Result<reqwest::Client, String> {
    http_client_builder()?
        .build()
        .map_err(|e| format!("create http client failed: {e}"))
}

pub(crate) fn api_domain_http_client() -> Result<reqwest::Client, String> {
    http_client_builder()?
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("too many redirects");
            }
            if attempt.previous().first().and_then(|url| url.host_str()) != attempt.url().host_str()
            {
                return attempt.stop();
            }
            attempt.follow()
        }))
        .build()
        .map_err(|e| format!("create http client failed: {e}"))
}

pub(crate) fn should_retry_status(status: reqwest::StatusCode) -> bool {
    let code = status.as_u16();
    matches!(code, 403 | 500 | 502 | 503 | 504 | 520 | 524) || status.is_server_error()
}

pub(crate) fn should_retry_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect()
}

pub(crate) fn should_retry_body(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("404 not found")
        || lower.contains("apache server")
        || lower.contains("cloudflare")
}
