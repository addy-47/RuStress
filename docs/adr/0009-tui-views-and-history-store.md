# ADR-0009 — TUI views, Quick Guide modal, and bounded local history store

- **Boundary:** tui. **Spec:** docs/tui/SPEC.md.

- **Status:** Accepted (2026-12-19, owner decision). Target: 0.2.0 (`docs/tui/SPEC.md`).
- **Context:** Operators need to configure runs, watch live telemetry, and inspect/compare past runs without leaving the terminal. Adding a 4th view for documentation or auto-popping onboarding tours adds chrome and friction. Storing unlimited run history would violate P0 bounded memory/disk invariants.

## Decision

1. **Exactly 3 top-level views:**
   - `[1] Setup` — config form, presets, traffic profile preview, and working inline help/error box.
   - `[2] Live Dashboard` — live RPS, service-time, and end-to-end latency sparklines, status breakdown, bytes, errors, measurement validity, and progress.
   - `[3] History & Reports` — list, inspect, compare, export, and re-run past runs.
2. **Quick Guide is a modal, not a 4th view:**
   - Triggered by `?` (outside text inputs), `F1`, `Ctrl+B h`, and Command Palette (`Ctrl+P`).
   - **No auto-popping onboarding tour.** Operators open it on demand.
   - **`Ctrl+?` is not bound by default:** standard terminal byte encoding without the kitty keyboard protocol cannot reliably distinguish `Ctrl+?` from `Ctrl+_` / `0x1F` across terminals.
3. **Bounded local history store:**
   - Default directory: `$XDG_DATA_HOME/rustress/runs/` (fallback `~/.local/share/rustress/runs/`).
   - Named constants in `core/constants.rs`: `MAX_HISTORY_ENTRIES = 500`, `MAX_HISTORY_TOTAL_BYTES = 52_428_800` (50 MiB). Oldest entries are pruned automatically on write to stay within both bounds.
   - Every stored run summary persists metadata: `url`, `method`, `mode`, `target`, `duration`, `timestamp`, `measurement_valid`.
   - Operators can also import/inspect external `--out` files directly inside View `[3]`.

## Consequences

- (+) Clear 3-view mental model; no modal spam on first launch; bounded disk footprint.
- (+) Re-running or comparing historical runs requires no shell archaeology.
- (−) History pruning drops the oldest runs past 500 entries or 50 MiB. Explicit `--out` exports remain untouched because they are user-owned files outside the store.

## Amendment (2026-12-19, doc-hardening retro)

- **Footer lock (0.3.0):** the status footer is fixed — bottom-left: run state + `Shift+←/→` view navigation; bottom-right: `?` Help. No additional always-on footer widgets without an ADR note (the 0.2.0 churn loop, retro S10).
- **Non-blocking history loading (0.3.0):** `[3] History` must not synchronously parse the full store directory on the event-loop thread (0.2.0 `list()` cost is O(all files on disk), run at startup and on every view switch). Loading moves off-loop (`spawn_blocking` or incremental) behind the existing 500-entry/50 MiB bounds; correctness of bounds is unchanged.
- **History replay, cross-run trends, compare, filter & clickable Export (0.3.0):**
  - `HistoryEntry` carries an optional bounded replay array (`#[serde(default)]` for backward compatibility): `sparkline_rps: Vec<u64>` and `sparkline_p99_ms: Vec<u64>`, each capped at `MAX_HISTORY_SPARKLINE_POINTS = 60` in `core/constants.rs` (`2 × 60 × 8 B ≈ 960 B` raw; worst case `500 × ~1 KiB ≈ 500 KiB` across the store, well within `MAX_HISTORY_TOTAL_BYTES = 50 MiB`).
  - `[3] History` adds always-visible clickable `[Load] [Export] [Delete]` chips (disabled when empty), URL/method filter, side-by-side compare (`c` / `[Compare]`), cross-run endpoint trend sparkline, and single-run replay charts when sparkline points are present.
  - `[2] Live Dashboard` adds a clickable `[Export]` chip (enabled once a run has data) that writes the run summary JSON to the current directory immediately without requiring `--out` at launch.
