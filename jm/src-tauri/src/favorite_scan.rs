use crate::album::{api_album, parse_series_latest, LatestChapterEntry};
use crate::cancellation::CancelRegistry;
use crate::config::stored_session_cookies;
use crate::progress::ReadProgressEntry;
use crate::storage::{
    read_follow_tree, read_latest_seen_tree, read_latest_tree, read_progress_tree,
    read_update_tree, LocalFavoriteItem, LocalFavoritesStore,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Emitter, Manager};

const LOCAL_FAVORITES_SCAN_PROGRESS_EVENT: &str = "local-favorites-scan-progress";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FollowStateEntry {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestScanEntry {
    aid: String,
    scanned_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LatestScanSummary {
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

#[tauri::command]
pub(crate) async fn api_follow_state_list() -> Result<Vec<FollowStateEntry>, String> {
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

pub(crate) async fn scan_latest_chapters(app: tauri::AppHandle) -> Result<(), String> {
    let _ = scan_latest_chapters_with_mode(app, false, None, None, None).await?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn api_local_favorites_scan_latest(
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
pub(crate) fn api_local_favorites_scan_cancel(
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

pub(crate) async fn scan_follow_updates(app: tauri::AppHandle) -> Result<(), String> {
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
