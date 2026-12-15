use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(crate) struct CancelRegistry {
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

    pub(crate) fn token_for(&self, key: &str) -> Arc<AtomicBool> {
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

    pub(crate) fn cancel(&self, key: &str) {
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

#[tauri::command]
pub(crate) async fn api_read_cancel(
    read_key: String,
    registry: tauri::State<'_, CancelRegistry>,
) -> Result<(), String> {
    logl!("[tauri][cancel] read_key={:?} set=true", read_key);
    registry.cancel(&read_key);
    Ok(())
}
