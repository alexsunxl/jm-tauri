use crate::api_domains;
use crate::api_protocol::{
    md5_hex, unpad_like_python, JM_APP_TOKEN_SECRET_DEFAULT, JM_APP_VERSION, JM_HEADER_VER,
};
use crate::config::{
    current_socks_proxy, preferred_api_base, save_api_bases, save_preferred_api_base,
    stored_api_bases,
};
use crate::http_client::{api_domain_http_client, http_client};
use crate::storage::resolve_data_dir;
use aes::Aes256;
use base64::Engine as _;
use cipher::{block_padding::NoPadding, BlockDecryptMut, KeyInit};
use serde::Serialize;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Emitter;

static JM_API_BASES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static JM_API_BASE_CURRENT: Mutex<Option<String>> = Mutex::new(None);
static READING_DOMAINS: OnceLock<Mutex<api_domains::ReadingDomains>> = OnceLock::new();
static API_DOMAIN_CHECK_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static API_DOMAIN_REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const JM_API_BASE_DEFAULT: &str = "https://www.cdnhth.club";
const JM_API_BASE_LIST_DEFAULT: &[&str] = &["www.cdngwc.cc"];
const JM_API_DOMAIN_SERVER_LIST: &[&str] = &[
    "https://rup4a04-c01.tos-ap-southeast-1.bytepluses.com/newsvr-2025.txt",
    "https://rup4a04-c02.tos-cn-hongkong.bytepluses.com/newsvr-2025.txt",
];

const JM_API_DOMAIN_SERVER_SECRET: &str = "diosfjckwpqpdfjkvnqQjsik";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiBaseLatency {
    base: String,
    ms: i64,
    ok: bool,
    status: Option<u16>,
}

fn api_domain_cache_path() -> Result<std::path::PathBuf, String> {
    Ok(resolve_data_dir()?.join("api-domain-list.json"))
}

fn load_api_domain_cache() -> Vec<String> {
    let path = match api_domain_cache_path() {
        Ok(p) => p,
        Err(_) => return Vec::new(),
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let raw: Vec<String> = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for item in raw {
        if let Some(v) = normalize_api_base_root(&item) {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

fn save_api_domain_cache(list: &[String]) -> Result<(), String> {
    let path = api_domain_cache_path()?;
    let tmp = path.with_extension("json.tmp");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(list)
        .map_err(|e| format!("serialize api domain cache failed: {e}"))?;
    std::fs::write(&tmp, &bytes).map_err(|e| format!("write api domain cache tmp failed: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("commit api domain cache failed: {e}"))?;
    Ok(())
}

fn normalize_api_base(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }
    let with_scheme = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    Some(with_scheme.trim_end_matches('/').to_string())
}

fn normalize_api_base_root(input: &str) -> Option<String> {
    let normalized = normalize_api_base(input)?;
    if let Some(pos) = normalized.find("://") {
        let rest = &normalized[(pos + 3)..];
        if let Some(slash) = rest.find('/') {
            let prefix = &normalized[..pos];
            let host = &rest[..slash];
            return Some(format!("{prefix}://{host}"));
        }
    }
    Some(normalized)
}

fn parse_api_domain_list(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        for token in line.split(|c: char| c == ',' || c.is_whitespace()) {
            if let Some(v) = normalize_api_base_root(token) {
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
    }
    out
}

fn parse_api_domain_payload(payload: &str) -> Vec<String> {
    let value: serde_json::Value = match serde_json::from_str(payload) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let Some(server) = value.get("Server") else {
        return Vec::new();
    };
    if let Some(list) = server.as_array() {
        let mut out = Vec::new();
        for item in list {
            if let Some(s) = item.as_str() {
                if let Some(v) = normalize_api_base_root(s) {
                    if !out.contains(&v) {
                        out.push(v);
                    }
                }
            }
        }
        return out;
    }
    if let Some(s) = server.as_str() {
        return parse_api_domain_list(s);
    }
    Vec::new()
}

fn strip_leading_non_ascii(text: &str) -> &str {
    for (pos, ch) in text.char_indices() {
        if ch.is_ascii() {
            return &text[pos..];
        }
    }
    text
}

fn decode_domain_server_payload(data_b64: &str) -> Result<String, String> {
    let key = md5_hex(JM_API_DOMAIN_SERVER_SECRET).into_bytes();
    let mut trimmed = data_b64.trim().to_string();
    let pad = trimmed.len() % 4;
    if pad != 0 {
        trimmed.push_str(&"=".repeat(4 - pad));
    }
    let mut ciphertext = base64::engine::general_purpose::STANDARD
        .decode(trimmed.as_bytes())
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(trimmed.as_bytes()))
        .map_err(|e| format!("base64 decode failed: {e}"))?;

    type Aes256EcbDec = ecb::Decryptor<Aes256>;
    let cipher =
        Aes256EcbDec::new_from_slice(&key).map_err(|e| format!("cipher init failed: {e}"))?;

    let decrypted_padded = cipher
        .decrypt_padded_mut::<NoPadding>(&mut ciphertext)
        .map_err(|e| format!("decrypt failed: {e}"))?
        .to_vec();

    let decrypted = unpad_like_python(decrypted_padded);
    String::from_utf8(decrypted).map_err(|e| format!("utf8 decode failed: {e}"))
}

fn load_api_base_list() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let add = |out: &mut Vec<String>, s: &str| {
        if let Some(v) = normalize_api_base_root(s) {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    };

    for item in load_api_domain_cache() {
        add(&mut out, &item);
    }

    for item in &stored_api_bases() {
        add(&mut out, item);
    }

    if let Ok(list) = std::env::var("JM_API_BASE_LIST") {
        for item in list.split(|c: char| c == ',' || c.is_whitespace()) {
            add(&mut out, item);
        }
    }

    if out.is_empty() {
        if let Ok(single) = std::env::var("JM_API_BASE") {
            add(&mut out, &single);
        }
    }

    if out.is_empty() {
        for item in JM_API_BASE_LIST_DEFAULT {
            add(&mut out, item);
        }
    }

    if out.is_empty() {
        add(&mut out, JM_API_BASE_DEFAULT);
    }

    out
}

fn api_bases_state() -> &'static Mutex<Vec<String>> {
    JM_API_BASES.get_or_init(|| Mutex::new(load_api_base_list()))
}

fn get_api_bases() -> Vec<String> {
    api_bases_state()
        .lock()
        .map(|v| v.clone())
        .unwrap_or_default()
}

fn set_api_bases(list: Vec<String>) {
    if list.is_empty() {
        return;
    }

    if let Ok(mut bases) = api_bases_state().lock() {
        if let Ok(mut state) = reading_domains().lock() {
            state.retain(&list);
        }
        *bases = list;
    }
}

#[allow(dead_code)]
fn update_api_base_list(list: Vec<String>) -> Result<(), String> {
    if list.is_empty() {
        return Ok(());
    }
    save_api_bases(&list)?;
    set_api_bases(list);
    Ok(())
}

fn update_api_domain_cache(list: Vec<String>) -> Result<(), String> {
    if list.is_empty() {
        return Ok(());
    }
    save_api_domain_cache(&list)?;
    set_api_bases(list);
    Ok(())
}

pub(crate) fn api_base_candidates() -> Vec<String> {
    let mut bases = get_api_bases();
    let preferred = preferred_api_base();
    let last = JM_API_BASE_CURRENT
        .lock()
        .ok()
        .and_then(|base| base.clone());
    bases.sort_by_key(|base| {
        (
            preferred.as_ref() != Some(base),
            last.as_ref() != Some(base),
        )
    });
    bases
}

pub(crate) fn remember_api_base(base: &str) {
    if let Ok(mut current) = JM_API_BASE_CURRENT.lock() {
        *current = Some(base.to_owned());
    }
}

fn current_api_base() -> Option<String> {
    let base = api_base_candidates().into_iter().next();
    if let Some(b) = &base {
        logl!("[tauri][api] current api base: {}", b);
    }
    base
}

#[tauri::command]
pub(crate) fn api_api_base_current() -> Result<String, String> {
    current_api_base().ok_or_else(|| "api base unavailable".to_string())
}

#[tauri::command]
pub(crate) fn api_api_base_list() -> Result<Vec<String>, String> {
    Ok(get_api_bases())
}

#[tauri::command]
pub(crate) fn api_api_base_select(
    app: tauri::AppHandle,
    base: Option<String>,
) -> Result<Option<String>, String> {
    let normalized = match base {
        Some(base) => {
            let normalized =
                normalize_api_base_root(&base).ok_or_else(|| "invalid api base".to_string())?;
            if !get_api_bases().contains(&normalized) {
                return Err(format!("api base not found: {normalized}"));
            }
            Some(normalized)
        }
        None => None,
    };
    save_preferred_api_base(normalized.clone())?;
    let _ = app.emit(api_domains::STATE_CHANGED, ());
    Ok(normalized)
}

pub(crate) fn reading_domains() -> &'static Mutex<api_domains::ReadingDomains> {
    READING_DOMAINS.get_or_init(Mutex::default)
}

pub(crate) fn reading_domain_candidates(preferred: Option<&str>) -> Result<Vec<String>, String> {
    let bases = get_api_bases();
    let state = reading_domains()
        .lock()
        .map_err(|error| error.to_string())?;
    Ok(state.candidates(bases, preferred, Instant::now()))
}

#[tauri::command]
pub(crate) fn api_api_domain_state() -> Result<api_domains::SettingsState, String> {
    let bases = get_api_bases();
    let preferred = preferred_api_base();
    let state = reading_domains()
        .lock()
        .map_err(|error| error.to_string())?;
    Ok(state.settings(bases, preferred))
}

#[tauri::command]
pub(crate) async fn api_api_domain_check(
    app: tauri::AppHandle,
    progress: tauri::ipc::Channel<api_domains::DomainCheck>,
) -> Result<(), String> {
    let _guard = API_DOMAIN_CHECK_LOCK.lock().await;
    let client = api_domain_http_client()?;
    let mut pending = get_api_bases().into_iter().flat_map(|base| {
        [
            (base.clone(), api_domains::CheckKind::Latest),
            (base, api_domains::CheckKind::Reading),
        ]
    });
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        while tasks.len() < 3 {
            let Some((base, kind)) = pending.next() else {
                break;
            };
            let client = client.clone();
            tasks.spawn(async move { api_domains::check_domain(&client, base, kind).await });
        }
        let Some(result) = tasks.join_next().await else {
            break;
        };
        let check = result.map_err(|error| error.to_string())?;
        let bases = api_bases_state()
            .lock()
            .map_err(|error| error.to_string())?;
        if !bases.contains(&check.base) {
            continue;
        }
        reading_domains()
            .lock()
            .map_err(|error| error.to_string())?
            .record_check(check.clone(), Instant::now());
        drop(bases);
        let _ = progress.send(check);
    }
    let _ = app.emit(api_domains::STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn api_api_base_latency() -> Result<Vec<ApiBaseLatency>, String> {
    let bases = get_api_bases();
    let client = http_client()?;
    let mut out = Vec::with_capacity(bases.len());
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("system time error: {e}"))?
        .as_secs() as i64;
    let token_secret =
        std::env::var("JM_APP_TOKEN_SECRET").unwrap_or_else(|_| JM_APP_TOKEN_SECRET_DEFAULT.into());
    let token = md5_hex(&format!("{ts}{token_secret}"));
    let tokenparam = format!("{ts},{JM_HEADER_VER}");
    for base in bases {
        let url = format!("{}/latest/?page=0", base.trim_end_matches('/'));
        let started = Instant::now();
        let resp = tokio::time::timeout(
            Duration::from_secs(5),
            client
                .get(&url)
                .header("tokenparam", tokenparam.clone())
                .header("token", token.clone())
                .header(
                    "user-agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0.0.0 Safari/537.36 Edg/114.0.1823.43",
                )
                .header("accept-encoding", "identity")
                .header("version", JM_APP_VERSION)
                .send(),
        )
        .await;
        let mut ok = false;
        let mut status = None;
        match resp {
            Ok(Ok(r)) => {
                status = Some(r.status().as_u16());
                ok = r.status().is_success();
            }
            Ok(Err(_)) => {}
            Err(_) => {}
        }
        out.push(ApiBaseLatency {
            base,
            ms: started.elapsed().as_millis() as i64,
            ok,
            status,
        });
    }
    Ok(out)
}

async fn fetch_api_domain_list() -> Result<Vec<String>, String> {
    let client = http_client()?;
    let mut last_err: Option<String> = None;
    for url in JM_API_DOMAIN_SERVER_LIST {
        logl!("[tauri][api] domain fetch start url={}", url);
        let resp = match client.get(*url).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = Some(format!("fetch failed: {e}"));
                logl!("[tauri][api] domain fetch error url={} err={}", url, e);
                continue;
            }
        };
        if !resp.status().is_success() {
            last_err = Some(format!("http status {} from {}", resp.status(), url));
            logl!(
                "[tauri][api] domain fetch status url={} status={}",
                url,
                resp.status()
            );
            continue;
        }
        let body = resp
            .text()
            .await
            .map_err(|e| format!("read response body failed: {e}"))?;
        let cleaned = strip_leading_non_ascii(&body);
        let mut list = Vec::new();
        match decode_domain_server_payload(cleaned) {
            Ok(decoded) => {
                list = parse_api_domain_payload(&decoded);
                if list.is_empty() {
                    let preview = decoded.chars().take(200).collect::<String>();
                    logl!("[tauri][api] domain decode payload empty: {}", preview);
                }
            }
            Err(e) => {
                let preview = cleaned.chars().take(200).collect::<String>();
                logl!(
                    "[tauri][api] domain decode failed: {} raw_preview={}",
                    e,
                    preview
                );
            }
        }
        if list.is_empty() {
            list = parse_api_domain_list(cleaned);
        }
        if !list.is_empty() {
            logl!(
                "[tauri][api] domain fetch success url={} count={}",
                url,
                list.len()
            );
            logl!("[tauri][api] domain fetch list: {}", list.join(", "));
            return Ok(list);
        }
        last_err = Some(format!("empty domain list from {}", url));
        logl!("[tauri][api] domain fetch empty url={}", url);
    }
    Err(last_err.unwrap_or_else(|| "api domain list unavailable".to_string()))
}

pub(crate) async fn refresh_api_domains() -> Result<Vec<String>, String> {
    let _guard = API_DOMAIN_REFRESH_LOCK.lock().await;
    let list = fetch_api_domain_list().await?;
    update_api_domain_cache(list.clone())?;
    Ok(list)
}

#[tauri::command]
pub(crate) async fn api_api_domain_fetch(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let list = refresh_api_domains().await?;
    let _ = app.emit(api_domains::STATE_CHANGED, ());
    Ok(list)
}

#[tauri::command]
pub(crate) async fn api_proxy_check(proxy: Option<String>) -> Result<String, String> {
    let proxy = proxy
        .and_then(|s| {
            let t = s.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        })
        .or_else(current_socks_proxy);

    let Some(proxy) = proxy else {
        return Err("未配置SOCKS代理".to_string());
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .proxy(reqwest::Proxy::all(&proxy).map_err(|e| format!("invalid proxy url: {e}"))?)
        .build()
        .map_err(|e| format!("create http client failed: {e}"))?;

    let probe_url = current_api_base().unwrap_or_else(|| JM_API_BASE_DEFAULT.to_string());
    let resp = client
        .get(&probe_url)
        .send()
        .await
        .map_err(|e| format!("proxy request failed: {e}"))?;

    let status = resp.status();
    if status.is_success() || status.is_redirection() {
        Ok(format!("代理连接成功（HTTP {}）", status.as_u16()))
    } else {
        Err(format!("代理连接失败（HTTP {}）", status.as_u16()))
    }
}
