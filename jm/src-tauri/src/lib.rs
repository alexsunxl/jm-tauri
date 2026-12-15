#[macro_use]
mod logging;

mod album;
mod album_tags;
mod api_client;
mod api_domains;
mod api_protocol;
mod auth;
mod cancellation;
mod catalog;
mod chapters;
mod config;
mod cover_cache;
mod domain_pool;
mod favorite_scan;
mod favorites;
mod http_client;
mod image_processing;
mod images;
mod local_favorites;
mod page_cache;
mod progress;
mod read_cache;
mod reader_network;
mod registration;
mod storage;
mod updates;

use crate::cancellation::CancelRegistry;
use crate::domain_pool::refresh_api_domains;
use crate::favorite_scan::{scan_follow_updates, scan_latest_chapters};
use crate::images::jmcache_protocol;
use crate::storage::LocalFavoritesStore;
use serde::Deserialize;
#[cfg(target_os = "android")]
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{Emitter, Manager};

#[cfg(target_os = "android")]
static APPEARANCE_PLUGIN: OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> = OnceLock::new();

pub(crate) fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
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
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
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
                        let _ = updates::UPDATE_PLUGIN.set(handle);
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
        .register_uri_scheme_protocol("jmcache", jmcache_protocol)
        .invoke_handler(tauri::generate_handler![
            greet,
            config::api_config_get,
            config::api_config_set_socks_proxy,
            config::api_session_clear,
            updates::app_update_check,
            updates::app_update_download,
            updates::app_update_open,
            app_set_appearance,
            progress::api_read_progress_upsert,
            progress::api_read_progress_clear,
            progress::api_read_progress_list,
            progress::api_read_progress_export,
            progress::api_read_progress_import,
            favorite_scan::api_follow_state_list,
            domain_pool::api_proxy_check,
            auth::login,
            catalog::api_latest,
            catalog::api_promote,
            catalog::api_history,
            catalog::api_daily,
            catalog::api_daily_check,
            catalog::api_comments,
            catalog::api_comment_send,
            catalog::api_categories,
            read_cache::api_read_cache_overview,
            read_cache::api_read_cache_stats,
            read_cache::api_read_offline_cache_get,
            read_cache::api_read_offline_cache_upsert_album,
            read_cache::api_read_offline_cache_upsert_chapter,
            read_cache::api_read_cache_list,
            read_cache::api_read_cache_remove,
            read_cache::api_read_cache_refresh,
            read_cache::api_read_cache_cleanup,
            registration::api_register_captcha,
            registration::api_register,
            registration::api_register_verify,
            registration::api_reset_password,
            registration::api_verify_mail,
            domain_pool::api_api_base_current,
            domain_pool::api_api_base_list,
            domain_pool::api_api_base_select,
            domain_pool::api_api_base_latency,
            domain_pool::api_api_domain_state,
            domain_pool::api_api_domain_check,
            domain_pool::api_api_domain_fetch,
            catalog::api_category_search,
            images::api_cover_cache,
            catalog::api_search,
            catalog::api_search_cancel,
            local_favorites::api_local_favorites_list,
            local_favorites::api_local_favorite_tags,
            favorite_scan::api_local_favorites_scan_latest,
            favorite_scan::api_local_favorites_scan_cancel,
            local_favorites::api_local_favorite_has,
            local_favorites::api_local_favorite_toggle,
            album::api_album,
            chapters::api_chapter,
            chapters::api_comic_page_count,
            chapters::api_comic_extra_get,
            chapters::api_chapter_scramble_id,
            chapters::api_segmentation_nums,
            images::api_image_descramble,
            images::api_image_descramble_file,
            cancellation::api_read_cancel,
            favorites::api_favorites,
            favorites::api_favorite_toggle,
            favorites::api_online_favorite_tags,
            favorites::api_online_favorite_tag_set,
            favorites::api_favorite_folder_add,
            favorites::api_favorite_folder_del,
            favorites::api_favorite_folder_move
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
