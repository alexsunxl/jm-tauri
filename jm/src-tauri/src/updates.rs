use crate::http_client::http_client;
use crate::storage::sanitize_path_component;
use serde::{Deserialize, Serialize};
use std::io::Write as _;
#[cfg(target_os = "android")]
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

// Android 应用内安装 APK 的 mini 插件句柄（UpdateApkPlugin，见 gen/android .../com/aa/jm/）
#[cfg(target_os = "android")]
pub(crate) static UPDATE_PLUGIN: OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> =
    OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct UpdateAssetInfo {
    name: String,
    url: String,
    size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateCheckInfo {
    current_version: String,
    current_tag: Option<String>,
    latest_tag: Option<String>,
    release_url: Option<String>,
    notes: Option<String>,
    has_update: bool,
    asset: Option<UpdateAssetInfo>,
    is_dev: bool,
    compare_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateDownloadInfo {
    path: String,
    name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct UpdateDownloadProgressEvent {
    url: String,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    percent: Option<u8>,
}

const UPDATE_DOWNLOAD_PROGRESS_EVENT: &str = "app-update-download-progress";

fn extract_build_tag(version: &str) -> Option<String> {
    let trimmed = version.trim();
    let (_, suffix) = trimmed.split_once('+')?;
    let suffix = suffix.trim();
    if suffix.is_empty() {
        None
    } else {
        Some(suffix.to_string())
    }
}

fn parse_base_version(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let main = trimmed.split(['+', '-']).next().unwrap_or("").trim();
    let parts: Vec<&str> = main.split('.').collect();
    if parts.len() < 3 {
        return None;
    }
    let major = parts[0].parse().ok()?;
    let minor = parts[1].parse().ok()?;
    let patch = parts[2].parse().ok()?;
    Some((major, minor, patch))
}

fn parse_version_from_tag(tag: &str) -> Option<(u64, u64, u64)> {
    let trimmed = tag.trim().trim_start_matches('v');
    if trimmed.is_empty() {
        return None;
    }
    let mut buf = String::new();
    let mut dots = 0usize;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            buf.push(ch);
            continue;
        }
        if ch == '.' {
            buf.push(ch);
            dots += 1;
            continue;
        }
        if !buf.is_empty() {
            break;
        }
    }
    if dots < 2 {
        return None;
    }
    parse_base_version(&buf)
}

fn pick_update_asset(assets: &[UpdateAssetInfo], os: &str) -> Option<UpdateAssetInfo> {
    let normalized_os = os.to_lowercase();
    let find_by_name = |name: &str| {
        assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .cloned()
    };
    match normalized_os.as_str() {
        "windows" => find_by_name("jm-windows.zip"),
        "macos" => find_by_name("jm-macos.dmg"),
        "android" => find_by_name("jm.apk"),
        "linux" => find_by_name("jm-linux.AppImage").or_else(|| find_by_name("jm-linux.deb")),
        _ => None,
    }
}

#[tauri::command]
pub(crate) async fn app_update_check(app: tauri::AppHandle) -> Result<UpdateCheckInfo, String> {
    let current_version = app.package_info().version.to_string();
    let current_tag = extract_build_tag(&current_version);
    let is_release = current_tag
        .as_deref()
        .map(|t| t.starts_with("jm-"))
        .unwrap_or(false);
    let client = http_client()?;
    let resp = client
        .get("https://api.github.com/repos/alexsunxl/jm-tauri/releases/latest")
        .header(reqwest::header::USER_AGENT, "jm-tauri")
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("fetch release failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("release http status {}", status.as_u16()));
    }
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("parse release json failed: {e}"))?;
    let latest_tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let release_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let notes = json
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let assets = json
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.to_string();
                    let url = item.get("browser_download_url")?.as_str()?.to_string();
                    let size = item.get("size")?.as_u64().unwrap_or(0);
                    Some(UpdateAssetInfo { name, url, size })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let asset = pick_update_asset(&assets, std::env::consts::OS);

    let mut has_update = false;
    let mut compare_mode = None;
    if let Some(latest) = latest_tag.as_deref() {
        if is_release {
            has_update = current_tag.as_deref().map(|t| t != latest).unwrap_or(true);
            compare_mode = Some("tag".to_string());
        } else if let (Some(cur), Some(lat)) = (
            parse_base_version(&current_version),
            parse_version_from_tag(latest),
        ) {
            has_update = lat > cur;
            compare_mode = Some("version".to_string());
        } else {
            has_update = true;
            compare_mode = Some("unknown".to_string());
        }
    }

    Ok(UpdateCheckInfo {
        current_version,
        current_tag,
        latest_tag,
        release_url,
        notes,
        has_update,
        asset,
        is_dev: !is_release,
        compare_mode,
    })
}

#[tauri::command]
pub(crate) async fn app_update_download(
    app: tauri::AppHandle,
    url: String,
    name: Option<String>,
) -> Result<UpdateDownloadInfo, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("download url is empty".to_string());
    }
    if !trimmed.starts_with("https://github.com/alexsunxl/jm-tauri/releases/download/") {
        return Err("unsupported download url".to_string());
    }
    let download_url = trimmed.to_string();

    let raw_name = name
        .and_then(|n| {
            let t = n.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        })
        .or_else(|| trimmed.rsplit('/').next().map(|s| s.to_string()))
        .unwrap_or_else(|| "update.bin".to_string());
    let safe_name = sanitize_path_component(&raw_name);

    let base_dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| format!("resolve download dir failed: {e}"))?;
    let target_dir = base_dir.join("jm-updates");
    std::fs::create_dir_all(&target_dir).map_err(|e| format!("mkdir failed: {e}"))?;
    let dest = target_dir.join(&safe_name);

    let client = http_client()?;
    let mut resp = client
        .get(trimmed)
        .header(reqwest::header::USER_AGENT, "jm-tauri")
        .send()
        .await
        .map_err(|e| format!("download failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("download http status {}", status.as_u16()));
    }
    let total_bytes = resp.content_length();

    let _ = app.emit(
        UPDATE_DOWNLOAD_PROGRESS_EVENT,
        UpdateDownloadProgressEvent {
            url: download_url.clone(),
            downloaded_bytes: 0,
            total_bytes,
            percent: Some(0),
        },
    );

    let mut file = std::fs::File::create(&dest).map_err(|e| format!("create file failed: {e}"))?;
    let mut downloaded_bytes: u64 = 0;
    let mut last_percent: Option<u8> = Some(0);
    let mut last_emit_at = Instant::now();

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("read update chunk failed: {e}"))?
    {
        file.write_all(&chunk)
            .map_err(|e| format!("write update failed: {e}"))?;
        downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);

        let percent = total_bytes
            .and_then(|total| downloaded_bytes.saturating_mul(100).checked_div(total))
            .map(|value| value.min(100) as u8);

        let should_emit =
            percent != last_percent || last_emit_at.elapsed() >= Duration::from_millis(150);
        if should_emit {
            let _ = app.emit(
                UPDATE_DOWNLOAD_PROGRESS_EVENT,
                UpdateDownloadProgressEvent {
                    url: download_url.clone(),
                    downloaded_bytes,
                    total_bytes,
                    percent,
                },
            );
            last_percent = percent;
            last_emit_at = Instant::now();
        }
    }

    let _ = app.emit(
        UPDATE_DOWNLOAD_PROGRESS_EVENT,
        UpdateDownloadProgressEvent {
            url: download_url,
            downloaded_bytes,
            total_bytes,
            percent: Some(100),
        },
    );

    Ok(UpdateDownloadInfo {
        path: dest.to_string_lossy().to_string(),
        name: safe_name,
    })
}

/// 打开/安装下载好的更新包。
/// - Android：走 UpdateApkPlugin（FileProvider content:// + 授权安装 intent）
/// - 桌面：open_path 用系统默认程序打开
#[tauri::command]
pub(crate) async fn app_update_open(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("path is empty".to_string());
    }
    #[cfg(target_os = "android")]
    {
        let _ = &app;
        let handle = UPDATE_PLUGIN
            .get()
            .ok_or_else(|| "update plugin not ready".to_string())?;
        handle
            .run_mobile_plugin::<serde_json::Value>(
                "installApk",
                serde_json::json!({ "path": trimmed }),
            )
            .map_err(|e| format!("install apk failed: {e}"))?;
        return Ok(());
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_path(trimmed, None::<&str>)
            .map_err(|e| format!("open path failed: {e}"))
    }
}
