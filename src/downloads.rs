//! Download destination rules.
//!
//! The file name a site suggests is never trusted as a path: it is
//! reduced to a single file name, path separators and `..` are removed,
//! and the destination must stay inside the chosen download directory.
//! Progress is tracked as received / total bytes when the site reports
//! a total; otherwise progress is indeterminate.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_DOWNLOAD_HISTORY: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    Finished,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub file_name: String,
    pub path: PathBuf,
    pub status: DownloadStatus,
    /// Unix milliseconds when the download finished or failed.
    pub finished_at: u64,
}

impl DownloadRecord {
    pub fn finished(file_name: &str, path: &Path) -> Self {
        Self {
            file_name: file_name.to_owned(),
            path: path.to_owned(),
            status: DownloadStatus::Finished,
            finished_at: now_millis(),
        }
    }

    pub fn failed(file_name: &str, path: &Path, reason: &str) -> Self {
        Self {
            file_name: file_name.to_owned(),
            path: path.to_owned(),
            status: DownloadStatus::Failed(reason.chars().take(200).collect()),
            finished_at: now_millis(),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.status == DownloadStatus::Finished
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// In-memory download history, newest first, capped so a long
/// session cannot grow it without bound. This is the list the
/// Downloads dialog shows; finished downloads stay visible there
/// until the user clears them or the app exits.
#[derive(Debug, Default, Clone)]
pub struct DownloadHistory {
    records: Vec<DownloadRecord>,
}

impl DownloadHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, record: DownloadRecord) {
        self.records.insert(0, record);
        self.records.truncate(MAX_DOWNLOAD_HISTORY);
    }

    pub fn records(&self) -> &[DownloadRecord] {
        &self.records
    }

    pub fn latest_finished(&self) -> Option<&DownloadRecord> {
        self.records.iter().find(|record| record.is_finished())
    }

    pub fn clear(&mut self) {
        self.records.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadPlan {
    pub file_name: String,
    pub destination: PathBuf,
}

/// Reduce a suggested file name to a safe single file name.
pub fn safe_file_name(suggested: &str) -> String {
    let base = suggested
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(suggested)
        .trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !matches!(c, '\0' | '/' | '\\'))
        .collect();
    let cleaned = cleaned.trim_matches('.');
    if cleaned.is_empty() {
        "download".to_owned()
    } else {
        cleaned.chars().take(200).collect()
    }
}

/// Resolve a destination inside `download_dir`. Returns an error when
/// the result would escape the directory.
pub fn plan_download(download_dir: &Path, suggested: &str) -> Result<DownloadPlan, String> {
    if !download_dir.is_absolute() {
        return Err("download folder must be an absolute path".to_owned());
    }
    let file_name = safe_file_name(suggested);
    let destination = download_dir.join(&file_name);
    if destination.parent() != Some(download_dir) {
        return Err("download file name would escape the download folder".to_owned());
    }
    Ok(DownloadPlan {
        file_name,
        destination,
    })
}

/// `file://` URI for a local path, with spaces and other
/// non-URI characters percent-encoded. `/` separators are kept.
pub fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for byte in path.to_string_lossy().as_bytes() {
        let byte = *byte;
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// Progress fraction 0.0..=1.0 when the total is known, else `None`.
pub fn progress_fraction(received: u64, total: Option<u64>) -> Option<f64> {
    let total = total?;
    if total == 0 {
        return Some(1.0);
    }
    Some((received as f64 / total as f64).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_names_cannot_escape_the_folder() {
        let dir = Path::new("/home/user/Downloads");
        assert_eq!(
            plan_download(dir, "../../etc/passwd").unwrap().file_name,
            "passwd"
        );
        assert_eq!(
            plan_download(dir, "report.pdf").unwrap().destination,
            PathBuf::from("/home/user/Downloads/report.pdf")
        );
        assert_eq!(plan_download(dir, "").unwrap().file_name, "download");
        assert!(plan_download(Path::new("relative"), "a.txt").is_err());
    }

    #[test]
    fn download_progress_is_a_fraction_or_unknown() {
        assert_eq!(progress_fraction(50, Some(100)), Some(0.5));
        assert_eq!(progress_fraction(200, Some(100)), Some(1.0));
        assert_eq!(progress_fraction(10, None), None);
    }

    #[test]
    fn file_uri_percent_encodes_spaces() {
        assert_eq!(
            file_uri(Path::new("/home/user/My File.pdf")),
            "file:///home/user/My%20File.pdf"
        );
        assert_eq!(
            file_uri(Path::new("/tmp/report-1.txt")),
            "file:///tmp/report-1.txt"
        );
    }

    #[test]
    fn download_history_is_capped_newest_first() {
        let mut history = DownloadHistory::new();
        for index in 0..(MAX_DOWNLOAD_HISTORY + 5) {
            history.push(DownloadRecord::finished(
                &format!("file-{index}.txt"),
                Path::new(&format!("/tmp/file-{index}.txt")),
            ));
        }
        assert_eq!(history.records().len(), MAX_DOWNLOAD_HISTORY);
        assert_eq!(history.records()[0].file_name, "file-24.txt");
        assert!(history.latest_finished().is_some());
        history.push(DownloadRecord::failed(
            "broken.bin",
            Path::new("/tmp/broken.bin"),
            "network error",
        ));
        assert_eq!(history.records()[0].file_name, "broken.bin");
        assert!(!history.records()[0].is_finished());
        history.clear();
        assert!(history.records().is_empty());
    }
}
