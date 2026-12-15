use crate::storage::resolve_data_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

static APP_CONFIG: OnceLock<Mutex<AppConfig>> = OnceLock::new();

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
pub(crate) struct PublicAppConfig {
    socks_proxy: Option<String>,
}

fn config_path() -> Result<std::path::PathBuf, String> {
    Ok(resolve_data_dir()?.join("config.json"))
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

pub(crate) fn stored_api_bases() -> Vec<String> {
    config_state()
        .lock()
        .map(|c| c.api_base_list.clone())
        .unwrap_or_default()
}

pub(crate) fn save_api_bases(list: &[String]) -> Result<(), String> {
    let mut cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?;
    cfg.api_base_list = list.to_vec();
    save_config_to_disk(&cfg)
}

pub(crate) fn preferred_api_base() -> Option<String> {
    config_state().lock().ok()?.api_base_selected.clone()
}

pub(crate) fn save_preferred_api_base(base: Option<String>) -> Result<(), String> {
    let mut cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?;
    let mut updated = cfg.clone();
    updated.api_base_selected = base;
    save_config_to_disk(&updated)?;
    *cfg = updated;
    Ok(())
}

pub(crate) fn save_session_cookies(cookies: HashMap<String, String>) -> Result<(), String> {
    let mut cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?;
    cfg.session_cookies = cookies;
    save_config_to_disk(&cfg)
}

pub(crate) fn current_socks_proxy() -> Option<String> {
    config_state()
        .lock()
        .ok()
        .and_then(|c| c.socks_proxy.clone())
}

pub(crate) fn stored_session_cookies() -> HashMap<String, String> {
    config_state()
        .lock()
        .map(|c| c.session_cookies.clone())
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) async fn api_config_get() -> Result<PublicAppConfig, String> {
    let cfg = config_state()
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?
        .clone();
    Ok(PublicAppConfig {
        socks_proxy: cfg.socks_proxy,
    })
}

#[tauri::command]
pub(crate) async fn api_config_set_socks_proxy(proxy: Option<String>) -> Result<(), String> {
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
pub(crate) async fn api_session_clear() -> Result<(), String> {
    save_session_cookies(HashMap::new())
}
