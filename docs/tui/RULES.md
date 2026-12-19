# TUI RULES — RuStress

Implementer invariants for the terminal surface: terminal safety (P0), signal paths, exit precedence, and the visual verification gate. This is the backend/test/QA read set for TUI work; the matching contract lives in `docs/tui/SPEC.md` (architect and reviewer only).

Folded verbatim from the former CLI/TUI rule file (terminal-safety and visual-gate sections).

## Terminal safety (P0)

### 5. Terminal safety (P0, this repo)

- All terminal takeover lives behind `tui::TerminalGuard` (`enable_raw_mode`, alternate screen, mouse capture). Teardown is in `Drop` — `?`, panic, early return, and SIGINT must all restore the terminal.
- **Process signals are a P0 path, not a key event (F-01).** One shared async `shutdown_signal()` helper (`ctrl_c` + Unix `SIGTERM`) races the TUI loop and the headless monitor loop. On signal: break loop, join input task, drain via controller shutdown, exit `130`. Review greps for this helper in `tui/app.rs`, `headless.rs`, and `main.rs`. A future `sleep_until` in the scheduler selects against cancellation the same way — no unguarded long sleeps. Scheduler waits are additionally deadline-bounded and ramp-sliced; see `docs/engine/RULES.md` §3.
- **Exit precedence parity (0.1.3 retro):** `130 > 1 > 0` everywhere. `run_tui` returns the signal marker before the measurement-invalid marker, exactly as headless and `main.rs` do: a signalled run that also shed requests exits `130`, never `1`. Reordering these arms in one path only is a defect class — check all three sites.
- **Overlay fits 80×24 (0.1.3 retro):** clamp the status-overlay width to the frame *before* the visibility guard, so a ≥100-char error still renders at the minimum 80×24 terminal size. Guarding on the unclamped width first makes long errors invisible exactly on small terminals — the terminals where they matter most.
- TUI launch requires both stdin and stdout TTY. Non-TTY with no URL/command prints a usage hint to stderr and exits `2`. Banner text strips ANSI when stdout is not a TTY or `NO_COLOR` is set.
- TUI controls speak truth (spec TU-5/TU-6 win over this summary): no global digit keys while a text field is focused (digits `1`–`3` type into fields); `Ctrl+B 1/2/3` leader jumps and `Shift+Left/Right` cycle views; `Esc` closes the top dialog first, then quits from a root view; `Ctrl+R` starts/restarts and refreshes dashboard config from the new run; `get_config()` preserves CLI timeout/concurrency/pool values.
- `panic = "abort"` is banned in every profile (skips `Drop`). Headless mode never touches the terminal. The render/input loop must never block on network or worker tasks.
- A process-level kill (sandbox/`rlimit`, ADR-0001) must never be able to skip the guard: enforced limits apply to a child worker, never to the terminal-owning supervisor in the same process.
- **Hidden-field honesty (0.3.0 retro S2):** an active `Config` field that overrides visible form fields (e.g. launch-time `--stage` profiles overriding the ramp/duration inputs) must either be editable in the form or visibly lock/banner the overridden controls — dead controls that silently do nothing are a defect. Post-TUI summary/export must use the *executed* `Config` (post-form-edit), never the launch clone.

## Visual verification gate

### 7. Visual verification gate (retro, session `b2a4314e`)

A version bump, release claim, or "TUI looks right" sign-off without rendered evidence is fake completion (S1, three recurrences in that session).

- Render the **real binary** (not `TestBackend` alone) to PNG at 80×24, 120×34, and 200×50 before any sign-off. A human/lead eyeballs every frame against the **mandatory checklist** below; text-buffer assertions alone do not substitute:
  1. **Binary version parity:** `./target/release/rustress --version` matches `Cargo.toml` before any screenshot or manual QA capture (never judge stale binaries).
  2. **Inner padding:** every bordered panel across **all 3 views** (`Setup`, `Dashboard`, `History`, incl. Collections sidebar) has `>= 1` column horizontal padding (`>= 1` row vertical on spacious `>= 120×34` frames); zero text touches a border glyph.
  3. **Zero background bleed:** outside card borders `cell.bg == theme.bg`; inside card inner rects `cell.bg == theme.surface` (no lighter horizontal bands extending past borders).
  4. **Modal backdrop dimming:** overlays visibly dim rendered cells outside `dialog.area`.
  5. **Destructive-action safety:** single `d`/`Delete` in Collections or History opens a confirmation modal defaulting to `No`, never deleting immediately.
  6. **Active graph captures:** before shipping UI/graph changes, capture real-binary PNGs showing non-idle graphs across flat RPS, ramp, multi-stage, closed-loop VUs, error mix, and saturation/shedding (plus History).
- Opaque themes paint every cell: root canvas `bg = theme.bg`, KPI/card cells `bg = theme.surface`. A KPI card showing wallpaper/transparent background is a P1 defect, not polish.
- Every advertised key is exercised in both directions where paired (`Shift+Left` **and** `Shift+Right`, leader `Ctrl+B 1/2/3` from every view); history click/`Enter` inspects in place and never jumps views.
- A user-reported visual defect lands as a failing render/key test or an explicit waiver line in `docs/work_log.md` — never a silent fix (retro S8).
