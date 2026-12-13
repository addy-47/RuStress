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

# 8 + 12 share one comment-stripped pass over scheduler.rs (single small
# file; gate 7's whole-tree corpus is deliberately untouched for speed).
# Comments (// and /* */, string-aware) are stripped first, so tokens in
# comments never satisfy a gate. A call is judged on its own statement:
# gate 8 requires `cancel`/`&cancel` as the 2nd sleep_until argument
# (an unrelated `cancel` token in the window does not count); gate 12
# requires the 1st argument to be `end_time`, to contain
# `.min(end_time)` in the same call, to be a variable whose nearest
# preceding assignment statement contains `.min(end_time)`, or to be
# compared against `end_time` by a guard within 8 lines above the call.
sched_hits=$(awk '
  function strip_line(s,   out,i,c,nc,instr,esc) {
    out = ""; instr = 0; esc = 0
    for (i = 1; i <= length(s); i++) {
      c = substr(s, i, 1); nc = substr(s, i + 1, 1)
      if (inblock) { if (c == "*" && nc == "/") { inblock = 0; i++ } continue }
      if (instr) {
        out = out c
        if (esc) esc = 0; else if (c == "\\") esc = 1; else if (c == "\"") instr = 0
        continue
      }
      if (c == "\"") { instr = 1; out = out c; continue }
      if (c == "/" && nc == "/") break
      if (c == "/" && nc == "*") { inblock = 1; i++; continue }
      out = out c
    }
    return out
  }
  function trim(x,   t) { t = x; sub(/^[ \t]+/, "", t); sub(/[ \t]+$/, "", t); return t }
  function gather(st,   s2,j2,lim) {
    s2 = ""; lim = st + 5; if (lim > n) lim = n
    for (j2 = st; j2 <= lim; j2++) { s2 = s2 a[j2] " "; if (a[j2] ~ /;/) break }
    return s2
  }
  function parse_args(s,   pos,i,c,depth,instr2,esc2) {
    pos = index(s, "sleep_until("); if (pos == 0) return 0
    i = pos + length("sleep_until("); depth = 1; NA = 1; ARG[1] = ""; instr2 = 0; esc2 = 0
    for (; i <= length(s); i++) {
      c = substr(s, i, 1)
      if (instr2) {
        ARG[NA] = ARG[NA] c
        if (esc2) esc2 = 0; else if (c == "\\") esc2 = 1; else if (c == "\"") instr2 = 0
        continue
      }
      if (c == "\"") { instr2 = 1; ARG[NA] = ARG[NA] c; continue }
      if (c == "(") { depth++; ARG[NA] = ARG[NA] c; continue }
      if (c == ")") { depth--; if (depth == 0) break; ARG[NA] = ARG[NA] c; continue }
      if (c == "," && depth == 1) { NA++; ARG[NA] = ""; continue }
      ARG[NA] = ARG[NA] c
    }
    return 1
  }
  { a[NR] = strip_line($0); n = NR }
  END {
    for (i = 1; i <= n; i++) {
      if (a[i] ~ /sleep_until\(/ && a[i] !~ /fn sleep_until/) {
        s = gather(i)
        parse_args(s)
        a2 = (NA >= 2) ? trim(ARG[2]) : ""
        if (!(a2 ~ /^&?cancel$/ || a2 ~ /^&?cancel\.clone\(\)$/)) print "8:" i ": " a[i]
        ok = 0; a1 = trim(ARG[1])
        if (a1 ~ /\.min\([[:space:]]*end_time[[:space:]]*\)/) ok = 1
        else if (a1 == "end_time") ok = 1
        else if (a1 ~ /^[A-Za-z_][A-Za-z0-9_]*$/) {
          var = a1
          gpat = "(^|[^A-Za-z0-9_])" var "[[:space:]]*(>=|<=|>|<)[[:space:]]*end_time([^A-Za-z0-9_]|$)"
          rpat = "end_time[[:space:]]*(>=|<=|>|<)[[:space:]]*" var "([^A-Za-z0-9_]|$)"
          apat1 = "let[[:space:]]+(mut[[:space:]]+)?" var "[[:space:]]*=[^=]"
          apat2 = "(^|[^A-Za-z0-9_])" var "[[:space:]]*=[^=<>]"
          for (j = i - 1; j >= 1 && j >= i - 8; j--) {
            if (a[j] ~ gpat || a[j] ~ rpat) ok = 1
            if (a[j] ~ apat1 || a[j] ~ apat2) {
              ast = gather(j)
              if (ast ~ /\.min\([[:space:]]*end_time/) ok = 1
              break
            }
          }
        }
        if (!ok) print "12:" i ": " a[i]
      }
    }
  }' src/runner/scheduler.rs)
hits=$(printf '%s\n' "$sched_hits" | grep '^8:' || true)
[ -z "$hits" ]; check "sleep_until calls pass cancellation" $? "$hits"

# 9. Headless must not label service times as Latency.
hits=$(grep -nE '"[^"]*Latency' src/cli/commands/headless.rs || true)
[ -z "$hits" ]; check "no Latency label in headless output" $? "$hits"

# 10. CliError must never carry raw -H/--cookie input (credentials leak
#     into stderr, CI logs, and bug reports). Comment-stripped, positive
#     allowlist matching only the shapes present in args.rs today:
#     InvalidHeader/InvalidCookie take a string-literal reason only
#     (`"..."` must be the first token after `(`), and CliError::Config
#     takes only format!("failed to ... config file '{path}': {e}") —
#     its format string must not mention -H/--cookie and every {...}
#     interpolation must be {path} or {e}. Any variable (h, value, raw,
#     a format! arg, a positional {}) therefore fails.
hits=$(awk '
  function strip_line(s,   out,i,c,nc,instr,esc) {
    out = ""; instr = 0; esc = 0
    for (i = 1; i <= length(s); i++) {
      c = substr(s, i, 1); nc = substr(s, i + 1, 1)
      if (inblock) { if (c == "*" && nc == "/") { inblock = 0; i++ } continue }
      if (instr) {
        out = out c
        if (esc) esc = 0; else if (c == "\\") esc = 1; else if (c == "\"") instr = 0
        continue
      }
      if (c == "\"") { instr = 1; out = out c; continue }
      if (c == "/" && nc == "/") break
      if (c == "/" && nc == "*") { inblock = 1; i++; continue }
      out = out c
    }
    return out
  }
  function trim(x,   t) { t = x; sub(/^[ \t]+/, "", t); sub(/[ \t]+$/, "", t); return t }
  function gather(st,   s2,j2,lim) {
    s2 = ""; lim = st + 4; if (lim > n) lim = n
    for (j2 = st; j2 <= lim; j2++) { s2 = s2 a[j2] " "; if (a[j2] ~ /;/) break }
    return s2
  }
  { a[NR] = strip_line($0); n = NR }
  END {
    for (i = 1; i <= n; i++) {
      if (a[i] ~ /InvalidHeader\(|InvalidCookie\(/) {
        s = gather(i)
        if (s ~ /Invalid(Header|Cookie)\(String\)/) continue
        if (!(s ~ /Invalid(Header|Cookie)\([[:space:]]*"/)) print i ": " a[i]
      }
      if (a[i] ~ /CliError::Config\(/) {
        s = gather(i)
        if (!(s ~ /CliError::Config\([[:space:]]*format!\([[:space:]]*"/)) { print i ": " a[i]; continue }
        q = index(s, "\""); rest = substr(s, q + 1); fmt = ""; esc = 0
        for (t = 1; t <= length(rest); t++) {
          ch = substr(rest, t, 1)
          if (esc) { fmt = fmt ch; esc = 0; continue }
          if (ch == "\\") { fmt = fmt ch; esc = 1; continue }
          if (ch == "\"") break
          fmt = fmt ch
        }
        bad = 0
        if (index(fmt, "-H") || index(fmt, "--cookie")) bad = 1
        for (t = 1; t <= length(fmt); t++) {
          if (substr(fmt, t, 1) == "{") {
            if (substr(fmt, t + 1, 1) == "{") { t++; continue }
            rel = index(substr(fmt, t), "}"); if (rel == 0) break
            inner = trim(substr(fmt, t + 1, rel - 2))
            if (!(inner == "path" || inner == "e")) bad = 1
            t = t + rel - 1
          }
        }
        if (bad) print i ": " a[i]
      }
    }
  }' src/cli/args.rs)
[ -z "$hits" ]; check "no raw -H/--cookie interpolation in CliError" $? "$hits"

# 11. No bare `+` on ramp stage durations in the runner: u64 stage fields
#     can overflow before validate runs. Use saturating_add or
#     Config::total_duration(). Scoped to src/runner/ so the descriptive
#     error string in core/config.rs is not a false positive.
hits=$(grep -rnE "ramp_(up|down)_secs[[:space:]]*\+|steady_dur_secs[[:space:]]*\+|\+[[:space:]]*(cfg|self)\.(ramp_up_secs|steady_dur_secs|ramp_down_secs)" src/runner/ || true)
[ -z "$hits" ]; check "no bare + on ramp stage durations" $? "$hits"

# 12. Deadline-bounded sleep_until calls; computed in the gate 8/12
#     comment-stripped pass above (hits labelled "12:"). During ramps
#     the caller additionally slices sleeps to <=50ms (see
#     load-testing-domain.md §3); that behaviour is test-proven, not greppable.
hits=$(printf '%s\n' "$sched_hits" | grep '^12:' || true)
[ -z "$hits" ]; check "sleep_until calls are deadline-bounded" $? "$hits"

exit $fail
