use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

static LOG_WRITER: OnceLock<Mutex<LogWriter>> = OnceLock::new();
static LOG_LINE_COUNT: AtomicUsize = AtomicUsize::new(0);
static LOG_LEVEL: OnceLock<LogLevel> = OnceLock::new();

const LOG_ROTATE_MAX_BYTES: u64 = 10 * 1024 * 1024;
const LOG_ROTATE_FILES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

struct LogWriter {
    path: std::path::PathBuf,
    writer: std::io::BufWriter<std::fs::File>,
    rotate_enabled: bool,
}

macro_rules! logl {
    () => {
        $crate::logging::log_line($crate::logging::LogLevel::Info, file!(), line!(), format_args!(""));
    };
    ($($arg:tt)+) => {
        $crate::logging::log_line($crate::logging::LogLevel::Info, file!(), line!(), format_args!($($arg)+));
    };
}

macro_rules! logd {
    () => {
        $crate::logging::log_line($crate::logging::LogLevel::Debug, file!(), line!(), format_args!(""));
    };
    ($($arg:tt)+) => {
        $crate::logging::log_line($crate::logging::LogLevel::Debug, file!(), line!(), format_args!($($arg)+));
    };
}

fn log_file_path() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("JM_LOG_DIR") {
        return std::path::PathBuf::from(dir).join("jm.log");
    }

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()));

    exe_dir
        .unwrap_or_else(|| {
            std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
        })
        .join("jmcomic-logs")
        .join("jm.log")
}

fn parse_log_level(raw: &str) -> Option<LogLevel> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "debug" => Some(LogLevel::Debug),
        "info" => Some(LogLevel::Info),
        "warn" | "warning" => Some(LogLevel::Warn),
        "error" => Some(LogLevel::Error),
        _ => None,
    }
}

fn current_log_level() -> LogLevel {
    *LOG_LEVEL.get_or_init(|| {
        if let Ok(v) = std::env::var("JM_LOG_LEVEL") {
            if let Some(lv) = parse_log_level(&v) {
                return lv;
            }
        }
        if cfg!(debug_assertions) {
            LogLevel::Debug
        } else {
            LogLevel::Info
        }
    })
}

fn log_rotated_path(base: &std::path::Path, idx: usize) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{}.{}", base.to_string_lossy(), idx))
}

fn rotate_log_files(base: &std::path::Path) -> std::io::Result<()> {
    for idx in (1..LOG_ROTATE_FILES).rev() {
        let src = if idx == 1 {
            base.to_path_buf()
        } else {
            log_rotated_path(base, idx - 1)
        };
        if !src.exists() {
            continue;
        }
        let dst = log_rotated_path(base, idx);
        let _ = std::fs::remove_file(&dst);
        std::fs::rename(&src, &dst)?;
    }
    Ok(())
}

fn maybe_rotate_log_writer(log: &mut LogWriter) -> std::io::Result<()> {
    if !log.rotate_enabled {
        return Ok(());
    }
    let size = log.writer.get_ref().metadata()?.len();
    if size < LOG_ROTATE_MAX_BYTES {
        return Ok(());
    }

    log.writer.flush()?;
    rotate_log_files(&log.path)?;

    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log.path)?;
    log.writer = std::io::BufWriter::new(file);
    Ok(())
}

fn get_log_writer() -> Option<&'static Mutex<LogWriter>> {
    LOG_WRITER.get_or_init(|| {
        let primary = log_file_path();

        let try_open =
            |path: &std::path::Path| -> std::io::Result<std::io::BufWriter<std::fs::File>> {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)?;
                Ok(std::io::BufWriter::new(file))
            };

        let opened = try_open(&primary)
            .map(|w| (primary.clone(), w))
            .or_else(|_| {
                let fallback = std::env::temp_dir().join("jmcomic-logs").join("jm.log");
                try_open(&fallback).map(|w| (fallback, w))
            });

        Mutex::new(opened.map_or_else(
            |_| {
                // Last resort: /dev/null style sink, so logging doesn't panic.
                let file = if cfg!(windows) {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open("NUL")
                        .unwrap_or_else(|_| {
                            std::fs::File::create(std::env::temp_dir().join("jm.log")).unwrap()
                        })
                } else {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open("/dev/null")
                        .unwrap_or_else(|_| {
                            std::fs::File::create(std::env::temp_dir().join("jm.log")).unwrap()
                        })
                };
                LogWriter {
                    path: std::path::PathBuf::new(),
                    writer: std::io::BufWriter::new(file),
                    rotate_enabled: false,
                }
            },
            |(path, w)| LogWriter {
                path,
                writer: w,
                rotate_enabled: true,
            },
        ))
    });
    Some(LOG_WRITER.get().expect("just initialized"))
}

pub(crate) fn log_line(level: LogLevel, file: &str, line: u32, msg: std::fmt::Arguments<'_>) {
    if level < current_log_level() {
        return;
    }

    if cfg!(debug_assertions) || std::env::var("JM_LOG_STDERR").ok().as_deref() == Some("1") {
        eprintln!("{} {file}:{line} {msg}", level.as_str());
    }

    if cfg!(debug_assertions) {
        return;
    }

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    if let Some(m) = get_log_writer() {
        if let Ok(mut log) = m.lock() {
            let _ = writeln!(
                log.writer,
                "{now_ms} {} {file}:{line} {msg}",
                level.as_str()
            );
            // Reduce overhead: flush every 50 lines.
            let n = LOG_LINE_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(50) {
                let _ = log.writer.flush();
                let _ = maybe_rotate_log_writer(&mut log);
            }
        }
    }
}
