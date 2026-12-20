#!/usr/bin/env bash
# Mechanical review gates (docs/engine/RULES.md, Stack conventions §6). Deterministic checks that
# prose rules kept missing. Run: ./scripts/lint-gates.sh
# Exit 1 if any gate fails. Exceptions are listed per-check with reasons.
# Gates 18-20 guard the TUI: colour ownership, both-direction view cycling,
# and history inspect-in-place. Gate 21 guards the async hot path against
# synchronous std::fs; Gate 22 guards persistence/export modules against
# non-atomic fs::write; Gate 23 checks target/release/rustress version parity
# against Cargo.toml (see each gate).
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
# compared against `end_time` by a guard within 8 lines above the call
# whose block exits the loop/function (contains break/continue/return
# in code only — string contents are dropped before scanning; a guard
# that only logs does not bound the sleep).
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
  function guard_exits(j, upto,   k,t,c,depth,seen,blk,instr3,esc3,closed) {
    blk = ""; depth = 0; seen = 0; instr3 = 0; esc3 = 0
    for (k = j; k < upto && k <= n; k++) {
      closed = 0
      for (t = 1; t <= length(a[k]); t++) {
        c = substr(a[k], t, 1)
        if (instr3) { if (esc3) esc3 = 0; else if (c == "\\") esc3 = 1; else if (c == "\"") instr3 = 0; continue }
        if (c == "\"") { instr3 = 1; continue }
        blk = blk c
        if (c == "{") { depth++; seen = 1 }
        else if (c == "}") { depth--; if (seen && depth == 0) { closed = 1; break } }
      }
      if (seen && depth == 0) break
    }
    return (blk ~ /(^|[^A-Za-z0-9_])(break|continue|return)([^A-Za-z0-9_]|$)/)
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
            if ((a[j] ~ gpat || a[j] ~ rpat) && guard_exits(j, i)) ok = 1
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
#     InvalidHeader/InvalidCookie take exactly one string literal as the
#     FULL argument expression, optionally followed by `.to_string()`
#     (any other suffix/prefix — .replace(), format!, concatenation,
#     a variable — fails); EVERY occurrence in a statement is checked,
#     so a second call on the same line cannot hide behind the first.
#     CliError::Config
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
  function find_occ(s, start,   i,c,esc) {
    i = start
    while (i <= length(s)) {
      c = substr(s, i, 1)
      if (c == "\"") {
        i++; esc = 0
        while (i <= length(s)) {
          c = substr(s, i, 1)
          if (esc) esc = 0
          else if (c == "\\") esc = 1
          else if (c == "\"") break
          i++
        }
        i++
        continue
      }
      if (substr(s, i, 14) == "InvalidHeader(" || substr(s, i, 14) == "InvalidCookie(") return i
      i++
    }
    return 0
  }
  function full_literal_at(s, p,   op,i,c,esc) {
    LIT_END = p
    op = index(substr(s, p), "("); i = p + op
    while (i <= length(s) && (substr(s, i, 1) == " " || substr(s, i, 1) == "\t")) i++
    if (substr(s, i, 7) == "String)") { LIT_END = i + 7; return 2 }
    if (substr(s, i, 1) != "\"") return 0
    i++; esc = 0
    while (i <= length(s)) {
      c = substr(s, i, 1)
      if (esc) esc = 0
      else if (c == "\\") esc = 1
      else if (c == "\"") break
      i++
    }
    if (i > length(s)) return 0
    i++
    while (i <= length(s) && (substr(s, i, 1) == " " || substr(s, i, 1) == "\t")) i++
    if (substr(s, i, 12) == ".to_string()") {
      i += 12
      while (i <= length(s) && (substr(s, i, 1) == " " || substr(s, i, 1) == "\t")) i++
    }
    c = substr(s, i, 1)
    if (c == ")") { LIT_END = i + 1; return 1 }
    if (c == ",") {
      i++
      while (i <= length(s) && (substr(s, i, 1) == " " || substr(s, i, 1) == "\t")) i++
      if (substr(s, i, 1) == ")") { LIT_END = i + 1; return 1 }
      return 0
    }
    return 0
  }
  function full_literal(s,   pos,p,r) {
    pos = 1
    while ((p = find_occ(s, pos)) != 0) {
      r = full_literal_at(s, p)
      if (r == 0) return 0
      pos = LIT_END
      if (pos <= p) pos = p + 1
    }
    return 1
  }
  { a[NR] = strip_line($0); n = NR }
  END {
    for (i = 1; i <= n; i++) {
      if (a[i] ~ /InvalidHeader\(|InvalidCookie\(/) {
        s = gather(i)
        if (!full_literal(s)) print i ": " a[i]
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

# 11. No bare `+` on ramp stage durations in the runner or TUI: u64 stage
#     fields can overflow before validate runs. Use saturating_add or
#     Config::total_duration(). Scoped to src/runner/ and src/tui/ so the
#     descriptive error string in core/config.rs is not a false positive.
#     Explicit `as f64` float conversions are excluded.
hits=$(grep -rnE "ramp_(up|down)_secs[[:space:]]*\+|steady_dur_secs[[:space:]]*\+|\+[[:space:]]*(cfg|self)\.(ramp_up_secs|steady_dur_secs|ramp_down_secs)|\b(ramp_up|ramp_down|steady)[[:space:]]*\+|\+[[:space:]]*(self\.)?(ramp_up|ramp_down|steady)\b" src/runner/ src/tui/ 2>/dev/null | grep -vE ':[0-9]+:\s*//' | grep -vE '\+[[:space:]]*(self\.)?(ramp_up|ramp_down|steady)[[:space:]]+as[[:space:]]+f64' || true)
[ -z "$hits" ]; check "no bare + on ramp stage durations" $? "$hits"

# 12. Deadline-bounded sleep_until calls; computed in the gate 8/12
#     comment-stripped pass above (hits labelled "12:"). During ramps
#     the caller additionally slices sleeps to <=50ms (see
#     docs/engine/RULES.md Load-testing domain §3); that behaviour is test-proven, not greppable.
hits=$(printf '%s\n' "$sched_hits" | grep '^12:' || true)
[ -z "$hits" ]; check "sleep_until calls are deadline-bounded" $? "$hits"

# 13. Single-owner measurement_valid (ADR-0004, MT-1): consumers read it;
#     only src/metrics/ computes it.
hits=$(grep -rnE '\.measurement_valid[[:space:]]*=' src/ --exclude-dir=metrics 2>/dev/null | grep -vE ':[0-9]+:\s*//' || true)
[ -z "$hits" ]; check "measurement_valid only assigned in src/metrics" $? "$hits"

# 14. No banned RLIMIT_AS/RLIMIT_RSS in code (ADR-0001).
hits=$(grep -rnE 'RLIMIT_AS|RLIMIT_RSS' src/ 2>/dev/null | grep -vE ':[0-9]+:\s*//' || true)
[ -z "$hits" ]; check "no RLIMIT_AS or RLIMIT_RSS in src" $? "$hits"

# 15. No discarded results/outcomes in sandbox supervisor, dialog dispatch, or dashboard.
hits=$(grep -rnE 'let _ =' src/cli/sandbox.rs src/tui/views/dashboard.rs 2>/dev/null | grep -vE ':[0-9]+:\s*//' || true)
hits2=$(grep -rnE 'let _ =.*apply_dialog_outcome' src/tui/ 2>/dev/null | grep -vE ':[0-9]+:\s*//' || true)
hits=$(printf '%s\n%s' "$hits" "$hits2" | sed '/^$/d')
[ -z "$hits" ]; check "no let _ = in sandbox.rs, dashboard.rs, or apply_dialog_outcome" $? "$hits"

# 16. History store must use bounded reads, never unbounded read_to_string.
hits=$(grep -rnE 'fs::read_to_string' src/history/ 2>/dev/null | grep -vE ':[0-9]+:\s*//' || true)
[ -z "$hits" ]; check "no unbounded fs::read_to_string in src/history" $? "$hits"

# 17. Tokio Notify::notified() must call .enable() before condition checks
#     to prevent lost wakeups.
hits=$(grep -rn '\.notified()' src/ 2>/dev/null | grep -vE ':[0-9]+:\s*//' | while IFS=: read -r f ln rest; do
  if ! sed -n "$((ln+1)),$((ln+4))p" "$f" | grep -q '\.enable()'; then
    echo "$f:$ln: $rest"
  fi
done)
[ -z "$hits" ]; check "Notify::notified() calls .enable() before await" $? "$hits"

# 18. Colour ownership. Two halves:
#     a) Color::Reset in theme.rs only inside terminal_theme()/monochrome()
#        (the two palettes that intentionally follow the terminal);
#     b) no raw Color::Rgb/Indexed/named literal anywhere else in src/tui/.
#        Views paint with theme fields, never hard-coded colours.
#     Methods are detected by their 4-space rustfmt closing brace; cfg(test)
#     mod tests is out of scope.
opaque_color_hits() {
  awk '
  { a[FNR] = $0; n = FNR }
  END {
    fn = ""
    for (i = 1; i <= n; i++) {
      L = a[i]
      if (L ~ /^[ \t]*#\[cfg\(test\)\]/) {
        j = i + 1
        while (j <= n && a[j] ~ /^[ \t]*$/) j++
        if (j <= n && a[j] ~ /^[ \t]*mod[ \t]+tests/) break
      }
      if (L ~ /^[ \t]*\/\//) continue
      if (match(L, /fn[ \t]+[A-Za-z0-9_]+/)) {
        t = L; sub(/.*fn[ \t]+/, "", t); sub(/[^A-Za-z0-9_].*/, "", t)
        fn = t
      }
      if (L ~ /Color::Reset/ && fn != "terminal_theme" && fn != "monochrome")
        print FILENAME ":" i ": " L
      if (L ~ /^    \}[ \t]*$/) fn = ""
    }
  }' src/tui/theme.rs
  for f in $(find src/tui -name '*.rs' ! -name theme.rs); do
    awk '
    { a[FNR] = $0; n = FNR }
    END {
      for (i = 1; i <= n; i++) {
        if (a[i] ~ /^[ \t]*#\[cfg\(test\)\]/) {
          j = i + 1
          while (j <= n && a[j] ~ /^[ \t]*$/) j++
          if (j <= n && a[j] ~ /^[ \t]*mod[ \t]+tests/) break
        }
        if (a[i] ~ /^[ \t]*\/\//) continue
        if (a[i] ~ /Color::(Rgb|Indexed|Red|Green|Yellow|Blue|Magenta|Cyan|Gray|DarkGray|LightRed|LightGreen|LightYellow|LightBlue|LightMagenta|LightCyan|White|Black)/)
          print FILENAME ":" i ": " a[i]
      }
    }' "$f"
  done
}
hits=$(opaque_color_hits)
[ -z "$hits" ]; check "TUI colours owned by theme.rs" $? "$hits"

# 19. Both-direction view cycling: Shift+Right AND Shift+Left handled in
#     src/tui/. A one-way binding silently traps the operator on the last
#     view. A key counts as handled when SHIFT is on its line or within the
#     6 lines above it (the modifier check precedes the match).
bidirectional_view_hits() {
  awk '
  FNR == 1 { delete lines; in_tests = 0; pending = 0 }
  {
    if (pending) {
      if ($0 ~ /^[ \t]*mod[ \t]+tests/) in_tests = 1
      if ($0 !~ /^[ \t]*$/) pending = 0
    }
    if (!in_tests && $0 ~ /^[ \t]*#\[cfg\(test\)\]/) { pending = 1; next }
    if (in_tests) next
    lines[FNR] = $0
    if ($0 ~ /KeyCode::Right/) {
      for (j = FNR; j > FNR - 7 && j >= 1; j--)
        if (lines[j] ~ /KeyModifiers::SHIFT/) { right = 1; break }
    }
    if ($0 ~ /KeyCode::Left/) {
      for (j = FNR; j > FNR - 7 && j >= 1; j--)
        if (lines[j] ~ /KeyModifiers::SHIFT/) { left = 1; break }
    }
  }
  END {
    if (!right) print "Shift+Right is not handled"
    if (!left) print "Shift+Left is not handled"
  }' $(find src/tui -name '*.rs')
}
hits=$(bidirectional_view_hits)
[ -z "$hits" ]; check "Shift+Left and Shift+Right both cycle views" $? "$hits"

# 20. History inspect stays in place: selecting or clicking a saved run must
#     not switch the active view. The only view jump allowed is the explicit
#     `r` load arm (HistoryAction::ReloadConfig); Enter must inspect in place.
history_inplace_hits() {
  awk '
  /AppView::History => match self\.history_view\.handle_key/ { active = 1; depth = 0; arm = "" }
  active {
    if ($0 ~ /HistoryAction::ReloadConfig/) arm = "reload"
    else if ($0 ~ /HistoryAction::Notice/) arm = "notice"
    else if ($0 ~ /HistoryAction::None/) arm = "none"
    if ($0 ~ /self\.view[ \t]*=/ && arm != "reload") print FILENAME ":" FNR ": " $0
    o = gsub(/\{/, "{")
    c = gsub(/\}/, "}")
    depth += o - c
    if (depth <= 0 && o + c > 0) active = 0
  }' src/tui/app.rs
  grep -qE 'KeyCode::Enter[ \t]*=>[ \t]*HistoryAction::None' src/tui/views/history.rs \
    || echo "history.rs: Enter no longer inspects in place"
}
hits=$(history_inplace_hits)
[ -z "$hits" ]; check "history inspect stays in place" $? "$hits"

# 21. No synchronous std::fs on the async hot path. executor.rs runs per
#     request and templates/engine.rs renders per request; a blocking file
#     read there parks a Tokio worker. A hit is a synchronous fs call
#     (std::fs::, aliased fs::, File::open) inside a function body unless it
#     is inside spawn_blocking(...) or the function is construction
#     (new/compile/parse/preload/...). tokio::fs is async and never matches.
#     #[cfg(test)] sections are out of scope. Char/byte literals (b'{') are
#     skipped while tracking braces, so parser code cannot desync the scan.
no_sync_fs_in_hot_path() {
  awk '
  function strip_line(s,   out,i,c,nc,instr,esc,inblock,j,sq) {
    sq = "\047"
    out = ""; instr = 0; esc = 0
    for (i = 1; i <= length(s); i++) {
      c = substr(s, i, 1); nc = substr(s, i + 1, 1)
      if (inblock) { if (c == "*" && nc == "/") { inblock = 0; i++ } continue }
      if (instr) {
        if (esc) esc = 0
        else if (c == "\\") esc = 1
        else if (c == "\"") { instr = 0; out = out "\"" }
        continue
      }
      if (c == "\"") { instr = 1; continue }
      if (c == sq) {
        # char/byte literal vs lifetime: b{ is data, &a is syntax
        if (substr(s, i + 1, 1) == "\\") {
          j = i + 2
          while (j <= length(s) && substr(s, j, 1) != sq) j++
          i = j
          continue
        }
        if (substr(s, i + 2, 1) == sq) { i = i + 2; continue }
        out = out c
        continue
      }
      if (c == "/" && nc == "/") break
      if (c == "/" && nc == "*") { inblock = 1; i++; continue }
      out = out c
    }
    return out
  }
  { line[NR] = strip_line($0); n = NR }
  END {
    depth = 0; pdepth = 0
    fn_state = 0; fn_name = ""; fn_depth = 0; pending = 0
    sb_depth = -1
    for (i = 1; i <= n; i++) {
      L = line[i]
      if (depth == 0 && L ~ /^[ \t]*#\[cfg\(test\)\]/) break

      # Function start (impl and free fns alike). A trait declaration
      # (fn x();) is discarded before it can capture later lines.
      if (fn_state == 0 && !pending && match(L, /(^|[^A-Za-z0-9_])fn[ \t]+[A-Za-z0-9_]+/)) {
        t = L; sub(/.*fn[ \t]+/, "", t); sub(/[^A-Za-z0-9_].*/, "", t)
        fn_name = t
        if (index(L, "{") && (!index(L, ";") || index(L, "{") < index(L, ";"))) {
          fn_state = 1; fn_depth = depth
        } else if (index(L, ";")) {
          fn_name = ""
        } else {
          pending = 1
        }
      } else if (pending) {
        if (index(L, "{")) { pending = 0; fn_state = 1; fn_depth = depth }
        else if (index(L, ";")) { pending = 0; fn_name = "" }
      }

      # Paren depth just inside a spawn_blocking( call on this line.
      p = index(L, "spawn_blocking")
      sb_open_at = 0
      if (p > 0) {
        for (j = p + length("spawn_blocking"); j <= length(L); j++) {
          if (substr(L, j, 1) == "(") { sb_open_at = j; break }
          if (substr(L, j, 1) !~ /[ \t]/) break
        }
      }

      # Judge synchronous fs (tokio::fs is async and removed first).
      judged = L
      gsub(/tokio::fs::[A-Za-z_]+/, "", judged)
      fs_hit = (judged ~ /fs::/ || judged ~ /File::(open|create)/)
      construction = (fn_name ~ /^(new|default|compile|compile_name|compile_once|parse|preload_literal_files|register_functions)$/)
      if (fs_hit && fn_state == 1 && sb_depth == -1 && !construction) print i ": " L

      # Update brace/paren depth and spawn_blocking state.
      for (j = 1; j <= length(L); j++) {
        c = substr(L, j, 1)
        if (c == "{") depth++
        else if (c == "}") depth--
        else if (c == "(") { pdepth++; if (j == sb_open_at) sb_depth = pdepth }
        else if (c == ")") { pdepth--; if (sb_depth != -1 && pdepth < sb_depth) sb_depth = -1 }
      }
      if (sb_depth != -1 && pdepth < sb_depth) sb_depth = -1

      if (fn_state == 1 && depth == fn_depth) { fn_state = 0; fn_name = "" }
    }
  }' "$@"
}
hits=$(no_sync_fs_in_hot_path src/runner/executor.rs src/templates/engine.rs)
[ -z "$hits" ]; check "no synchronous std::fs in async hot paths" $? "$hits"

# 22. Persistence writes must be atomic (temp file + rename), never a raw
#     fs::write to the final path: a crash mid-write must not leave a torn
#     config/history/collection/export file. Scope: src/history/,
#     src/collections/ (when present), src/export/, src/tui/theme.rs, and
#     src/cli/. A write whose line names a tmp/temp path is the allowed first
#     leg of temp+rename; history export destinations (`dest`) are caller-owned
#     output, not store persistence (documented exception). #[cfg(test)] mod
#     tests sections are out of scope; a cfg(test) item elsewhere in the file
#     does not exempt the rest.
raw_fs_write_hits() {
  for file in "$@"; do
    awk '
    { a[FNR] = $0; n = FNR }
    END {
      for (i = 1; i <= n; i++) {
        if (a[i] ~ /^[ \t]*#\[cfg\(test\)\]/) {
          j = i + 1
          while (j <= n && a[j] ~ /^[ \t]*$/) j++
          if (j <= n && a[j] ~ /^[ \t]*mod[ \t]+tests/) break
        }
        if (a[i] ~ /fs::write/) {
          line = tolower(a[i])
          if (line !~ /tmp|temp|dest/) print FILENAME ":" i ": " a[i]
        }
      }
    }' "$file"
  done
}
persistence_files=$( {
  [ -d src/history ] && find src/history -name '*.rs'
  [ -d src/collections ] && find src/collections -name '*.rs'
  [ -d src/export ] && find src/export -name '*.rs'
  [ -f src/tui/theme.rs ] && echo src/tui/theme.rs
  [ -d src/cli ] && find src/cli -name '*.rs'
} 2>/dev/null )
hits=$(raw_fs_write_hits $persistence_files)
[ -z "$hits" ]; check "no raw fs::write in persistence modules" $? "$hits"

# 23. Stale release binary check: if target/release/rustress exists, its
#     `--version` token must match `version` in Cargo.toml so pre-release/eval
#     runs never silently benchmark an outdated binary.
#     Fix on failure: ./scripts/safe-cargo.sh build --release
if [ -x target/release/rustress ]; then
  cargo_version=$(grep -m1 '^version[[:space:]]*=' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')
  bin_version=$(./target/release/rustress --version 2>/dev/null | head -n1 || true)
  bin_tok=$(printf '%s\n' "$bin_version" | awk '{print $2}')
  if [ "$bin_tok" = "$cargo_version" ]; then
    check "target/release/rustress version matches Cargo.toml ($cargo_version)" 0 ""
  else
    check "target/release/rustress version matches Cargo.toml ($cargo_version)" 1 \
      "stale release binary: got '${bin_version:-<empty>}', expected 'rustress $cargo_version'. Fix: ./scripts/safe-cargo.sh build --release"
  fi
else
  check "target/release/rustress version matches Cargo.toml (absent, skipped)" 0 ""
fi

# 24. Private temp files are created at their final mode. Opening under the
#     umask and chmod-ing afterwards leaves a readable window on credential
#     files (ADR-0011). Fix: OpenOptionsExt::mode(0o600).
mode_hits=$(grep -n 'mode(0o600)' src/core/persist.rs 2>/dev/null || true)
chmod_hits=$(grep -n 'set_permissions' src/core/persist.rs 2>/dev/null || true)
[ -n "$mode_hits" ] && [ -z "$chmod_hits" ]
check "private temp files are created 0600, never chmod'd after open" $? \
  "missing mode(0o600): ${mode_hits:-none}; chmod-after-open: ${chmod_hits:-none}"

# 25. Eval workload parity: whenever the rustress adapter raises the
#     concurrency cap it must also raise the idle pool, or sockets churn
#     against the 64-idle default (S15, 512 in flight).
if grep -q -- '--max-concurrency' benches/eval/adapters/rustress.rs 2>/dev/null \
  && ! grep -q -- '--pool-max-idle-per-host' benches/eval/adapters/rustress.rs 2>/dev/null; then
  check "eval adapter pairs max-concurrency with pool-max-idle-per-host" 1 \
    "benches/eval/adapters/rustress.rs: --max-concurrency without --pool-max-idle-per-host"
else
  check "eval adapter pairs max-concurrency with pool-max-idle-per-host" 0 ""
fi

# 26. Bruno YAML alias guard runs before the parser: alias expansion is
#     exponential and serde_yaml_ng resolves it during parse.
guard_line=$(grep -n 'first_yaml_alias(text)' src/collections/bruno.rs 2>/dev/null | head -n1 | cut -d: -f1)
parse_line=$(grep -n 'serde_yaml_ng::from_str' src/collections/bruno.rs 2>/dev/null | head -n1 | cut -d: -f1)
[ -n "$guard_line" ] && [ -n "$parse_line" ] && [ "$guard_line" -lt "$parse_line" ]
check "Bruno YAML alias guard runs before parsing" $? \
  "guard=${guard_line:-none} parse=${parse_line:-none}"

exit $fail
