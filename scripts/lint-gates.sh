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

# 8. Scheduler sleeps must take the cancellation token. Window-aware:
#    rustfmt may split a call across lines, so the token may sit up to
#    3 lines after the `sleep_until(` line.
hits=$(awk '
  { a[NR] = $0; n = NR }
  END {
    for (i = 1; i <= n; i++) {
      if (a[i] ~ /sleep_until\(/ && a[i] !~ /fn sleep_until/) {
        s = ""
        for (j = i; j <= i + 3 && j <= n; j++) s = s a[j] "\n"
        if (s !~ /cancel/) print i ": " a[i]
      }
    }
  }' src/runner/scheduler.rs)
[ -z "$hits" ]; check "sleep_until calls pass cancellation" $? "$hits"

# 9. Headless must not label service times as Latency.
hits=$(grep -nE '"[^"]*Latency' src/cli/commands/headless.rs || true)
[ -z "$hits" ]; check "no Latency label in headless output" $? "$hits"

# 10. CliError must never format raw -H/--cookie input (credentials leak
#     into stderr, CI logs, and bug reports). Flag name + static reason only.
#     Bans: the quoted '{0}' header echo, passing the raw header string
#     `h`/`h.clone()` to InvalidHeader, and any `{raw}` interpolation
#     (its only uses were the InvalidCookie error formats).
hits=$(grep -nE "header '\{0\}'|InvalidHeader\(h|\{raw\}" src/cli/args.rs || true)
[ -z "$hits" ]; check "no raw -H/--cookie interpolation in CliError" $? "$hits"

# 11. No bare `+` on ramp stage durations in the runner: u64 stage fields
#     can overflow before validate runs. Use saturating_add or
#     Config::total_duration(). Scoped to src/runner/ so the descriptive
#     error string in core/config.rs is not a false positive.
hits=$(grep -rnE "ramp_(up|down)_secs[[:space:]]*\+|steady_dur_secs[[:space:]]*\+|\+[[:space:]]*(cfg|self)\.(ramp_up_secs|steady_dur_secs|ramp_down_secs)" src/runner/ || true)
[ -z "$hits" ]; check "no bare + on ramp stage durations" $? "$hits"

# 12. sleep_until call sites must be deadline-bounded. Window-aware
#     (5 lines back, 3 forward): a correct site clamps with `.min(`,
#     sleeps directly to `end_time`, or guards `>= end_time` before
#     sleeping. A bare `end_time` mention (e.g. a neighbouring call's
#     argument) does not count — only a clamp or a guard. During ramps
#     the caller additionally slices sleeps to <=50ms (see
#     load-testing-domain.md §3); that behaviour is test-proven, not greppable.
hits=$(awk '
  { a[NR] = $0; n = NR }
  END {
    for (i = 1; i <= n; i++) {
      if (a[i] ~ /sleep_until\(/ && a[i] !~ /fn sleep_until/) {
        s = ""
        for (j = i - 5; j <= i + 3; j++) if (j >= 1 && j <= n) s = s a[j] "\n"
        if (s !~ /\.min\(|>= end_time|< end_time|sleep_until\(end_time/) print i ": " a[i]
      }
    }
  }' src/runner/scheduler.rs)
[ -z "$hits" ]; check "sleep_until calls are deadline-bounded" $? "$hits"

exit $fail
