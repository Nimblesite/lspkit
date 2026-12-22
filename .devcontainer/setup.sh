#!/usr/bin/env bash
# Installs what this repo's checks need. Run by the cloud environments of Claude Code (environment and
# SessionStart hook), Google Antigravity (.agents/environment.json) and Codex, so it must be safe to rerun.
# Every tool lands in /usr/local/bin, so no shell needs its PATH changed.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export DEBIAN_FRONTEND=noninteractive

as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo --preserve-env=DEBIAN_FRONTEND "$@"; fi; }

apt_packages() {
  local package missing=()
  for package in "$@"; do dpkg -s "$package" >/dev/null 2>&1 || missing+=("$package"); done
  [ "${#missing[@]}" -gt 0 ] || return 0
  as_root apt-get update -qq
  as_root apt-get install -y -qq --no-install-recommends "${missing[@]}" >/dev/null
}

# <url> <sha256>: installs every program in a release archive into /usr/local/bin.
release() {
  local tmp
  tmp=$(mktemp -d)
  curl -fsSL --retry 3 -o "$tmp/archive" "$1"
  echo "$2  $tmp/archive" | sha256sum --check --quiet
  mkdir "$tmp/out"
  tar -xf "$tmp/archive" -C "$tmp/out"
  find "$tmp/out" -type f -perm -u+x -print0 | as_root xargs -0 install -m 755 -t /usr/local/bin
  rm -rf "$tmp"
}

[ "$(uname -m)" = x86_64 ] || { echo "Only x86_64 Linux is supported, as in CI" >&2; exit 1; }

apt_packages build-essential curl jq pkg-config strace xz-utils

# Versions come from the files CI reads.
RUST=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
TYPEDIAGRAM=$(grep -om1 'typediagram@[0-9.]*' .github/workflows/ci.yml)

rust() {
  if ! command -v rustup >/dev/null && [ ! -x "$HOME/.cargo/bin/rustup" ]; then
    curl -fsSL --retry 3 https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal --default-toolchain "$RUST" >/dev/null
  fi
  local tool
  for tool in "$HOME"/.cargo/bin/{rustup,cargo,rustc,rustdoc,rustfmt,cargo-fmt,cargo-clippy,clippy-driver}; do
    [ ! -x "$tool" ] || as_root ln -sfn "$tool" "/usr/local/bin/${tool##*/}"
  done
  rustup toolchain install "$RUST" --profile minimal -c rustfmt,clippy,llvm-tools-preview >/dev/null
  cargo fetch --locked --quiet
}

cargo_tools() {
  local gh=https://github.com
  cargo-llvm-cov llvm-cov --version >/dev/null 2>&1 || release "$gh/taiki-e/cargo-llvm-cov/releases/download/v0.9.4/cargo-llvm-cov-x86_64-unknown-linux-gnu.tar.gz" \
    d01fe75620737e7319bedcee93cd3a44d312ed0c0702cff6d4ea3e1a1f98b482
  command -v cargo-nextest >/dev/null || release "$gh/nextest-rs/nextest/releases/download/cargo-nextest-0.9.154/cargo-nextest-0.9.154-x86_64-unknown-linux-gnu.tar.gz" \
    4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31
}

lean() {
  if [ ! -x "$HOME/.elan/bin/elan" ]; then
    local tmp
    tmp=$(mktemp -d)
    curl -fsSL --retry 3 -o "$tmp/elan.tar.gz" https://github.com/leanprover/elan/releases/download/v4.5.0/elan-x86_64-unknown-linux-gnu.tar.gz
    echo "797beeb1244d07a6887942f85b32b5c03339c5a69adbb24ffa6ca747eb6bd5e4  $tmp/elan.tar.gz" | sha256sum --check --quiet
    tar -xzf "$tmp/elan.tar.gz" -C "$tmp"
    "$tmp/elan-init" -y --no-modify-path --default-toolchain none >/dev/null
    rm -rf "$tmp"
  fi
  as_root ln -sfn "$HOME/.elan/bin/lean" /usr/local/bin/lean
  as_root ln -sfn "$HOME/.elan/bin/lake" /usr/local/bin/lake
  (cd proofs && lake --version >/dev/null)
}

node_packages() {
  local dir
  typediagram --version 2>/dev/null | grep -qF "${TYPEDIAGRAM#*@}" ||
    as_root env "PATH=$PATH" npm install -g --no-audit --no-fund "$TYPEDIAGRAM" >/dev/null
  local bin
  bin=$(npm prefix -g)/bin/typediagram
  [ "$bin" = /usr/local/bin/typediagram ] || as_root ln -sfn "$bin" /usr/local/bin/typediagram
  for dir in website packages/lsp-profiler-ui; do
    [ "$dir/node_modules/.package-lock.json" -nt "$dir/package-lock.json" ] || npm ci --prefix "$dir" --no-audit --no-fund >/dev/null
  done
}

pids=()
for step in rust cargo_tools lean node_packages; do "$step" & pids+=("$!"); done
for pid in "${pids[@]}"; do wait "$pid"; done
