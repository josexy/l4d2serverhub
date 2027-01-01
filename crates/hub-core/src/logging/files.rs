use super::LogState;
use crate::{
    LOG_FILE_NAME,
    errors::{AppError, AppResult},
};
use chrono::{NaiveDate, NaiveDateTime, Utc};
use log::{LevelFilter, Log, Metadata, Record};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        mpsc::{self, SyncSender},
    },
    thread::JoinHandle,
};

const LIMIT: u64 = 5 * 1024 * 1024;
const KEEP: usize = 5;
const STAMP: &str = "%Y-%m-%d_%H-%M-%S";
static FILES: Mutex<()> = Mutex::new(());
static SECRET: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)[0-9a-f]{32}").unwrap());

enum Message {
    Line(String),
    Flush(mpsc::Sender<()>),
    Stop,
}
struct Logger {
    state: Arc<LogState>,
    sender: SyncSender<Message>,
}
pub struct LogGuard {
    sender: SyncSender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        let _ = self.sender.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn error(e: impl ToString) -> AppError {
    AppError::LogOperationFailed(e.to_string())
}

pub fn install(dir: PathBuf, state: Arc<LogState>) -> AppResult<LogGuard> {
    let (sender, rx) = mpsc::sync_channel(1024);
    let thread = std::thread::Builder::new()
        .name("hub-log".into())
        .spawn(move || {
            while let Ok(message) = rx.recv() {
                match message {
                    Message::Line(line) => {
                        let _ = append(&dir, &line);
                    }
                    Message::Flush(done) => {
                        let _ = done.send(());
                    }
                    Message::Stop => break,
                }
            }
        })
        .map_err(error)?;
    let guard = LogGuard {
        sender: sender.clone(),
        thread: Some(thread),
    };
    log::set_boxed_logger(Box::new(Logger { state, sender })).map_err(error)?;
    log::set_max_level(LevelFilter::Trace);
    Ok(guard)
}

impl Log for Logger {
    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        // Never collect dependency logs, especially HTTP headers, keyring operations and SQL.
        let target = meta.target();
        (target == "hub_core" || target.starts_with("hub_core::"))
            && self.state.allows(meta.level())
    }
    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let mut line = format!(
            "[{}][{}][{}] {}",
            Utc::now().format("%F %T%.3f"),
            record.level(),
            record.target(),
            record.args()
        );
        line = SECRET
            .replace_all(&line, "[redacted]")
            .replace(['\r', '\n'], " ");
        line.truncate(line.floor_char_boundary(8192));
        line.push('\n');
        let _ = self.sender.try_send(Message::Line(line));
    }
    fn flush(&self) {
        let (done, wait) = mpsc::channel();
        if self.sender.send(Message::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }
}

fn is_archive(path: &Path) -> bool {
    let Some(name) = path
        .file_name()
        .and_then(|v| v.to_str())
        .and_then(|s| s.strip_prefix(LOG_FILE_NAME))
        .and_then(|s| s.strip_prefix('_'))
        .and_then(|s| {
            s.strip_suffix(".log")
                .or_else(|| s.strip_suffix(".log.bak"))
        })
    else {
        return false;
    };
    match name.len() {
        10 => NaiveDate::parse_from_str(name, "%Y-%m-%d").is_ok(),
        19 => NaiveDateTime::parse_from_str(name, STAMP).is_ok(),
        23 => NaiveDateTime::parse_from_str(name, "%Y-%m-%d_%H-%M-%S%.3f").is_ok(),
        _ => false,
    }
}
fn active(dir: &Path) -> PathBuf {
    dir.join(format!("{LOG_FILE_NAME}.log"))
}

fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut result = vec![];
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && is_archive(&entry.path()) {
            result.push(entry.path());
        }
    }
    Ok(result)
}

fn append(dir: &Path, line: &str) -> io::Result<()> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(dir)?;
    let path = active(dir);
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => return Err(io::Error::other("Invalid active log file")),
        Ok(meta) if meta.len() > 0 && meta.len().saturating_add(line.len() as u64) > LIMIT => {
            let mut now = Utc::now();
            let archived = loop {
                let path = dir.join(format!(
                    "{LOG_FILE_NAME}_{}.log",
                    now.format("%Y-%m-%d_%H-%M-%S%.3f")
                ));
                if !path.try_exists()? {
                    break path;
                }
                now += chrono::Duration::milliseconds(1);
            };
            fs::rename(&path, archived)?;
            let mut archives = files(dir)?;
            archives.sort();
            let excess = archives.len().saturating_sub(KEEP);
            for old in archives.into_iter().take(excess) {
                fs::remove_file(old)?;
            }
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

pub async fn clear_log_files_in_dir(dir: &Path) -> AppResult<u32> {
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || -> io::Result<u32> {
        log::logger().flush();
        let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&dir)?;
        let path = active(&dir);
        let mut count = 0;
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file()) {
            OpenOptions::new().write(true).truncate(true).open(path)?;
            count += 1;
        }
        for path in files(&dir)? {
            fs::remove_file(path)?;
            count += 1;
        }
        Ok(count)
    })
    .await
    .map_err(error)?
    .map_err(error)
}
