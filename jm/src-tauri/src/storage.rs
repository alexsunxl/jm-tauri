use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

static READ_PROGRESS_DB: OnceLock<Result<sled::Db, String>> = OnceLock::new();

pub(crate) fn read_progress_db() -> Result<sled::Db, String> {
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

pub(crate) fn read_progress_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_progress")
        .map_err(|e| format!("open read progress tree failed: {e}"))
}

pub(crate) fn read_follow_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_follow_state")
        .map_err(|e| format!("open read follow tree failed: {e}"))
}

pub(crate) fn read_update_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_updates")
        .map_err(|e| format!("open read updates tree failed: {e}"))
}

pub(crate) fn read_latest_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_latest")
        .map_err(|e| format!("open read latest tree failed: {e}"))
}

pub(crate) fn read_latest_seen_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("read_latest_seen")
        .map_err(|e| format!("open read latest seen tree failed: {e}"))
}

pub(crate) fn read_comic_extra_tree() -> Result<sled::Tree, String> {
    read_progress_db()?
        .open_tree("comic_extra")
        .map_err(|e| format!("open comic extra tree failed: {e}"))
}

pub(crate) fn export_read_progress_zip(path: &std::path::Path) -> Result<(), String> {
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

pub(crate) fn import_read_progress_zip(path: &std::path::Path) -> Result<(), String> {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalFavoriteItem {
    pub(crate) aid: String,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) author: String,
    #[serde(default)]
    pub(crate) cover_url: String,
    pub(crate) added_at: i64,
    pub(crate) updated_at: i64,
}

pub(crate) struct LocalFavoritesStore {
    tree: Option<sled::Tree>,
    init_error: Option<String>,
}

impl LocalFavoritesStore {
    pub(crate) fn open() -> Self {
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

    pub(crate) fn tree(&self) -> Result<&sled::Tree, String> {
        self.tree.as_ref().ok_or_else(|| {
            self.init_error
                .clone()
                .unwrap_or_else(|| "local favorites store unavailable".into())
        })
    }
}

pub(crate) fn sanitize_path_component(s: &str) -> String {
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

pub(crate) fn resolve_read_cache_dir<R: tauri::Runtime>(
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

pub(crate) fn resolve_data_dir() -> Result<std::path::PathBuf, String> {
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
