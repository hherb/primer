#!/bin/bash
# techdebt-gate.sh — the local mirror of ci.yml's required
# `cargo test (default features)` job, for the techdebt-loop worker.
#
# It exists because the worker's permission allowlist matches on command
# PREFIX: `RUSTFLAGS=-D warnings cargo test` can never be allowlisted, so the
# env the gate needs is baked in here. Keep the steps in step with ci.yml.
#
# Run from anywhere inside a checkout or worktree: scripts/techdebt-gate.sh
set -euo pipefail
cd "$(cd "$(dirname "$0")/.." && pwd)/src"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items
RUSTFLAGS="-D warnings" cargo test --workspace --no-fail-fast
echo "techdebt-gate: all green"
