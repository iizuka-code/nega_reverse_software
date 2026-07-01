#!/usr/bin/env bash
set -euo pipefail

# Rust (rustup) is required
if ! command -v cargo >/dev/null 2>&1; then
  # Try sourcing cargo env in case it's installed but not in PATH
  if [ -f "$HOME/.cargo/env" ]; then
    # shellcheck source=/dev/null
    source "$HOME/.cargo/env"
  fi
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo not found. Please install Rust with rustup first:"
  echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y"
  exit 1
fi

echo "=== Rust ==="
rustc --version
cargo --version

echo ""
echo "=== Build ==="
cargo build --workspace

echo ""
echo "=== Test ==="
cargo test --workspace

echo ""
echo "=== Done ==="
echo "SilverTurn build and tests passed successfully."
