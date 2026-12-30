#!/bin/sh
# Installs afk, or a newer version of it: curl -fsSL https://edvin.github.io/afk/install.sh | sh
# AFK_BIN is the folder it goes in (~/.local/bin), AFK_VERSION the version (the latest, else like 0.1.0).
set -eu

say() { printf '%s\n' "$*"; }
stop() { say "afk: $*" >&2; exit 1; }

main() {
  case "$(uname -s) $(uname -m)" in
    "Linux x86_64") what=afk-linux-x86_64 ;;
    "Linux aarch64" | "Linux arm64") what=afk-linux-aarch64 ;;
    "Darwin arm64") what=afk-macos-aarch64 ;;
    # A shell under Rosetta says x86_64 on Apple's own chips too.
    "Darwin x86_64") if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then what=afk-macos-aarch64; else what=afk-macos-x86_64; fi ;;
    *) stop "there's no ready-made afk for $(uname -s) on $(uname -m). See https://edvin.github.io/afk/docs/start.html" ;;
  esac
  if [ "$(uname -s)" = Linux ] && ! command -v systemd-run >/dev/null 2>&1; then stop "it needs systemd on Linux, and that isn't here."; fi

  from=https://github.com/edvin/afk/releases
  if [ -n "${AFK_VERSION:-}" ]; then from=$from/download/v${AFK_VERSION#v}; else from=$from/latest/download; fi
  from=${AFK_FROM:-$from}
  bin=${AFK_BIN:-$HOME/.local/bin}
  mkdir -p "$bin"
  # In the same folder, so that it takes the old one's place in one step.
  tmp=$(mktemp -d "$bin/.afk-install.XXXXXX")
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' INT TERM

  say "Fetching $what"
  get "$from/$what" "$tmp/afk"
  get "$from/SHA256SUMS" "$tmp/sums"
  want=$(awk -v f="$what" '$2 == f { print $1 }' "$tmp/sums")
  if command -v sha256sum >/dev/null 2>&1; then have=$(sha256sum "$tmp/afk"); else have=$(shasum -a 256 "$tmp/afk"); fi
  [ -n "$want" ] && [ "$want" = "${have%% *}" ] || stop "what was fetched isn't what was released (its checksum differs). Nothing is installed."

  chmod 755 "$tmp/afk"
  "$tmp/afk" version >/dev/null || stop "it doesn't run on this machine. Nothing is installed."
  mv -f "$tmp/afk" "$bin/afk"
  say "$("$bin/afk" version) is in $bin"

  # Sessions that are running go on with the new version.
  if [ "$("$bin/afk" ls --json)" != "[]" ]; then "$bin/afk" upgrade </dev/null || say "Those stay on the version they have."; fi
  case ":$PATH:" in
    *":$bin:"*) say "Start with: afk" ;;
    *) say "$bin isn't on your PATH yet. Add this to your shell's settings (~/.zshrc or ~/.bashrc):"; say "  export PATH=\"$bin:\$PATH\"" ;;
  esac
  if [ "$(uname -s)" = Linux ] && [ "$(loginctl show-user "$(id -u)" -p Linger --value 2>/dev/null || true)" = no ]; then
    say "For sessions that go on when you log out: sudo loginctl enable-linger $(id -un)"
  fi
}

get() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL -o "$2" "$1" || stop "couldn't fetch $1"
  elif command -v wget >/dev/null 2>&1; then wget -qO "$2" "$1" || stop "couldn't fetch $1"
  else stop "it takes curl or wget to fetch it."; fi
  [ -s "$2" ] || stop "couldn't fetch $1"
}

# Last, so that nothing is done by half of this file.
main
