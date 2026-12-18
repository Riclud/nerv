#!/bin/sh
# nerv bootstrap: installs the nerv binary from GitHub Releases for this platform.
set -eu

REPO="${NERV_REPO:-Riclud/nerv}"
NERV_HOME="${NERV_HOME:-$HOME/.local/share/nerv}"
BIN_DIR="${NERV_BIN_DIR:-$HOME/.local/bin}"

os=$(uname -s | tr 'A-Z' 'a-z')
case "$os" in
  linux) os=linux ;;
  darwin) os=macos ;;
  *) echo "nerv: unsupported OS: $os" >&2; exit 1 ;;
esac

arch=$(uname -m)
case "$arch" in
  x86_64 | amd64) arch=x64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) echo "nerv: unsupported architecture: $arch" >&2; exit 1 ;;
esac

platform="$os-$arch"
asset="nerv-$platform.tar.gz"
url="https://github.com/$REPO/releases/latest/download/$asset"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "nerv: downloading $asset"
if command -v curl >/dev/null 2>&1; then
  curl -fsSL "$url" -o "$tmp/$asset"
elif command -v wget >/dev/null 2>&1; then
  wget -qO "$tmp/$asset" "$url"
else
  echo "nerv: need curl or wget" >&2
  exit 1
fi

mkdir -p "$NERV_HOME/bin" "$BIN_DIR"
tar -xzf "$tmp/$asset" -C "$NERV_HOME/bin"
chmod +x "$NERV_HOME/bin/nerv"
ln -sf "$NERV_HOME/bin/nerv" "$BIN_DIR/nerv"

echo "nerv: installed to $NERV_HOME/bin/nerv"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "  add $BIN_DIR to your PATH" ;;
esac
