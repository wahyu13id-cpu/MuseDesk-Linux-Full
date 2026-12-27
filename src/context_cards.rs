//! Context cards: short reusable text the user can inject by hand.
//!
//! A card is never sent automatically. Injecting a card means the user
//! confirms a dialog first, then the card text is copied to the clipboard
//! and its account is opened, so the user pastes and sends it in the page
//! themselves. No hidden send, no DOM automation.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const MAX_CARD_TITLE_LEN: usize = 80;
pub const MAX_CARD_BODY_LEN: usize = 8000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContextCard {
    pub id: String,
    pub title: String,
    pub body: String,
    pub created_at: u64,
    pub updated_at: u64,
}

impl ContextCard {
    pub fn new(title: &str, body: &str) -> Result<Self, String> {
        let title = title.trim();
        let body = body.trim();
        if title.is_empty() {
            return Err("card title cannot be empty".to_owned());
        }
        if body.is_empty() {
            return Err("card text cannot be empty".to_owned());
        }
        if body.chars().count() > MAX_CARD_BODY_LEN {
            return Err(format!(
                "card text is too long (max {MAX_CARD_BODY_LEN} characters)"
            ));
        }
        let now = now_millis();
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            title: title.chars().take(MAX_CARD_TITLE_LEN).collect(),
            body: body.to_owned(),
            created_at: now,
            updated_at: now,
        })
    }

    /// Text shown in the inject confirmation dialog, bounded so a huge
    /// card cannot flood the dialog.
    pub fn inject_preview(&self) -> String {
        const PREVIEW_LEN: usize = 400;
        let mut preview: String = self.body.chars().take(PREVIEW_LEN).collect();
        if self.body.chars().count() > PREVIEW_LEN {
            preview.push_str(" …");
        }
        preview
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Pure CRUD over the stored card list. Persistence lives in `ConfigStore`.
pub fn add_card(
    cards: &mut Vec<ContextCard>,
    title: &str,
    body: &str,
) -> Result<ContextCard, String> {
    let card = ContextCard::new(title, body)?;
    cards.push(card.clone());
    Ok(card)
}

pub fn update_card(
    cards: &mut [ContextCard],
    id: &str,
    title: &str,
    body: &str,
) -> Result<ContextCard, String> {
    let Some(card) = cards.iter_mut().find(|card| card.id == id) else {
        return Err("card not found".to_owned());
    };
    let checked = ContextCard::new(title, body)?;
    card.title = checked.title;
    card.body = checked.body;
    card.updated_at = now_millis();
    Ok(card.clone())
}

pub fn delete_card(cards: &mut Vec<ContextCard>, id: &str) -> bool {
    let before = cards.len();
    cards.retain(|card| card.id != id);
    cards.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_crud_rejects_empty_and_oversized_cards() {
        let mut cards = Vec::new();
        assert!(add_card(&mut cards, "", "text").is_err());
        assert!(add_card(&mut cards, "Title", "").is_err());
        let card = add_card(&mut cards, "Greeting", "Hello, help me.").unwrap();
        assert_eq!(cards.len(), 1);
        let updated = update_card(&mut cards, &card.id, "Greeting v2", "Hello again.").unwrap();
        assert_eq!(updated.title, "Greeting v2");
        assert!(update_card(&mut cards, "missing", "x", "y").is_err());
        assert!(delete_card(&mut cards, &card.id));
        assert!(cards.is_empty());
        assert!(!delete_card(&mut cards, &card.id));
    }

    #[test]
    fn inject_preview_is_bounded() {
        let card = ContextCard::new("Big", &"x".repeat(1000)).unwrap();
        assert!(card.inject_preview().chars().count() <= 402);
        assert!(card.inject_preview().ends_with('…'));
    }
}
