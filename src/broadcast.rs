//! Prompt broadcast planning: which accounts, in what order, with what
//! limits. This module never touches the network or a WebView.
//!
//! Sending is manual by design: after the user confirms the broadcast,
//! the app opens each target account in turn (at most
//! `MAX_BROADCAST_CONCURRENCY` accounts are prepared at once) and copies
//! the prompt to the clipboard, so the user pastes and sends it in the
//! page. A target is reported as `Opened` only when its account was
//! opened and the prompt was copied; it is never reported as sent,
//! because the app does not press send in the page.

use serde::{Deserialize, Serialize};

pub const MAX_BROADCAST_TARGETS: usize = 20;
pub const MAX_BROADCAST_CONCURRENCY: usize = 2;
pub const MAX_PROMPT_LEN: usize = 8000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BroadcastTargetStatus {
    Pending,
    Opened,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroadcastTarget {
    pub account_id: String,
    pub account_name: String,
    pub status: BroadcastTargetStatus,
}

#[derive(Debug, Clone)]
pub struct BroadcastPlan {
    pub prompt: String,
    pub targets: Vec<BroadcastTarget>,
    /// Reply summary per account, written by the user in the
    /// compare view after pasting the prompt. This is the only
    /// record of what each target actually answered: the app
    /// never reads page content itself.
    pub notes: std::collections::BTreeMap<String, String>,
}

/// One row of the side-by-side compare view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareRow {
    pub account_name: String,
    pub status: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BroadcastError {
    EmptyPrompt,
    PromptTooLong,
    NoTargets,
    TooManyTargets,
    DuplicateTarget(String),
}

impl std::fmt::Display for BroadcastError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyPrompt => write!(f, "prompt cannot be empty"),
            Self::PromptTooLong => {
                write!(f, "prompt is too long (max {MAX_PROMPT_LEN} characters)")
            }
            Self::NoTargets => write!(f, "choose at least one account"),
            Self::TooManyTargets => {
                write!(f, "too many targets (max {MAX_BROADCAST_TARGETS})")
            }
            Self::DuplicateTarget(id) => write!(f, "account {id} was selected twice"),
        }
    }
}

impl std::error::Error for BroadcastError {}

/// Validate a broadcast before any account is opened. Returns the plan
/// in the order the user selected the targets.
pub fn plan_broadcast(
    prompt: &str,
    targets: Vec<(String, String)>,
) -> Result<BroadcastPlan, BroadcastError> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err(BroadcastError::EmptyPrompt);
    }
    if prompt.chars().count() > MAX_PROMPT_LEN {
        return Err(BroadcastError::PromptTooLong);
    }
    if targets.is_empty() {
        return Err(BroadcastError::NoTargets);
    }
    if targets.len() > MAX_BROADCAST_TARGETS {
        return Err(BroadcastError::TooManyTargets);
    }
    let mut seen = std::collections::HashSet::new();
    for (id, _) in &targets {
        if !seen.insert(id.clone()) {
            return Err(BroadcastError::DuplicateTarget(id.clone()));
        }
    }
    Ok(BroadcastPlan {
        prompt: prompt.to_owned(),
        targets: targets
            .into_iter()
            .map(|(account_id, account_name)| BroadcastTarget {
                account_id,
                account_name,
                status: BroadcastTargetStatus::Pending,
            })
            .collect(),
        notes: std::collections::BTreeMap::new(),
    })
}

impl BroadcastPlan {
    /// Batches of at most `MAX_BROADCAST_CONCURRENCY` targets, in order.
    /// The UI prepares one batch at a time so two accounts are never
    /// opened in the same instant.
    pub fn batches(&self) -> Vec<&[BroadcastTarget]> {
        self.targets.chunks(MAX_BROADCAST_CONCURRENCY).collect()
    }

    pub fn mark_opened(&mut self, account_id: &str) {
        if let Some(target) = self
            .targets
            .iter_mut()
            .find(|target| target.account_id == account_id)
        {
            target.status = BroadcastTargetStatus::Opened;
        }
    }

    pub fn mark_failed(&mut self, account_id: &str, reason: &str) {
        if let Some(target) = self
            .targets
            .iter_mut()
            .find(|target| target.account_id == account_id)
        {
            target.status = BroadcastTargetStatus::Failed(reason.to_owned());
        }
    }

    pub fn summary(&self) -> String {
        let opened = self
            .targets
            .iter()
            .filter(|t| t.status == BroadcastTargetStatus::Opened)
            .count();
        let failed = self
            .targets
            .iter()
            .filter(|t| matches!(t.status, BroadcastTargetStatus::Failed(_)))
            .count();
        format!(
            "Broadcast: {opened} opened, {failed} failed, {} total.",
            self.targets.len()
        )
    }

    /// Store the user's reply summary for one target, bounded so
    /// a pasted reply cannot grow the plan without limit.
    pub fn set_note(&mut self, account_id: &str, note: &str) {
        let note = note.trim().chars().take(2000).collect::<String>();
        if note.is_empty() {
            self.notes.remove(account_id);
        } else {
            self.notes.insert(account_id.to_owned(), note);
        }
    }

    pub fn note(&self, account_id: &str) -> &str {
        self.notes.get(account_id).map(String::as_str).unwrap_or("")
    }

    /// Side-by-side compare rows, in target order: account, status
    /// and the user's reply note for that account.
    pub fn compare_rows(&self) -> Vec<CompareRow> {
        self.targets
            .iter()
            .map(|target| CompareRow {
                account_name: target.account_name.clone(),
                status: match &target.status {
                    BroadcastTargetStatus::Pending => "Pending".to_owned(),
                    BroadcastTargetStatus::Opened => {
                        "Opened — paste and send, then note the reply here".to_owned()
                    }
                    BroadcastTargetStatus::Failed(reason) => format!("Failed: {reason}"),
                },
                note: self.note(&target.account_id).to_owned(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_rejects_empty_prompt_no_targets_and_duplicates() {
        assert!(matches!(
            plan_broadcast("", vec![("a".into(), "A".into())]),
            Err(BroadcastError::EmptyPrompt)
        ));
        assert!(matches!(
            plan_broadcast("hi", vec![]),
            Err(BroadcastError::NoTargets)
        ));
        assert!(matches!(
            plan_broadcast(
                "hi",
                vec![("a".into(), "A".into()), ("a".into(), "A".into())]
            ),
            Err(BroadcastError::DuplicateTarget(_))
        ));
        let plan = plan_broadcast(
            "  hello  ",
            vec![
                ("a".into(), "A".into()),
                ("b".into(), "B".into()),
                ("c".into(), "C".into()),
            ],
        )
        .unwrap();
        assert_eq!(plan.prompt, "hello");
        assert_eq!(plan.batches().len(), 2);
        assert_eq!(plan.batches()[0].len(), 2);
        assert_eq!(plan.batches()[1].len(), 1);
    }

    #[test]
    fn plan_tracks_per_target_status() {
        let mut plan = plan_broadcast(
            "hi",
            vec![("a".into(), "A".into()), ("b".into(), "B".into())],
        )
        .unwrap();
        plan.mark_opened("a");
        plan.mark_failed("b", "account deleted");
        assert_eq!(plan.summary(), "Broadcast: 1 opened, 1 failed, 2 total.");
    }

    #[test]
    fn compare_rows_show_status_and_user_notes() {
        let mut plan = plan_broadcast(
            "hi",
            vec![("a".into(), "Muse".into()), ("b".into(), "Claude".into())],
        )
        .unwrap();
        plan.mark_opened("a");
        plan.mark_failed("b", "account deleted");
        plan.set_note("a", "Short answer, needs a follow-up.");
        plan.set_note("b", "  ");
        let rows = plan.compare_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].account_name, "Muse");
        assert!(rows[0].status.contains("Opened"));
        assert_eq!(rows[0].note, "Short answer, needs a follow-up.");
        assert!(rows[1].status.contains("account deleted"));
        assert_eq!(rows[1].note, "");
        assert_eq!(plan.note("missing"), "");
    }
}
