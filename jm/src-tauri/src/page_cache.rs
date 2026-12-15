use image::ImageFormat;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const EXTENSIONS: [&str; 4] = ["png", "jpg", "webp", "bin"];
// Serialize validation/replacement for a page shared by the reader and a cache job.
// Never hold a lock over the network or while descrambling.
static LOCKS: [Mutex<()>; 32] = [const { Mutex::new(()) }; 32];

#[derive(Clone)]
pub(super) struct PageCache {
    path: PathBuf,
    lock: &'static Mutex<()>,
}

pub(super) fn validate(bytes: &[u8]) -> Result<ImageFormat, String> {
    let format = image::guess_format(bytes).map_err(|e| format!("invalid image format: {e}"))?;
    image::load_from_memory_with_format(bytes, format)
        .map_err(|e| format!("decode image failed: {e}"))?;
    Ok(format)
}

fn extension(format: ImageFormat) -> Result<&'static str, String> {
    match format {
        ImageFormat::Jpeg => Ok("jpg"),
        ImageFormat::Png => Ok("png"),
        ImageFormat::WebP => Ok("webp"),
        _ => Err("unsupported image format".into()),
    }
}

impl PageCache {
    pub(super) fn new(dir: &Path, url: &str, num: i64) -> Self {
        let key = super::md5_hex(&format!("{url}|{num}"));
        let bucket = usize::from_str_radix(&key[..2], 16).unwrap_or(0) % LOCKS.len();
        Self {
            path: dir.join(key),
            lock: &LOCKS[bucket],
        }
    }

    pub(super) fn lookup(&self) -> Result<Option<PathBuf>, String> {
        let _guard = self.lock.lock().map_err(|e| e.to_string())?;
        for ext in EXTENSIONS {
            let path = self.path.with_extension(ext);
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("read cached image failed: {e}")),
            };
            match validate(&bytes) {
                Ok(format) => {
                    // Older builds wrote unshuffled WebP pages as .bin.
                    let dest = self.path.with_extension(extension(format)?);
                    if path != dest {
                        std::fs::rename(&path, &dest)
                            .map_err(|e| format!("rename cached image failed: {e}"))?;
                    }
                    return Ok(Some(dest));
                }
                Err(_) => {
                    std::fs::remove_file(&path)
                        .map_err(|e| format!("remove bad image failed: {e}"))?;
                }
            }
        }
        Ok(None)
    }

    pub(super) fn process(
        &self,
        bytes: &[u8],
        num: i64,
        cancel: Option<&AtomicBool>,
    ) -> Result<PathBuf, String> {
        let (out, format) = super::descramble_image_bytes_with_cancel(bytes, num, cancel)?;
        let dest = self.path.with_extension(extension(format)?);
        let dir = dest.parent().ok_or("missing image directory")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("mkdir failed: {e}"))?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)
            .map_err(|e| format!("create cache file failed: {e}"))?;
        tmp.write_all(&out)
            .map_err(|e| format!("write file failed: {e}"))?;
        let _guard = self.lock.lock().map_err(|e| e.to_string())?;
        if cancel.is_some_and(|t| t.load(Ordering::Relaxed)) {
            return Err("cancelled".into());
        }
        tmp.persist(&dest)
            .map_err(|e| format!("commit cache image failed: {e}"))?;
        // A forced refresh can return a different format. Keep the old copy until commit.
        for ext in EXTENSIONS {
            let other = self.path.with_extension(ext);
            if other != dest {
                let _ = std::fs::remove_file(other);
            }
        }
        Ok(dest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn image_bytes(format: ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::new_rgb8(12, 18)
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    #[test]
    fn damaged_pages_are_evicted_individually_and_bad_responses_never_persist() {
        let dir = tempfile::tempdir().unwrap();
        let first = PageCache::new(dir.path(), "1.jpg", 1);
        let second = PageCache::new(dir.path(), "2.jpg", 10);
        let sibling = second
            .process(&image_bytes(ImageFormat::Png), 10, None)
            .unwrap();
        let bad = first.path.with_extension("jpg");
        std::fs::write(&bad, [0xff, 0xd8, 0xff]).unwrap();
        assert!(first.lookup().unwrap().is_none());
        assert!(!bad.exists());
        assert!(first.process(b"error", 1, None).is_err());
        assert!(first.lookup().unwrap().is_none());
        assert_eq!(
            first
                .process(&image_bytes(ImageFormat::Jpeg), 1, None)
                .unwrap(),
            bad
        );
        assert_eq!(first.lookup().unwrap(), Some(bad));
        assert_eq!(second.lookup().unwrap(), Some(sibling));
    }

    #[test]
    fn legacy_webp_is_reused_and_only_replaced_after_successful_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let page = PageCache::new(dir.path(), "1.webp", 1);
        let old = page.path.with_extension("bin");
        let bytes = image_bytes(ImageFormat::WebP);
        std::fs::write(&old, &bytes).unwrap();
        let webp = page.path.with_extension("webp");
        assert_eq!(page.lookup().unwrap().as_ref(), Some(&webp));
        assert!(!old.exists());
        assert!(page.process(b"", 1, None).is_err());
        assert_eq!(std::fs::read(&webp).unwrap(), bytes);
        let png = image_bytes(ImageFormat::Png);
        assert!(page.process(&png, 1, Some(&AtomicBool::new(true))).is_err());
        assert!(webp.exists());
        let new = page.process(&png, 1, None).unwrap();
        assert!(!webp.exists());
        assert_eq!(page.lookup().unwrap(), Some(new));
        assert_eq!(page.process(&bytes, 1, None).unwrap(), webp);
    }
}
