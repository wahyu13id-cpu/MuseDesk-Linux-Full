# MuseDesk — Keyboard Walkthrough

MuseDesk's stage is a full-page Muse view with no toolbar, tab bar, or
address bar. Everything below is keyboard-first; the sidebar is the
only visible chrome.

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+T | New tab in the active account |
| Ctrl+W | Close the active tab (closing the last tab shows the empty state) |
| Ctrl+Tab / Ctrl+Shift+Tab | Cycle tabs, wrapping around at the ends |
| Ctrl+F | Open the find bar; Esc closes it, Enter finds the next match |
| Ctrl+plus / Ctrl+minus / Ctrl+0 | Zoom in / out / reset, persisted per account |
| Alt+Left / Alt+Right | Back / forward |
| Ctrl+R | Reload the active page |
| Esc | Close the find bar, close the Tools panel if it is open, or close an open popover/dialog |

Zoom set from the page context menu (right-click → Zoom in/out/reset)
persists per account exactly like keyboard zoom.

## Sidebar Tools panel — keyboard-only walkthrough

The sidebar shows only the brand, Add account, Import/Export and
the account list. Everything else lives behind one Tools button:

1. Tab to the Tools button at the bottom of the sidebar.
2. Press Enter or Space: the panel opens (the button reads
   "Tools ▾") and its first control is reachable by Tab.
3. Tab through Tabs, Appearance, Group filter, Hibernate/Wake
   group, Split view and Workspace exactly as before — every
   control keeps its original handler.
4. Press Esc while the panel is open: it closes ("Tools ▸") and
   focus stays on the Tools button. Esc also closes the find bar
   first when the find bar is open.

The panel is a `gtk::Revealer` in the sidebar, not a dialog, so
it never covers the Muse page. It has its own scroll area, so
the account list is never pushed off-screen when it opens.

## Sidebar account menu (⋯) — keyboard-only walkthrough

1. Tab into the sidebar (or click any account row). Tab reaches each
   account row's ⋯ button.
2. Press Enter or Space on ⋯: the popover opens and its first item
   (Edit name / note) is focused.
3. Arrow Down / Arrow Up moves between menu items: Edit name/note,
   Proxy…, Mute/Unmute account, Move to group…, Pin/Unpin, Delete.
4. Enter or Space activates the focused item.
5. Esc closes the popover without choosing anything. Focus returns to
   the ⋯ button.

The items are plain GtkButtons inside a GtkPopover, so they follow
normal GTK focus, arrow-key navigation, and activation. There is no
custom key handling to get out of sync with the toolkit.

## Ctrl+Tab and the window manager

Ctrl+Tab is the standard tab-cycling shortcut in browsers, but some
window managers / compositors bind Ctrl+Tab themselves (or bind Tab
with a modifier for window switching). In the headless Xvfb run used
for screenshots there is no window manager at all, so Ctrl+Tab reaches
the app. On a real desktop, if Ctrl+Tab switches windows instead of
tabs, check the compositor's key bindings first — the app itself
handles Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+T, Ctrl+W, Ctrl+F and the zoom
keys as GActions bound on the application window.

## Other keyboard notes

- The group filter is a GtkDropDown: focus it, press Space/Enter to
  open the list, use arrows to pick a group, Enter to confirm.
- The split right-pane picker is a ComboBoxText with the same
  keyboard behaviour.
- Downloads and Recent activity open from the Tools section; their
  dialogs are standard GTK dialogs (Tab to move, Enter to activate,
  Esc to close).
- Tab titles in the sidebar update live from the page's title-changed
  signal, including after a restart restores saved tabs.
