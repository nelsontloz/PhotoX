#!/usr/bin/env bash
# Runs all 15 mobile e2e scenarios against a real core stack (same compose
# overrides as e2e/mobile/run.sh) from the host Rust test harness.
#
#   MOBILE_E2E_BUILD=1   rebuild compose images first
#   MOBILE_E2E_KEEP=1    leave the stack running
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
MOBILE="$ROOT/apps/mobile-rs"
if [ -z "${PHOTOX_E2E_API_URL:-}" ]; then
  PORT="$(node -e "const s=require('net').createServer(); s.listen(0,'127.0.0.1',()=>{console.log(s.address().port); s.close()})")"
  PROJECT="${MOBILE_E2E_PROJECT:-photox-mobile-rs-$$-$RANDOM}"
  COMPOSE=(docker compose -p "$PROJECT" -f "$ROOT/docker-compose.yml" -f "$ROOT/docker-compose.e2e.yml" -f "$ROOT/docker-compose.mobile-e2e.yml")
  export MOBILE_E2E_CORE_PORT="$PORT"
  cleanup() {
    local status=$?
    if [ "${MOBILE_E2E_KEEP:-0}" = "1" ]; then
      echo "MOBILE_E2E_KEEP=1: leaving stack $PROJECT running on 127.0.0.1:$PORT"
    else
      "${COMPOSE[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
    fi
    exit "$status"
  }
  trap cleanup EXIT
  if [ "${MOBILE_E2E_BUILD:-0}" = "1" ]; then
    "${COMPOSE[@]}" up -d --build
  else
    "${COMPOSE[@]}" up -d
  fi
  for i in $(seq 1 180); do
    if curl -sf "http://127.0.0.1:${PORT}/health" >/dev/null 2>&1; then break; fi
    [ "$i" -eq 180 ] && { "${COMPOSE[@]}" logs --tail=40; echo "core not ready" >&2; exit 1; }
    sleep 1
  done
  export PHOTOX_E2E_API_URL="http://127.0.0.1:${PORT}"
fi

cd "$MOBILE"
cargo test --features e2e --test e2e_core -- --test-threads=1
