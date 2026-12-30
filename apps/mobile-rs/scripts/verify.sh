#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo fmt --check
cargo clippy --all-targets --features e2e -- -D warnings
cargo test --features testkit
./scripts/check-architecture.sh
./scripts/e2e.sh
