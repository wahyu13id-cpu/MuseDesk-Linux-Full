//! URL presets for well-known AI sites, plus the split-screen state.
//!
//! Presets are only a starting URL. The user can always type a custom
//! HTTP/HTTPS URL for an account; presets never bypass URL validation.

use crate::url_policy::{WebUrlError, normalize_web_url};
use serde::{Deserialize, Serialize};

/// A named starting URL offered when an account is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub url: &'static str,
    pub description: &'static str,
}

/// The label shown in the Add Account dialog for a user-supplied URL.
pub const CUSTOM_PRESET_LABEL: &str = "Custom URL";

/// MuseDesk is a Muse workspace by default: Muse is the first
/// preset and the default selection when an account is created.
pub fn default_preset() -> Preset {
    presets()
        .into_iter()
        .next()
        .expect("the Muse preset is always first")
}

/// Resolve the URL for a new account from the preset dialog's
/// selection. A preset name resolves to its URL; "Custom URL"
/// resolves to the user-supplied address, which must be a valid
/// HTTP/HTTPS URL. Anything else is treated as a custom address
/// and validated the same way.
pub fn resolve_account_url(selection: &str, custom_url: &str) -> Result<String, WebUrlError> {
    let selection = selection.trim();
    if selection.eq_ignore_ascii_case(CUSTOM_PRESET_LABEL) {
        return normalize_web_url(custom_url).map(|url| url.to_string());
    }
    if let Some(url) = preset_url(selection) {
        return Ok(url.to_owned());
    }
    normalize_web_url(selection).map(|url| url.to_string())
}

pub fn presets() -> Vec<Preset> {
    vec![
        Preset {
            name: "Muse",
            url: "https://muse.ai",
            description: "Muse AI workspace",
        },
        Preset {
            name: "ChatGPT",
            url: "https://chatgpt.com",
            description: "OpenAI ChatGPT",
        },
        Preset {
            name: "Gemini",
            url: "https://gemini.google.com",
            description: "Google Gemini",
        },
        Preset {
            name: "Claude",
            url: "https://claude.ai",
            description: "Anthropic Claude",
        },
        Preset {
            name: "DeepSeek",
            url: "https://chat.deepseek.com",
            description: "DeepSeek chat",
        },
        Preset {
            name: "Kimi",
            url: "https://www.kimi.com",
            description: "Moonshot Kimi",
        },
        Preset {
            name: "Grok",
            url: "https://grok.com",
            description: "xAI Grok",
        },
        Preset {
            name: "Manus",
            url: "https://manus.im",
            description: "Manus agent",
        },
        Preset {
            name: "Perplexity",
            url: "https://www.perplexity.ai",
            description: "Perplexity search chat",
        },
        Preset {
            name: "Doubao",
            url: "https://www.doubao.com/chat",
            description: "Doubao chat",
        },
    ]
}

pub fn preset_url(name: &str) -> Option<&'static str> {
    presets()
        .into_iter()
        .find(|preset| preset.name.eq_ignore_ascii_case(name.trim()))
        .map(|preset| preset.url)
}

/// Pick the right-hand split account explicitly: the user's saved
/// preference wins when it names a different account from the
/// left one, otherwise the first other account in display order.
/// Returns `None` when there is no second account at all.
pub fn pick_split_right(
    account_ids_in_order: &[String],
    left_id: &str,
    preferred_right_id: Option<&str>,
) -> Option<String> {
    if let Some(preferred) = preferred_right_id {
        if preferred != left_id && account_ids_in_order.iter().any(|id| id == preferred) {
            return Some(preferred.to_owned());
        }
    }
    account_ids_in_order
        .iter()
        .find(|id| id.as_str() != left_id)
        .cloned()
}

/// Split-screen state: two accounts side by side in one window.
///
/// `ratio` is the fraction of the stage width given to the left pane.
/// It is clamped to 0.25..=0.75 so neither pane can be squeezed away.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SplitState {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub left_account_id: Option<String>,
    #[serde(default)]
    pub right_account_id: Option<String>,
    #[serde(default = "default_split_ratio")]
    pub ratio: f64,
}

impl Default for SplitState {
    fn default() -> Self {
        Self {
            enabled: false,
            left_account_id: None,
            right_account_id: None,
            ratio: default_split_ratio(),
        }
    }
}

impl SplitState {
    pub fn normalize(&mut self) {
        if !self.ratio.is_finite() || !(0.25..=0.75).contains(&self.ratio) {
            self.ratio = default_split_ratio();
        }
        if self.left_account_id.as_deref() == self.right_account_id.as_deref() {
            self.enabled = false;
        }
    }

    pub fn set_ratio(&mut self, ratio: f64) {
        self.ratio = ratio.clamp(0.25, 0.75);
    }
}

fn default_split_ratio() -> f64 {
    0.5
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::url_policy::normalize_web_url;

    #[test]
    fn every_preset_is_a_valid_https_url() {
        for preset in presets() {
            let url = normalize_web_url(preset.url).expect("preset URL must be valid");
            assert_eq!(url.scheme(), "https");
            assert!(!preset.name.is_empty());
            assert!(!preset.description.is_empty());
        }
        assert_eq!(presets().len(), 10);
    }

    #[test]
    fn muse_is_the_default_preset_and_first_in_the_list() {
        let default = default_preset();
        assert_eq!(default.name, "Muse");
        assert_eq!(default.url, "https://muse.ai");
        assert!("  muse ".trim().eq_ignore_ascii_case(default.name));
        assert!(!"Claude".eq_ignore_ascii_case(default.name));
        assert_eq!(presets().first().unwrap().name, "Muse");
    }

    #[test]
    fn resolve_account_url_prefers_presets_and_validates_custom_urls() {
        assert_eq!(resolve_account_url("Muse", "").unwrap(), "https://muse.ai");
        assert_eq!(
            resolve_account_url("claude", "").unwrap(),
            "https://claude.ai"
        );
        assert_eq!(
            resolve_account_url("Custom URL", "https://gemini.google.com").unwrap(),
            "https://gemini.google.com/"
        );
        assert_eq!(
            resolve_account_url("Custom URL", "chatgpt.com").unwrap(),
            "https://chatgpt.com/"
        );
        assert!(matches!(
            resolve_account_url("Custom URL", ""),
            Err(WebUrlError::Empty)
        ));
        assert!(matches!(
            resolve_account_url("Custom URL", "ftp://example.com"),
            Err(WebUrlError::UnsupportedScheme)
        ));
        assert!(matches!(
            resolve_account_url("Custom URL", "javascript://example.com"),
            Err(WebUrlError::UnsupportedScheme)
        ));
    }

    #[test]
    fn preset_lookup_is_case_insensitive() {
        assert_eq!(preset_url("claude"), Some("https://claude.ai"));
        assert_eq!(preset_url("  Muse "), Some("https://muse.ai"));
        assert_eq!(preset_url("unknown"), None);
    }

    #[test]
    fn split_ratio_is_clamped_to_25_to_75_percent() {
        let mut split = SplitState::default();
        split.set_ratio(0.05);
        assert_eq!(split.ratio, 0.25);
        split.set_ratio(0.99);
        assert_eq!(split.ratio, 0.75);
        split.ratio = f64::NAN;
        split.normalize();
        assert_eq!(split.ratio, 0.5);
    }

    #[test]
    fn split_with_same_account_on_both_sides_is_disabled() {
        let mut split = SplitState {
            enabled: true,
            left_account_id: Some("same".to_owned()),
            right_account_id: Some("same".to_owned()),
            ratio: 0.5,
        };
        split.normalize();
        assert!(!split.enabled);
    }

    #[test]
    fn split_right_picker_prefers_the_saved_choice() {
        let ids = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(pick_split_right(&ids, "a", Some("c")), Some("c".to_owned()));
        // Saved choice equal to the left pane, or missing, falls
        // back to the first other account.
        assert_eq!(pick_split_right(&ids, "a", Some("a")), Some("b".to_owned()));
        assert_eq!(
            pick_split_right(&ids, "a", Some("missing")),
            Some("b".to_owned())
        );
        assert_eq!(pick_split_right(&ids, "a", None), Some("b".to_owned()));
        assert_eq!(pick_split_right(&["only".to_owned()], "only", None), None);
    }
}
