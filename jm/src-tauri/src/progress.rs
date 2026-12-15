use crate::storage::{
    export_read_progress_zip, import_read_progress_zip, read_progress_tree, resolve_data_dir,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadProgressEntry {
    aid: String,
    updated_at: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    pub(crate) chapter_id: Option<String>,
    #[serde(default)]
    chapter_sort: Option<String>,
    #[serde(default)]
    chapter_name: Option<String>,
    #[serde(default)]
    page_index: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExportResult {
    path: String,
}

#[tauri::command]
pub(crate) async fn api_read_progress_upsert(entry: ReadProgressEntry) -> Result<(), String> {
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
pub(crate) async fn api_read_progress_clear(aid: String) -> Result<(), String> {
    let tree = read_progress_tree()?;
    tree.remove(aid.as_bytes())
        .map_err(|e| format!("delete read progress failed: {e}"))?;
    let _ = tree.flush();
    Ok(())
}

#[tauri::command]
pub(crate) async fn api_read_progress_list() -> Result<Vec<ReadProgressEntry>, String> {
    let tree = read_progress_tree()?;
    let mut out = Vec::new();
    for item in tree.iter() {
        let (_, val) = item.map_err(|e| format!("sled iter failed: {e}"))?;
        if let Ok(entry) = serde_json::from_slice::<ReadProgressEntry>(&val) {
            out.push(entry);
        }
    }
    out.sort_by_key(|entry| std::cmp::Reverse(entry.updated_at));
    Ok(out)
}

#[tauri::command]
pub(crate) async fn api_read_progress_export(path: Option<String>) -> Result<ExportResult, String> {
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
pub(crate) async fn api_read_progress_import(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("导入路径不能为空".to_string());
    }
    let p = std::path::PathBuf::from(trimmed);
    import_read_progress_zip(&p)?;
    Ok(())
}
