use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use tokio::sync::{Mutex, Semaphore};

static COVER_LOCKS: OnceLock<[Mutex<()>; 16]> = OnceLock::new();
static COVER_TASKS: Semaphore = Semaphore::const_new(4);

pub(crate) async fn load_cover(
    dir: &Path,
    url: &str,
    make_client: impl FnOnce() -> Result<reqwest::Client, String>,
) -> Result<PathBuf, String> {
    let hash = crate::api_protocol::md5_hex(url);
    let clean_url = url.split(['#', '?']).next().unwrap_or(url);
    let ext = Path::new(clean_url)
        .extension()
        .and_then(|value| value.to_str())
        .map(crate::storage::sanitize_path_component)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "jpg".to_string());
    let path = dir.join(format!("{hash}.{ext}"));

    let lock_index = usize::from_str_radix(&hash[..1], 16).unwrap_or(0);
    let _guard = COVER_LOCKS.get_or_init(|| std::array::from_fn(|_| Mutex::new(())))[lock_index]
        .lock()
        .await;
    let _permit = COVER_TASKS
        .acquire()
        .await
        .map_err(|_| "cover cache queue closed".to_string())?;

    std::fs::create_dir_all(dir).map_err(|error| format!("mkdir failed: {error}"))?;
    match std::fs::read(&path) {
        Ok(bytes) if image::load_from_memory(&bytes).is_ok() => return Ok(path),
        Ok(_) => match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(format!("remove invalid cover failed: {error}")),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(format!("read cover cache failed: {error}")),
    }

    let client = make_client()?;
    let mut last_error = String::new();
    for attempt in 0..3 {
        match download_cover(&client, url).await {
            Ok(bytes) => {
                let mut temp = tempfile::NamedTempFile::new_in(dir)
                    .map_err(|error| format!("create cover cache file failed: {error}"))?;
                temp.write_all(bytes.as_ref())
                    .map_err(|error| format!("write cover cache failed: {error}"))?;
                temp.persist(&path)
                    .map_err(|error| format!("replace cover cache failed: {error}"))?;
                return Ok(path);
            }
            Err(error) => last_error = error,
        }
        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
    Err(last_error)
}

async fn download_cover(client: &reqwest::Client, url: &str) -> Result<impl AsRef<[u8]>, String> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|error| format!("cover request failed: {error}"))?
        .error_for_status()
        .map_err(|error| format!("cover response failed: {error}"))?;
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("read cover response failed: {error}"))?;
    image::load_from_memory(&bytes).map_err(|error| format!("invalid cover image: {error}"))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Cursor};
    use std::net::TcpListener;

    #[test]
    fn cover_1496473_replaces_only_its_bad_cache_and_rejects_an_invalid_response() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/media/albums/1496473_3x4.jpg",
            listener.local_addr().unwrap()
        );
        let path = dir
            .path()
            .join(format!("{}.jpg", crate::api_protocol::md5_hex(&url)));
        let other_cover = dir.path().join("other.jpg");
        let mut jpeg = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(3, 4)
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let jpeg = jpeg.into_inner();
        std::fs::write(&path, &jpeg[..jpeg.len() / 2]).unwrap();
        std::fs::write(&other_cover, &jpeg).unwrap();

        let checked_path = path.clone();
        let response_image = jpeg.clone();
        let server = std::thread::spawn(move || {
            for body in [b"<html>CDN error</html>".as_slice(), &response_image] {
                let (mut connection, _) = listener.accept().unwrap();
                connection
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&mut connection);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with("GET /media/albums/1496473_3x4.jpg "));
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                assert!(!checked_path.exists());
                write!(connection, "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                connection.write_all(body).unwrap();
            }
        });

        tauri::async_runtime::block_on(async {
            let client = || {
                reqwest::Client::builder()
                    .no_proxy()
                    .build()
                    .map_err(|error| error.to_string())
            };
            assert_eq!(load_cover(dir.path(), &url, client).await.unwrap(), path);
            assert_eq!(std::fs::read(&path).unwrap(), jpeg);
            assert_eq!(std::fs::read(other_cover).unwrap(), jpeg);
            assert_eq!(
                load_cover(dir.path(), &url, || panic!(
                    "valid covers should not be downloaded again"
                ))
                .await
                .unwrap(),
                path
            );
        });
        server.join().unwrap();
    }
}
