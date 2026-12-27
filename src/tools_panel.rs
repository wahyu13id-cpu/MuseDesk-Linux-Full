/// State of the sidebar Tools panel.
///
/// The sidebar shows only the brand, Add account, Import/Export
/// and the account list by default. Everything else — Tabs,
/// Appearance, Group filter, Split view and Workspace tools —
/// lives behind one Tools button and is hidden until the user
/// opens the panel. This struct is the testable, UI-free part of
/// that behaviour: the GTK layer only mirrors `is_open` into a
/// `gtk::Revealer` and the button label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolsPanelState {
    open: bool,
}

impl ToolsPanelState {
    pub fn new() -> Self {
        Self { open: false }
    }

    /// The panel starts closed: the sidebar is accounts only.
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) -> bool {
        self.open = !self.open;
        self.open
    }
}

impl Default for ToolsPanelState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_starts_closed() {
        let state = ToolsPanelState::new();
        assert!(!state.is_open());
        assert_eq!(ToolsPanelState::default(), state);
    }

    #[test]
    fn toggle_opens_then_closes() {
        let mut state = ToolsPanelState::new();
        assert!(state.toggle());
        assert!(state.is_open());
        assert!(!state.toggle());
        assert!(!state.is_open());
    }

    #[test]
    fn toggle_twice_returns_to_closed() {
        let mut state = ToolsPanelState::new();
        assert!(state.toggle());
        assert!(state.is_open());
        assert!(!state.toggle());
        assert!(!state.is_open());
        assert!(state.toggle());
        assert!(state.is_open());
    }
}
