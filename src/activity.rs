//! Recent activity: the status messages the app has shown, with
//! important ones kept instead of disappearing.
//!
//! The floating status pill used to hide every message after four
//! seconds, so a download that finished while the user looked away
//! left no trace. Important messages (download finished/failed,
//! broadcast results, errors) now stay on the pill until the user
//! closes it, and every message is kept in this capped history,
//! which the sidebar "Recent activity" dialog shows.

pub const MAX_STATUS_HISTORY: usize = 20;

/// A status message is important when it reports an outcome the
/// user should not miss: a finished or failed download, a
/// broadcast result, or any failure.
pub fn is_important_status(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("download finished")
        || lower.contains("download failed")
        || lower.contains("broadcast:")
        || lower.contains("could not")
        || lower.contains("failed")
        || lower.contains("error")
}

/// Capped, newest-first status history.
#[derive(Debug, Default, Clone)]
pub struct StatusHistory {
    entries: Vec<String>,
}

impl StatusHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, text: &str) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        if self.entries.first().is_some_and(|first| first == &text) {
            return;
        }
        self.entries.insert(0, text);
        self.entries.truncate(MAX_STATUS_HISTORY);
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn last_important(&self) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| is_important_status(entry))
            .map(String::as_str)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn important_statuses_are_the_ones_with_outcomes() {
        assert!(is_important_status("Download finished: report.pdf"));
        assert!(is_important_status("Download failed: network error"));
        assert!(is_important_status(
            "Broadcast: 2 opened, 0 failed, 2 total."
        ));
        assert!(is_important_status("Could not save proxy: bad port"));
        assert!(!is_important_status("Muse 1 · Loading…"));
        assert!(!is_important_status("Muse 1 · Page loaded"));
        assert!(!is_important_status("Muse 1 · isolated profile"));
    }

    #[test]
    fn status_history_is_capped_and_dedupes_repeats() {
        let mut history = StatusHistory::new();
        for index in 0..(MAX_STATUS_HISTORY + 3) {
            history.push(&format!("message {index}"));
        }
        assert_eq!(history.entries().len(), MAX_STATUS_HISTORY);
        assert_eq!(history.entries()[0], "message 22");
        history.push("Download finished: a.pdf");
        assert_eq!(history.last_important(), Some("Download finished: a.pdf"));
        history.push("Download finished: a.pdf");
        assert_eq!(history.entries().len(), MAX_STATUS_HISTORY);
        history.push("");
        assert_eq!(history.entries().len(), MAX_STATUS_HISTORY);
        history.clear();
        assert!(history.entries().is_empty());
        assert_eq!(history.last_important(), None);
    }
}
