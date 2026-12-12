#!/usr/bin/env bash
# Mechanical review gates (stack-conventions §6). Deterministic checks that
# prose rules kept missing. Run: ./scripts/lint-gates.sh
# Exit 1 if any gate fails. Exceptions are listed per-check with reasons.
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0
check() { # name, condition-result(0=pass), hits
  if [ "$2" -eq 0 ]; then echo "PASS  $1"; else echo "FAIL  $1"; echo "$3" | head -n 20; fail=1; fi
}

# 1. cli must stay binary-only.
hits=$(grep -n "pub mod cli" src/lib.rs 2>/dev/null || true)
[ -z "$hits" ]; check "no pub mod cli in lib.rs" $? "$hits"

# 2. anyhow only in cli/ and main.rs.
hits=$(grep -rn "anyhow" src/core src/metrics src/templates src/runner src/export src/tui src/dummy 2>/dev/null | grep -v "^\s*//" || true)
[ -z "$hits" ]; check "no anyhow in library modules" $? "$hits"

# 3. No expect( in executor production code (before #[cfg(test)]).
hits=$(awk '/#\[cfg\(test\)\]/{exit} {print NR": "$0}' src/runner/executor.rs | grep "expect(" || true)
[ -z "$hits" ]; check "no expect( in executor production path" $? "$hits"

# 4. No swallowed JoinHandles. Exception: stats.rs try_send frame drops are
#    documented design (counters stay authoritative) and are not joins.
hits=$(grep -rn "let _ = .*\.await" src/runner/engine.rs src/runner/scheduler.rs src/runner/controller.rs src/cli/commands/headless.rs src/tui/app.rs 2>/dev/null || true)
[ -z "$hits" ]; check "no let _ = handle.await in lifecycle files" $? "$hits"

# 5. No per-request full-collection clone in template cache.
hits=$(grep -n "lines\.clone()" src/templates/cache.rs | grep -v "MUTANT" | grep -vE ":[0-9]+:\s*//" || true)
[ -z "$hits" ]; check "no lines.clone() in templates/cache.rs" $? "$hits"

# 6. Bytes never from content_length().
hits=$(grep -rn "content_length()" src/ 2>/dev/null || true)
[ -z "$hits" ]; check "no content_length() byte counting" $? "$hits"

# 7. Every named constant wired somewhere outside constants.rs.
dead=""
for name in $(grep -oE "pub const [A-Z_0-9]+" src/core/constants.rs | awk '{print $3}'); do
  if ! grep -rqw "$name" src/ benches/ tests/ examples/ --exclude=constants.rs 2>/dev/null; then dead="$dead $name"; fi
done
[ -z "$dead" ]; check "no dead constants in core/constants.rs" $? "dead:$dead"

# 8. Scheduler sleeps must take the cancellation token.
hits=$(grep -rn "sleep_until(" src/runner/ | grep -v "fn sleep_until" | grep -v "," || true)
[ -z "$hits" ]; check "sleep_until calls pass cancellation" $? "$hits"

# 9. Headless must not label service times as Latency.
hits=$(grep -nE '"[^"]*Latency' src/cli/commands/headless.rs || true)
[ -z "$hits" ]; check "no Latency label in headless output" $? "$hits"

exit $fail
