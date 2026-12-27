#!/usr/bin/env bash
set -euo pipefail

REPO="${MUSEDESK_REPO:-wahyu13id-cpu/MuseDesk-Linux-Full}"
BRANCH="${MUSEDESK_BRANCH:-main}"
RAW_BASE="${MUSEDESK_RAW_BASE:-https://raw.githubusercontent.com/${REPO}/${BRANCH}}"
INSTALL_DIR="${MUSEDESK_INSTALL_DIR:-${HOME:-}/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-${HOME:-}/.local/share}"
APP_ID="io.github.uki1206.MuseDesk"
BIN_PATH="${INSTALL_DIR}/musedesk"
DESKTOP_PATH="${DATA_HOME}/applications/${APP_ID}.desktop"
ICON_PATH="${DATA_HOME}/icons/hicolor/scalable/apps/${APP_ID}.svg"

say() {
    printf '[musedesk] %s\n' "$*"
}

warn() {
    printf '[musedesk] warning: %s\n' "$*" >&2
}

die() {
    printf '[musedesk] error: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
MuseDesk Linux installer

Usage:
  curl -fsSL https://github.com/wahyu13id-cpu/MuseDesk-Linux-Full/raw/main/install.sh | bash
  curl -fsSL .../install.sh | bash -s -- --uninstall

Environment variables:
  MUSEDESK_INSTALL_DIR  Install directory (default: ~/.local/bin)
  MUSEDESK_SKIP_DEPS=1  Do not run apt-get automatically for missing runtime libraries

The installer downloads the prebuilt x86_64 binary, verifies its SHA-256
checksum, installs it to ~/.local/bin/musedesk, and creates a desktop launcher.
Existing accounts, settings, and browser profiles are never overwritten.
EOF
}

refresh_desktop_caches() {
    local desktop_dir
    desktop_dir="$(dirname "$DESKTOP_PATH")"
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$desktop_dir" >/dev/null 2>&1 || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q -t -f "${DATA_HOME}/icons/hicolor" >/dev/null 2>&1 || true
    fi
}

uninstall_musedesk() {
    [[ -n "${HOME:-}" ]] || die "HOME is not set."
    rm -f "$BIN_PATH" "$DESKTOP_PATH" "$ICON_PATH"
    refresh_desktop_caches
    say "MuseDesk was removed from ${INSTALL_DIR} and its desktop launcher was removed."
    say "Your accounts, settings, and local browser profiles were kept."
}

case "${1:-}" in
    -h | --help)
        usage
        exit 0
        ;;
    --uninstall)
        uninstall_musedesk
        exit 0
        ;;
    "")
        ;;
    *)
        die "Unknown argument: $1 (use --help)"
        ;;
esac

[[ "$(uname -s)" == "Linux" ]] || die "This installer only supports Linux."
[[ -n "${HOME:-}" ]] || die "HOME is not set."

for tool in curl install mktemp; do
    command -v "$tool" >/dev/null 2>&1 || die "Missing required command: ${tool}"
done

machine="$(uname -m)"
case "$machine" in
    x86_64 | amd64)
        asset="musedesk-linux-x86_64"
        ;;
    *)
        die "No prebuilt binary is available for ${machine} yet. Build from source instead: https://github.com/${REPO}#build-from-source"
        ;;
esac

tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/musedesk-install.XXXXXX")"
trap 'rm -rf "$tmp_dir"' EXIT

tmp_bin="${tmp_dir}/musedesk"
tmp_sha="${tmp_dir}/musedesk.sha256"
asset_url="${RAW_BASE}/dist/${asset}"

say "Downloading MuseDesk for ${machine}..."
curl --fail --location --silent --show-error --retry 3 --connect-timeout 15 \
    "$asset_url" -o "$tmp_bin" ||
    die "Could not download ${asset_url}"
curl --fail --location --silent --show-error --retry 3 --connect-timeout 15 \
    "${asset_url}.sha256" -o "$tmp_sha" ||
    die "Could not download ${asset_url}.sha256"

expected_sha="$(awk 'NR == 1 { print $1 }' "$tmp_sha")"
[[ "$expected_sha" =~ ^[0-9a-fA-F]{64}$ ]] ||
    die "Invalid checksum file from ${asset_url}.sha256"

if command -v sha256sum >/dev/null 2>&1; then
    actual_sha="$(sha256sum "$tmp_bin" | awk '{ print $1 }')"
elif command -v shasum >/dev/null 2>&1; then
    actual_sha="$(shasum -a 256 "$tmp_bin" | awk '{ print $1 }')"
else
    die "Missing sha256sum or shasum; cannot verify the download."
fi
[[ "${actual_sha,,}" == "${expected_sha,,}" ]] ||
    die "Checksum verification failed for ${asset_url}"

chmod 0755 "$tmp_bin"

missing_libs=""
if command -v ldd >/dev/null 2>&1; then
    missing_libs="$(ldd "$tmp_bin" 2>/dev/null | awk '/=> not found/ { print $1 }' || true)"
fi

run_apt() {
    if [[ -r /dev/tty ]]; then
        "$@" </dev/tty
    else
        "$@" </dev/null
    fi
}

if [[ -n "$missing_libs" ]]; then
    warn "Missing runtime libraries: $(printf '%s ' $missing_libs)"
    if [[ "${MUSEDESK_SKIP_DEPS:-0}" != "1" ]] && command -v apt-get >/dev/null 2>&1; then
        say "Installing GTK4 and WebKitGTK 6 runtime packages with apt-get..."
        if [[ "$(id -u)" -eq 0 ]]; then
            apt_cmd=(env DEBIAN_FRONTEND=noninteractive apt-get)
        else
            command -v sudo >/dev/null 2>&1 ||
                die "sudo is required to install runtime packages. Run: sudo apt-get update && sudo apt-get install -y libgtk-4-1 libwebkitgtk-6.0-4"
            apt_cmd=(sudo env DEBIAN_FRONTEND=noninteractive apt-get)
        fi
        run_apt "${apt_cmd[@]}" update -qq ||
            die "apt-get update failed. Install GTK4 and WebKitGTK 6 runtime packages manually and retry."
        run_apt "${apt_cmd[@]}" install -y --no-install-recommends libgtk-4-1 libwebkitgtk-6.0-4 ||
            die "Could not install GTK4/WebKitGTK 6 runtime packages. On Debian 13/Ubuntu try: sudo apt-get install -y libgtk-4-1 libwebkitgtk-6.0-4"
        missing_libs="$(ldd "$tmp_bin" 2>/dev/null | awk '/=> not found/ { print $1 }' || true)"
    fi
fi

if [[ -n "$missing_libs" ]]; then
    die "MuseDesk still needs these runtime libraries: $(printf '%s ' $missing_libs). Install GTK4 and WebKitGTK 6 runtime packages (Debian 13/Ubuntu: sudo apt-get install -y libgtk-4-1 libwebkitgtk-6.0-4) and retry."
fi

say "Installing binary to ${BIN_PATH}..."
mkdir -p "$INSTALL_DIR" "$(dirname "$DESKTOP_PATH")" "$(dirname "$ICON_PATH")"
install -m 0755 "$tmp_bin" "${BIN_PATH}.new"
mv -f "${BIN_PATH}.new" "$BIN_PATH"

desktop_exec="$BIN_PATH"
desktop_exec="${desktop_exec//\\/\\\\}"
desktop_exec="${desktop_exec//\"/\\\"}"
desktop_exec="${desktop_exec//\`/\\\`}"
desktop_exec="${desktop_exec//\$/\\\$}"

cat >"${tmp_dir}/${APP_ID}.desktop" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=MuseDesk
GenericName=Multi-Account AI Workspace
Comment=Native Linux workspace for Muse AI and web AI accounts
Exec="${desktop_exec}"
TryExec=${BIN_PATH}
Icon=${APP_ID}
Terminal=false
StartupNotify=true
StartupWMClass=${APP_ID}
Categories=Network;
Keywords=Muse;AI;Chat;Workspace;Browser;
EOF
install -m 0644 "${tmp_dir}/${APP_ID}.desktop" "$DESKTOP_PATH"

cat >"${tmp_dir}/${APP_ID}.svg" <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">
  <rect width="128" height="128" rx="28" fill="#f4f2ec"/>
  <rect x="14" y="14" width="100" height="100" rx="22" fill="#151719"/>
  <path d="M36 92V42h12l16 24 16-24h12v50H80V62L64 85 48 62v30z" fill="#f4f2ec"/>
</svg>
EOF
install -m 0644 "${tmp_dir}/${APP_ID}.svg" "$ICON_PATH"

refresh_desktop_caches

say "MuseDesk installed successfully."
printf '  Binary:   %s\n' "$BIN_PATH"
printf '  Launcher: %s\n' "$DESKTOP_PATH"
case ":${PATH:-}:" in
    *":${INSTALL_DIR}:"*)
        printf '  Run:      musedesk\n'
        ;;
    *)
        printf '  Note:     %s is not in your PATH\n' "$INSTALL_DIR"
        printf '  Run now:  %s\n' "$BIN_PATH"
        printf '  Or open "MuseDesk" from your application launcher.\n'
        printf '  Add to PATH permanently with:\n'
        printf '    echo '\''export PATH="%s:$PATH"'\'' >> ~/.profile\n' "$INSTALL_DIR"
        ;;
esac
