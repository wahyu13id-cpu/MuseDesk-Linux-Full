# MuseDesk Rust — Architecture & Release Blueprint

## 1. Product goal

Deliver a native Linux desktop workspace for multiple Muse AI accounts and other web AI services. The application is written in Rust; the embedded websites remain web content rendered by the system WebKitGTK engine.

The goal is a dependable everyday desktop app, not only a compiling demo. Preserve the useful user-facing behavior of the Electron MuseDesk while replacing platform-specific interactions with Linux-native equivalents. Keep dependencies and package size low by using the system GTK/WebKit runtime, and validate performance rather than promising it.

## 2. Repository baseline

The project currently has a small GTK4 + WebKitGTK Rust binary:

- `src/main.rs` — account sidebar, address entry, navigation controls, initial Warm Folio styling.
- `src/browser.rs` — lazily creates persistent WebKit `NetworkSession`s, one data/cache directory per account; popup views are constructed with their originating session; active-view load/title/error state is surfaced. Automatic eviction is disabled for safety, so opened account views remain resident until exit.
- `src/model.rs` — initial account/config data model.
- `src/storage.rs` — XDG config/profile paths, JSON persistence, atomic config replacement, two storage tests.
- `Cargo.toml` — Rust 2024 (MSRV 1.85), GTK4 0.10, WebKitGTK 6 bindings (`webkit6` 0.5) and small supporting dependencies, selected to match Debian 13's available Rust toolchain.

This baseline passes `cargo check`, eight unit tests, and a release build on Debian 13 with GTK 4.18.6 and WebKitGTK 6.0 version 2.54.5. Wayland launch smoke is inconclusive: the process stays alive until forced timeout, but a local page request was not confirmed and teardown warnings were emitted. Browser workflows, popup/session behavior, and target-site compatibility remain unverified.

## 3. Target architecture

Keep a single Rust binary and clear module boundaries until the code size justifies a workspace. Do not move product logic into GTK callbacks as features are added.

```text
GTK4 UI (GTK main thread)
        ↓ commands / view state
Application services (account, tabs, sync, automation)
        ↓ traits/interfaces where useful
Domain models and policies
        ↓
Adapters: WebKitGTK, XDG portals, Secret Service, filesystem, WebDAV
```

Suggested growth from the current modules:

```text
src/
  main.rs                 application startup and dependency wiring
  app/                    commands and app state; no business rules in callbacks
  domain/                 Account, settings, tabs, cards, extensions, policies
  browser/                per-account sessions, views, navigation, popup policy
  persistence/            schema, migrations, atomic writes, import/export
  features/               handoff, broadcast, theater, extension catalog, sync
  platform/linux/         portals, notifications, shortcuts, tray, file dialogs
  ui/                     GTK windows, widgets, CSS, translations
```

This is a destination, not a requirement to create empty directories now. Extract modules when there is real behavior to isolate. GTK and WebKit objects are main-thread-bound; only move safe data/network/crypto work to background tasks.

## 4. Browser/session design

- Create a persistent WebKit `NetworkSession` for each account, with unique data and cache directories under that account's XDG profile path.
- Build every account-owned `WebView` using that account's `NetworkSession`.
- Every related OAuth or popup view must use the originating account's session. Never use WebKit's default session as a fallback for account pages.
- Keep views lazy. Cache a bounded number of inactive views; make the limit configurable only after lifecycle behavior is reliable.
- Before hibernating/evicting a view, inspect its runtime state. Never evict a generating page, active download, or other user-visible operation. Surface why and when an account was hibernated.
- Persist profile data; the in-memory page itself may be discarded. Clearly communicate that an evicted page can lose unsaved page state.
- Use standard WebKit TLS validation. The app must not accept arbitrary certificate errors.
- Default navigation to HTTP/HTTPS. Validate `mailto:` or other external URIs before calling the desktop opener.
- Add integration tests with a local test origin that can set/read a cookie and localStorage value. Verify account A cannot read account B data and both profiles remain independent after app restart.

## 5. Data and migration

- Keep application metadata in a versioned, validated schema. The current JSON config is acceptable for the initial single-user app; preserve atomic replacement and add schema migrations as fields change.
- Store data under XDG directories: configuration in config home, persistent browser data in data home, disposable WebKit caches in cache home.
- Import Electron MuseDesk account metadata, settings, groups, context cards and extension metadata only after defining and testing a migration map.
- Do not copy Chromium partition/profile files into WebKitGTK. Existing users should be told they need to sign in again unless a separate safe and tested migration design is approved.
- Store WebDAV credentials and sync passphrases through Secret Service/keyring. If no keyring is available, disable secret persistence or require a user-entered secret for each operation; never silently write plaintext.
- Preserve the existing sync envelope (`scrypt` + `AES-256-GCM`) if compatibility is required. Add fixed test vectors and compatibility tests before changing cryptographic parameters or envelope format.
- Validate imported JSON, URLs, IDs, sizes and enum values. Do not deserialize untrusted backup data directly into active runtime state without validation.

## 6. Implementation phases and acceptance gates

### Phase 0 — Buildable foundation

- Install/confirm Rust stable, GTK4 development libraries, WebKitGTK 6 development libraries, `pkg-config`, and C toolchain.
- Make `cargo check`, `cargo test`, `cargo fmt --check`, and `cargo clippy --all-targets -- -D warnings` pass.
- Build and launch the app on at least one supported Linux desktop session.
- Fix any existing GTK/WebKit API or runtime errors before adding large feature sets.

**Gate:** clean debug build and a launch smoke test. Document exact distro/runtime versions.

### Phase 1 — Everyday account/browser management

- Complete account CRUD: create, rename, delete with confirmation, reorder, pin/group, URL presets, custom HTTP(S) URL, notes.
- Per-account browser navigation, loading/error state, title, back/forward/reload, zoom, mute, find, downloads, context menu and tabs.
- Account popup/OAuth routing through the same account session; safe handling of external protocols.
- Add settings for resident-view cap and preload/hibernation behavior.
- Add profile/session clear action with confirmation.

**Gate:** create two accounts, sign in independently, switch, restart and verify both logins remain separate; use a popup login without crossing profiles; exercise tabs, download and deletion safely.

### Phase 2 — Workspace and comparison

- Split-screen for two accounts with adjustable ratio and clear pane focus.
- Workspace groups, group filters and safe group hibernation.
- Per-account proxy and proxy test, with validation and no TLS workarounds.
- Shared context cards, import/export config and backup/restore of MuseDesk-owned data.
- Dynamic theme/profile accents where supported.

**Gate:** settings and split state survive restart; account-specific proxy and profile state do not leak across accounts.

### Phase 3 — AI workflows and provider adapters

- Build isolated adapters for supported sites; keep DOM selectors and site-specific scripts out of generic account/session logic.
- Context extraction/handoff and multi-account prompt broadcast, with per-target result/error status and explicit user confirmation before auto-send.
- Muse-specific theater and scheduled task aggregation.
- Shared Skills/MCP inventory and sync. Validate paths and content; do not execute imported local commands automatically.
- Background reply monitoring only where it can be implemented reliably and without polling that causes excessive CPU/network use.

**Gate:** provider-specific acceptance checks pass on current sites; failures degrade to a clear manual workflow. Document that third-party DOM changes can break integrations.

### Phase 4 — Linux desktop integration

- Notifications via desktop notification APIs.
- Global shortcuts through supported portal/compositor APIs. Report unsupported/conflicting shortcuts and retain in-window alternatives.
- Region screenshot through XDG ScreenCast/RemoteDesktop portal where supported. Ask user consent; support cancellation and failure states.
- Tray/status notifier is optional and must degrade without blocking core app use.
- Mini/always-on-top behavior only if GTK/window manager behavior is verified; provide ordinary resize/minimize alternatives.

**Gate:** test both Wayland and X11 where available. Do not state universal Wayland capability without tests on named compositors.

### Phase 5 — Privacy, sync, and release readiness

- PIN/privacy lock with a reviewed password hash and timing-safe comparison; never store a raw PIN.
- End-to-end encrypted WebDAV sync with keyring-backed credentials, tested merge rules, conflict reporting and recovery from corrupted data.
- Backup/restore with path traversal protection, size limits, confirmation and atomic recovery; never silently overwrite browser data.
- Bilingual UI (Simplified Chinese and English) across core screens, errors and notifications.
- Flatpak packaging using a compatible GTK/WebKit runtime; add desktop metadata, icon, permissions review and release instructions.
- Measure startup time, idle/active resident memory, package/runtime size, and switch latency on representative hardware. Publish measurements with machine and runtime details.

**Gate:** all required rows in `docs/FEATURE_PARITY.md` are implemented or have an explicit, tested Linux alternative; all release commands pass in CI; clean install, upgrade, backup/restore, and uninstall are checked.

## 7. Definition of ready

The app is ready for users only when all of the following are true:

1. It builds from a clean checkout with documented Linux dependencies and produces an installable package.
2. Account CRUD, custom URL navigation, independent persistent profiles, popup session inheritance, split-screen and core browser controls work in real use.
3. Required feature parity rows are tested or carry an explicit Linux alternative and user-facing limitation.
4. No known user-data loss, cross-account session leakage, plaintext secret persistence, or TLS bypass remains.
5. Wayland/X11 support claims match actual test results; unsupported portal capabilities have fallbacks.
6. Tests, format, clippy and release build pass; security-sensitive and migration paths have regression tests.
7. Startup, memory, hibernation and package/runtime behavior have been measured; “lightweight” claims include those measurements.
8. `docs/STATUS.md`, `docs/FEATURE_PARITY.md`, README and release notes describe actual delivered behavior.

## 8. Testing and release commands

Run the narrowest relevant tests first, then the project checks:

```sh
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo build --release
```

Add CI for those checks and a Linux release build once native dependencies are available in the runner. A green editor diagnostic is not a substitute for compilation or runtime tests.

## 9. Highest-priority sequence

1. Make the current scaffold compile and run with real GTK4/WebKitGTK development packages.
2. Add automated per-account cookie/localStorage isolation and restart tests.
3. Complete account/browser management and safe popup/download handling.
4. Implement split-screen and storage migration.
5. Continue through the feature matrix and Linux platform phases; update status after each verified gate.
