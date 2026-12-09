use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 1_048_576; // 1 MB rotation threshold

static LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub fn log_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|d| d.join("fold-launcher"))
}

pub fn log_file() -> Option<PathBuf> {
    log_dir().map(|d| d.join("tfx-launcher.log"))
}

fn format_timestamp() -> String {
    // Format UTC-like epoch + readable seconds without extra crates; Windows local time via chrono-free math
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Apply +08:00 offset for readable CN local logs if TZ isn't parsed, or pure ISO UTC
    let local = secs + 8 * 3600;
    let days = (local / 86400) as i64;
    let rem = local % 86400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

pub fn write_to_path(path: &PathBuf, level: &str, scope: &str, message: &str) {
    let lock = LOG_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = match lock.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= MAX_LOG_BYTES {
            let prev = path.with_extension("log.prev");
            let _ = fs::remove_file(&prev);
            let _ = fs::rename(path, &prev);
        }
    }
    let clean = message.replace('\r', " ").replace('\n', " ");
    let line = format!("[{}] [{}] [{}] {}", format_timestamp(), level, scope, clean);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn info(scope: &str, message: &str) {
    if let Some(path) = log_file() {
        write_to_path(&path, "INFO", scope, message);
    }
}

pub fn warn(scope: &str, message: &str) {
    if let Some(path) = log_file() {
        write_to_path(&path, "WARN", scope, message);
    }
}

pub fn error(scope: &str, message: &str) {
    if let Some(path) = log_file() {
        write_to_path(&path, "ERROR", scope, message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logger_writes_formatted_lines_to_file() {
        let tmp = std::env::temp_dir().join(format!(
            "tfx-log-test-{}.log",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        write_to_path(&tmp, "INFO", "boot", "TFX Launcher started");
        write_to_path(&tmp, "ERROR", "launch", "sample\nmultiline");
        let body = fs::read_to_string(&tmp).expect("log file should exist");
        let _ = fs::remove_file(&tmp);
        assert!(body.contains("[INFO] [boot] TFX Launcher started"));
        assert!(body.contains("[ERROR] [launch] sample multiline"));
    }
}
