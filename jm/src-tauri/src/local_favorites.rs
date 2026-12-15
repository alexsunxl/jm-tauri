use crate::album::{api_album, LatestChapterEntry};
use crate::album_tags;
use crate::favorite_scan::scan_latest_chapters;
use crate::now_unix_ms;
use crate::read_cache::load_read_offline_meta;
use crate::storage::{
    read_follow_tree, read_latest_seen_tree, read_latest_tree, LocalFavoriteItem,
    LocalFavoritesStore,
};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::OnceLock;

static FAVORITE_TAG_SEMAPHORE: OnceLock<tokio::sync::Semaphore> = OnceLock::new();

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
pub(crate) struct LocalFavoritesListResponse {
    total: u64,
    filtered: u64,
    list: Vec<LocalFavoriteView>,
}

#[tauri::command]
pub(crate) async fn api_local_favorites_list(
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
pub(crate) async fn api_local_favorite_tags(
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
pub(crate) async fn api_local_favorite_has(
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
pub(crate) async fn api_local_favorite_toggle(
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
        // Each index is independent. Failure to open one should not skip the others.
        for open in [read_latest_tree, read_latest_seen_tree, read_follow_tree] {
            if let Ok(index) = open() {
                let _ = index.remove(aid.as_bytes());
                let _ = index.flush();
            }
        }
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
