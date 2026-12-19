# Backlog — Open Decisions, Future Work, and Unverified Items

> Living document. This is the **only** place open items live. `docs/work_log.md` records what happened (history, append-only); specs in `docs/specs/` record contracts; this file records everything still pending, undecided, or unverified. Add items here, never to the work log. Every item carries its source so it can be traced and closed.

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
| C1 | Real-time steering of a running load from the TUI (currently observation only). | architecture-spec, tui-spec Decisions |
| C2 | `--command` + `--url` together: command wins silently today. Tighten to a conflict error (exit 2)? | cli-spec Open questions |
| C3 | Streaming export for very long runs (today: bounded-ring window only). | export-spec Open questions |
| C4 | Summary-schema consumers beyond the bundled `report` subcommand. | export-spec Open questions |
| C5 | Detached open-loop tasks hold no join handle; panic visibility there is an asymmetry vs Users mode. Accept, or add proof? | runner-scheduling-spec Open questions |
| C6 | Requests abandoned at the drain-grace backstop can record after the final snapshot; no snapshot field marks this yet. | runner-scheduling-spec Open questions |
| C7 | Dynamic-path template cache misses do file IO on the render path; `spawn_blocking` offload unexplored. | templates-spec Open questions |
| C8 | Line-offset template representation (single buffer + offsets) would cut per-line overhead structurally. Phase 2 candidate. | templates-spec Open questions |
| C9 | Summary unit suffixes (`_us` in v1) reconciled under future schema v2 (B1). | metrics-telemetry-spec Open questions |

## D. Follow-up engineering (identified, not yet ticketed)

| # | Item | Source |
|---|---|---|
| D1 | Retro gates 18–20 + TUI render/key tests: opaque-cell paint (root `theme.bg`, cards `theme.surface`), both-direction navigation from every view, history-inspect-stays-in-place; sizes 80×24, 120×34, 200×50. Super-session `b2a4314e` S1/S2 deterministic follow-up. | retro S1/S2; `cli-and-tui.md` §7 |
| D2 | Live competitor eval campaign for 0.2.0 (requires `k6`/`oha`/`vegeta`/`wrk2` installed). Current `docs/eval/report.md` is a dated 0.1.3 campaign record. | work_log 2026-12-19; eval-card |
| D3 | Eval `S17 route_noop` body-drain fix (deferred eval follow-up). | work_log 2026-12-19 |
| D4 | Eval slope margin is thin (one-sided bound, allocator-variance-dominated medians). | work_log 2026-12-13 |
| D5 | `S18` HTTPS ceiling scenario has no TLS oracle in the harness; permanently `skipped-unverified`. | eval report Unverified sections |
| D6 | Leader-key timeout refreshes only on next event (reported 2026-12-13; re-verify current behaviour before ticketing). | work_log 2026-12-13 |
| D7 | Residual review yellows reported 2026-12-13: `dispatch_key` bind literals duplicated from the command registry; dashboard `scroll_offset` state unclamped. Re-verify before ticketing. | work_log 2026-12-13 |

## E. Hygiene

| # | Item | Source |
|---|---|---|
| E1 | ADR-0006 still says the sandbox supervisor "remains future work". Sandbox shipped in 0.2.0 (ADR-0001). Amend ADR-0006 with a dated note (ADRs are otherwise immutable). | `docs/adr/0006` Consequences |

## F. Unverified claims

| # | Claim | Why unverified |
|---|---|---|
| F2 | TUI visual quality at 0.2.0 | No rendered-PNG pass from the real binary has been recorded since the retro gate was added (`cli-and-tui.md` §7). First pass outstanding. |
