# Backlog — 0.3.0 Handoff & Open Work

> Last updated: 2026-12-20 (0.3.0 ship-gate run). **DO NOT publish `0.3.0` yet.** `lint-gates.sh` is `23/23` PASS and `smoke` PASSes, **but** the live `full (k=5)` eval gate is **BLOCK** on the absolute `rss-slope` check (`+11.0%` vs the `+10%` bound), and the exploratory `compare (k=3)` run reports `S15`/`S24` blockers. `F3` chaos tests ran, and the GCP VM is deleted.

---

## Next Agent — MANDATORY FIRST TASK (Before Any Fixes)

1. **Conduct an honest retrospective** of why the defects below bypassed **3 review passes** (OpenCode Pass 1, OpenCode Pass 2, blind Gemini Pass 3) and **why no existing test caught them**:
   - Why did none of the 3 reviewers flag `LatencyHistogram::new()` eagerly allocating `34` `Histogram<u64>` (`~7.1 MiB`!) after `0.2.0` added the second `latency` histogram?
   - Why did no unit/integration/memory test catch a `+3.5` to `+4.5 MiB` flat RSS regression on small-body runs?
   - Why did `S32` (`infinite-bytes-capped`) fail `0/5` on **both** `0.1.3` and `0.3.0` without an engine/integration test catching the chunk-overshoot accounting bug in `src/runner/executor.rs:145-153`?
   - Why did `S23` (`low-rps-cancel`) grade CPU `µs/succ` over **1 successful request** (`9.7 ms → 14.4 ms`), turning startup histogram faulting into a `+47.9%` CPU noise spike?
   - Why did `benches/eval/report.rs` ship with no plain-English Executive Summary (17-column raw tables only)?
   - Why did the coordinator wrongly tell `qa-eng` "do NOT enable APIs" when the user explicitly authorized a GCP VM on `vox-agent-001`?
2. **Spawn a dedicated sub-agent** to execute a **brutal test-design & falsifiability review across all 4 seams** (`engine`, `cli`, `tui`, `eval`), auditing why tests missed these issues and specifying concrete missing tests/gates (per `create-test` / `mutate` standards).
3. **Only after** the retrospective + seam test audit, execute the **Pending Work** items below directly.

---

## Pending Work & Exact Root Causes (Confirmed in Source / Live JSONL)

| ID | Priority | Item | Root Cause / Exact Evidence | Required Fix |
|---|---|---|---|---|
| **R1** | **RESOLVED 2026-12-20** | **RSS regression vs `0.1.3`** — full eval: 25/25 paired scenarios improved, 0 over the `+15%` bound (worst `S13 -3.8%`) | **NOT TUI coupling** (headless never touches `src/tui/`). `src/metrics/histogram.rs:53,59` eagerly allocates `16` shards + `1` `merge_scratch` = **`17` `Histogram<u64>`** (~210 KiB each). `src/metrics/collector.rs:39-40` constructs **two** (`service_time` + `latency`) = **`34` histograms (~7.1 MiB)** eagerly even on 1-core runs. Small-body deltas: `S01` `+3,472 KiB (+30.0%)`, `S02` `+3,832 KiB (+35.1%)`, `S03` `+4,260 KiB (+35.1%)`, `S12` `+3,956 KiB (+34.0%)`. High-throughput already beats `0.1.3`: `S14` `-7,664 KiB (-14.5%)`, `S15` `-7,380 KiB (-10.5%)`, `S20` `-5,544 KiB (-11.5%)`, `S22` `-6,756 KiB (-12.5%)`. **Also investigate `S26` (`+8,156 KiB`, `+48.2%`)** — double the ~4 MiB flat jump (`23k` reqs, `X-Eval-User: {{ uuid() }}`). | Make `LatencyHistogram` shards lazy (`OnceLock<Mutex<Histogram<u64>>>`) and `merge_scratch` lazy (`Mutex<Option<Histogram<u64>>>`); `merge_into()` skips untouched shards. Expected: `34 → 4` histograms (~0.8 MiB) on 1-core runs. Re-measure `S26` after fix and resolve any remaining delta. |
| **R2** | **RESOLVED 2026-12-20** | **CPU regressions vs `0.1.3`** — full: `S24 +3.6%`, `S25 +0.9%` (bound `+15%`), `S23` CPU not evaluated (1 success < 20); worst overall `S28 +9.5%` | `target/eval/20261219-162132/trials.jsonl`: `S23` completes only **`1` ok request** (`cpu: 9.7 ms → 14.4 ms`, `+4.7 ms` — dominated by startup zeroing/page-faulting 17 extra histograms). `S24` (`1,940` reqs): `cpu: 0.157s → 0.183s` (`+26 ms`), `p99` drifted (`54.0 ms` vs oracle, `1/3` on `0.3.0`, `2/3` on `0.1.3`, `0/3` on `k6`/`oha`, `3/3` on `vegeta`). | Re-measure after `R1` lazy histograms; investigate remaining `S24`/`S25` CPU and `S24` p99 drift if still above threshold. Guard/flag tiny-request-count CPU `µs/succ` scenarios (`S23`). |
| **R3** | **RESOLVED 2026-12-20** | **`S32` (`infinite-bytes-capped`)** — full: 5/5 PASS on both sides (p99 4.2 vs 2.8 ms, RSS -10.4%) | `src/runner/executor.rs:145-153` adds the full incoming hyper chunk (`~64 KiB`) to `bytes` **before** checking `bytes > MAX_DRAINED_BODY_BYTES` (`8,388,608 B`), yielding `~8,454,090 B/req` on both sides (`drain-cap-exceeded`). | Fix honestly (keep reported `bytes` true to wire bytes read; do not fake-clamp). Either bound chunk read / stop cleanly and define grader bound as `MAX_DRAINED_BODY_BYTES + MAX_CHUNK_BYTES` (with seam test) — verify socket actually closes immediately on breach. |
| **R4** | **RESOLVED 2026-12-20** | **Executive Summary** — `docs/eval/report.md` opens `## Executive Summary` before `## Detailed Tables` (full and compare runs) | `benches/eval/report.rs` dumps 17-column raw tables at line 18 with zero plain-English summary, verdict, or competitor takeaway. | Add an auto-generated **Executive Summary** at the top of `docs/eval/report.md`: (1) Ship verdict + blockers, (2) `0.3.0` vs `0.1.3` scorecard, (3) compact 1-line-per-competitor summary, (4) skipped/unverified list. Move wide tables under `## Detailed Tables`. |
| **F3** | **RESOLVED 2026-12-20** | **GCP chaos VM** — ran on `rustress-chaos-030`; VM deleted, `instances list` 0 items (details `.scratch/qa-f3-030.md`) | `gcloud services list --enabled --project=vox-agent-001` confirmed `compute.googleapis.com` is disabled. Previous coordinator wrongly blocked `qa-eng` from enabling it. No VM exists yet. | Run `gcloud services enable compute.googleapis.com --project=vox-agent-001`, spin up temporary `e2-medium` VM (`rustress-chaos-030`, `us-central1-a`), run `tc netem` (50 ms delay + 5% loss), live cgroup `MemoryMax` kill recovery, and short high-rate sweep; **delete VM immediately after** and confirm deletion with `instances list`. |
| **R5** | **P1 (OPEN)** | **Re-run live Eval + canonical gates + H-REL** — 2026-12-20: `smoke` PASS; `full` BLOCK (`rss-slope`); `compare` exit 0 but `S15`/`S24` blockers; `lint-gates` 23/23 PASS | Must clear `R7`/`R8` first; then confirm `Ship verdict: PASS` and re-run `make check`. Rebuild `--release`, run `smoke`, `full (k=5)`, and `compare (k=3)` vs `~/.cargo/bin/rustress` (`0.1.3`) + `oha`/`vegeta`/`wrk2`/`k6`. Confirm `Ship verdict: PASS` (zero regressions, no unapproved waivers). Re-run `make check` / sequential `safe-cargo.sh` gates. Sync `docs/skills/rustress/SKILL.md` **only after** crates.io publish (`AGENTS.md §7`). |
| **R6** | **P2 (carryover)** | **Minor review items left unaddressed from Pass 1/2** | `m3` (`EX-1` field names `requests`/`success`/`failures` vs emitted `total_requests`/`total_success`/`total_fail`); `m11` (`csv.rs` puts `r.error` in both `response_message` and `failure_message`); `m13` (unused `is_finalized`, `tui_config_path_from`, `split_config_document`, v1 summary helpers); `m14` (`upsert_tui_key` table scoping/CRLF); Pass 2 #8 (collection row omitting URL vs `SPEC:175`). | Verify against SPECs during test audit and either clean up or explicitly close/waive. |
| **R7** | **P1 (BLOCK, NEW)** | **Absolute `rss-slope` fails: `+11.0%` vs the one-sided `+10%` bound** | `target/eval/20261220-061355/trials.jsonl`: post-plateau `VmHWM` median `33,680 KiB` (`S19`, ring capacity) -> `37,396 KiB` (`S20`) = `+11.0%`; plateau bound `98,304 KiB` is ok on both legs. Baseline passes the same check (`53,856 -> 43,444`, `-19.3%`). This is separate from the baseline-relative `R1` (which is clean). | Investigate ring-capacity retention growth (50k retained entries) and either reduce per-entry retention or justify a bound change through the SPEC owner. Do not weaken the grader locally. |
| **R8** | **P2 (compare, NEW)** | **Compare-tier blockers: `S15` 0/3 and `S24` accuracy 0/3** | `target/eval/20261220-063600/trials.jsonl`: `S15` ceiling-contract `0/3`, `S15` ceiling-vs-baseline median completed `41,475` vs `44,616` (99% noise floor), `S24` accuracy `0/3`. Both scenarios passed `5/5` in the full tier the same day, so 6-side compare interference or a real compare-mode regression must be distinguished. | Re-run compare (or `S15`/`S24` alone with all sides) and investigate before claiming noise. |

---

## 2026-12-20 Ship-Gate Snapshot (exact)

| Run | Verdict | Exit | JSONL |
|---|---|---|---|
| `smoke` (k=1) | **PASS** | 0 | `target/eval/20261220-061152/trials.jsonl` |
| `full` (k=5) | **BLOCK** | 1 | `target/eval/20261220-061355/trials.jsonl` |
| `compare` (k=3, baseline + 4 competitors) | exploratory (exit 0) | 0 | `target/eval/20261220-063600/trials.jsonl` |

- **Full:** sole blocker `rss-slope` (`33,680 -> 37,396 KiB`, `+11.0%` vs `+10%`). `R1` 25/25 improved; `R2` worst `S28 +9.5%`, `S23` not evaluated, `S24 +3.6%`, `S25 +0.9%`; `R3` `S32` 5/5 both; `R4` Executive Summary present.
- **Compare:** Executive Summary BLOCK on `S15` (contract `0/3`, median `41,475` vs `44,616`) and `S24` accuracy `0/3`. Competitor clean-scenario counts: k6 `4/8`, vegeta `4/8`, oha `1/8`, wrk2 `1/7`.
- **F3 (GCP VM):** netem clean run `500/500`, p50 e2e `136.6 ms`, p99 `471.8 ms`; live `MemoryMax` OOM SIGKILL under PTY (dmesg `CONSTRAINT_MEMCG`, supervisor exit 1, ECHO/ICANON restored); 20k RPS run shed honestly (invalid flagged), 8k RPS valid, p99 `52.1 ms`. **VM deleted, `instances list` 0 items.**

---

## Completed & Verified in `0.3.0` Loop (Do Not Redo)

| Area | Status | Evidence |
|---|---|---|
| **Version bump & docs** | `Cargo.toml` & `CHANGELOG.md` bumped to `0.3.0` (skipped `0.2.0` publish — `A1`); stale root `./rustress` (`0.1.0`) deleted (`A2`). | `Cargo.toml`, `CHANGELOG.md` |
| **Layer 1 — Engine** | `C5` (`TaskPanicGuard` + `task_panics` + Users join panics), `C6` (`finalize()` freeze + `abandoned_at_drain`), `C7` (`spawn_blocking` / `block_in_place` dynamic template misses), `C8` (deferred), `C10` (`run_users` `DRAIN_GRACE_SECS` backstop + `current_users()` ramp-down thinning + non-default `max_concurrency` warn), Gate 21. | `tests/engine_layer1_test.rs` (`3/3`), `docs/engine/SPEC.md` |
| **Layer 2 — CLI / Config / Storage / Schema v2** | `src/core/persist.rs` atomic `0o600`/`0o700` helper + Gate 22; `src/core/config_file.rs` unified `~/.config/rustress/config.toml` + `[tui]` migration + recoverable TUI validation; `src/collections/mod.rs` bounded XDG-only TOML store (`0o600`/`0o700`, FIFO check, credential helper); non-blocking History mtime/size/name cache; sandbox supervisor `stty -g` `Drop` guard + escape-sequence reset (`\x1b[?2004l\x1b[?1006l\x1b[?1000l\x1b[?1049l\x1b[?25h`); executed-`Config` export; `--command`+`--url` exit `2` across ALL merged tiers; `_summary.json` schema v2 (`_ms` units, URL userinfo redaction); CSV v2 + `report` v2/v1/legacy support; serde `origin` (`alias = "query"`). | `tests/cli_layer2_test.rs` (`8/8` incl. real PTY `SIGKILL`), `tests/export_report_test.rs` (`10/10`), `tests/engine_results_test.rs` (`28/28`) |
| **Layer 3 — TUI Foundations** | `EnableBracketedPaste`/`DisableBracketedPaste` solely in `src/tui/guard.rs`; `App::handle_event` / `Event::Paste`; locked minimal footer (`Ctrl+R Run`, `Shift+←/→ Views`, clickable `? Help`, global `F1`); `C1` closed observation-only; `D6`/`D7`/`D10` fixed/verified; retro Gates `18–20`. | `tests/tui_layer3_test.rs` (`7/7`), `tests/tui_test.rs` (`22/22`) |
| **Layer 4 — TUI Workbench & Gate G-V** | `src/tui/curl_import.rs` (`shlex`, zero `pest`), `src/tui/views/headers.rs` (KV editor + 5-preset Quick Picker), `src/tui/views/collections.rs` (26-col collapsible sidebar w/ `▾`/`▸` folder dropdowns, CRUD, credential warn), clickable `LOAD MODEL` radios + non-clipping copy, toggleable right Traffic Schedule drawer w/ collapsed 1-line summary + interactive `--stage` editor. Fixed 5 PNG visual defects (`V1–V5`); **all 6 real-binary PNGs passed Gate G-V**. | `public/screenshots/{setup-80x24,setup-120x34,setup-200x50,setup-light-140x36,dashboard-120x34,history-120x34}.png` |
| **Layer 5 — Eval Harness & Review Fixes** | `k6` `constant-arrival-rate`, explicit Compare caps/timeouts, dual e2e/service latency, `S17` body drain on all oracle routes (`PASS 5/5`), `S18` local TLS oracle (`TempDir` + `socat` pgid kill + `--http2`, current `PASS 5/5`), `S03`/`S21` in Compare, `wait4` rusage, `0.1.3` baseline default, `+15%` CPU/RSS regression gates + waivers, `UNVERIFIED` exit-1 on empty evidence, `docs/eval/eval-card.md` (Locust exclusion + 1-core framing). Deduped fixes from OpenCode Pass 2 + blind Gemini Pass 3 (Batches A, B, C). | `tests/eval_grader_test.rs` (`56/56`), `target/eval/20261219-{161928,162132,164338}/trials.jsonl` |
| **Canonical gates (`rustress v0.3.0`)** | `lint-gates.sh` (`22/22`), `fmt --check`, `clippy --all-targets -- -D warnings`, `env -u NO_COLOR test --all-targets` (`315` lib + all integration), `test --doc` (`1/1`), `build --examples`, `doc --no-deps` — all exit `0`. | `docs/work_log.md` |
| **F4 (HTTP/2 option path RSS)** | Plaintext `/big-ok` 8 MiB, 50 RPS, cap 16: HTTP/1.1 median `20,844 KiB` vs `--http2` median `21,308 KiB` (`+464 KiB`, `+2.2%`, noise; caveat: plaintext dummy did not negotiate h2 wire). | `scratch/qa-f3-f4.md` |

---

## Live Compare Snapshot (`k=3`, 144 trials, `target/eval/20261219-164338/trials.jsonl`)

- **Accuracy (`S01`, `S02`):** RuStress `3/3`, `vegeta` `3/3`, `k6` `3/3`; `oha` `0/3` on `S01`; `wrk2` `0/3` on `S01` (missing p99).
- **Noise floor (`S12`):** RuStress `3/3` (`1.7 ms` svc p99, `15.6 MB`), `vegeta` `3/3` (`1.3 ms`, `16.9 MB`), `k6` `3/3` (`2.4 ms`, `71.5 MB`), `oha` `2/3` (`1.4 ms`, `10.2 MB`).
- **1-core 20k ceiling (`S15`):** RuStress `3/3` (`59,985` req, `58.3 MB`, `20.8 µs/ok`, `-15.5%` RSS vs `0.1.3`), `vegeta` `3/3` (`38.7 MB`, `29.2 µs/ok`), `oha` `1/3`, `wrk2` `0/3` (`52.8k` req), `k6` `0/3` (`47.0k` req, `192.7 MB`, `66.9 µs/ok`).
- **Saturation honesty (`S03`):** RuStress `3/3`, `oha` `3/3`, `vegeta` `1/3`, `k6` `0/3` (`shed-misreported`), `wrk2` `0/3` (`shed-misreported`).
- **8 MiB big body (`S21`):** RuStress `3/3` (`17.4 MB` RSS) vs `k6` (`89.9 MB`) and `vegeta` (`249.5 MB`).
- **Closed-loop Users (`S24`):** RuStress `1/3` (`0.1.3` `2/3`, `vegeta` `3/3`, `k6` `0/3`, `oha` `0/3`).

---

## 2026-12-20 Review Hardening (fixed) & Remaining Decisions

Fixed and gated (see `docs/work_log.md` 2026-12-20): Bruno YAML alias expansion, private temp-file mode window, cURL toast query leak, template cache per-chunk budget, template double-park, detached script stdout task + script `retains_results`, systemd-normalized ceiling diagnostics, per-request URL parse, eval `wait4` `EINTR`, PTY output cap, eval pool parity, aggregation-bench `NaN` display, URL userinfo in CLI errors, `sample_of` double pass, `run_users` leftover handles, eval-card drain threshold.

| ID | Priority | Item | Why it is not fixed here |
|---|---|---|---|
| **R9** | **P1 (decision)** | `PERMIT_WAIT_MAX_LATENESS` (100 ms) exceeds the eval's `QUEUE_WAIT_MAX_MS` (10 ms). S15 compare queue wait pins at ~99.6 ms on **both** 0.1.3 and 0.3.0; full tier is ~2 ms. | Contradicts `ADR-0008`'s documented bound. Needs an ADR decision, not a local constant flip. |
| **R10** | **RESOLVED 2026-12-20** | `ResultLog::drain_vec` now does `mem::take` + `Vec::from`, which std guarantees never reallocates. | The earlier pushback was wrong: std's `From<VecDeque> for Vec` docs (verified in the installed rust-src) promise no reallocation, only O(n) movement. A pointer-reuse test pins it. |
| **R11** | **RESOLVED 2026-12-20** | S19 (`max_concurrency 256`) vs S20 (now also 256): the re-run passes `rss-slope` (`S19` 30,796 -> `S20` 29,516 KiB, high < low). | S20's concurrency mismatch was the confound; `Vec::from` in `drain_vec` also removed the export double buffer. |
| **R12** | **P2 (measurement)** | Default `pool_max_idle_per_host` 64 vs default `max_concurrency` 128. | Eval parity is now guarded by `supports_flag` (Gate 25). The product default still needs an RSS/throughput measurement.
| **R13** | **P2 (documented)** | S24 20-VU wave tolerance (`2 ms` floor). | Documented in `docs/eval/eval-card.md`. The 2026-12-20 compare re-run is 3/3 for baseline and current; the full run flaked 3/5 on both sides, so it is host noise, not a run_users defect (queue wait 0). |
| **R14** | **P1 (needs a PTY test)** | Supervisor forwards `SIGTERM` after a terminal `SIGINT`, which can be the child's second shutdown signal (force-quit). | Needs a real-TTY reproduction before changing signal policy. |
| **R15** | **P2 (measurement)** | Merge the `service_time`/`latency` shard locks into one dual histogram (M2 remainder). `Cow` fields and the script `retains_results` guards are done. | `aggregation_bench` is single-threaded, so it cannot show a lock-contention win, and the claimed `0.1.3` baseline (`46.8 ns`) has no stored measurement in this repo. A dual-shard rewrite needs a measured baseline first. |
