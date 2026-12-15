// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
mod album_tags;
mod api_domains;
mod cover_cache;
mod page_cache;
mod reader_network;

use reader_network::{cancelable, ReaderNetworkReporter};
use std::collections::HashMap;
use std::io::Cursor;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{atomic::AtomicUsize, OnceLock};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aes::Aes256;
use base64::Engine as _;
use cipher::{block_padding::NoPadding, BlockDecryptMut, KeyInit};
use image::ImageFormat;
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use tauri::Emitter;
use tauri::Manager;

static LOG_WRITER: OnceLock<Mutex<LogWriter>> = OnceLock::new();
static LOG_LINE_COUNT: AtomicUsize = AtomicUsize::new(0);
static LOG_LEVEL: OnceLock<LogLevel> = OnceLock::new();
static APP_CONFIG: OnceLock<Mutex<AppConfig>> = OnceLock::new();
static REGISTER_COOKIE_JAR: OnceLock<Arc<reqwest::cookie::Jar>> = OnceLock::new();
static JM_API_BASES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static JM_API_BASE_CURRENT: Mutex<Option<String>> = Mutex::new(None);
static READING_DOMAINS: OnceLock<Mutex<api_domains::ReadingDomains>> = OnceLock::new();
static API_DOMAIN_CHECK_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static API_DOMAIN_REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
// Android 应用内安装 APK 的 mini 插件句柄（UpdateApkPlugin，见 gen/android .../com/aa/jm/）
#[cfg(target_os = "android")]
static UPDATE_PLUGIN: OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> = OnceLock::new();
#[cfg(target_os = "android")]
static APPEARANCE_PLUGIN: OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> = OnceLock::new();
static READ_PROGRESS_DB: OnceLock<Result<sled::Db, String>> = OnceLock::new();
static READ_OFFLINE_META_LOCK: Mutex<()> = Mutex::new(());
static FAVORITE_TAG_SEMAPHORE: OnceLock<tokio::sync::Semaphore> = OnceLock::new();

const JM_HEADER_VER: &str = "1.7.5";
const JM_APP_VERSION: &str = "2.0.6";
const JM_API_BASE_DEFAULT: &str = "https://www.cdnhth.club";
const JM_API_BASE_LIST_DEFAULT: &[&str] = &["www.cdngwc.cc"];
const JM_API_DOMAIN_SERVER_LIST: &[&str] = &[
    "https://rup4a04-c01.tos-ap-southeast-1.bytepluses.com/newsvr-2025.txt",
    "https://rup4a04-c02.tos-cn-hongkong.bytepluses.com/newsvr-2025.txt",
];
const JM_WEB_BASE_DEFAULT: &str = "https://18-comicblade.art";
const JM_APP_DATA_SECRET_DEFAULT: &str = "185Hcomic3PAPP7R";
const JM_APP_TOKEN_SECRET_DEFAULT: &str = "18comicAPP";
const JM_APP_TOKEN_SECRET_2_DEFAULT: &str = "18comicAPPContent";
const JM_API_DOMAIN_SERVER_SECRET: &str = "diosfjckwpqpdfjkvnqQjsik";
const LOG_ROTATE_MAX_BYTES: u64 = 10 * 1024 * 1024;
const LOG_ROTATE_FILES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

struct LogWriter {
    path: std::path::PathBuf,
    writer: std::io::BufWriter<std::fs::File>,
    rotate_enabled: bool,
}

macro_rules! logl {
    () => {
        log_line(LogLevel::Info, file!(), line!(), format_args!(""));
    };
    ($($arg:tt)+) => {
        log_line(LogLevel::Info, file!(), line!(), format_args!($($arg)+));
    };
}

macro_rules! logd {
    () => {
        log_line(LogLevel::Debug, file!(), line!(), format_args!(""));
    };
    ($($arg:tt)+) => {
        log_line(LogLevel::Debug, file!(), line!(), format_args!($($arg)+));
    };
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AppConfig {
    #[serde(default)]
    socks_proxy: Option<String>,
    #[serde(default)]
    api_base_list: Vec<String>,
    #[serde(default)]
    api_base_selected: Option<String>,
    #[serde(default)]
    session_cookies: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicAppConfig {
    socks_proxy: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalFavoriteItem {
    aid: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    cover_url: String,
    added_at: i64,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ReadCacheStats {
    total_bytes: u64,
    total_files: u64,
    total_comics: u64,
    updated_at: i64,
    elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct UpdateAssetInfo {
    name: String,
    url: String,
    size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct UpdateCheckInfo {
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
struct UpdateDownloadInfo {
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
const LOCAL_FAVORITES_SCAN_PROGRESS_EVENT: &str = "local-favorites-scan-progress";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ReadCacheComicStats {
    aid: String,
    #[serde(default)]
    title: Option<String>,
    files: u64,
    bytes: u64,
    updated_at: i64,
    #[serde(default)]
    newest_ms: i64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadCacheOverview {
    #[serde(flatten)]
    stats: ReadCacheStats,
    items: Vec<ReadCacheComicStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ReadOfflineCacheMeta {
    aid: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entry_ids: Vec<String>,
    #[serde(default)]
    album: Option<serde_json::Value>,
    #[serde(default)]
    chapters: HashMap<String, ReadOfflineChapterMeta>,
    #[serde(default)]
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ReadOfflineChapterMeta {
    #[serde(default)]
    chapter: Option<serde_json::Value>,
    #[serde(default)]
    scramble_id: Option<i64>,
    #[serde(default)]
    segment_nums: Vec<i64>,
    #[serde(default)]
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadProgressEntry {
    aid: String,
    updated_at: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    chapter_id: Option<String>,
    #[serde(default)]
    chapter_sort: Option<String>,
    #[serde(default)]
    chapter_name: Option<String>,
    #[serde(default)]
    page_index: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FollowStateEntry {
    aid: String,
    last_known_chapter_id: String,
    last_known_chapter_sort: Option<String>,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FollowUpdateEntry {
    aid: String,
    latest_chapter_id: String,
    latest_chapter_sort: Option<String>,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalFavoriteView {
    aid: String,
    title: String,
    author: String,
    cover_url: String,
    added_at: i64,
    updated_at: i64,
    latest_chapter_sort: Option<String>,
    tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalFavoritesListResponse {
    total: u64,
    filtered: u64,
    list: Vec<LocalFavoriteView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestChapterEntry {
    aid: String,
    latest_chapter_id: String,
    latest_chapter_sort: Option<String>,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestScanEntry {
    aid: String,
    scanned_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LatestScanSummary {
    total: u64,
    scanned: u64,
    updated: u64,
    failed: u64,
    forced: bool,
    cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LatestScanProgressEvent {
    scan_id: String,
    aid: String,
    title: String,
    status: String,
    total: u64,
    scanned: u64,
    updated: u64,
    failed: u64,
    latest_chapter_sort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ComicExtraEntry {
    id: String,
    #[serde(default)]
    page_count: u64,
    #[serde(default)]
    updated_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportResult {
    path: String,
}

struct LocalFavoritesStore {
    tree: Option<sled::Tree>,
    init_error: Option<String>,
}

impl LocalFavoritesStore {
    fn open() -> Self {
        let base_dir = match resolve_data_dir() {
            Ok(p) => p,
            Err(e) => {
                logl!("[tauri][localfav] resolve data dir failed: {e}");
                return Self {
                    tree: None,
                    init_error: Some(e),
                };
            }
        };

        let db_dir = base_dir.join("local-favorites.sled");
        match sled::open(&db_dir).and_then(|db| db.open_tree("local_favorites").map(|t| (db, t))) {
            Ok((_db, tree)) => {
                logl!("[tauri][localfav] sled opened at {:?}", db_dir);
                Self {
                    tree: Some(tree),
                    init_error: None,
                }
            }
            Err(e) => {
                let msg = format!("open sled failed at {:?}: {e}", db_dir);
                logl!("[tauri][localfav] {msg}");
                Self {
                    tree: None,
                    init_error: Some(msg),
                }
            }
        }
    }

    fn tree(&self) -> Result<&sled::Tree, String> {
        self.tree.as_ref().ok_or_else(|| {
            self.init_error
                .clone()
                .unwrap_or_else(|| "local favorites store unavailable".into())
        })
    }
}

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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiEnvelope {
    code: i64,
    #[serde(default)]
    error_msg: String,
    #[serde(default)]
    message: String,
    data: serde_json::Value,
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
struct LoginResult {
    user: ApiUserInfo,
    cookies: HashMap<String, String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImagePayload {
    mime: String,
    data_b64: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiBaseLatency {
    base: String,
    ms: i64,
    ok: bool,
    status: Option<u16>,
}

#[derive(Default)]
struct CancelRegistry {
    map: Mutex<HashMap<String, (Arc<AtomicBool>, i64)>>,
}

impl CancelRegistry {
    fn cleanup_locked(map: &mut HashMap<String, (Arc<AtomicBool>, i64)>, now: i64) {
        // Keep memory bounded: drop tokens not touched for ~10 minutes.
        const TTL_SECS: i64 = 10 * 60;
        map.retain(|_, (_, ts)| now.saturating_sub(*ts) <= TTL_SECS);

        // Hard cap as a safety net.
        const MAX: usize = 512;
        if map.len() <= MAX {
            return;
        }
        // Remove oldest entries first.
        let mut keys: Vec<(String, i64)> =
            map.iter().map(|(k, (_, ts))| (k.clone(), *ts)).collect();
        keys.sort_by_key(|(_, ts)| *ts);
        for (k, _) in keys.into_iter().take(map.len().saturating_sub(MAX)) {
            map.remove(&k);
        }
    }

    fn token_for(&self, key: &str) -> Arc<AtomicBool> {
        let mut map = self.map.lock().unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self::cleanup_locked(&mut map, now);
        map.entry(key.to_string())
            .and_modify(|(_, ts)| *ts = now)
            .or_insert_with(|| (Arc::new(AtomicBool::new(false)), now))
            .0
            .clone()
    }

    fn cancel(&self, key: &str) {
        let mut map = self.map.lock().unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self::cleanup_locked(&mut map, now);
        let token = map
            .entry(key.to_string())
            .and_modify(|(t, ts)| {
                t.store(true, Ordering::Relaxed);
                *ts = now;
            })
            .or_insert_with(|| {
                let t = Arc::new(AtomicBool::new(true));
                (t, now)
            })
            .0
            .clone();
        token.store(true, Ordering::Relaxed);
    }
}

fn log_file_path() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("JM_LOG_DIR") {
        return std::path::PathBuf::from(dir).join("jm.log");
    }

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()));

    let primary = exe_dir
        .unwrap_or_else(|| {
            std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
        })
        .join("jmcomic-logs")
        .join("jm.log");

    primary
}

fn parse_log_level(raw: &str) -> Option<LogLevel> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "debug" => Some(LogLevel::Debug),
        "info" => Some(LogLevel::Info),
        "warn" | "warning" => Some(LogLevel::Warn),
        "error" => Some(LogLevel::Error),
        _ => None,
    }
}

fn current_log_level() -> LogLevel {
    *LOG_LEVEL.get_or_init(|| {
        if let Ok(v) = std::env::var("JM_LOG_LEVEL") {
            if let Some(lv) = parse_log_level(&v) {
                return lv;
            }
        }
        if cfg!(debug_assertions) {
            LogLevel::Debug
        } else {
            LogLevel::Info
        }
    })
}

fn log_rotated_path(base: &std::path::Path, idx: usize) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{}.{}", base.to_string_lossy(), idx))
}

fn rotate_log_files(base: &std::path::Path) -> std::io::Result<()> {
    for idx in (1..LOG_ROTATE_FILES).rev() {
        let src = if idx == 1 {
            base.to_path_buf()
        } else {
            log_rotated_path(base, idx - 1)
        };
        if !src.exists() {
            continue;
        }
        let dst = log_rotated_path(base, idx);
        let _ = std::fs::remove_file(&dst);
        std::fs::rename(&src, &dst)?;
    }
    Ok(())
}

fn maybe_rotate_log_writer(log: &mut LogWriter) -> std::io::Result<()> {
    if !log.rotate_enabled {
        return Ok(());
    }
    let size = log.writer.get_ref().metadata()?.len();
    if size < LOG_ROTATE_MAX_BYTES {
        return Ok(());
    }

    log.writer.flush()?;
    rotate_log_files(&log.path)?;

    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log.path)?;
    log.writer = std::io::BufWriter::new(file);
    Ok(())
}

fn get_log_writer() -> Option<&'static Mutex<LogWriter>> {
    LOG_WRITER.get_or_init(|| {
        let primary = log_file_path();

        let try_open =
            |path: &std::path::Path| -> std::io::Result<std::io::BufWriter<std::fs::File>> {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)?;
                Ok(std::io::BufWriter::new(file))
            };

        let opened = try_open(&primary)
            .map(|w| (primary.clone(), w))
            .or_else(|_| {
                let fallback = std::env::temp_dir().join("jmcomic-logs").join("jm.log");
                try_open(&fallback).map(|w| (fallback, w))
            });

        Mutex::new(opened.map_or_else(
            |_| {
                // Last resort: /dev/null style sink, so logging doesn't panic.
                let file = if cfg!(windows) {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open("NUL")
                        .unwrap_or_else(|_| {
                            std::fs::File::create(std::env::temp_dir().join("jm.log")).unwrap()
                        })
                } else {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open("/dev/null")
                        .unwrap_or_else(|_| {
                            std::fs::File::create(std::env::temp_dir().join("jm.log")).unwrap()
                        })
                };
                LogWriter {
                    path: std::path::PathBuf::new(),
                    writer: std::io::BufWriter::new(file),
                    rotate_enabled: false,
                }
            },
            |(path, w)| LogWriter {
                path,
                writer: w,
                rotate_enabled: true,
            },
        ))
    });
    Some(LOG_WRITER.get().expect("just initialized"))
}

fn config_path() -> Result<std::path::PathBuf, String> {
    Ok(resolve_data_dir()?.join("config.json"))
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

fn read_progress_db() -> Result<sled::Db, String> {
    let res = READ_PROGRESS_DB.get_or_init(|| {
        let data_dir = resolve_data_dir()?;
        let path = data_dir.join("read-progress.sled");
        let import_dir = data_dir.join("read-progress.import");
        if import_dir.exists() {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup = data_dir.join(format!("read-progress.sled.backup.{ts}"));
            if path.exists() {
                let _ = std::fs::rename(&path, &backup);
            }
            if let Err(e) = std::fs::rename(&import_dir, &path) {
                return Err(format!("apply read progress import failed: {e}"));
            }
            logl!("[tauri][read] applied imported read progress db");
        }
        match sled::open(&path) {
            Ok(db) => Ok(db),
            Err(e) => {
                let msg = e.to_string();
                let lower = msg.to_ascii_lowercase();
                let should_repair = lower.contains("corrupt")
                    || lower.contains("checksum")
                    || lower.contains("invalid")
                    || lower.contains("incompatible");
                if !should_repair {
                    return Err(format!("open read progress db failed: {e}"));
                }

                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let backup = data_dir.join(format!("read-progress.sled.broken.{ts}"));
                if let Err(rename_err) = std::fs::rename(&path, &backup) {
                    return Err(format!(
                        "open read progress db failed: {e}; rename failed: {rename_err}"
                    ));
                }
                logl!(
                    "[tauri][read] read progress db corrupted, moved to {:?}",
                    backup
                );
                sled::open(&path)
                    .map_err(|e| format!("open read progress db failed after repair: {e}"))
            }
        }
    });
    match res {
        Ok(db) => Ok(db.clone()),
        Err(e) => Err(e.clone()),
    }
}

fn read_progress_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_progress")
        .map_err(|e| format!("open read progress tree failed: {e}"))
}

fn read_follow_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_follow_state")
        .map_err(|e| format!("open read follow tree failed: {e}"))
}

fn read_update_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_updates")
        .map_err(|e| format!("open read updates tree failed: {e}"))
}

fn read_latest_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_latest")
        .map_err(|e| format!("open read latest tree failed: {e}"))
}

fn read_latest_seen_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_latest_seen")
        .map_err(|e| format!("open read latest seen tree failed: {e}"))
}

fn read_comic_extra_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("comic_extra")
        .map_err(|e| format!("open comic extra tree failed: {e}"))
}

fn export_read_progress_zip(path: &std::path::Path) -> Result<(), String> {
    let data_dir = resolve_data_dir()?;
    let db_dir = data_dir.join("read-progress.sled");
    if !db_dir.exists() {
        return Err("read progress db not found".to_string());
    }

    if let Some(Ok(db)) = READ_PROGRESS_DB.get() {
        let _ = db.flush();
    }

    let file =
        std::fs::File::create(path).map_err(|e| format!("create export file failed: {e}"))?;
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);

    let mut stack = vec![db_dir.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| format!("read dir failed: {e}"))? {
            let entry = entry.map_err(|e| format!("read dir entry failed: {e}"))?;
            let path = entry.path();
            let rel = path.strip_prefix(&data_dir).unwrap_or(&path);
            let name = rel.to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                zip.add_directory(format!("{name}/"), options)
                    .map_err(|e| format!("zip add dir failed: {e}"))?;
                stack.push(path);
            } else {
                zip.start_file(name, options)
                    .map_err(|e| format!("zip start file failed: {e}"))?;
                let mut f =
                    std::fs::File::open(&path).map_err(|e| format!("zip open file failed: {e}"))?;
                std::io::copy(&mut f, &mut zip)
                    .map_err(|e| format!("zip write file failed: {e}"))?;
            }
        }
    }

    zip.finish()
        .map_err(|e| format!("zip finish failed: {e}"))?;
    Ok(())
}

fn import_read_progress_zip(path: &std::path::Path) -> Result<(), String> {
    let data_dir = resolve_data_dir()?;
    let import_dir = data_dir.join("read-progress.import");
    if import_dir.exists() {
        std::fs::remove_dir_all(&import_dir)
            .map_err(|e| format!("remove old import dir failed: {e}"))?;
    }
    std::fs::create_dir_all(&import_dir).map_err(|e| format!("mkdir failed: {e}"))?;

    let file = std::fs::File::open(path).map_err(|e| format!("open import file failed: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("open zip failed: {e}"))?;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("zip entry failed: {e}"))?;
        let name = file.name().to_string();
        if name.is_empty() {
            continue;
        }
        let out_path = import_dir.join(name);
        if file.name().ends_with('/') {
            std::fs::create_dir_all(&out_path).map_err(|e| format!("mkdir failed: {e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
            }
            let mut out =
                std::fs::File::create(&out_path).map_err(|e| format!("create file failed: {e}"))?;
            std::io::copy(&mut file, &mut out).map_err(|e| format!("write file failed: {e}"))?;
        }
    }
    Ok(())
}

fn load_config_from_disk() -> AppConfig {
    let path = match config_path() {
        Ok(p) => p,
        Err(_) => return AppConfig::default(),
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => return AppConfig::default(),
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn config_state() -> &'static Mutex<AppConfig> {
    APP_CONFIG.get_or_init(|| Mutex::new(load_config_from_disk()))
}

fn save_config_to_disk(cfg: &AppConfig) -> Result<(), String> {
    let path = config_path()?;
    let tmp = path.with_extension("json.tmp");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    let bytes =
        serde_json::to_vec_pretty(cfg).map_err(|e| format!("serialize config failed: {e}"))?;
    std::fs::write(&tmp, &bytes).map_err(|e| format!("write config tmp failed: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("commit config failed: {e}"))?;
    Ok(())
}

fn current_socks_proxy() -> Option<String> {
    config_state()
        .lock()
        .ok()
        .and_then(|c| c.socks_proxy.clone())
}

fn stored_session_cookies() -> HashMap<String, String> {
    config_state()
        .lock()
        .map(|c| c.session_cookies.clone())
        .unwrap_or_default()
}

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

fn http_client() -> Result<reqwest::Client, String> {
    http_client_builder()?
        .build()
        .map_err(|e| format!("create http client failed: {e}"))
}

fn api_domain_http_client() -> Result<reqwest::Client, String> {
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
    let main = trimmed
        .split(|c| c == '+' || c == '-')
        .next()
        .unwrap_or("")
        .trim();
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

fn scan_dir_bytes(path: &std::path::Path) -> (u64, u64, i64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut newest_ms = 0i64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(v) => v,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    stack.push(p);
                } else if meta.is_file()
                    && !entry.file_name().to_string_lossy().starts_with(".tmp")
                    && p.extension().is_none_or(|extension| extension != "tmp")
                {
                    files += 1;
                    bytes += meta.len();
                    if let Ok(modified) = meta.modified() {
                        if let Ok(ms) = modified.duration_since(std::time::UNIX_EPOCH) {
                            newest_ms = newest_ms.max(ms.as_millis() as i64);
                        }
                    }
                }
            }
        }
    }
    (files, bytes, newest_ms)
}

fn read_cache_items(read_dir: &std::path::Path) -> Result<Vec<ReadCacheComicStats>, String> {
    let entries = match std::fs::read_dir(read_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("read cache directory failed: {error}")),
    };
    let updated_at = now_unix_ms();
    let mut items = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let path = entry.path();
        let (files, bytes, newest_ms) = scan_dir_bytes(&path);
        if files == 0 {
            continue;
        }
        items.push(ReadCacheComicStats {
            aid: entry.file_name().to_string_lossy().into_owned(),
            title: read_cache_title(&path),
            files,
            bytes,
            updated_at,
            newest_ms,
        });
    }
    Ok(items)
}

fn read_cache_title(path: &std::path::Path) -> Option<String> {
    #[derive(Deserialize)]
    struct CachedAlbum {
        name: Option<String>,
    }
    #[derive(Deserialize)]
    struct CacheMetadata {
        album: Option<CachedAlbum>,
    }

    let bytes = std::fs::read(path.join("offline-meta.json")).ok()?;
    let metadata: CacheMetadata = serde_json::from_slice(&bytes).ok()?;
    metadata.album?.name.filter(|name| !name.trim().is_empty())
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_offline_meta_path<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    aid: &str,
) -> Result<std::path::PathBuf, String> {
    let trimmed = aid.trim();
    if trimmed.is_empty() {
        return Err("aid is empty".to_string());
    }
    let base = resolve_read_cache_dir(app)?;
    Ok(base
        .join("read")
        .join(sanitize_path_component(trimmed))
        .join("offline-meta.json"))
}

fn load_read_offline_meta<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    aid: &str,
) -> Result<Option<ReadOfflineCacheMeta>, String> {
    let path = read_offline_meta_path(app, aid)?;
    read_offline_file(&path)
}

fn read_offline_file(path: &std::path::Path) -> Result<Option<ReadOfflineCacheMeta>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("read offline cache meta failed: {error}")),
    };
    let meta = serde_json::from_slice::<ReadOfflineCacheMeta>(&bytes)
        .map_err(|e| format!("decode offline cache meta failed: {e}"))?;
    Ok(Some(meta))
}

fn offline_album_matches(meta: &ReadOfflineCacheMeta, aid: &str) -> bool {
    let Some(album) = &meta.album else {
        return false;
    };
    let matches_id = |value: &serde_json::Value| match value {
        serde_json::Value::String(id) => id.trim() == aid,
        serde_json::Value::Number(id) => id.to_string() == aid,
        _ => false,
    };
    meta.aid == aid
        || meta.entry_ids.iter().any(|id| id == aid)
        || meta.chapters.contains_key(aid)
        || matches_id(&album["id"])
        || matches_id(&album["series_id"])
        || album["series"]
            .as_array()
            .is_some_and(|chapters| chapters.iter().any(|chapter| matches_id(&chapter["id"])))
}

// Only resolve aliases on a missed album lookup. Chapter reads and writes stay
// scoped to their own directory, including for caches made before entryIds.
fn find_offline_album(
    read_dir: &std::path::Path,
    aid: &str,
) -> Result<Option<ReadOfflineCacheMeta>, String> {
    let aid = aid.trim();
    if aid.is_empty() || aid == "0" || aid.starts_with('.') || sanitize_path_component(aid) != aid {
        return Err("invalid offline album id".into());
    }
    let direct = read_offline_file(&read_dir.join(aid).join("offline-meta.json"));
    if matches!(&direct, Ok(Some(meta)) if meta.album.is_some()) {
        return direct;
    }
    let Ok(entries) = std::fs::read_dir(read_dir) else {
        return direct;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) || entry.file_name() == aid {
            continue;
        }
        if let Ok(Some(meta)) = read_offline_file(&entry.path().join("offline-meta.json")) {
            if offline_album_matches(&meta, aid) {
                return Ok(Some(meta));
            }
        }
    }
    direct
}

fn save_read_offline_meta<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    aid: &str,
    meta: &ReadOfflineCacheMeta,
) -> Result<(), String> {
    let path = read_offline_meta_path(app, aid)?;
    let parent = path
        .parent()
        .ok_or_else(|| "offline cache directory missing".to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("mkdir offline cache meta failed: {error}"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|error| format!("create offline cache meta failed: {error}"))?;
    let bytes =
        serde_json::to_vec(meta).map_err(|e| format!("encode offline cache meta failed: {e}"))?;
    tmp.write_all(&bytes)
        .map_err(|error| format!("write offline cache meta failed: {error}"))?;
    tmp.persist(&path)
        .map_err(|error| format!("commit offline cache meta failed: {error}"))?;
    Ok(())
}

fn read_cache_overview(read_dir: &std::path::Path) -> Result<ReadCacheOverview, String> {
    let started = Instant::now();
    let mut items = read_cache_items(read_dir)?;
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.aid.cmp(&b.aid)));
    let stats = ReadCacheStats {
        total_bytes: items.iter().map(|item| item.bytes).sum(),
        total_files: items.iter().map(|item| item.files).sum(),
        total_comics: items.len() as u64,
        updated_at: now_unix_ms(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    };
    Ok(ReadCacheOverview { stats, items })
}

async fn manage_read_cache(
    app: tauri::AppHandle,
    update: impl FnOnce(&std::path::Path) -> Result<(), String> + Send + 'static,
) -> Result<ReadCacheOverview, String> {
    run_cache_disk_task(move || {
        let base = resolve_read_cache_dir(&app)?;
        let read_dir = base.join("read");
        let _guard = READ_OFFLINE_META_LOCK
            .lock()
            .map_err(|error| error.to_string())?;
        update(&read_dir)?;
        read_cache_overview(&read_dir)
    })
    .await
}

async fn run_cache_disk_task<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| error.to_string())?
}

fn update_read_offline_meta(
    app: &tauri::AppHandle,
    aid: &str,
    update: impl FnOnce(&mut ReadOfflineCacheMeta),
) -> Result<(), String> {
    let _guard = READ_OFFLINE_META_LOCK
        .lock()
        .map_err(|error| error.to_string())?;
    let mut meta = load_read_offline_meta(app, aid)?.unwrap_or_default();
    meta.aid = aid.trim().to_string();
    meta.updated_at = now_unix_ms();
    update(&mut meta);
    save_read_offline_meta(app, aid, &meta)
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

fn log_line(level: LogLevel, file: &str, line: u32, msg: std::fmt::Arguments<'_>) {
    if level < current_log_level() {
        return;
    }

    if cfg!(debug_assertions) || std::env::var("JM_LOG_STDERR").ok().as_deref() == Some("1") {
        eprintln!("{} {file}:{line} {msg}", level.as_str());
    }

    if cfg!(debug_assertions) {
        return;
    }

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    if let Some(m) = get_log_writer() {
        if let Ok(mut log) = m.lock() {
            let _ = writeln!(
                log.writer,
                "{now_ms} {} {file}:{line} {msg}",
                level.as_str()
            );
            // Reduce overhead: flush every 50 lines.
            let n = LOG_LINE_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
            if n % 50 == 0 {
                let _ = log.writer.flush();
                let _ = maybe_rotate_log_writer(&mut log);
            }
        }
    }
}

#[tauri::command]
async fn api_config_get() -> Result<PublicAppConfig, String> {
    let cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?
        .clone();
    Ok(PublicAppConfig {
        socks_proxy: cfg.socks_proxy,
    })
}

#[tauri::command]
async fn api_config_set_socks_proxy(proxy: Option<String>) -> Result<(), String> {
    let proxy = proxy.and_then(|s| {
        let t = s.trim().to_string();
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    });

    if let Some(p) = &proxy {
        reqwest::Proxy::all(p).map_err(|e| format!("invalid proxy url: {e}"))?;
    }

    let mut cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?;
    cfg.socks_proxy = proxy;
    save_config_to_disk(&cfg)?;
    Ok(())
}

#[tauri::command]
async fn api_session_clear() -> Result<(), String> {
    let mut cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?;
    cfg.session_cookies.clear();
    save_config_to_disk(&cfg)?;
    Ok(())
}

#[tauri::command]
async fn app_update_check(app: tauri::AppHandle) -> Result<UpdateCheckInfo, String> {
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
async fn app_update_download(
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

        let percent = total_bytes.and_then(|total| {
            if total > 0 {
                Some(((downloaded_bytes.saturating_mul(100) / total).min(100)) as u8)
            } else {
                None
            }
        });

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
async fn app_update_open(app: tauri::AppHandle, path: String) -> Result<(), String> {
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

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AppearanceMode {
    System,
    Light,
    Dark,
}

#[tauri::command]
async fn app_set_appearance(
    app: tauri::AppHandle,
    mode: AppearanceMode,
    dark: bool,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let _ = (app, mode);
        APPEARANCE_PLUGIN
            .get()
            .ok_or_else(|| "appearance plugin not ready".to_string())?
            .run_mobile_plugin::<()>("setBars", serde_json::json!({ "dark": dark }))
            .map_err(|error| error.to_string())?;
    }
    #[cfg(desktop)]
    {
        let _ = dark;
        app.set_theme(match mode {
            AppearanceMode::System => None,
            AppearanceMode::Light => Some(tauri::Theme::Light),
            AppearanceMode::Dark => Some(tauri::Theme::Dark),
        });
    }
    #[cfg(target_os = "ios")]
    let _ = (app, mode, dark);
    Ok(())
}

#[tauri::command]
async fn api_read_progress_upsert(entry: ReadProgressEntry) -> Result<(), String> {
    let tree = read_progress_tree()?;
    let key = entry.aid.as_bytes();
    let val =
        serde_json::to_vec(&entry).map_err(|e| format!("encode read progress failed: {e}"))?;
    tree.insert(key, val)
        .map_err(|e| format!("write read progress failed: {e}"))?;
    let _ = tree.flush();
    Ok(())
}

#[tauri::command]
async fn api_read_progress_clear(aid: String) -> Result<(), String> {
    let tree = read_progress_tree()?;
    tree.remove(aid.as_bytes())
        .map_err(|e| format!("delete read progress failed: {e}"))?;
    let _ = tree.flush();
    Ok(())
}

#[tauri::command]
async fn api_read_progress_list() -> Result<Vec<ReadProgressEntry>, String> {
    let tree = read_progress_tree()?;
    let mut out = Vec::new();
    for item in tree.iter() {
        let (_, val) = item.map_err(|e| format!("sled iter failed: {e}"))?;
        if let Ok(entry) = serde_json::from_slice::<ReadProgressEntry>(&val) {
            out.push(entry);
        }
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(out)
}

#[tauri::command]
async fn api_read_progress_export(path: Option<String>) -> Result<ExportResult, String> {
    let data_dir = resolve_data_dir()?;
    let export_path = if let Some(p) = path {
        let trimmed = p.trim();
        if trimmed.is_empty() {
            data_dir.join(format!(
                "read-progress-export-{}.zip",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            ))
        } else {
            std::path::PathBuf::from(trimmed)
        }
    } else {
        data_dir.join(format!(
            "read-progress-export-{}.zip",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ))
    };
    if let Some(parent) = export_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    export_read_progress_zip(&export_path)?;
    Ok(ExportResult {
        path: export_path.to_string_lossy().to_string(),
    })
}

#[tauri::command]
async fn api_read_progress_import(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("导入路径不能为空".to_string());
    }
    let p = std::path::PathBuf::from(trimmed);
    import_read_progress_zip(&p)?;
    Ok(())
}

#[tauri::command]
async fn api_follow_state_list() -> Result<Vec<FollowStateEntry>, String> {
    let tree = read_follow_tree()?;
    let mut out = Vec::new();
    for item in tree.iter() {
        let (_, val) = item.map_err(|e| format!("sled iter failed: {e}"))?;
        if let Ok(entry) = serde_json::from_slice::<FollowStateEntry>(&val) {
            out.push(entry);
        }
    }
    Ok(out)
}

#[tauri::command]
async fn api_proxy_check(proxy: Option<String>) -> Result<String, String> {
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

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

fn md5_hex(input: &str) -> String {
    format!("{:x}", md5::compute(input.as_bytes()))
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

fn unpad_like_python(mut data: Vec<u8>) -> Vec<u8> {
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

fn decode_resp_data(data_b64: &str, ts: i64) -> Result<String, String> {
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

fn cookie_header(cookies: &HashMap<String, String>) -> String {
    cookies
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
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

    if let Ok(cfg) = config_state().lock() {
        for item in &cfg.api_base_list {
            add(&mut out, item);
        }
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
    {
        let mut cfg = config_state()
            .lock()
            .map_err(|_| "config lock poisoned".to_string())?;
        cfg.api_base_list = list.clone();
        save_config_to_disk(&cfg)?;
    }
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

fn preferred_api_base() -> Option<String> {
    config_state().lock().ok()?.api_base_selected.clone()
}

fn api_base_candidates() -> Vec<String> {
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

fn remember_api_base(base: &str) {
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

fn should_retry_status(status: reqwest::StatusCode) -> bool {
    let code = status.as_u16();
    matches!(code, 403 | 500 | 502 | 503 | 504 | 520 | 524) || status.is_server_error()
}

fn should_retry_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect()
}

fn should_retry_body(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("404 not found")
        || lower.contains("apache server")
        || lower.contains("cloudflare")
}

#[tauri::command]
fn api_api_base_current() -> Result<String, String> {
    current_api_base().ok_or_else(|| "api base unavailable".to_string())
}

#[tauri::command]
fn api_api_base_list() -> Result<Vec<String>, String> {
    Ok(get_api_bases())
}

#[tauri::command]
fn api_api_base_select(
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
    let mut cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?;
    let mut updated = cfg.clone();
    updated.api_base_selected = normalized.clone();
    save_config_to_disk(&updated)?;
    *cfg = updated;
    drop(cfg);
    let _ = app.emit(api_domains::STATE_CHANGED, ());
    Ok(normalized)
}

fn reading_domains() -> &'static Mutex<api_domains::ReadingDomains> {
    READING_DOMAINS.get_or_init(Mutex::default)
}

fn reading_domain_candidates(preferred: Option<&str>) -> Result<Vec<String>, String> {
    let bases = get_api_bases();
    let state = reading_domains()
        .lock()
        .map_err(|error| error.to_string())?;
    Ok(state.candidates(bases, preferred, Instant::now()))
}

#[tauri::command]
fn api_api_domain_state() -> Result<api_domains::SettingsState, String> {
    let bases = get_api_bases();
    let preferred = preferred_api_base();
    let state = reading_domains()
        .lock()
        .map_err(|error| error.to_string())?;
    Ok(state.settings(bases, preferred))
}

#[tauri::command]
async fn api_api_domain_check(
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
async fn api_api_base_latency() -> Result<Vec<ApiBaseLatency>, String> {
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

fn parse_series_latest(series: &[serde_json::Value]) -> Option<(String, Option<String>)> {
    let mut items: Vec<(usize, Option<f64>, String, Option<String>)> = Vec::new();
    for (idx, item) in series.iter().enumerate() {
        let id = item
            .get("id")
            .map(|v| v.to_string().trim_matches('"').to_string())
            .unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let sort_raw = item.get("sort");
        let sort_str = sort_raw
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .or_else(|| sort_raw.and_then(|v| v.as_i64().map(|n| n.to_string())))
            .or_else(|| sort_raw.and_then(|v| v.as_f64().map(|n| n.to_string())));
        let sort_num = sort_raw
            .and_then(|v| v.as_f64())
            .or_else(|| sort_raw.and_then(|v| v.as_i64().map(|n| n as f64)))
            .or_else(|| sort_raw.and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok())));
        items.push((idx, sort_num, id, sort_str));
    }
    if items.len() <= 1 {
        return None;
    }
    items.sort_by(|a, b| match (a.1, b.1) {
        (Some(sa), Some(sb)) => sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => a.0.cmp(&b.0),
    });
    let last = items.pop()?;
    Some((last.2, last.3))
}

fn local_favorites_scan_cancel_key(scan_id: &str) -> String {
    format!("localfav_scan:{scan_id}")
}

fn emit_latest_scan_progress(app: &tauri::AppHandle, ev: LatestScanProgressEvent) {
    let _ = app.emit(LOCAL_FAVORITES_SCAN_PROGRESS_EVENT, ev);
}

async fn scan_latest_chapters_with_mode(
    app: tauri::AppHandle,
    force: bool,
    kind: Option<String>,
    scan_id: Option<String>,
    cancel_token: Option<Arc<AtomicBool>>,
) -> Result<LatestScanSummary, String> {
    let store = app.state::<LocalFavoritesStore>();
    let tree = store.tree()?.clone();
    let latest_tree = read_latest_tree()?;
    let seen_tree = read_latest_seen_tree()?;

    let kind = kind.unwrap_or_else(|| "all".to_string());
    let kind = kind.trim().to_ascii_lowercase();
    let filter_multi = if kind.eq_ignore_ascii_case("single") {
        Some(false)
    } else if kind.eq_ignore_ascii_case("multi") {
        Some(true)
    } else {
        None
    };

    let mut targets: Vec<(LocalFavoriteItem, Option<LatestChapterEntry>)> = Vec::new();
    for item in tree.iter() {
        let (_, val) = item.map_err(|e| format!("sled iter failed: {e}"))?;
        let fav: LocalFavoriteItem =
            bincode::deserialize(&val).map_err(|e| format!("decode favorite failed: {e}"))?;
        let latest = latest_tree
            .get(fav.aid.as_bytes())
            .map_err(|e| format!("read latest failed: {e}"))?
            .and_then(|bytes| serde_json::from_slice::<LatestChapterEntry>(&bytes).ok());
        if let Some(need_multi) = filter_multi {
            let is_multi = latest
                .as_ref()
                .and_then(|entry| entry.latest_chapter_sort.as_ref())
                .is_some();
            if need_multi != is_multi {
                continue;
            }
        }
        targets.push((fav, latest));
    }

    let mut summary = LatestScanSummary {
        total: targets.len() as u64,
        scanned: 0,
        updated: 0,
        failed: 0,
        forced: force,
        cancelled: false,
    };

    for (fav, prev_latest) in targets {
        if cancel_token
            .as_ref()
            .is_some_and(|token| token.load(Ordering::Relaxed))
        {
            summary.cancelled = true;
            break;
        }
        let aid = fav.aid.clone();
        let title = if fav.title.trim().is_empty() {
            format!("AID {}", aid)
        } else {
            fav.title.clone()
        };
        let prev_pair = prev_latest.as_ref().map(|entry| {
            (
                entry.latest_chapter_id.clone(),
                entry.latest_chapter_sort.clone(),
            )
        });

        if let Some(scan_id) = &scan_id {
            emit_latest_scan_progress(
                &app,
                LatestScanProgressEvent {
                    scan_id: scan_id.clone(),
                    aid: aid.clone(),
                    title: title.clone(),
                    status: "scanning".to_string(),
                    total: summary.total,
                    scanned: summary.scanned,
                    updated: summary.updated,
                    failed: summary.failed,
                    latest_chapter_sort: None,
                    message: None,
                },
            );
        }

        let album = match api_album(aid.clone(), stored_session_cookies()).await {
            Ok(v) => v,
            Err(e) => {
                logl!("[tauri][latest] album fetch failed aid={} err={}", aid, e);
                summary.failed += 1;
                summary.scanned += 1;
                if let Some(scan_id) = &scan_id {
                    emit_latest_scan_progress(
                        &app,
                        LatestScanProgressEvent {
                            scan_id: scan_id.clone(),
                            aid: aid.clone(),
                            title,
                            status: "failed".to_string(),
                            total: summary.total,
                            scanned: summary.scanned,
                            updated: summary.updated,
                            failed: summary.failed,
                            latest_chapter_sort: None,
                            message: Some(e),
                        },
                    );
                }
                continue;
            }
        };
        let series = album
            .get("series")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let mut latest_for_emit: Option<String> = None;
        let mut status = "noUpdate".to_string();

        if let Some((latest_id, latest_sort)) = parse_series_latest(&series) {
            let next_pair = Some((latest_id.clone(), latest_sort.clone()));
            latest_for_emit = latest_sort.clone();
            let latest_entry = LatestChapterEntry {
                aid: aid.clone(),
                latest_chapter_id: latest_id,
                latest_chapter_sort: latest_sort,
                updated_at: now,
            };
            latest_tree
                .insert(
                    aid.as_bytes(),
                    serde_json::to_vec(&latest_entry)
                        .map_err(|e| format!("encode latest failed: {e}"))?,
                )
                .map_err(|e| format!("write latest failed: {e}"))?;
            let _ = latest_tree.flush();

            if prev_pair != next_pair {
                summary.updated += 1;
                status = "updated".to_string();
            }
        } else {
            if prev_pair.is_some() {
                summary.updated += 1;
                status = "updated".to_string();
            }
            let _ = latest_tree.remove(aid.as_bytes());
            let _ = latest_tree.flush();
        }

        summary.scanned += 1;

        let seen_entry = LatestScanEntry {
            aid: aid.clone(),
            scanned_at: now,
        };
        seen_tree
            .insert(
                aid.as_bytes(),
                serde_json::to_vec(&seen_entry).map_err(|e| format!("encode seen failed: {e}"))?,
            )
            .map_err(|e| format!("write seen failed: {e}"))?;
        let _ = seen_tree.flush();

        if let Some(scan_id) = &scan_id {
            emit_latest_scan_progress(
                &app,
                LatestScanProgressEvent {
                    scan_id: scan_id.clone(),
                    aid,
                    title,
                    status,
                    total: summary.total,
                    scanned: summary.scanned,
                    updated: summary.updated,
                    failed: summary.failed,
                    latest_chapter_sort: latest_for_emit,
                    message: None,
                },
            );
        }
    }

    if summary.cancelled {
        if let Some(scan_id) = &scan_id {
            emit_latest_scan_progress(
                &app,
                LatestScanProgressEvent {
                    scan_id: scan_id.clone(),
                    aid: "".to_string(),
                    title: "扫描已取消".to_string(),
                    status: "cancelled".to_string(),
                    total: summary.total,
                    scanned: summary.scanned,
                    updated: summary.updated,
                    failed: summary.failed,
                    latest_chapter_sort: None,
                    message: None,
                },
            );
        }
    }

    Ok(summary)
}

async fn scan_latest_chapters(app: tauri::AppHandle) -> Result<(), String> {
    let _ = scan_latest_chapters_with_mode(app, false, None, None, None).await?;
    Ok(())
}

#[tauri::command]
async fn api_local_favorites_scan_latest(
    app: tauri::AppHandle,
    kind: Option<String>,
    scan_id: Option<String>,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<LatestScanSummary, String> {
    let scan_id = scan_id.and_then(|s| {
        let t = s.trim().to_string();
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    });
    let cancel_token = scan_id.as_ref().map(|id| {
        let key = local_favorites_scan_cancel_key(id);
        let token = registry.token_for(&key);
        token.store(false, Ordering::Relaxed);
        token
    });

    let summary =
        scan_latest_chapters_with_mode(app.clone(), true, kind, scan_id, cancel_token).await?;
    if !summary.cancelled {
        if let Err(e) = scan_follow_updates(app).await {
            logl!("[tauri][follow] scan after manual latest refresh failed: {e}");
        }
    }
    Ok(summary)
}

#[tauri::command]
fn api_local_favorites_scan_cancel(
    scan_id: String,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<(), String> {
    let scan_id = scan_id.trim();
    if scan_id.is_empty() {
        return Err("scan id is required".to_string());
    }
    let key = local_favorites_scan_cancel_key(scan_id);
    registry.cancel(&key);
    Ok(())
}

async fn scan_follow_updates(app: tauri::AppHandle) -> Result<(), String> {
    let store = app.state::<LocalFavoritesStore>();
    let tree = store.tree()?.clone();
    let progress_tree = read_progress_tree()?;
    let follow_tree = read_follow_tree()?;
    let updates_tree = read_update_tree()?;
    let latest_tree = read_latest_tree()?;

    for item in tree.iter() {
        let (_, val) = item.map_err(|e| format!("sled iter failed: {e}"))?;
        let fav: LocalFavoriteItem =
            bincode::deserialize(&val).map_err(|e| format!("decode favorite failed: {e}"))?;
        let aid = fav.aid.clone();
        let Some(progress_bytes) = progress_tree
            .get(aid.as_bytes())
            .map_err(|e| format!("read progress failed: {e}"))?
        else {
            continue;
        };
        let progress: ReadProgressEntry = serde_json::from_slice(&progress_bytes)
            .map_err(|e| format!("decode read progress failed: {e}"))?;
        let Some(progress_chapter_id) = progress.chapter_id.clone() else {
            continue;
        };

        let latest_entry = latest_tree
            .get(aid.as_bytes())
            .map_err(|e| format!("read latest failed: {e}"))?
            .and_then(|bytes| serde_json::from_slice::<LatestChapterEntry>(&bytes).ok());
        let Some(latest_entry) = latest_entry else {
            continue;
        };
        let latest_id = latest_entry.latest_chapter_id.clone();
        let latest_sort = latest_entry.latest_chapter_sort.clone();

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let prev_state = follow_tree
            .get(aid.as_bytes())
            .map_err(|e| format!("read follow state failed: {e}"))?
            .and_then(|bytes| serde_json::from_slice::<FollowStateEntry>(&bytes).ok());

        if let Some(state) = prev_state {
            if state.last_known_chapter_id != latest_id {
                let update = FollowUpdateEntry {
                    aid: aid.clone(),
                    latest_chapter_id: latest_id.clone(),
                    latest_chapter_sort: latest_sort.clone(),
                    updated_at: now,
                };
                updates_tree
                    .insert(
                        aid.as_bytes(),
                        serde_json::to_vec(&update)
                            .map_err(|e| format!("encode update failed: {e}"))?,
                    )
                    .map_err(|e| format!("write update failed: {e}"))?;
                let _ = updates_tree.flush();
                logl!(
                    "[tauri][follow] update found aid={} latest={}",
                    aid,
                    latest_id
                );
            }
        }

        if progress_chapter_id == latest_id {
            let state = FollowStateEntry {
                aid: aid.clone(),
                last_known_chapter_id: latest_id.clone(),
                last_known_chapter_sort: latest_sort.clone(),
                updated_at: now,
            };
            follow_tree
                .insert(
                    aid.as_bytes(),
                    serde_json::to_vec(&state).map_err(|e| format!("encode follow failed: {e}"))?,
                )
                .map_err(|e| format!("write follow failed: {e}"))?;
            let _ = follow_tree.flush();
        } else {
            let _ = follow_tree.remove(aid.as_bytes());
            let _ = follow_tree.flush();
        }
    }

    Ok(())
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

async fn refresh_api_domains() -> Result<Vec<String>, String> {
    let _guard = API_DOMAIN_REFRESH_LOCK.lock().await;
    let list = fetch_api_domain_list().await?;
    update_api_domain_cache(list.clone())?;
    Ok(list)
}

#[tauri::command]
async fn api_api_domain_fetch(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let list = refresh_api_domains().await?;
    let _ = app.emit(api_domains::STATE_CHANGED, ());
    Ok(list)
}

fn is_auth_expired_api_error(api_code: i64, msg: &str) -> bool {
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

fn api_error(status: reqwest::StatusCode, api_code: i64, msg: impl AsRef<str>) -> String {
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

    #[test]
    fn cache_overview_reads_titles_from_offline_metadata_and_keeps_older_entries() {
        let root = tempfile::tempdir().unwrap();
        let read = root.path().join("read");
        let named = read.join("123");
        let legacy = read.join("456");
        std::fs::create_dir_all(&named).unwrap();
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(
            named.join("offline-meta.json"),
            br#"{"aid":"123","album":{"name":"Cached comic"},"chapters":{"22":{"chapter":{"images":["1.jpg"]}}}}"#,
        )
        .unwrap();
        std::fs::write(named.join(".tmp-incomplete"), [0; 200]).unwrap();
        std::fs::write(named.join("p1.png"), [0; 12]).unwrap();
        std::fs::write(legacy.join("p1.jpg"), [0; 7]).unwrap();

        let overview = read_cache_overview(&read).unwrap();
        assert_eq!(overview.stats.total_comics, 2);
        assert_eq!(overview.stats.total_files, 3);
        assert_eq!(overview.items[0].title.as_deref(), Some("Cached comic"));
        assert_eq!(overview.items[1].title, None);
        remove_read_cache_dir(&read, "123").unwrap();
        let remaining = read_cache_overview(&read).unwrap();
        assert_eq!(remaining.stats.total_bytes, 7);
        assert_eq!(remaining.items[0].aid, "456");
    }

    #[test]
    fn offline_album_resolves_entries_and_chapters_without_copying_or_reviving_deleted_data() {
        let root = tempfile::tempdir().unwrap();
        let read = root.path();
        let album = read.join("100");
        std::fs::create_dir_all(&album).unwrap();
        let path = album.join("offline-meta.json");
        let mut meta = serde_json::json!({
            "aid":"100", "album":{"id":"202","series_id":100,"series":[{"id":201},{"id":"202"}]},
            "chapters":{"203":{"chapter":{"images":["p1.jpg"]}}}
        });
        std::fs::write(&path, meta.to_string()).unwrap();
        for id in ["100", "201", "202", "203"] {
            assert_eq!(find_offline_album(read, id).unwrap().unwrap().aid, "100");
        }
        assert!(find_offline_album(read, "20").unwrap().is_none());
        meta["entryIds"] = serde_json::json!(["999"]);
        std::fs::write(&path, meta.to_string()).unwrap();
        assert_eq!(find_offline_album(read, "999").unwrap().unwrap().aid, "100");
        assert_eq!(std::fs::read_dir(read).unwrap().count(), 1);
        remove_read_cache_dir(read, "100").unwrap();
        assert!(find_offline_album(read, "201").unwrap().is_none());
    }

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

    #[test]
    fn search_cancellation_is_scoped_and_works_before_the_request_starts() {
        tauri::async_runtime::block_on(async {
            let registry = CancelRegistry::default();
            let old = search_cancel_key("main", "page-2");
            registry.cancel(&old);
            let old_token = registry.token_for(&old);
            assert_eq!(
                cancelable(async { 2 }, Some(&old_token)).await,
                Err("cancelled".into())
            );

            let next_token = registry.token_for(&search_cancel_key("main", "page-3"));
            let other_window = registry.token_for(&search_cancel_key("other", "page-2"));
            assert_eq!(cancelable(async { 3 }, Some(&next_token)).await, Ok(3));
            assert_eq!(cancelable(async { 2 }, Some(&other_window)).await, Ok(2));
        });
    }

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

async fn api_get_encrypted(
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

const TAGS_FAVORITE_PATH: &str = "/tags_favorite";
const TAGS_FAVORITE_UPDATE_PATH: &str = "/tags_favorite_update";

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

async fn api_get_encrypted_with_query(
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

async fn api_post_encrypted(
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

#[tauri::command]
async fn login(username: String, password: String) -> Result<LoginResult, String> {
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
        if let Ok(mut cfg) = config_state().lock() {
            cfg.session_cookies = cookies.clone();
            if let Err(e) = save_config_to_disk(&cfg) {
                logl!("[tauri][login] save cookies failed: {e}");
            }
        }
        return Ok(LoginResult { user, cookies });
    }

    Err(last_err.unwrap_or_else(|| "login failed".to_string()))
}

#[tauri::command]
async fn api_latest(
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_get_encrypted("/latest", page, cookies).await
}

#[tauri::command]
async fn api_promote(
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_get_encrypted("/promote", page, cookies).await
}

#[tauri::command]
async fn api_history(
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_get_encrypted("/watch_list", page, cookies).await
}

#[tauri::command]
async fn api_daily(
    user_id: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let query = format!("user_id={}", user_id);
    api_get_encrypted_with_query("/daily", Some(query), cookies).await
}

#[tauri::command]
async fn api_daily_check(
    user_id: String,
    daily_id: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_post_encrypted(
        "/daily_chk",
        &[
            ("user_id", user_id.as_str()),
            ("daily_id", daily_id.as_str()),
        ],
        cookies,
    )
    .await
}

#[tauri::command]
async fn api_comments(
    aid: String,
    page: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let aid_trim = aid.trim();
    let page_trim = page.trim();
    let page_val = if page_trim.is_empty() { "1" } else { page_trim };
    let query = format!(
        "mode=manhua&aid={}&page={}",
        urlencoding::encode(aid_trim),
        urlencoding::encode(page_val)
    );
    api_get_encrypted_with_query("/forum", Some(query), cookies).await
}

#[tauri::command]
async fn api_comment_send(
    aid: String,
    comment: String,
    comment_id: Option<String>,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let cid = comment_id.unwrap_or_default();
    let mut form = vec![("comment", comment.as_str()), ("aid", aid.as_str())];
    if !cid.trim().is_empty() {
        form.push(("comment_id", cid.as_str()));
    }
    api_post_encrypted("/comment", &form, cookies).await
}

#[tauri::command]
async fn api_categories(cookies: HashMap<String, String>) -> Result<serde_json::Value, String> {
    api_get_encrypted_with_query("/categories", None, cookies).await
}

#[tauri::command]
async fn api_read_cache_overview(app: tauri::AppHandle) -> Result<ReadCacheOverview, String> {
    manage_read_cache(app, |_| Ok(())).await
}

#[tauri::command]
async fn api_read_cache_stats(app: tauri::AppHandle) -> Result<ReadCacheStats, String> {
    Ok(api_read_cache_overview(app).await?.stats)
}

#[tauri::command]
async fn api_read_offline_cache_get(
    app: tauri::AppHandle,
    aid: String,
    resolve_album: Option<bool>,
) -> Result<Option<ReadOfflineCacheMeta>, String> {
    run_cache_disk_task(move || {
        if resolve_album.unwrap_or(false) {
            return find_offline_album(&resolve_read_cache_dir(&app)?.join("read"), &aid);
        }
        load_read_offline_meta(&app, &aid)
    })
    .await
}

#[tauri::command]
async fn api_read_offline_cache_upsert_album(
    app: tauri::AppHandle,
    aid: String,
    album: serde_json::Value,
    entry_aid: Option<String>,
) -> Result<(), String> {
    run_cache_disk_task(move || {
        if let Ok(cache) = album_tags::AlbumTagCache::open() {
            let _ = cache.store_album(&aid, &album, now_unix_ms());
        }
        update_read_offline_meta(&app, &aid, |meta| {
            if let Some(id) = entry_aid.filter(|id| !id.is_empty() && id != &meta.aid) {
                if !meta.entry_ids.contains(&id) {
                    meta.entry_ids.push(id);
                }
            }
            meta.album = Some(album);
        })
    })
    .await
}

#[tauri::command]
async fn api_read_offline_cache_upsert_chapter(
    app: tauri::AppHandle,
    aid: String,
    chapter_id: String,
    chapter: serde_json::Value,
    scramble_id: Option<i64>,
    segment_nums: Vec<i64>,
) -> Result<(), String> {
    let chapter_id = chapter_id.trim().to_string();
    if chapter_id.is_empty() {
        return Err("chapter id is empty".to_string());
    }
    run_cache_disk_task(move || {
        update_read_offline_meta(&app, &aid, |meta| {
            meta.chapters.insert(
                chapter_id,
                ReadOfflineChapterMeta {
                    chapter: Some(chapter),
                    scramble_id,
                    segment_nums,
                    updated_at: meta.updated_at,
                },
            );
        })
    })
    .await
}

#[tauri::command]
async fn api_read_cache_list(app: tauri::AppHandle) -> Result<Vec<ReadCacheComicStats>, String> {
    Ok(api_read_cache_overview(app).await?.items)
}

fn remove_read_cache_dir(base: &std::path::Path, aid: &str) -> Result<(), String> {
    let mut components = std::path::Path::new(aid).components();
    if !matches!(components.next(), Some(std::path::Component::Normal(_)))
        || components.next().is_some()
        || sanitize_path_component(aid) != aid
        || aid.starts_with('.')
        || aid.ends_with('.')
    {
        return Err("invalid cache aid".to_string());
    }
    match std::fs::remove_dir_all(base.join(aid)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("remove cache failed: {error}")),
    }
}

#[tauri::command]
async fn api_read_cache_remove(
    app: tauri::AppHandle,
    aid: String,
) -> Result<ReadCacheOverview, String> {
    manage_read_cache(app, move |read_dir| {
        remove_read_cache_dir(read_dir, aid.trim())
    })
    .await
}

#[tauri::command]
async fn api_read_cache_refresh(app: tauri::AppHandle) -> Result<(), String> {
    api_read_cache_overview(app).await.map(drop)
}

#[tauri::command]
async fn api_read_cache_cleanup(
    app: tauri::AppHandle,
    max_bytes: u64,
) -> Result<ReadCacheOverview, String> {
    manage_read_cache(app, move |read_dir| {
        let mut items = read_cache_items(read_dir)?;
        let mut bytes: u64 = items.iter().map(|item| item.bytes).sum();
        items.sort_by_key(|item| item.newest_ms);
        for item in items {
            if bytes <= max_bytes {
                break;
            }
            remove_read_cache_dir(read_dir, &item.aid)?;
            bytes = bytes.saturating_sub(item.bytes);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn api_register_captcha(web_base: Option<String>) -> Result<String, String> {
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
async fn api_register(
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
async fn api_register_verify(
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
async fn api_reset_password(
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
async fn api_verify_mail(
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

#[tauri::command]
async fn api_category_search(
    category: String,
    page: String,
    sort: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    let mut params: Vec<(String, String)> = Vec::new();
    if let Ok(p) = page.parse::<i64>() {
        if p > 1 {
            params.push(("page".to_string(), p.to_string()));
        }
    }
    if !sort.trim().is_empty() {
        params.push(("o".to_string(), sort));
    }
    if !category.trim().is_empty() {
        params.push(("c".to_string(), category));
    }

    let query = if params.is_empty() {
        None
    } else {
        Some(
            params
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&"),
        )
    };

    api_get_encrypted_with_query("/categories/filter", query, cookies).await
}

#[tauri::command]
async fn api_cover_cache(url: String, app: tauri::AppHandle) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("empty url".to_string());
    }
    let dir = resolve_read_cache_dir(&app)?.join("cover");
    let path = cover_cache::load_cover(&dir, url, http_client).await?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
async fn api_search(
    webview: tauri::Webview,
    request_id: String,
    search_query: String,
    sort: String,
    page: String,
    tags_only: Option<bool>,
    cookies: HashMap<String, String>,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<serde_json::Value, String> {
    let key = search_cancel_key(webview.label(), &request_id);
    let token = registry.token_for(&key);
    cancelable(
        search_remote(
            search_query,
            sort,
            page,
            tags_only.unwrap_or(false),
            cookies,
        ),
        Some(&token),
    )
    .await?
}

fn search_cancel_key(webview_label: &str, request_id: &str) -> String {
    format!("search:{webview_label}:{request_id}")
}

#[tauri::command]
fn api_search_cancel(
    webview: tauri::Webview,
    request_id: String,
    registry: tauri::State<'_, CancelRegistry>,
) {
    registry.cancel(&search_cancel_key(webview.label(), &request_id));
}

async fn search_remote(
    search_query: String,
    sort: String,
    page: String,
    tags_only: bool,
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
            "{}/search/?search_query={}&o={}",
            base.trim_end_matches('/'),
            urlencoding::encode(&search_query),
            urlencoding::encode(&sort)
        );
        if page.trim() != "1" && !page.trim().is_empty() {
            url.push_str(&format!("&page={}", urlencoding::encode(page.trim())));
        }
        if tags_only {
            url.push_str("&main_tag=3");
        }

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
                    logl!("[tauri][search] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][search] retry base={} status={}", base, status);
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
            logl!("[tauri][search] retry base={} body_hint", base);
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
                "[tauri][search] error http_status={} api_code={} base={:?} msg={:?}",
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

#[tauri::command]
async fn api_album(
    id: String,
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
        let url = format!("{}/album/?comicName=&id={}", base.trim_end_matches('/'), id);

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
                    logl!("[tauri][album] retry base={} err={:?}", base, msg);
                    continue;
                }
                return Err(msg);
            }
        };

        let status = resp.status();
        if !status.is_success() && should_retry_status(status) && pos + 1 < candidates.len() {
            let msg = format!("http status {status}");
            last_err = Some(msg.clone());
            logl!("[tauri][album] retry base={} status={}", base, status);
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
            logl!("[tauri][album] retry base={} body_hint", base);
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
                "[tauri][album] error http_status={} api_code={} base={:?} msg={:?}",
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
        let album: serde_json::Value = serde_json::from_str(&decrypted)
            .map_err(|e| format!("parse decrypted json failed: {e}"))?;
        if let Some(series) = album.get("series").and_then(|v| v.as_array()) {
            if let Ok(tree) = read_latest_tree() {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                if let Some((latest_id, latest_sort)) = parse_series_latest(series) {
                    let entry = LatestChapterEntry {
                        aid: id.clone(),
                        latest_chapter_id: latest_id,
                        latest_chapter_sort: latest_sort,
                        updated_at: now,
                    };
                    if let Ok(val) = serde_json::to_vec(&entry) {
                        let _ = tree.insert(id.as_bytes(), val);
                        let _ = tree.flush();
                    }
                } else {
                    let _ = tree.remove(id.as_bytes());
                    let _ = tree.flush();
                }
            }
        }
        if let Ok(cache) = album_tags::AlbumTagCache::open() {
            let _ = cache.store_album(&id, &album, now_unix_ms());
        }
        return Ok(album);
    }

    Err(last_err.unwrap_or_else(|| "request failed".to_string()))
}

#[tauri::command]
async fn api_chapter(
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
async fn api_comic_page_count(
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

fn chapter_page_count(chapter: &serde_json::Value) -> Option<u64> {
    let count = chapter
        .get("images")?
        .as_array()?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .count() as u64;
    (count > 0).then_some(count)
}

#[tauri::command]
async fn api_comic_extra_get(id: String) -> Result<Option<ComicExtraEntry>, String> {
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
async fn api_chapter_scramble_id(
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
async fn api_segmentation_nums(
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

fn mime_from_format(fmt: ImageFormat) -> &'static str {
    match fmt {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::WebP => "image/webp",
        _ => "application/octet-stream",
    }
}

fn descramble_image_bytes(bytes: &[u8], num: i64) -> Result<(Vec<u8>, ImageFormat), String> {
    descramble_image_bytes_with_cancel(bytes, num, None)
}

fn descramble_image_bytes_with_cancel(
    bytes: &[u8],
    num: i64,
    cancel: Option<&AtomicBool>,
) -> Result<(Vec<u8>, ImageFormat), String> {
    let started = Instant::now();
    if num <= 1 {
        let fmt = page_cache::validate(bytes)?;
        return Ok((bytes.to_vec(), fmt));
    }

    let fmt_in = image::guess_format(bytes).unwrap_or(ImageFormat::Jpeg);
    let img = image::load_from_memory(bytes).map_err(|e| format!("decode image failed: {e}"))?;

    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let num_u32 = num as u32;
    if num_u32 <= 1 || h == 0 || w == 0 {
        return Ok((bytes.to_vec(), fmt_in));
    }

    let rem = h % num_u32;
    let copy_height = h / num_u32;

    let mut blocks: Vec<(u32, u32)> = Vec::with_capacity(num_u32 as usize);
    let mut total_h = 0u32;
    for i in 0..num_u32 {
        let mut end = copy_height * (i + 1);
        if i == num_u32 - 1 {
            end += rem;
        }
        blocks.push((total_h, end));
        total_h = end;
    }

    let src = rgba.as_raw();
    let mut dst = vec![0u8; src.len()];
    let row_bytes = (w * 4) as usize;

    let mut y = 0u32;
    for (start, end) in blocks.into_iter().rev() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("cancelled".to_string());
        }
        let seg_h = end.saturating_sub(start);
        for dy in 0..seg_h {
            if dy % 64 == 0 && cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err("cancelled".to_string());
            }
            let src_y = start + dy;
            let dst_y = y + dy;
            let src_off = (src_y as usize) * row_bytes;
            let dst_off = (dst_y as usize) * row_bytes;
            dst[dst_off..dst_off + row_bytes].copy_from_slice(&src[src_off..src_off + row_bytes]);
        }
        y += seg_h;
    }

    let out_rgba = image::RgbaImage::from_raw(w, h, dst).ok_or("image buffer create failed")?;

    let fmt_out = if fmt_in == ImageFormat::Jpeg {
        ImageFormat::Jpeg
    } else {
        ImageFormat::Png
    };

    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err("cancelled".to_string());
    }

    let mut out_bytes = Vec::new();
    if fmt_out == ImageFormat::Jpeg {
        let rgb = image::DynamicImage::ImageRgba8(out_rgba).to_rgb8();
        image::DynamicImage::ImageRgb8(rgb)
            .write_to(&mut Cursor::new(&mut out_bytes), fmt_out)
            .map_err(|e| format!("encode image failed: {e}"))?;
    } else {
        image::DynamicImage::ImageRgba8(out_rgba)
            .write_to(&mut Cursor::new(&mut out_bytes), fmt_out)
            .map_err(|e| format!("encode image failed: {e}"))?;
    }

    logd!(
        "[tauri][img] descramble done num={} fmt_in={:?} fmt_out={:?} in={}B out={}B cost_ms={}",
        num,
        fmt_in,
        fmt_out,
        bytes.len(),
        out_bytes.len(),
        started.elapsed().as_millis()
    );

    Ok((out_bytes, fmt_out))
}

fn sanitize_path_component(s: &str) -> String {
    let filtered: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect();
    if filtered.is_empty() {
        "unknown".to_string()
    } else {
        filtered
    }
}

fn resolve_read_cache_dir<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
) -> Result<std::path::PathBuf, String> {
    // Always store cache alongside the executable (cross-platform, easy for user to locate).
    // Env override for debugging/testing.
    if let Ok(dir) = std::env::var("JM_CACHE_DIR") {
        let base = std::path::PathBuf::from(dir);
        let p = base.join("jmcomic-cache");
        std::fs::create_dir_all(&p).map_err(|e| format!("mkdir failed: {e}"))?;
        return Ok(p);
    }

    let exe_dir = std::env::current_exe()
        .map_err(|e| format!("current exe error: {e}"))?
        .parent()
        .ok_or_else(|| "current exe has no parent dir".to_string())?
        .to_path_buf();

    let p = exe_dir.join("jmcomic-cache");
    std::fs::create_dir_all(&p).map_err(|e| format!("mkdir failed: {e}"))?;
    Ok(p)
}

fn resolve_data_dir() -> Result<std::path::PathBuf, String> {
    if let Ok(dir) = std::env::var("JM_DATA_DIR") {
        let p = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&p).map_err(|e| format!("mkdir failed: {e}"))?;
        return Ok(p);
    }

    let exe_dir = std::env::current_exe()
        .map_err(|e| format!("current exe error: {e}"))?
        .parent()
        .ok_or_else(|| "current exe has no parent dir".to_string())?
        .to_path_buf();

    let p = exe_dir.join("data");
    std::fs::create_dir_all(&p).map_err(|e| format!("mkdir failed: {e}"))?;
    Ok(p)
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

fn jmcache_protocol<R: tauri::Runtime>(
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
async fn api_local_favorites_list(
    kind: Option<String>,
    store: tauri::State<'_, LocalFavoritesStore>,
) -> Result<LocalFavoritesListResponse, String> {
    let tree = store.tree()?;
    let latest_tree = read_latest_tree()?;
    let tag_cache = album_tags::AlbumTagCache::open().ok();
    let now = now_unix_ms();

    let kind = kind.unwrap_or_else(|| "all".to_string());
    let kind = kind.trim();
    let filter_multi = if kind.eq_ignore_ascii_case("single") {
        Some(false)
    } else if kind.eq_ignore_ascii_case("multi") {
        Some(true)
    } else {
        None
    };

    let mut latest_map = HashMap::new();
    for res in latest_tree.iter() {
        let (k, v) = res.map_err(|e| format!("sled iter failed: {e}"))?;
        if let Ok(entry) = serde_json::from_slice::<LatestChapterEntry>(&v) {
            latest_map.insert(k.to_vec(), entry);
        }
    }

    let mut items = Vec::new();
    let mut total: u64 = 0;
    let mut filtered: u64 = 0;
    for res in tree.iter() {
        let (_, v) = res.map_err(|e| format!("sled iter failed: {e}"))?;
        let it: LocalFavoriteItem =
            bincode::deserialize(&v).map_err(|e| format!("decode local favorite failed: {e}"))?;
        total += 1;
        let latest = latest_map
            .get(it.aid.as_bytes())
            .and_then(|entry| entry.latest_chapter_sort.clone());
        if let Some(need_multi) = filter_multi {
            let is_multi = latest.is_some();
            if need_multi != is_multi {
                continue;
            }
        }
        filtered += 1;
        items.push(LocalFavoriteView {
            tags: tag_cache.as_ref().and_then(|cache| cache.get(&it.aid, now)),
            aid: it.aid,
            title: it.title,
            author: it.author,
            cover_url: it.cover_url,
            added_at: it.added_at,
            updated_at: it.updated_at,
            latest_chapter_sort: latest,
        });
    }
    items.sort_by_key(|x| -x.updated_at);
    Ok(LocalFavoritesListResponse {
        total,
        filtered,
        list: items,
    })
}

#[tauri::command]
async fn api_local_favorite_tags(
    app: tauri::AppHandle,
    aid: String,
    cookies: HashMap<String, String>,
) -> Result<Vec<String>, String> {
    let cache = album_tags::AlbumTagCache::open().ok();
    if let Some(tags) = cache
        .as_ref()
        .and_then(|cache| cache.get(&aid, now_unix_ms()))
    {
        return Ok(tags);
    }
    let _permit = FAVORITE_TAG_SEMAPHORE
        .get_or_init(|| tokio::sync::Semaphore::new(2))
        .acquire()
        .await
        .map_err(|e| e.to_string())?;
    // Another caller may have filled the cache while this request was queued.
    if let Some(tags) = cache
        .as_ref()
        .and_then(|cache| cache.get(&aid, now_unix_ms()))
    {
        return Ok(tags);
    }
    let offline = load_read_offline_meta(&app, &aid).ok().flatten();
    let offline_tags = offline
        .as_ref()
        .and_then(|meta| meta.album.as_ref())
        .and_then(album_tags::extract_tags);
    if let (Some(meta), Some(tags)) = (&offline, &offline_tags) {
        if album_tags::is_fresh(meta.updated_at, now_unix_ms()) {
            if let (Some(cache), Some(album)) = (&cache, &meta.album) {
                let _ = cache.store_album(&aid, album, meta.updated_at);
            }
            return Ok(tags.clone());
        }
    }
    let cached_fallback = cache.as_ref().and_then(|cache| cache.fallback(&aid));
    match api_album(aid, cookies).await {
        Ok(album) => album_tags::extract_tags(&album)
            .or(offline_tags)
            .or(cached_fallback)
            .ok_or_else(|| "详情未提供完整标签数据".to_string()),
        Err(error) => offline_tags.or(cached_fallback).ok_or(error),
    }
}

#[tauri::command]
async fn api_local_favorite_has(
    aid: String,
    store: tauri::State<'_, LocalFavoritesStore>,
) -> Result<bool, String> {
    let tree = store.tree()?;
    Ok(tree
        .get(aid.as_bytes())
        .map_err(|e| format!("sled get failed: {e}"))?
        .is_some())
}

#[tauri::command]
async fn api_local_favorite_toggle(
    aid: String,
    title: Option<String>,
    author: Option<String>,
    cover_url: Option<String>,
    store: tauri::State<'_, LocalFavoritesStore>,
    app: tauri::AppHandle,
) -> Result<bool, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("system time error: {e}"))?
        .as_secs() as i64;

    let tree = store.tree()?;

    if tree
        .get(aid.as_bytes())
        .map_err(|e| format!("sled get failed: {e}"))?
        .is_some()
    {
        tree.remove(aid.as_bytes())
            .map_err(|e| format!("sled remove failed: {e}"))?;
        let _ = tree.flush();
        logl!("[tauri][localfav] removed aid={}", aid);
        let _ = read_latest_tree().and_then(|t| {
            let _ = t.remove(aid.as_bytes());
            let _ = t.flush();
            Ok(())
        });
        let _ = read_latest_seen_tree().and_then(|t| {
            let _ = t.remove(aid.as_bytes());
            let _ = t.flush();
            Ok(())
        });
        let _ = read_follow_tree().and_then(|t| {
            let _ = t.remove(aid.as_bytes());
            let _ = t.flush();
            Ok(())
        });
        return Ok(false);
    }

    let title_log = title.clone();
    let item = LocalFavoriteItem {
        aid: aid.clone(),
        title: title.unwrap_or_default(),
        author: author.unwrap_or_default(),
        cover_url: cover_url.unwrap_or_default(),
        added_at: now,
        updated_at: now,
    };
    let val =
        bincode::serialize(&item).map_err(|e| format!("encode local favorite failed: {e}"))?;
    tree.insert(aid.as_bytes(), val)
        .map_err(|e| format!("sled insert failed: {e}"))?;
    let _ = tree.flush();
    logl!("[tauri][localfav] added aid={} title={:?}", aid, title_log);
    let handle = app.clone();
    std::thread::spawn(move || {
        tauri::async_runtime::block_on(async {
            if let Err(e) = scan_latest_chapters(handle).await {
                logl!("[tauri][latest] scan failed: {e}");
            }
        });
    });
    Ok(true)
}

#[tauri::command]
async fn api_read_cancel(
    read_key: String,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<(), String> {
    logl!("[tauri][cancel] read_key={:?} set=true", read_key);
    registry.cancel(&read_key);
    Ok(())
}

#[tauri::command]
async fn api_image_descramble(url: String, num: i64) -> Result<ImagePayload, String> {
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
async fn api_image_descramble_file(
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

#[tauri::command]
async fn api_favorites(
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
struct OnlineFavoriteTag {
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
async fn api_online_favorite_tags(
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
async fn api_online_favorite_tag_set(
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
async fn api_favorite_toggle(
    aid: String,
    cookies: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    api_post_encrypted("/favorite", &[("aid", aid.as_str())], cookies).await
}

#[tauri::command]
async fn api_favorite_folder_add(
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
async fn api_favorite_folder_del(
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
async fn api_favorite_folder_move(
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(CancelRegistry::default())
        .plugin(tauri_plugin_edge_to_edge::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri::plugin::Builder::<tauri::Wry, ()>::new("jm-appearance")
                .setup(|_app, _api| {
                    #[cfg(target_os = "android")]
                    {
                        let handle =
                            _api.register_android_plugin("com.aa.jm", "AppearancePlugin")?;
                        let _ = APPEARANCE_PLUGIN.set(handle);
                    }
                    Ok(())
                })
                .build(),
        )
        .plugin(
            // 应用内更新安装（Android 端 Kotlin 插件 UpdateApkPlugin 注册）
            tauri::plugin::Builder::<tauri::Wry, ()>::new("jm-updater")
                .setup(|_app, _api| {
                    #[cfg(target_os = "android")]
                    {
                        let handle =
                            _api.register_android_plugin("com.aa.jm", "UpdateApkPlugin")?;
                        let _ = UPDATE_PLUGIN.set(handle);
                        logl!("[tauri][update] android install plugin registered");
                    }
                    Ok(())
                })
                .build(),
        )
        .setup(|app| {
            if cfg!(target_os = "android") {
                if let Ok(base) = app.path().app_data_dir() {
                    let _ = std::fs::create_dir_all(&base);
                    let _ = std::fs::create_dir_all(base.join("jmcomic-logs"));
                    let _ = std::fs::create_dir_all(base.join("data"));
                    std::env::set_var("JM_CACHE_DIR", base.to_string_lossy().as_ref());
                    std::env::set_var(
                        "JM_LOG_DIR",
                        base.join("jmcomic-logs").to_string_lossy().as_ref(),
                    );
                    std::env::set_var("JM_DATA_DIR", base.join("data").to_string_lossy().as_ref());
                }
            }
            app.manage(LocalFavoritesStore::open());
            let follow_handle = app.handle().clone();
            std::thread::spawn(move || loop {
                let h = follow_handle.clone();
                tauri::async_runtime::block_on(async {
                    if let Err(e) = scan_latest_chapters(h.clone()).await {
                        logl!("[tauri][latest] scan failed: {e}");
                    }
                    if let Err(e) = scan_follow_updates(h).await {
                        logl!("[tauri][follow] scan failed: {e}");
                    }
                });
                std::thread::sleep(Duration::from_secs(600));
            });
            let domain_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match refresh_api_domains().await {
                    Ok(list) => {
                        logl!("[tauri][api] api domain cache updated: {}", list.len());
                        let _ = domain_handle.emit(api_domains::STATE_CHANGED, ());
                    }
                    Err(e) => {
                        logl!("[tauri][api] fetch api domain list failed: {e}");
                    }
                }
            });
            Ok(())
        })
        .register_uri_scheme_protocol("jmcache", |ctx, request| jmcache_protocol(ctx, request))
        .invoke_handler(tauri::generate_handler![
            greet,
            api_config_get,
            api_config_set_socks_proxy,
            api_session_clear,
            app_update_check,
            app_update_download,
            app_update_open,
            app_set_appearance,
            api_read_progress_upsert,
            api_read_progress_clear,
            api_read_progress_list,
            api_read_progress_export,
            api_read_progress_import,
            api_follow_state_list,
            api_proxy_check,
            login,
            api_latest,
            api_promote,
            api_history,
            api_daily,
            api_daily_check,
            api_comments,
            api_comment_send,
            api_categories,
            api_read_cache_overview,
            api_read_cache_stats,
            api_read_offline_cache_get,
            api_read_offline_cache_upsert_album,
            api_read_offline_cache_upsert_chapter,
            api_read_cache_list,
            api_read_cache_remove,
            api_read_cache_refresh,
            api_read_cache_cleanup,
            api_register_captcha,
            api_register,
            api_register_verify,
            api_reset_password,
            api_verify_mail,
            api_api_base_current,
            api_api_base_list,
            api_api_base_select,
            api_api_base_latency,
            api_api_domain_state,
            api_api_domain_check,
            api_api_domain_fetch,
            api_category_search,
            api_cover_cache,
            api_search,
            api_search_cancel,
            api_local_favorites_list,
            api_local_favorite_tags,
            api_local_favorites_scan_latest,
            api_local_favorites_scan_cancel,
            api_local_favorite_has,
            api_local_favorite_toggle,
            api_album,
            api_chapter,
            api_comic_page_count,
            api_comic_extra_get,
            api_chapter_scramble_id,
            api_segmentation_nums,
            api_image_descramble,
            api_image_descramble_file,
            api_read_cancel,
            api_favorites,
            api_favorite_toggle,
            api_online_favorite_tags,
            api_online_favorite_tag_set,
            api_favorite_folder_add,
            api_favorite_folder_del,
            api_favorite_folder_move
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
