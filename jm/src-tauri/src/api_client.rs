use crate::api_protocol::{
    api_error, cookie_header, decode_resp_data, md5_hex, ApiEnvelope, JM_APP_TOKEN_SECRET_DEFAULT,
    JM_APP_VERSION, JM_HEADER_VER,
};
use crate::domain_pool::{api_base_candidates, remember_api_base};
use crate::http_client::{http_client, should_retry_body, should_retry_error, should_retry_status};
use std::collections::HashMap;
use std::time::Duration;

pub(crate) async fn api_get_encrypted(
    path: &str,
    page: String,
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
            "{}/{}/?page={}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/'),
            page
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
                    logl!("[tauri][api] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][api] retry base={} status={}", base, status);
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
            logl!("[tauri][api] retry base={} body_hint", base);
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
                "[tauri][api] error path={} http_status={} api_code={} base={:?} msg={:?}",
                path,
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

pub(crate) const TAGS_FAVORITE_PATH: &str = "/tags_favorite";
pub(crate) const TAGS_FAVORITE_UPDATE_PATH: &str = "/tags_favorite_update";

async fn send_tag_request(
    url: &str,
    build: impl Fn(&str) -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, reqwest::Error> {
    let response = build(url).timeout(Duration::from_secs(10)).send().await?;
    let status = response.status();
    if status.is_server_error() || matches!(status.as_u16(), 404 | 405) {
        let alternate = format!("{}/", url.trim_end_matches('/'));
        drop(response);
        return build(&alternate)
            .timeout(Duration::from_secs(10))
            .send()
            .await;
    }
    Ok(response)
}

pub(crate) async fn api_get_encrypted_with_query(
    path: &str,
    query: Option<String>,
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
            "{}/{}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/')
        );

        if let Some(q) = query.clone() {
            if !q.is_empty() {
                if !url.ends_with('/') {
                    url.push('/');
                }
                url.push('?');
                url.push_str(&q);
            }
        }

        let build = |url: &str| {
            client.get(url)
                .header("tokenparam", tokenparam.clone())
                .header("token", token.clone())
                .header(
                    "user-agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43",
                )
                .header("accept-encoding", "identity")
                .header("version", JM_APP_VERSION)
                .header(reqwest::header::COOKIE, cookie_header(&cookies))
        };
        let response = if path == TAGS_FAVORITE_PATH {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                .to_string();
            send_tag_request(&url, |url| {
                build(url)
                    .header(reqwest::header::CACHE_CONTROL, "no-cache")
                    .query(&[("_", &now)])
            })
            .await
        } else {
            build(&url).send().await
        };
        let resp = match response {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("request failed: {e}");
                last_err = Some(msg.clone());
                if should_retry_error(&e) && pos + 1 < candidates.len() {
                    logl!("[tauri][api] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][api] retry base={} status={}", base, status);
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
            logl!("[tauri][api] retry base={} body_hint", base);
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
                "[tauri][api] error path={} http_status={} api_code={} base={:?} msg={:?}",
                path,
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

pub(crate) async fn api_post_encrypted(
    path: &str,
    form: &[(&str, &str)],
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
            "{}/{}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/')
        );

        let build = |url: &str| {
            client.post(url)
                .header("tokenparam", tokenparam.clone())
                .header("token", token.clone())
                .header(
                    "user-agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43",
                )
                .header("accept-encoding", "identity")
                .header("version", JM_APP_VERSION)
                .header(reqwest::header::COOKIE, cookie_header(&cookies))
                .form(form)
        };
        let response = if path == TAGS_FAVORITE_UPDATE_PATH {
            send_tag_request(&url, build).await
        } else {
            build(&url).send().await
        };
        let resp = match response {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("request failed: {e}");
                last_err = Some(msg.clone());
                if should_retry_error(&e) && pos + 1 < candidates.len() {
                    logl!("[tauri][api] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][api] retry base={} status={}", base, status);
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
            logl!("[tauri][api] retry base={} body_hint", base);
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
                "[tauri][api] error path={} http_status={} api_code={} base={:?} msg={:?}",
                path,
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
    use std::io::Write as _;

    #[test]
    fn tag_requests_retry_with_a_trailing_slash_on_the_same_host() {
        use std::io::{BufRead, BufReader};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}{TAGS_FAVORITE_PATH}",
            server.local_addr().unwrap()
        );
        let worker = std::thread::spawn(move || {
            for (path, status) in [
                ("/tags_favorite", "500 Internal Server Error"),
                ("/tags_favorite/", "200 OK"),
            ] {
                let (mut stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut lines = BufReader::new(&mut stream).lines();
                assert_eq!(
                    lines.next().unwrap().unwrap(),
                    format!("GET {path}?_=1 HTTP/1.1")
                );
                for line in lines {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });

        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let response = send_tag_request(&url, |url| client.get(url).query(&[("_", "1")]))
                .await
                .unwrap();
            assert_eq!(response.status(), reqwest::StatusCode::OK);
        });
        worker.join().unwrap();
    }
}
