use crate::api_domains;
use crate::api_protocol::{
    chapter_page_count, md5_hex, JM_APP_TOKEN_SECRET_2_DEFAULT, JM_HEADER_VER,
};
use crate::cancellation::CancelRegistry;
use crate::config::preferred_api_base;
use crate::domain_pool::{reading_domain_candidates, reading_domains};
use crate::http_client::api_domain_http_client;
use crate::reader_network::cancelable;
use crate::storage::read_comic_extra_tree;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;
use tauri::Emitter;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComicExtraEntry {
    id: String,
    #[serde(default)]
    page_count: u64,
    #[serde(default)]
    updated_at: i64,
}

#[tauri::command]
pub(crate) async fn api_chapter(
    app: tauri::AppHandle,
    id: String,
    cookies: HashMap<String, String>,
    read_key: Option<String>,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<serde_json::Value, String> {
    let token = read_key.as_deref().map(|key| registry.token_for(key));
    cancelable(load_chapter(&id, &cookies, Some(&app)), token.as_deref()).await?
}

async fn load_chapter(
    id: &str,
    cookies: &HashMap<String, String>,
    app: Option<&tauri::AppHandle>,
) -> Result<serde_json::Value, String> {
    let client = api_domain_http_client()?;
    let preferred = preferred_api_base();
    let candidates = reading_domain_candidates(preferred.as_deref())?;
    let result = fetch_chapter(id, cookies, &client, &candidates).await?;
    let route = app.map(|_| api_domains::ReadingRoute {
        fallback_from: preferred
            .filter(|base| base != &result.base)
            .or_else(|| result.failed_bases.first().cloned()),
        base: result.base.clone(),
    });
    let changed = reading_domains()
        .lock()
        .map_err(|error| error.to_string())?
        .confirm_reading(
            id,
            &result.base,
            &result.failed_bases,
            route,
            Instant::now(),
        );
    if let Some(app) = app.filter(|_| changed) {
        let _ = app.emit(api_domains::STATE_CHANGED, ());
    }
    Ok(result.chapter)
}

#[derive(Debug)]
struct ChapterResponse {
    base: String,
    chapter: serde_json::Value,
    failed_bases: Vec<String>,
}

async fn fetch_chapter(
    id: &str,
    cookies: &HashMap<String, String>,
    client: &reqwest::Client,
    candidates: &[String],
) -> Result<ChapterResponse, String> {
    let mut last_error = None;
    let mut failed_bases = Vec::new();
    for base in candidates {
        match api_domains::request_chapter(client, base, id, cookies).await {
            Ok((chapter, _)) => {
                return Ok(ChapterResponse {
                    base: base.clone(),
                    chapter,
                    failed_bases,
                });
            }
            Err(error) => {
                use api_domains::CheckStatus;
                logl!(
                    "[tauri][chapter] id={} base={} result={:?} http_status={:?}",
                    id,
                    base,
                    error.status,
                    error.http_status
                );
                if error.status == CheckStatus::Session {
                    return Err(error.message);
                }
                if error.status != CheckStatus::Api {
                    failed_bases.push(base.clone());
                }
                last_error = Some(error.message);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| "没有可用的 API 域名".to_string()))
}

#[tauri::command]
pub(crate) async fn api_comic_page_count(
    id: String,
    chapter_id: String,
    cookies: HashMap<String, String>,
) -> Result<Option<u64>, String> {
    let chapter = load_chapter(&chapter_id, &cookies, None).await?;
    let Some(page_count) = chapter_page_count(&chapter) else {
        return Ok(None);
    };

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("system time error: {e}"))?
        .as_secs() as i64;

    let entry = ComicExtraEntry {
        id,
        page_count,
        updated_at: now,
    };
    let tree = read_comic_extra_tree()?;
    let val = serde_json::to_vec(&entry).map_err(|e| format!("encode comic extra failed: {e}"))?;
    tree.insert(entry.id.as_bytes(), val)
        .map_err(|e| format!("write comic extra failed: {e}"))?;
    let _ = tree.flush();

    Ok(Some(page_count))
}

#[tauri::command]
pub(crate) async fn api_comic_extra_get(id: String) -> Result<Option<ComicExtraEntry>, String> {
    let tree = read_comic_extra_tree()?;
    let Some(bytes) = tree
        .get(id.as_bytes())
        .map_err(|e| format!("read comic extra failed: {e}"))?
    else {
        return Ok(None);
    };
    let entry: ComicExtraEntry =
        serde_json::from_slice(&bytes).map_err(|e| format!("decode comic extra failed: {e}"))?;
    Ok((entry.page_count > 0).then_some(entry))
}

const SCRAMBLE_220980: i64 = 220_980;
const SCRAMBLE_268850: i64 = 268_850;
const SCRAMBLE_421926: i64 = 421_926; // 2023-02-08 changed image split algorithm.

fn parse_scramble_id(text: &str) -> Option<i64> {
    let needle = "var scramble_id = ";
    let start = text.find(needle)? + needle.len();
    let tail = &text[start..];
    let mut end = 0usize;
    for (i, ch) in tail.char_indices() {
        if !ch.is_ascii_digit() {
            break;
        }
        end = i + ch.len_utf8();
    }
    if end == 0 {
        return None;
    }
    tail[..end].parse::<i64>().ok()
}

#[tauri::command]
pub(crate) async fn api_chapter_scramble_id(
    id: String,
    read_key: Option<String>,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<i64, String> {
    let client = api_domain_http_client()?;
    let preferred = preferred_api_base();
    let candidates = reading_domain_candidates(preferred.as_deref())?;
    let token = read_key.as_deref().map(|key| registry.token_for(key));
    cancelable(
        fetch_chapter_scramble_id(&id, &client, &candidates),
        token.as_deref(),
    )
    .await?
}

async fn fetch_chapter_scramble_id(
    id: &str,
    client: &reqwest::Client,
    candidates: &[String],
) -> Result<i64, String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("system time error: {e}"))?
        .as_secs() as i64;

    let token_secret = std::env::var("JM_APP_TOKEN_SECRET_2")
        .unwrap_or_else(|_| JM_APP_TOKEN_SECRET_2_DEFAULT.into());
    let token = md5_hex(&format!("{ts}{token_secret}"));
    let tokenparam = format!("{ts},{JM_HEADER_VER}");

    let mut last_error = None;
    let mut incomplete_template = false;

    for base in candidates {
        let url = format!(
            "{}/chapter_view_template/?id={}&mode=vertical&page=0&app_img_shunt=NaN",
            base.trim_end_matches('/'),
            urlencoding::encode(id)
        );

        let resp = match client
            .get(&url)
            .timeout(api_domains::REQUEST_TIMEOUT)
            .header("tokenparam", tokenparam.clone())
            .header("token", token.clone())
            .header(
                "user-agent",
                "Mozilla/5.0 (Linux; Android 7.1.2; DT1901A Build/N2G47O; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/86.0.4240.198 Mobile Safari/537.36",
            )
            .header("accept-encoding", "identity")
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                let message = format!("request failed: {error}");
                logl!("[tauri][chapter_scramble] base={} err={:?}", base, message);
                last_error = Some(message);
                continue;
            }
        };

        let status = resp.status();
        if !status.is_success() {
            logl!("[tauri][chapter_scramble] base={} status={}", base, status);
            last_error = Some(format!("http status {status}"));
            continue;
        }

        match resp.text().await {
            Ok(text) => {
                if let Some(value) = parse_scramble_id(&text) {
                    return Ok(value);
                }
                logl!(
                    "[tauri][chapter_scramble] missing scramble_id base={}",
                    base
                );
                incomplete_template = true;
            }
            Err(error) => {
                last_error = Some(format!("failed reading response text: {error}"));
            }
        }
    }

    if incomplete_template {
        return Ok(SCRAMBLE_220980);
    }
    Err(last_error.unwrap_or_else(|| "没有可用的 API 域名".to_string()))
}

fn get_segmentation_num(eps_id: i64, scramble_id: i64, picture_name: &str) -> i64 {
    if eps_id < scramble_id {
        return 0;
    }
    if eps_id < SCRAMBLE_268850 {
        return 10;
    }

    let digest = md5_hex(&format!("{eps_id}{picture_name}"));
    let last = digest.as_bytes().last().copied().unwrap_or(b'0') as i64; // ord(hex[-1])

    if eps_id > SCRAMBLE_421926 {
        let mut num = last % 8;
        num = num * 2 + 2;
        num
    } else {
        let mut num = last % 10;
        num = num * 2 + 2;
        num
    }
}

#[tauri::command]
pub(crate) async fn api_segmentation_nums(
    eps_id: String,
    scramble_id: i64,
    picture_names: Vec<String>,
) -> Result<Vec<i64>, String> {
    let eps = eps_id
        .parse::<i64>()
        .map_err(|_| "invalid eps_id".to_string())?;
    Ok(picture_names
        .iter()
        .map(|name| get_segmentation_num(eps, scramble_id, name))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_protocol::JM_APP_DATA_SECRET_DEFAULT;
    use aes::Aes256;
    use base64::Engine as _;
    use cipher::KeyInit;
    use std::io::Write as _;
    use std::time::Duration;

    const TEST_CHAPTER_PATH: &str = "chapter/?comicName=&skip=&id=1496233";

    fn encrypted_api_test_server(
        responses: Vec<(&'static str, Option<serde_json::Value>)>,
    ) -> (Vec<String>, std::thread::JoinHandle<()>) {
        use cipher::{block_padding::Pkcs7, BlockEncryptMut};
        use std::io::{BufRead, BufReader};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let candidates = (0..responses.len())
            .map(|idx| format!("http://{address}/{idx}"))
            .collect();
        let worker = std::thread::spawn(move || {
            for (idx, (path, payload)) in responses.into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut lines = BufReader::new(&mut stream).lines().map(Result::unwrap);
                assert_eq!(lines.next().unwrap(), format!("GET /{idx}/{path} HTTP/1.1"));
                let timestamp = lines
                    .take_while(|line| !line.is_empty())
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("tokenparam")
                            .then(|| value.trim().split(',').next().unwrap().to_owned())
                    })
                    .unwrap();
                let Some(payload) = payload else {
                    write!(
                        stream,
                        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    continue;
                };
                let secret = std::env::var("JM_APP_DATA_SECRET")
                    .unwrap_or_else(|_| JM_APP_DATA_SECRET_DEFAULT.into());
                let key = md5_hex(&format!("{timestamp}{secret}"));
                let mut data = payload.to_string().into_bytes();
                let len = data.len();
                data.resize(len + 16, 0);
                let ciphertext = ecb::Encryptor::<Aes256>::new_from_slice(key.as_bytes())
                    .unwrap()
                    .encrypt_padded_mut::<Pkcs7>(&mut data, len)
                    .unwrap();
                let encrypted = base64::engine::general_purpose::STANDARD.encode(ciphertext);
                let body = serde_json::json!({ "code": 200, "data": encrypted }).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (candidates, worker)
    }

    #[test]
    fn chapter_continues_past_empty_images_and_a_failed_fallback() {
        let valid = serde_json::json!({ "id": 1496233, "images": ["00001.jpg", "00002.jpg"] });
        let (candidates, worker) = encrypted_api_test_server(vec![
            (
                TEST_CHAPTER_PATH,
                Some(serde_json::json!({ "id": 1496233, "images": [] })),
            ),
            (TEST_CHAPTER_PATH, None),
            (TEST_CHAPTER_PATH, Some(valid.clone())),
        ]);
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let result = fetch_chapter("1496233", &HashMap::new(), &client, &candidates)
                .await
                .unwrap();
            assert_eq!(result.base, candidates[2]);
            assert_eq!(result.chapter, valid);
            assert_eq!(result.failed_bases, candidates[..2]);
        });
        worker.join().unwrap();
    }

    #[test]
    fn chapter_returns_an_error_when_all_domains_have_no_images() {
        let (candidates, worker) = encrypted_api_test_server(vec![
            (
                TEST_CHAPTER_PATH,
                Some(serde_json::json!({ "id": 1496233, "images": [] })),
            ),
            (
                TEST_CHAPTER_PATH,
                Some(serde_json::json!({ "id": 1496233 })),
            ),
        ]);
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let result = fetch_chapter("1496233", &HashMap::new(), &client, &candidates).await;
            assert!(result.unwrap_err().contains("未返回可用的图片列表"));
        });
        worker.join().unwrap();
    }

    #[test]
    fn domain_check_reports_empty_images_separately_from_a_valid_latest_response() {
        use api_domains::CheckKind;

        let (bases, worker) = encrypted_api_test_server(vec![
            (
                "latest/?page=0",
                Some(serde_json::json!({ "list": [{ "id": 1496233 }] })),
            ),
            (
                TEST_CHAPTER_PATH,
                Some(serde_json::json!({ "id": 1496233, "images": [] })),
            ),
        ]);
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let latest =
                api_domains::check_domain(&client, bases[0].clone(), CheckKind::Latest).await;
            let reading =
                api_domains::check_domain(&client, bases[1].clone(), CheckKind::Reading).await;
            assert_eq!(serde_json::to_value(latest).unwrap()["status"], "ok");
            let reading = serde_json::to_value(reading).unwrap();
            assert_eq!(reading["status"], "emptyImages");
            assert_eq!(reading["httpStatus"], 200);
        });
        worker.join().unwrap();
    }

    #[test]
    fn scramble_id_falls_back_after_redirect_and_incomplete_template() {
        use std::io::{BufRead, BufReader};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let candidates: Vec<_> = (0..3)
            .map(|index| format!("http://{address}/{index}"))
            .collect();
        let worker = std::thread::spawn(move || {
            let responses = [
                ("302 Found", ""),
                ("200 OK", "<html>missing chapter template</html>"),
                ("200 OK", "<script>var scramble_id = 268850;</script>"),
            ];
            for (index, (status, body)) in responses.into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut request = BufReader::new(&mut stream).lines().map(Result::unwrap);
                assert_eq!(
                    request.next().unwrap(),
                    format!("GET /{index}/chapter_view_template/?id=1496233&mode=vertical&page=0&app_img_shunt=NaN HTTP/1.1")
                );
                request.take_while(|line| !line.is_empty()).for_each(drop);
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            assert_eq!(
                fetch_chapter_scramble_id("1496233", &client, &candidates).await,
                Ok(SCRAMBLE_268850)
            );
        });
        worker.join().unwrap();
    }
}
