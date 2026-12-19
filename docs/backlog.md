# Backlog — Open Decisions, Future Work, and Unverified Items

> Living document. This is the **only** place open items live. `docs/work_log.md` records what happened (history, append-only); specs in `docs/` record contracts; this file records everything still pending, undecided, or unverified. Add items here, never to the work log. Every item carries its source so it can be traced and closed.

Last gathered: 2026-12-19 (architect takeover doc-sync). Sources: spec "Open questions" sections, ADRs, `PRODUCT.md`, eval reports, retro on session `b2a4314e`.

## A. Owner decisions pending

| # | Item | Source / evidence |
|---|---|---|
| A1 | Publish 0.2.0 to crates.io and push? In-tree 0.2.0 is local/unpublished; crates.io serves 0.1.3. Until published, `cargo install rustress` gives 0.1.3 without the 0.2.0 flags. | `PRODUCT.md` versioning note; bump commit `8b1261f` "local only" |
| A2 | Delete the stale `./rustress` binary (0.1.0) at the repo root? It shadows the real binary in this directory and reports the wrong version. | `ls` + `./rustress --version` → `rustress 0.1.0` |

## B. Spec'd future work (locked contract, not shipped)

| # | Item | Contract |
|---|---|---|
| B1 | `_summary.json` schema v2: consistent units, run metadata, `thresholds` results. Shipped schema is v1 (latency/`p99.9` fields already ship inside v1). | export spec EX-1a **[future]** |
| B2 | `ExperimentResult.query` → `origin` rename with `#[serde(alias = "query")]` migration. Shipped field is still `query`. | core-config spec CC-17 **[future]** |
| B3 | CSV v2 column hygiene (casing/units), paired with B2. `report` keeps accepting prior layouts by header name. | export spec EX-3 **[future]** |

## C. Open questions from specs (behaviour undecided)

| # | Question | Source |
|---|---|---|
| C1 | Real-time steering of a running load from the TUI (currently observation only). | engine SPEC Architecture + tui SPEC Decisions |
| C2 | `--command` + `--url` together: command wins silently today. Tighten to a conflict error (exit 2)? | cli SPEC Open questions |
| C3 | Streaming export for very long runs (today: bounded-ring window only). | export-spec Open questions |
| C4 | Summary-schema consumers beyond the bundled `report` subcommand. | export-spec Open questions |
| C5 | Detached open-loop tasks hold no join handle; panic visibility there is an asymmetry vs Users mode. Accept, or add proof? | engine SPEC Runner Open questions |
| C6 | Requests abandoned at the drain-grace backstop can record after the final snapshot; no snapshot field marks this yet. | engine SPEC Runner Open questions |
| C7 | Dynamic-path template cache misses do file IO on the render path; `spawn_blocking` offload unexplored. | engine SPEC Templates Open questions |
| C8 | Line-offset template representation (single buffer + offsets) would cut per-line overhead structurally. Phase 2 candidate. | engine SPEC Templates Open questions |
| C9 | Summary unit suffixes (`_us` in v1) reconciled under future schema v2 (B1). | engine SPEC Metrics Open questions |

## D. Follow-up engineering (identified, not yet ticketed)

| # | Item | Source |
|---|---|---|
| D1 | Retro gates 18–22 + tests (brief step 3, red-on-defect/green-on-fix proof each): 18–20 opaque-cell paint, both-direction navigation, history-inspect-in-place (sizes 80×24/120×34/200×50); 21 ban sync `std::fs` on Tokio workers/event loop outside construction/`spawn_blocking`; 22 ban raw `fs::write` in persistence modules (shared atomic temp+rename helper, 0600 for credential stores). Plus PTY SIGKILL supervisor-restore test (ADR-0001 amendment). | retro S1/S2; 0.3.0 hardening brief; `docs/tui/RULES.md` visual gate; `docs/eval/RULES.md` §7 |
| D2 | Live competitor eval campaign for 0.2.0 (requires `k6`/`oha`/`vegeta`/`wrk2` installed). Current `docs/eval/report.md` is a dated 0.1.3 campaign record. | work_log 2026-12-19; docs/eval/SPEC.md |
| D3 | Eval `S17` body-drain **implementation** (decision locked: ADR-0012 §3 oracle hygiene — every route drains request body to EOF). | ADR-0012; `.scratch/report2.md` Q6 |
| D4 | Eval slope margin is thin (one-sided bound, allocator-variance-dominated medians). | work_log 2026-12-13 |
| D5 | `S18` TLS oracle **implementation** (decision locked: ADR-0012 §5 self-signed local oracle + `--insecure/--cacert` plumbing; ship-gate skip outcome pinned by test meanwhile). | ADR-0012; `.scratch/report2.md` Q11/Q12 |
| D6 | Leader-key timeout refreshes only on next event (reported 2026-12-13; re-verify current behaviour before ticketing). | work_log 2026-12-13 |
| D7 | Residual review yellows reported 2026-12-13: `dispatch_key` bind literals duplicated from the command registry; dashboard `scroll_offset` state unclamped. Re-verify before ticketing. | work_log 2026-12-13 |
| D8 | 0.3.0 TUI implementation tickets (decisions locked, code pending): minimal footer per ADR-0009 amendment; LOAD MODEL radio-row mouse toggle; bracketed paste in `TerminalGuard` + multi-line `Event::Paste` handling (ADR-0006 amendment); `--stage` form lock/banner + executed-Config export (`docs/tui/RULES.md` §5). | ADR-0006/0009 amendments; `.scratch/report.md` Q1/Q2/Q4 |

## E. Hygiene

| # | Item | Source |
|---|---|---|
| — | (E1 closed 2026-12-19: ADR-0006 amendment records sandbox shipped and closes the stale "future work" text.) | `docs/adr/0006` Amendment |

## F. Unverified claims

| # | Claim | Why unverified |
|---|---|---|
| F2 | TUI visual quality at 0.2.0 | No rendered-PNG pass from the real binary has been recorded since the retro gate was added (`docs/tui/RULES.md` visual gate). First pass outstanding. |
| F3 | Breaking-point / chaos testing (1M RPS sweeps, multi-hour soak, `tc netem` latency/packet-loss/TCP-reset, live cgroup OOM-kill recovery; cloud/VM recommended, generator separated from target) | Moved from `docs/handoff.md` §4 at fold time (2026-12-19); never run. Setup sketch survives only there — recreate from ADR-0001/0012 before scheduling. |
