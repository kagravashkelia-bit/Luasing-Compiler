#!/bin/sh
# Luasing compiler installer for Linux. Downloads the static binary for this
# machine from the matching GitHub release and installs it as `lsgc`.
set -eu

VERSION="@VERSION@"
REPO="kagravashkelia-bit/Luasing-Compiler"
ARCH="$(uname -m)"
case "$ARCH" in
    x86_64|amd64) LABEL="x86_64" ;;
    aarch64|arm64) LABEL="arm64" ;;
    *) echo "unsupported architecture: $ARCH" >&2; exit 1 ;;
esac

DEST="${LSGC_INSTALL_DIR:-$HOME/.local/bin}"
URL="https://github.com/$REPO/releases/download/v$VERSION/lsgc-$VERSION-linux-$LABEL"
TMP="$(mktemp)"
trap 'rm -f "$TMP"' EXIT

if command -v curl >/dev/null 2>&1; then
    curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL "$URL" -o "$TMP"
elif command -v wget >/dev/null 2>&1; then
    wget --https-only -qO "$TMP" "$URL" # NOSONAR: --https-only blocks non-HTTPS redirects
else
    echo "curl or wget is required" >&2
    exit 1
fi

mkdir -p "$DEST"
install -m 755 "$TMP" "$DEST/lsgc"
echo "installed $DEST/lsgc (Luasing $VERSION, linux-$LABEL)"
case ":$PATH:" in
    *":$DEST:"*) ;;
    *) echo "note: add $DEST to PATH: export PATH=\"$DEST:\$PATH\"" ;;
esac
