# Agent guide — MuseDesk Rust

## Mission

Build this repository into a reliable, installable, lightweight Linux desktop app that replaces the user-facing MuseDesk Electron app. Do not stop at the current scaffold. Continue until the required features in `docs/FEATURE_PARITY.md` are implemented or have a clearly documented Linux-specific alternative, and the release acceptance criteria in `docs/BLUEPRINT.md` pass.

## Read first

Before taking a task, read these in order:

1. `docs/STATUS.md` — verified repository state and immediate blockers.
2. `docs/BLUEPRINT.md` — architecture, phases, risks, and definition of ready.
3. `docs/FEATURE_PARITY.md` — feature inventory and status against the original MuseDesk.
4. `README.md` — build and runtime prerequisites.

Update `docs/STATUS.md` and the parity matrix as implementation progresses. Never mark a feature complete based only on source code existing; require the listed acceptance check or a test.

## Product and repository facts

- Product: **MuseDesk**, a multi-account workspace for Muse AI and other web AI services.
- Target: Linux desktop. Existing Windows/macOS-only behaviors are not required as-is; provide a good Linux-native equivalent where possible.
- Language: Rust for application logic and native UI. Do not introduce a web frontend, Electron, Tauri frontend, or a Node runtime.
- Current stack: GTK4 (`gtk4` crate) + WebKitGTK 6 (`webkit6` crate), with a persistent WebKit `NetworkSession` per account.
- This app embeds remote websites. Their content is still web content; do not claim the browser engine itself is Rust.
- Current implementation is a prototype scaffold, not a compiled or release-ready app. See `docs/STATUS.md`.

## Non-negotiable engineering rules

### Browser sessions and privacy

- Every account must have an independent persistent WebKit data/cache profile. Never share a `NetworkSession` between accounts.
- OAuth/pop-up views must inherit the originating account's session; they must not silently fall back to a global/default session.
- Test cookie and local-storage isolation across accounts, including after app restart.
- Do not migrate or copy Chromium/Electron cookies into WebKitGTK unless there is a safe, explicit, tested migration design. The default migration must import metadata and ask users to sign in again.
- Never store WebDAV passwords, sync passphrases, or other secrets as plaintext in JSON. Use the desktop Secret Service/keyring and explain when it is unavailable.
- Do not disable TLS checks or accept arbitrary certificate errors as a workaround.
- Restrict navigation to HTTP/HTTPS by default. External protocols must be explicitly handed to the desktop opener with user-safe validation.

### Lightweight behavior

- Keep webviews lazy-loaded and cap resident inactive views. The current cap of three is a starting default, not a proven optimum.
- Do not evict a view while it is generating a reply, downloading, or otherwise doing user-visible work. Add an explicit user-visible reason/state for any hibernation.
- Measure startup, resident memory, and package/runtime size on representative hardware before claiming the app is lightweight.
- Prefer system GTK/WebKit runtimes and Flatpak runtime reuse over bundling duplicate browser engines.

### Linux behavior

- Design for both Wayland and X11. Global shortcuts and screen capture differ by compositor; use XDG Desktop Portal APIs where available and provide a clear fallback when a capability is unsupported.
- Do not silently promise universal global hotkeys or screen capture on Wayland.
- Use desktop notifications and standard Linux integration APIs. Tray support may vary by desktop environment and must degrade cleanly.

### Quality and handoff

- Keep business rules and persistence out of GTK callbacks as features grow. GTK/WebKit objects stay on the GTK main thread; use async/background workers only for work that can safely leave it.
- Add tests for data migration, session/profile path rules, encryption compatibility, merge logic, and other security-sensitive behavior.
- Run the narrowest relevant tests first, then `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and release build when the environment permits.
- Report actual command results. If the toolchain or native libraries are missing, state that explicitly; do not infer a successful build from editor diagnostics.
- Avoid unrelated refactors and do not remove existing functionality merely to make tests pass.
- Do not commit, branch, or change project identity unless explicitly requested.

## Expected handoff from every implementation task

Include:

- files changed;
- behavior implemented;
- tests/build commands actually run and their outcomes;
- known limitations and platform/runtime requirements;
- updated status/parity checkboxes;
- the single highest-priority next task.
