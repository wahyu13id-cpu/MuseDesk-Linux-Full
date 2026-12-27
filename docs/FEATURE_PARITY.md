# MuseDesk Linux — Feature Parity Matrix

This matrix compares the Rust Linux rebuild with the public MuseDesk 1.6.6 README and source structure. “Partial” means some source code exists but the complete behavior or acceptance test is missing. No feature is considered complete until its acceptance check passes on a real Linux build.

Status key:

- **Not started** — no Rust implementation.
- **Partial / unverified** — some implementation exists but is incomplete, uncompiled, or not acceptance-tested.
- **Verified** — acceptance check and relevant automated tests have passed.
- **Linux alternative** — original platform behavior replaced by a documented, tested Linux UX.

## Core application and browser

| Feature | Priority | Status | Acceptance check |
| --- | --- | --- | --- |
| GTK4 native shell and Warm Folio starter UI | P0 | Partial / unverified | Clean build; launch and inspect on a GTK Linux desktop. |
| Create/select account | P0 | Partial / unverified | Create, select, restart; selection persists. Add now prompts for an alias, rename edits the saved name/row label, and delete with confirmation, next-account selection, active-popup/view cleanup, and UUID-validated profile-directory cleanup are implemented with unit tests. Runtime UI verification and reorder remain pending. |
| Account metadata persistence in XDG config | P0 | Partial / unverified | Round-trip and malformed-config recovery unit tests pass. Atomic-write durability and visible recovery notice still need acceptance checks. |
| Independent persistent WebKit profile per account | P0 | Partial / unverified | Each account has its own data/cache directories and SQLite cookie store; an isolated two-launch smoke verified a cookie is persisted and re-sent after restart. Cross-account cookie/localStorage isolation and real-site login persistence still need tests. |
| OAuth/pop-up inherits account session | P0 | Partial / unverified | Popup WebViews are constructed with the originating account's NetworkSession and shown in their own GTK window. Verify login flows for two accounts and confirm no default-session fallback. |
| Address entry and HTTP/HTTPS navigation | P0 | Linux alternative | No address bar by design (user request, Phase 3): the stage is a full-page Muse view and the URL is chosen in the Add Account preset dialog, with custom URLs validated as HTTP/HTTPS. In-page navigation works via links. |
| Back, forward and reload | P0 | Partial / unverified | Work against the active account and never the wrong split/tab. No toolbar any more (Phase 3): Alt+Left/Right and Ctrl+R, plus Back/Forward/Reload in the WebView context menu. |
| Account URL presets and arbitrary custom URL | P0 | Partial / unverified | Presets (Muse, ChatGPT, Gemini, Claude, DeepSeek, Kimi, Grok, Manus, Perplexity, Doubao) are offered in the add-account dialog; custom URL validated and remembered per account. Runtime UI acceptance still pending. |
| Tabs within each account | P0 | Partial / unverified | TabList rules unit-tested, including Ctrl+Tab wrap-around cycling; BrowserRegistry keeps one tab list per account and all tabs of an account share that account's NetworkSession. Tabs live in the sidebar since Phase 3 (no header tab bar): new/switch/close, Ctrl+T/Ctrl+W, Ctrl+Tab/Ctrl+Shift+Tab. Phase 4: tabs persist per account (URL + title + active tab) and restore on startup — screenshot-proven in `phase4-no-header-light.png`, where two saved tabs reopen with live titles. Runtime acceptance on a real desktop still pending. |
| Loading, page title, navigation error and login-expiry state | P0 | Partial / unverified | Active-view loading, redirect, title, and load-failure status are wired in source. Verify real site loads/errors; login-expiry detection remains unimplemented. |
| Downloads, save location, progress and open/show in file manager | P1 | Partial / unverified | Download destination is user-selected, file names are sanitised so they cannot escape the folder, existing files get -1/-2 suffixes, progress/finished/failed status is shown. Phase 4: a Downloads dialog (Tools → Downloads…) shows the persisted history with Open and Show in folder for finished downloads and the failure reason for failed ones — screenshot-proven in `phase4-downloads-dialog.png` (history seeded from a real file on disk; a live download started from a page still needs a runtime test). |
| Browser context menu, zoom, mute, find-in-page | P1 | Partial / unverified | Zoom out/in/reset (persisted per account via keyboard and, since Phase 4, via the context menu too — the zoom-changed callback persists it), find in page with Next/Prev, and a context menu with Reload/Back/Forward/Zoom are implemented for the active view. Phase 4: per-account mute is in the ⋯ menu (🔇 badge on the row, persisted, applied to new views). Runtime acceptance still pending. |
| Safe HTTP/HTTPS-only navigation and validated external URI handoff | P0 | Partial / unverified | Source restricts main-frame and popup navigation to HTTP(S). Runtime policy coverage and safe desktop handoff for validated external schemes remain missing. |
| Account-specific proxy and proxy connectivity test | P1 | Partial / unverified | Proxy URL is stored per account without embedded credentials, the Test button reports connection errors clearly, and the proxy is applied to that account's WebKit NetworkSession (Custom proxy mode), so it cannot leak into another account. Unit tests cover parsing and a closed-port failure. Phase 4: the Test button runs on a worker thread (`test_proxy_async`) with a Testing… label, so the dialog no longer blocks for up to 8 s. Runtime acceptance (real proxy routing on a live site) still pending. |
| Per-account user-agent controls | P2 | Not started | Only added if site compatibility requires it; no claim of perfect login compatibility. |
| Lazy views, preload and LRU hibernation | P0 | Partial / unverified | Pages load lazily; automatic eviction is still disabled until busy-state protection and visible hibernation are implemented. Phase 4 added the safe manual alternative: per-group Hibernate/Wake buttons, busy accounts (loading or downloading) are skipped and named in the status, hibernated groups persist and show a 💤 badge, and waking recreates views from saved tabs. Verify bounded memory and safe behavior for generation/download before marking complete. |
| Split-screen with adjustable 25–75% ratio | P0 | Partial / unverified | SplitState (ratio clamped 25–75%) is unit-tested and persisted; the UI shows a second account in its own tab in the secondary pane. Phase 4: an explicit 'Right pane account' picker replaces auto-picking the first other account, and the 25% and 75% extremes are screenshot-proven in `phase4-split-25.png` / `phase4-split-75.png` (ratios set in the seeded config; a real pointer drag is still untested). Runtime acceptance (focus, resize, restart restore) still pending. |
| Pop-out account window | P2 | Not started | Window uses original account profile and closes safely. |
| Mini companion / always-on-top window | P2 | Not started | Implement only if GTK/window manager behavior is reliable; otherwise document alternative. |

## MuseDesk workspace and AI workflows

| Feature | Priority | Status | Acceptance check |
| --- | --- | --- | --- |
| Workspace groups, filtering, group hibernation | P1 | Partial / unverified | Groups, pin, reorder and a group filter are implemented and unit-tested. Phase 4: manual per-group hibernation with busy-state protection and a visible 💤 badge (see LRU row). The group filter is a DropDown with explicit dark styling, screenshot-verified in `phase4-dark-group-dropdown.png`. Runtime acceptance still pending. |
| Muse avatar/name sync and manual avatar upload | P1 | Not started | Muse-specific adapter tested; manual choices are not overwritten. |
| Avatar-derived dynamic accent color | P2 | Not started | Contrast remains readable in light/dark themes; color extraction has tests. |
| Dual Muse Theater / side-chat automation | P2 | Not started | Works on current Muse UI, user can cancel, and unsupported state is reported. |
| Scheduled task aggregation across accounts | P2 | Not started | Tasks refresh from each eligible Muse account with source account and errors shown. |
| Context cards (create/edit/delete/inject) | P1 | Partial / unverified | CRUD is persisted and unit-tested; inject requires an explicit confirmation dialog and only copies the card to the clipboard — nothing is sent automatically. Phase 4: inject now lets the user pick the target account and opens that account instead of only the active one. Runtime acceptance still pending. |
| Conversation context handoff | P1 | Not started | Extraction is bounded, role-labelled and previewable; target and source accounts are explicit. |
| Prompt broadcast / multi-AI compare | P1 | Partial / unverified | Broadcast planning is unit-tested (prompt/target validation, max 2 prepared at once, per-target status); the UI confirms before opening each target and copying the prompt to the clipboard. No auto-send. Phase 4: after confirming, a side-by-side compare dialog shows one row per target with its status and a note field for what that account answered (the app never reads page content). Runtime acceptance still pending. |
| Shared custom Skills catalog (`SKILL.md`) | P2 | Not started | Read-only audit and validated sync; imported content is never executed automatically. |
| Shared MCP catalog (remote/local stdio metadata) | P2 | Not started | Validate transport/auth/command data; no imported local process starts without user approval. |
| Background reply state and completion notification | P1 | Partial / unverified | A background account's page-title change sends a desktop notification that only says the page changed (a hint, not proof a reply finished). Phase 4: the notification registers the `app.open-account` action with the account id, so a click opens that account — code only, no notification daemon exists under Xvfb, so real-desktop acceptance is still pending. Important status messages also stay on the floating pill until dismissed and are kept in Recent activity. Runtime acceptance still pending. |
| Auth-expiry and cooldown detection/timers | P2 | Not started | Clearly distinguish detection uncertainty from confirmed expiry; timers survive restart if intended. |

## Linux desktop, privacy, sync and distribution

| Feature | Priority | Status | Acceptance check |
| --- | --- | --- | --- |
| In-window keyboard shortcuts and command palette | P1 | Partial / unverified | In-window shortcuts (Ctrl+T/W/Tab/F, zoom, Alt+Left/Right, Ctrl+R, Esc) are implemented as GActions and documented with a keyboard-only walkthrough in `docs/KEYBOARD.md`, including the Ctrl+Tab window-manager caveat. No command palette. No real key-event acceptance test on a desktop yet. |
| Global show/hide, Quick Ask global hotkey | P2 | Not started | Portal/compositor-supported path tested; unsupported shortcut gets a clear fallback. |
| Region screenshot and attach image | P2 | Not started | XDG portal consent/cancel/error flow works on supported Wayland and X11 sessions. |
| Desktop notifications | P1 | Partial / unverified | A title-change hint notification is sent via gio; since Phase 4 its default action carries the account id (`app.open-account`). No notification daemon under Xvfb, so appearance and click behaviour still need a real desktop. |
| Tray/status notifier | P2 | Not started | Optional; app stays usable on desktops without tray support. |
| PIN/privacy lock | P2 | Not started | Only a salted password hash is stored; lock/unlock and idle behavior tested. |
| Config import/export | P1 | Not started | Validate schema, IDs, URL values and large/malformed inputs. |
| Electron metadata migration | P1 | Not started | Import account/settings/cards/extensions; explicitly exclude Chromium cookies and require sign-in. |
| Full app backup/restore | P2 | Partial / unverified | Folder export/import now saves metadata plus per-account WebKit data profiles (excluding cache) into a private `MuseDesk-backup` folder, validates manifests, confirms replacement, backs up prior config, and rolls back profile swaps on failure; unit round-trip tests pass. UI acceptance, live-session consistency, and encrypted/archive packaging remain missing. |
| AES-256-GCM + scrypt WebDAV E2EE sync | P2 | Not started | Golden compatibility vectors, wrong-passphrase/corruption tests, tested merge/conflict behavior. |
| Secret Service/keyring storage | P1 | Not started | No plaintext secrets in JSON; unavailable keyring is handled explicitly. |
| Simplified Chinese and English UI | P1 | Not started | Core UI, errors and notifications translated; user can switch at runtime. |
| Light/dark/system theme | P1 | Partial / unverified | Light/Dark/System switch works via the XDG portal and GTK prefer-dark hint, with contrast-checked palettes and unit tests. Phase 4: the group filter DropDown and split picker have explicit dark styling (`.group-filter` with `background-image: none`), screenshot-verified in `phase4-dark-group-dropdown.png`; dead CSS (`.toolbar`, `.status-bar`, `entry.address-entry`, `.nav-button`, `.go-button`) was removed and the theme test asserts it is gone. Runtime visual acceptance on a real desktop still pending. |
| Wayland and X11 support | P0 | Not started | Documented compositor matrix; portal fallbacks and unsupported capabilities tested. |
| Flatpak packaging and desktop metadata | P0 | Not started | Clean install, launch, sandbox permissions, upgrade and uninstall tested. |
| Updates/release process | P2 | Not started | Linux-compatible release/update strategy; never silently apply unsupported packages. |
| Startup, memory and package-size measurements | P0 | Not started | Published with hardware, runtime, account count and measurement method. |

## Current verified status

There are currently **zero Verified rows**. The GTK/WebKit code builds and 55 unit tests pass on this Ubuntu 24.04 environment (Rust 1.101, GTK 4.14.5, WebKitGTK 2.52.6), and the Phase 4 headless screenshots prove the UI renders as described, but browser workflows, real-desktop acceptance checks, and isolation coverage remain incomplete. See `docs/STATUS.md` before interpreting any partial row.
