use crate::cancellation::CancelRegistry;
use crate::cover_cache;
use crate::http_client::http_client;
use crate::image_processing::{descramble_image_bytes, mime_from_format};
use crate::page_cache;
use crate::read_cache::run_cache_disk_task;
use crate::reader_network::cancelable;
use crate::reader_network::ReaderNetworkReporter;
use crate::storage::{resolve_read_cache_dir, sanitize_path_component};
use base64::Engine as _;
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::time::Instant;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImagePayload {
    mime: String,
    data_b64: String,
}

#[tauri::command]
pub(crate) async fn api_cover_cache(url: String, app: tauri::AppHandle) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("empty url".to_string());
    }
    let dir = resolve_read_cache_dir(&app)?.join("cover");
    let path = cover_cache::load_cover(&dir, url, http_client).await?;
    Ok(path.to_string_lossy().into_owned())
}

fn mime_from_path(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

pub(crate) fn jmcache_protocol<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode};

    let app = ctx.app_handle();
    let path = request.uri().path();
    let path_part = path.strip_prefix('/').unwrap_or(path);

    let decoded = match urlencoding::decode(path_part) {
        Ok(s) => s.into_owned(),
        Err(_) => {
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .body(b"bad path encoding".to_vec())
                .unwrap_or_else(|_| Response::new(Vec::new()));
        }
    };

    let requested = std::path::PathBuf::from(decoded);
    let base = match resolve_read_cache_dir(app) {
        Ok(p) => p,
        Err(e) => {
            logl!("[tauri][jmcache] resolve cache dir failed: {e}");
            return Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(b"cache dir error".to_vec())
                .unwrap_or_else(|_| Response::new(Vec::new()));
        }
    };

    let (requested_canon, base_canon) = match (
        std::fs::canonicalize(&requested),
        std::fs::canonicalize(&base),
    ) {
        (Ok(r), Ok(b)) => (r, b),
        _ => {
            return Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(b"not found".to_vec())
                .unwrap_or_else(|_| Response::new(Vec::new()));
        }
    };

    if !requested_canon.starts_with(&base_canon) {
        logl!(
            "[tauri][jmcache] forbidden path requested={:?} base={:?}",
            requested_canon,
            base_canon
        );
        return Response::builder()
            .status(StatusCode::FORBIDDEN)
            .body(b"forbidden".to_vec())
            .unwrap_or_else(|_| Response::new(Vec::new()));
    }

    let bytes = match std::fs::read(&requested_canon) {
        Ok(b) => b,
        Err(_) => {
            return Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(b"not found".to_vec())
                .unwrap_or_else(|_| Response::new(Vec::new()));
        }
    };

    let mime = mime_from_path(&requested_canon);
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", mime)
        .body(bytes)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[tauri::command]
pub(crate) async fn api_image_descramble(url: String, num: i64) -> Result<ImagePayload, String> {
    let started = Instant::now();
    logd!("[tauri][img] start url={:?} num={}", url, num);

    let client = http_client()?;
    let resp = client
        .get(&url)
        .header("accept-encoding", "identity")
        .send()
        .await
        .map_err(|e| format!("request failed: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        logd!(
            "[tauri][img] http_error status={} url={:?} cost_ms={}",
            status,
            url,
            started.elapsed().as_millis()
        );
        return Err(format!("image http error: {status}"));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("read image failed: {e}"))?;

    let (out, fmt) = descramble_image_bytes(&bytes, num)?;
    let mime = mime_from_format(fmt).to_string();
    let data_b64 = base64::engine::general_purpose::STANDARD.encode(out);

    logd!(
        "[tauri][img] ok url={:?} num={} mime={} b64_len={} cost_ms={}",
        url,
        num,
        mime,
        data_b64.len(),
        started.elapsed().as_millis()
    );
    Ok(ImagePayload { mime, data_b64 })
}

#[tauri::command]
pub(crate) async fn api_image_descramble_file(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    url: String,
    num: i64,
    aid: Option<String>,
    read_key: Option<String>,
    force_refresh: Option<bool>,
    cache_only: Option<bool>,
    on_network_progress: Option<tauri::ipc::JavaScriptChannelId>,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<String, String> {
    let on_network_progress = on_network_progress.map(|id| id.channel_on(webview));
    let started = Instant::now();
    let num = if num <= 1 { 1 } else { num };
    logd!(
        "[tauri][imgfile] start url={:?} num={} read_key={:?}",
        url,
        num,
        read_key
    );

    let token = read_key.as_deref().map(|k| registry.token_for(k));
    if let Some(t) = &token {
        if t.load(Ordering::Relaxed) {
            logd!(
                "[tauri][imgfile] cancelled(before) url={:?} num={} read_key={:?} cost_ms={}",
                url,
                num,
                read_key,
                started.elapsed().as_millis()
            );
            return Err("cancelled".to_string());
        }
    }

    let base_dir = resolve_read_cache_dir(&app)?;
    let out_dir = match aid.as_deref() {
        Some(a) => base_dir.join("read").join(sanitize_path_component(a)),
        None => base_dir.join("read").join("unknown"),
    };
    let page = page_cache::PageCache::new(&out_dir, &url, num);
    if !force_refresh.unwrap_or(false) || cache_only.unwrap_or(false) {
        let cached = page.clone();
        let hit = run_cache_disk_task(move || cached.lookup()).await?;
        if token.as_ref().is_some_and(|t| t.load(Ordering::Relaxed)) {
            return Err("cancelled".into());
        }
        if let Some(path) = hit {
            return Ok(path.to_string_lossy().into_owned());
        }
    }

    if cache_only.unwrap_or(false) {
        return Err("当前页没有可用的离线缓存".into());
    }
    let client = http_client()?;
    // Cache hits above emit no samples. Stop measuring before descrambling or disk writes.
    let mut network = ReaderNetworkReporter::new(on_network_progress);
    let mut resp = cancelable(
        client
            .get(&url)
            .header("accept-encoding", "identity")
            .send(),
        token.as_deref(),
    )
    .await?
    .map_err(|e| format!("request failed: {e}"))?;

    let total_bytes = resp.content_length();
    let headers = resp.headers();
    logd!(
        "[tauri][imgfile] response host={:?} status={} http={:?} content_type={:?} content_length={:?} transfer_encoding={:?} content_encoding={:?} reqwest_length={:?}",
        resp.url().host_str(),
        resp.status().as_u16(),
        resp.version(),
        headers.get(reqwest::header::CONTENT_TYPE),
        headers.get(reqwest::header::CONTENT_LENGTH),
        headers.get(reqwest::header::TRANSFER_ENCODING),
        headers.get(reqwest::header::CONTENT_ENCODING),
        total_bytes,
    );

    if let Some(t) = &token {
        if t.load(Ordering::Relaxed) {
            logd!(
                "[tauri][imgfile] cancelled(after_http) url={:?} num={} read_key={:?} cost_ms={}",
                url,
                num,
                read_key,
                started.elapsed().as_millis()
            );
            return Err("cancelled".to_string());
        }
    }

    let status = resp.status();
    if !status.is_success() {
        logd!(
            "[tauri][imgfile] http_error status={} url={:?} cost_ms={}",
            status,
            url,
            started.elapsed().as_millis()
        );
        return Err(format!("image http error: {status}"));
    }

    let mut bytes = Vec::new();
    network.begin_body(total_bytes);
    while let Some(chunk) = cancelable(resp.chunk(), token.as_deref())
        .await?
        .map_err(|e| format!("read image failed: {e}"))?
    {
        if token.as_ref().is_some_and(|t| t.load(Ordering::Relaxed)) {
            return Err("cancelled".to_string());
        }
        network.received(chunk.len());
        bytes.extend_from_slice(&chunk);
    }
    network.finish();

    if let Some(t) = &token {
        if t.load(Ordering::Relaxed) {
            logd!(
                "[tauri][imgfile] cancelled(after_body) url={:?} num={} read_key={:?} cost_ms={}",
                url,
                num,
                read_key,
                started.elapsed().as_millis()
            );
            return Err("cancelled".to_string());
        }
    }

    let out_path = run_cache_disk_task(move || page.process(&bytes, num, token.as_deref())).await?;
    logd!(
        "[tauri][imgfile] ok num={} out={:?} read_key={:?} cost_ms={}",
        num,
        out_path,
        read_key,
        started.elapsed().as_millis()
    );
    Ok(out_path.to_string_lossy().to_string())
}
