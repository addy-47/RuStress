# Loop-back PTY pins — B5b / B7 / F3 drained-export (0ca24bf)

Role: Test Engineer. Tests only (`tests/pty_loopback_test.rs`, 3 tests).
No production code in the commit; three MUTANT defects were seeded
transiently to prove redness and reverted (`git checkout -- src/...`,
`src/` verified clean after each).

## Harness

`script(1)`-based, extending the `help_under_pty` pattern: spawn
`script -qec <inner> /dev/null` with piped stdin/stdout, a reader task
accumulating the terminal byte stream (CSI-stripped for matching; the
wait is whitespace-insensitive because ratatui pads diff cells).
Waits are positive: screen needles with deadlines, server hit counters,
process exit with deadline. No new dependencies.

Reachable TUI scene (confirmed by a Python-pty probe before encoding):
`main.rs` routes a non-empty `--url` to headless, so the TUI is entered
with prefilled flags and no URL — `--rate/--duration/--timeout/--out`
land in the initial `Config` and prefill the form (`out_prefix` is
preserved by `RunnerView::new`). Type the URL into the focused first
field, Ctrl+R (`0x12`) starts. The typed URL is not matchable in the
diff stream (redraws interleave between cells); stream order is FIFO
and raw mode is on at first frame, so RUNNING is the acceptance proof.

## Per-pin status

| Pin | Status | Evidence |
|---|---|---|
| B7 `tui_run_with_out_prefix_exports_csv_json_and_summary` | **GREEN** | Prefilled `--out`, typed URL, Ctrl+R → RUNNING → FINISHED → Esc → exit 0; exactly csv+json+`_summary.json`; summary `total_requests > 0`, `total_fail == 0`; 3 `Exported:` notices. MUTANT (export filtered out in `tui_mode`) → RED, reverted. |
| B5b `second_ctrl_c_byte_during_drain_force_quits_130_and_restores_terminal` | **GREEN** | Stalled target (60 s handler, ≥5 in flight), both `0x03` bytes in one write. Every attempt: exit 130 < 10 s, `stty -a` on same PTY shows `icanon`+`echo` restored. Force-quit signature (130, **no files, no SUMMARY**) observed within ≤3 attempts (bounded). MUTANT (drain key arm `&& false`) → all 3 attempts drained (`files=3, summary_printed=true`) → RED, reverted. Caveat: signature needs the 2nd byte queued before drain completes; both bytes in one write + biased select made it observed 8/8 in the Python probe and attempt-0 here; the bound absorbs loaded-CI jitter without masking the mutant (mutant can never produce the signature). |
| F3 `sigint_during_tui_run_exits_130_and_exports_partial_reports` | **GREEN** | Wrapper records binary pid (`echo $$` then `exec`), `kill -INT <pid>` mid-run → exit 130 promptly, SUMMARY printed, partial triple exported, summary total within [1, hits+64]. MUTANT (`signalled = false`) → RED, reverted. |

Python-pty probe notes (pre-encoding): natural flow exit 0 with triple;
double-Ctrl+C vs stalled target exit 130, 0 files, 8/8 runs;
SIGINT-to-pid exit 130 with triple. `tcgetattr` on the PTY showed
ICANON/ECHO restored on both paths.

## Gates

- `fmt` on the new file — clean (`fmt --check` clean after final format).
- Targeted: `test --test pty_loopback_test` — 3 passed.
- Clippy `--all-targets -D warnings` — clean (one `single_match` fixed).
- One full sweep `test --all-targets --no-fail-fast` — all targets ok,
  0 failed (only pre-existing memory `#[ignore]`s).

## False-green audit (summary)

| If this silently broke… | Would the pin still pass? |
|---|---|
| Engine never runs (upstream silent) | No — B7 asserts summary totals > 0 and hits > 0; SIGINT/B5b wait on real server hit counters ≥5. |
| `tui_mode` export dropped / `out_prefix` unpreserved | No — B7 and SIGINT file-triple asserts go red (mutation-proven). |
| Drain key arm deleted | No — B5b signature impossible; 3 attempts exhaust → red (mutation-proven). |
| `signalled` plumbing dropped | No — SIGINT pin sees exit 0 (mutation-proven). |
| Terminal not restored on force-quit | No — `stty -a` token assert on the same PTY after exit. |
