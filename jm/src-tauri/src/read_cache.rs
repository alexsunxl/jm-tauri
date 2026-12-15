use crate::album_tags;
use crate::now_unix_ms;
use crate::storage::{resolve_read_cache_dir, sanitize_path_component};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Mutex;
use std::time::Instant;

static READ_OFFLINE_META_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadCacheStats {
    total_bytes: u64,
    total_files: u64,
    total_comics: u64,
    updated_at: i64,
    elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadCacheComicStats {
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
pub(crate) struct ReadCacheOverview {
    #[serde(flatten)]
    stats: ReadCacheStats,
    items: Vec<ReadCacheComicStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadOfflineCacheMeta {
    aid: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entry_ids: Vec<String>,
    #[serde(default)]
    pub(crate) album: Option<serde_json::Value>,
    #[serde(default)]
    chapters: HashMap<String, ReadOfflineChapterMeta>,
    #[serde(default)]
    pub(crate) updated_at: i64,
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

pub(crate) fn load_read_offline_meta<R: tauri::Runtime>(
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

pub(crate) async fn run_cache_disk_task<T: Send + 'static>(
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

#[tauri::command]
pub(crate) async fn api_read_cache_overview(
    app: tauri::AppHandle,
) -> Result<ReadCacheOverview, String> {
    manage_read_cache(app, |_| Ok(())).await
}

#[tauri::command]
pub(crate) async fn api_read_cache_stats(app: tauri::AppHandle) -> Result<ReadCacheStats, String> {
    Ok(api_read_cache_overview(app).await?.stats)
}

#[tauri::command]
pub(crate) async fn api_read_offline_cache_get(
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
pub(crate) async fn api_read_offline_cache_upsert_album(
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
pub(crate) async fn api_read_offline_cache_upsert_chapter(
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
pub(crate) async fn api_read_cache_list(
    app: tauri::AppHandle,
) -> Result<Vec<ReadCacheComicStats>, String> {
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
pub(crate) async fn api_read_cache_remove(
    app: tauri::AppHandle,
    aid: String,
) -> Result<ReadCacheOverview, String> {
    manage_read_cache(app, move |read_dir| {
        remove_read_cache_dir(read_dir, aid.trim())
    })
    .await
}

#[tauri::command]
pub(crate) async fn api_read_cache_refresh(app: tauri::AppHandle) -> Result<(), String> {
    api_read_cache_overview(app).await.map(drop)
}

#[tauri::command]
pub(crate) async fn api_read_cache_cleanup(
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
