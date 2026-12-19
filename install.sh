#!/bin/sh
# nerv bootstrap: installs the nerv binary from GitHub Releases for this platform.
set -eu

REPO="${NERV_REPO:-Riclud/nerv}"
NERV_HOME="${NERV_HOME:-$HOME/.local/share/nerv}"
BIN_DIR="${NERV_BIN_DIR:-$HOME/.local/bin}"

if [ -t 1 ] && [ -z "${NO_COLOR:-}" ]; then
  BOLD=$(printf '\033[1m')
  DIM=$(printf '\033[2m')
  RESET=$(printf '\033[0m')
  GREEN=$(printf '\033[32m')
  CYAN=$(printf '\033[36m')
  YELLOW=$(printf '\033[33m')
  RED=$(printf '\033[31m')
else
  BOLD=""
  DIM=""
  RESET=""
  GREEN=""
  CYAN=""
  YELLOW=""
  RED=""
fi

say() {
  printf '%s\n' "$*"
}

step() {
  printf '%s→%s %s\n' "$CYAN" "$RESET" "$*"
}

ok() {
  printf '%s✓%s %s\n' "$GREEN" "$RESET" "$*"
}

warn() {
  printf '%s!%s %s\n' "$YELLOW" "$RESET" "$*"
}

fail() {
  printf '\n%snerv:%s %s\n' "$RED" "$RESET" "$*" >&2
  exit 1
}

printf '\n  %snerv%s  %ssmall JavaScript and TypeScript runtime in Rust%s\n\n' "$BOLD" "$RESET" "$DIM" "$RESET"

os=$(uname -s | tr 'A-Z' 'a-z')
case "$os" in
  linux) os=linux ;;
  darwin) os=macos ;;
  *) fail "unsupported OS: $os (supported: Linux, macOS)" ;;
esac

arch=$(uname -m)
case "$arch" in
  x86_64 | amd64) arch=x64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) fail "unsupported architecture: $arch (supported: x64, arm64)" ;;
esac

platform="$os-$arch"
asset="nerv-$platform.tar.gz"
url="https://github.com/$REPO/releases/latest/download/$asset"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

step "platform: $BOLD$platform$RESET"
step "downloading $asset"

if command -v curl >/dev/null 2>&1; then
  curl -fsSL --retry 3 --retry-delay 1 "$url" -o "$tmp/$asset" || fail "could not download $url"
elif command -v wget >/dev/null 2>&1; then
  wget -qO "$tmp/$asset" "$url" || fail "could not download $url"
else
  fail "need curl or wget to download nerv"
fi

mkdir -p "$tmp/unpack" "$NERV_HOME/bin" "$BIN_DIR"
tar -xzf "$tmp/$asset" -C "$tmp/unpack" || fail "could not extract $asset"
cp "$tmp/unpack/nerv" "$NERV_HOME/bin/nerv"
chmod +x "$NERV_HOME/bin/nerv"
ln -sf "$NERV_HOME/bin/nerv" "$BIN_DIR/nerv"

ok "installed ${BOLD}nerv${RESET} ($platform)"
say ""
say "  ${DIM}binary${RESET}   $BIN_DIR/nerv"
say "  ${DIM}home${RESET}     $NERV_HOME/bin/nerv"
say ""
say "  Try it:  ${CYAN}nerv run hello.ts${RESET}"

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *)
    say ""
    warn "$BIN_DIR is not on your PATH. Add it:"
    say "    export PATH=\"$BIN_DIR:\$PATH\""
    ;;
esac
say ""
