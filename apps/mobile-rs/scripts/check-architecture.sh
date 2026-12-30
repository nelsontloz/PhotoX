#!/usr/bin/env bash
# Grep-based layer guard for the Rust mobile app. Cheap, fast, and enforced in
# `scripts/verify.sh` / CI.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
FAIL=0

fail() {
  echo "ARCHITECTURE: $*" >&2
  FAIL=1
}

# 1. `unsafe` stays inside the ffi crate.
if grep -RInE '\bunsafe[[:space:]]*(fn|\{|impl|trait)' src crates/photox-core >/tmp/photox-arch-unsafe 2>/dev/null; then
  cat /tmp/photox-arch-unsafe >&2
  fail "unsafe code outside crates/photox-ffi"
fi

# 2. UI is presentation only; only shell.rs may touch App/controller APIs.
for file in src/ui/*.rs; do
  [ "$(basename "$file")" = "shell.rs" ] && continue
  if grep -nE 'crate::app::App\b|apply_action|\.tick\(|crate::infra|crate::ports' "$file"; then
    fail "$file touches App/infra/ports (only ui/shell.rs may)"
  fi
done
if grep -nE 'crate::(infra|ports)' src/ui/shell.rs; then
  fail "ui/shell.rs must only wire App, not reaching into infra/ports"
fi

# 3. App may only use infra::store.
if grep -RIn 'crate::infra::' src/app | grep -v 'crate::infra::store' >/dev/null; then
  grep -RIn 'crate::infra::' src/app | grep -v 'crate::infra::store' >&2
  fail "app layer imports infra beyond infra::store"
fi
if grep -RIn 'crate::ui' src/app >/dev/null; then
  fail "app layer imports ui"
fi

# 4. Ports depend only on model/core.
if grep -RInE '^[[:space:]]*(use|extern crate).*(crate::(infra|app|ui)|reqwest|egui)' src/ports >/dev/null; then
  fail "ports layer reached into an outer layer or an HTTP/UI crate"
fi

# 5. Model is pure domain: no app/infra/ports/ui, no HTTP/UI crates.
if grep -RInE '^[[:space:]]*(use|extern crate).*(crate::(infra|app|ports|ui)|reqwest|egui)' src/model >/dev/null; then
  fail "model layer reached into app/infra/ports/ui or HTTP/UI"
fi

# 6. Infra implements ports; never imports app/ui; only http/ uses reqwest.
if grep -RIn 'crate::\(app\|ui\)' src/infra >/dev/null; then
  fail "infra layer imports app or ui"
fi
if grep -RIn 'reqwest' src/infra --exclude=http.rs >/dev/null; then
  fail "reqwest outside infra/http.rs"
fi

# 7. Platform cfg stays in infra/** and root files (launch.rs/platform.rs/lib.rs/main.rs).
if grep -RIn 'target_os' src/model src/app src/ports src/ui >/dev/null; then
  fail "target_os cfg leaked into a platform-neutral layer"
fi

# 8. No UI variant branching.
if grep -RInE 'enum[[:space:]]+UiVariant|UiVariant' src >/dev/null; then
  fail "runtime UiVariant branching is forbidden"
fi

# 9. No YouTube/yttv-only leftovers.
if grep -RIniE 'sponsorblock|\byttv\b|SAPISIDHASH|html_escape|qrcode' src crates/photox-core crates/photox-ffi/src >/dev/null; then
  fail "yttv-only concepts remain in the PhotoX mobile crate"
fi

# 10. Private App fields.
if ! grep -A3 '^pub struct App {' src/app/mod.rs | grep -qE '^\s+inner:'; then
  fail "App::inner must stay private"
fi

# 11. E2E scenarios must never be skipped/ignored.
if grep -RInE '#\[ignore|#\[cfg_attr\(.*ignore' tests/e2e_core.rs >/dev/null; then
  fail "e2e scenario marked ignored"
fi

# 12. Android/iOS layers must not compile against host-only APIs.
if grep -RIn 'cfg(target_os' src | grep -vE 'src/(infra|launch\.rs|platform\.rs|lib\.rs|main\.rs)' >/dev/null; then
  fail "target_os cfg outside infra/root"
fi

if [ "$FAIL" -ne 0 ]; then
  echo "architecture check failed" >&2
  exit 1
fi
echo "architecture check passed"
