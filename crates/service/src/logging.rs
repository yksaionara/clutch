//! Minimal file logger. Buffered, size-capped (rotates at 2 MB, keeps one old file).
//! In Competitive Performance Mode only warnings and errors are written.

use parking_lot::Mutex;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

pub static QUIET: AtomicBool = AtomicBool::new(false);

struct FileLogger {
    path: PathBuf,
    file: Mutex<Option<std::io::BufWriter<std::fs::File>>>,
}

impl log::Log for FileLogger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        let max = if QUIET.load(Ordering::Relaxed) { log::Level::Warn } else { log::Level::Info };
        m.level() <= max && (m.target().starts_with("clutch") || m.level() <= log::Level::Warn)
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let mut g = self.file.lock();
        if g.is_none() {
            if let Ok(meta) = std::fs::metadata(&self.path) {
                if meta.len() > 2 * 1024 * 1024 {
                    let _ = std::fs::rename(&self.path, self.path.with_extension("old.log"));
                }
            }
            *g = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).ok().map(std::io::BufWriter::new);
        }
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{} {:<5} {}", crate::util::local_time_string(), r.level(), r.args());
            let _ = f.flush();
        }
    }

    fn flush(&self) {
        if let Some(f) = self.file.lock().as_mut() {
            let _ = f.flush();
        }
    }
}

pub fn init(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let logger = Box::new(FileLogger { path: dir.join("clutch.log"), file: Mutex::new(None) });
    if log::set_boxed_logger(logger).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

pub fn flush() {
    log::logger().flush();
}
