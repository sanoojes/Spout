use chrono::{Local, Timelike};
use regex::Regex;
use serde::Serialize;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use tauri::ipc::Channel;

const MAX_LOG_ENTRIES: usize = 1000;

static HOME_DIR: LazyLock<Option<String>> = LazyLock::new(|| {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| s.len() > 1)
});

static BEARER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(Bearer\s+)[A-Za-z0-9._~+/=-]+").expect("valid regex"));
static COOKIE_HDR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(FedAuth|rtFa|SPOIDCRL|Cookie|Set-Cookie|Authorization)\s*[:=]\s*(?:Bearer\s+)?[^\r\n\s;"']+"#)
        .expect("valid regex")
});
static QUERY_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(tempauth|access_token|driveAccessToken(?:V21)?|driveAccessCode(?:V21)?|sig|P1|P2|P3|P4)=[^\s&"']+"#)
        .expect("valid regex")
});
static ENCODED_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(tempauth|access_token|sig|P1|P2|P3|P4)%3D(?:[^\s&"'%]|%[0-9a-f]{2})+?"#)
        .expect("valid regex")
});
static JWT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:v\d+\.)?eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]*)?")
        .expect("valid regex")
});
static EMAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b").expect("valid regex")
});
static TENANT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(https?(?::\/\/|%3a%2f%2f))[a-z0-9-]+(-my)?(\.sharepoint\.com\b)")
        .expect("valid regex")
});

fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

fn replace_if_present<'a>(
    cur: Cow<'a, str>,
    predicate: impl FnOnce(&str) -> bool,
    re: &Regex,
    replacement: &str,
) -> Cow<'a, str> {
    if !predicate(&cur) {
        return cur;
    }
    match re.replace_all(&cur, replacement) {
        Cow::Borrowed(_) => cur,
        Cow::Owned(next) => Cow::Owned(next),
    }
}

fn sanitize_cow(raw: &str) -> Cow<'_, str> {
    let mut cur = Cow::Borrowed(raw);
    cur = replace_if_present(
        cur,
        |s| s.contains([':', '=']),
        &COOKIE_HDR_RE,
        "${1}=[REDACTED]",
    );
    cur = replace_if_present(
        cur,
        |s| contains_ascii_ci(s, b"bearer"),
        &BEARER_RE,
        "${1}[REDACTED]",
    );
    cur = replace_if_present(
        cur,
        |s| s.contains('='),
        &QUERY_SECRET_RE,
        "${1}=[REDACTED]",
    );
    cur = replace_if_present(
        cur,
        |s| contains_ascii_ci(s, b"%3d"),
        &ENCODED_SECRET_RE,
        "${1}%3D[REDACTED]",
    );
    cur = replace_if_present(cur, |s| s.contains("eyJ"), &JWT_RE, "[REDACTED_TOKEN]");
    cur = replace_if_present(cur, |s| s.contains('@'), &EMAIL_RE, "[REDACTED_EMAIL]");
    cur = replace_if_present(
        cur,
        |s| contains_ascii_ci(s, b".sharepoint.com"),
        &TENANT_RE,
        "${1}[tenant]${2}${3}",
    );

    if let Some(home) = HOME_DIR.as_deref()
        && cur.contains(home)
    {
        cur = Cow::Owned(cur.replace(home, "~"));
    }

    cur
}

fn sanitize_owned(raw: String) -> String {
    match sanitize_cow(&raw) {
        Cow::Borrowed(_) => raw,
        Cow::Owned(sanitized) => sanitized,
    }
}

fn open_log_file(dir: &Path, rotate: bool) -> Result<BufWriter<File>, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let log_path = dir.join("spout.log");
    if rotate {
        let old_path = dir.join("spout_old.log");
        let _ = fs::remove_file(&old_path);
        let _ = fs::rename(&log_path, &old_path);
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| e.to_string())?;
    Ok(BufWriter::new(file))
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub timestamp: String,
    pub level: Cow<'static, str>,
    pub message: String,
}

#[derive(Default)]
struct LoggerInner {
    enabled: bool,
    logs_dir: Option<PathBuf>,
    file: Option<BufWriter<File>>,
    entries: VecDeque<LogEntry>,
    subscribers: Vec<Channel<LogEntry>>,
}

#[derive(Clone, Default)]
pub struct AppLogger {
    inner: Arc<Mutex<LoggerInner>>,
}

impl AppLogger {
    pub fn set_logs_dir(&self, dir: PathBuf) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.logs_dir = Some(dir);
        }
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let mut guard = self.inner.lock().map_err(|e| e.to_string())?;
        if guard.enabled == enabled {
            return Ok(());
        }
        guard.enabled = enabled;
        if enabled {
            if let Some(dir) = guard.logs_dir.as_deref() {
                guard.file = Some(open_log_file(dir, true)?);
            }
        } else if let Some(mut f) = guard.file.take() {
            let _ = f.flush();
        }
        Ok(())
    }

    fn push_entry(&self, level: Cow<'static, str>, raw: String) {
        let now = Local::now();
        let entry = LogEntry {
            timestamp: format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second()),
            level,
            message: sanitize_owned(raw),
        };

        if let Ok(mut guard) = self.inner.lock() {
            if guard.enabled
                && let Some(file) = guard.file.as_mut()
            {
                let _ = writeln!(
                    file,
                    "[{}] [{}] {}",
                    entry.timestamp, entry.level, entry.message
                );
                // Flush the single buffered write immediately so crash/ffmpeg logs survive sudden exits.
                let _ = file.flush();
            }

            guard
                .subscribers
                .retain(|ch| ch.send(entry.clone()).is_ok());

            if guard.entries.len() >= MAX_LOG_ENTRIES {
                guard.entries.pop_front();
            }
            guard.entries.push_back(entry);
        }
    }

    pub fn info(&self, message: impl Into<String>) {
        self.push_entry(Cow::Borrowed("INFO"), message.into());
    }

    pub fn warn(&self, message: impl Into<String>) {
        self.push_entry(Cow::Borrowed("WARN"), message.into());
    }

    pub fn error(&self, message: impl Into<String>) {
        self.push_entry(Cow::Borrowed("ERROR"), message.into());
    }

    pub fn subscribe(&self, channel: Channel<LogEntry>) -> Vec<LogEntry> {
        if let Ok(mut guard) = self.inner.lock() {
            let snapshot: Vec<LogEntry> = guard.entries.iter().cloned().collect();
            guard.subscribers.push(channel);
            snapshot
        } else {
            Vec::new()
        }
    }

    pub fn clear_all(&self) -> Result<(), String> {
        let mut guard = self.inner.lock().map_err(|e| e.to_string())?;
        guard.entries.clear();
        if let Some(mut f) = guard.file.take() {
            let _ = f.flush();
        }
        if let Some(dir) = guard.logs_dir.as_deref() {
            for name in ["spout.log", "spout_old.log"] {
                match fs::remove_file(dir.join(name)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            if guard.enabled {
                guard.file = Some(open_log_file(dir, false)?);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_cow_should_redact_tokens_cookies_emails_and_tenant() {
        let raw = "GET https://contoso.sharepoint.com/sites/vid?tempauth=v1.eyJhbGciOiJub25lIn0.eyJhdWQiOiIxIn0.sig123&docid=https%3A%2F%2Fcontoso.sharepoint.com%3Ftempauth%3Dabc123%26version%3DPublished FedAuth=secretCookie; Authorization: Bearer mySecretToken user@example.com";
        let sanitized = sanitize_cow(raw);

        assert!(!sanitized.contains("contoso.sharepoint.com"));
        assert!(!sanitized.contains("v1.eyJ"));
        assert!(!sanitized.contains("secretCookie"));
        assert!(!sanitized.contains("mySecretToken"));
        assert!(!sanitized.contains("user@example.com"));
        assert!(sanitized.contains("https://[tenant].sharepoint.com"));
        assert!(sanitized.contains("tempauth=[REDACTED]"));
        assert!(sanitized.contains("FedAuth=[REDACTED]"));
        assert!(sanitized.contains("Authorization=[REDACTED]"));
        assert!(sanitized.contains("[REDACTED_EMAIL]"));
    }

    #[test]
    fn sanitize_owned_should_preserve_clean_messages_unchanged() {
        let raw = "[ffmpeg:12] 45% · 12.4 MB/s · muxing audio and video";
        assert_eq!(sanitize_owned(raw.to_string()), raw);
    }

    #[test]
    fn logger_rotates_caps_entries_and_clears_files() {
        let dir = std::env::temp_dir().join(format!("spout_log_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let logger = AppLogger::default();
        logger.set_logs_dir(dir.clone());
        logger.set_enabled(true).expect("enable logger");
        logger.info("first run");
        logger.set_enabled(false).expect("disable logger");

        logger.set_enabled(true).expect("re-enable with rotation");
        logger.warn("second run");

        assert!(dir.join("spout_old.log").exists());
        assert!(dir.join("spout.log").exists());
        assert!(
            fs::read_to_string(dir.join("spout_old.log"))
                .expect("read old log")
                .contains("first run")
        );
        assert!(
            fs::read_to_string(dir.join("spout.log"))
                .expect("read current log")
                .contains("second run")
        );

        for i in 0..MAX_LOG_ENTRIES + 5 {
            logger.error(format!("err {i}"));
        }
        assert_eq!(
            logger.inner.lock().expect("lock").entries.len(),
            MAX_LOG_ENTRIES
        );

        logger.clear_all().expect("clear logs");
        assert!(logger.inner.lock().expect("lock").entries.is_empty());
        assert!(!dir.join("spout_old.log").exists());
        assert!(dir.join("spout.log").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
