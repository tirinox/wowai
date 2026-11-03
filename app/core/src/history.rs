//! Q/A history as JSONL in the app data dir. Append-only, no DB.

use crate::protocol::Channel;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// UTC, `2026-11-03T14:02:05Z`. The UI converts to local time.
    pub ts: String,
    pub character: String,
    pub channel: Channel,
    pub question: String,
    pub answer: String,
    pub model: String,
    pub latency_ms: u64,
}

pub fn now_ts() -> String {
    format_ts(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
}

/// Unix seconds → RFC 3339 UTC (Hinnant's civil_from_days), to avoid a time crate.
pub fn format_ts(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

// ponytail: file grows forever and read_all loads it whole; fine for chat-rate writes,
// rotate/trim if it ever hits megabytes.
pub fn append(path: &Path, e: &Entry) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(e).map_err(io::Error::other)?;
    writeln!(f, "{line}")
}

/// Oldest first. Missing file → empty; corrupt lines are skipped.
pub fn read_all(path: &Path) -> Vec<Entry> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn clear(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps() {
        assert_eq!(format_ts(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_ts(1_793_714_525), "2026-11-03T14:02:05Z");
        assert_eq!(format_ts(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(format_ts(951_868_800), "2000-03-01T00:00:00Z");
        assert_eq!(now_ts().len(), 20);
    }

    #[test]
    fn jsonl_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/history.jsonl");
        assert!(read_all(&p).is_empty());
        let e = Entry {
            ts: now_ts(),
            character: "Tirinox".into(),
            channel: Channel::Party,
            question: "тактика Attumen\nв Каражане".into(),
            answer: "Танк держит Мидниайт".into(),
            model: "sonnet-5.5".into(),
            latency_ms: 2400,
        };
        append(&p, &e).unwrap();
        fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"{broken\n\n").unwrap();
        append(&p, &Entry { channel: Channel::Quiet, ..e.clone() }).unwrap();
        let all = read_all(&p);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], e);
        assert_eq!(all[1].channel, Channel::Quiet);
        clear(&p).unwrap();
        assert!(read_all(&p).is_empty());
        clear(&p).unwrap();
    }
}
