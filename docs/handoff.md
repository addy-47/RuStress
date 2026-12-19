# RuStress Handoff — `0.2.0` Local State (2026-12-19)

> **Update 2026-12-19 (architect takeover):** items decided/corrected since this handoff are removed or pointer-replaced below — unified config format + constants boundary (**ADR-0010**), collections/cURL (**ADR-0011**), eval parity (**ADR-0012**), footer lock (ADR-0009 amendment), bracketed-paste scope (ADR-0006 amendment), `??`-in-URL mechanism (`.scratch/report.md` Q1), VU spawn ramping already exists when `ramp_up_secs > 0` (`.scratch/report.md` Q12). Still-open items live in `docs/backlog.md`; still-pending implementations from §3 are tracked there as D8. `docs/cli-and-sandbox-spec.md` no longer exists (folded into `cli-spec.md`).

> Clean handoff for the next agent. **Local commits only** — nothing has been pushed to GitHub or published to crates.io. Do **not** execute `src/` changes from this file without owner alignment first.

---

## 1. Current Repository State

- **Version:** `0.2.0` (`Cargo.toml`, `PRODUCT.md`, `CHANGELOG.md`)
- **Branch / commits (ahead of `origin/master` `bea0be3`):**
  - `eddbfe7` — `0.1.4` glossary, ADRs (`0001`, `0002`, `0009`), `DESIGN.md`, and specs
  - `6c019c1` — `0.1.5 + 0.1.6` CLI flags/durations/env/thresholds/`--json`/TLS + native sandbox/watchdog + lint gates 13–15
  - `e39f6c1` — `0.1.7` 3-view TUI revamp, WCAG themes, Quick Guide modal, bounded history store + lint gate 16
  - `6cf250f` — `0.1.8` end-to-end `latency` histogram, `Notify` drain barrier, compact `CachedLines`, multi-stage ramps + lint gate 17
  - `ec6ab39` — `0.1.9` eval harness overhaul (ship-gate fix, oracle arrival rate, `/chunked`, `/error-mix`, `/infinite-fast`, adapter parity, S17 diagnosis)
  - `8b1261f` — `0.2.0` version bump
  - `682f2c0` — Impeccable TUI polish (`PrevView`/`NextView`, opaque cards, History inspect-in-place, 3-col Quick Guide, test history isolation)
  - `5760db3` — charcoal/cream themes, 7 palettes, `RuStress` wordmark, responsive Setup, `README.md` 0.2.0
  - `b9a22b1` — screenshots added to `public/screenshots/` (trimmed to 3 dark images & integrated inline in `README.md` in this handoff commit)
- **Installed global binary:** `/home/addy/.local/bin/rustress` is **`0.1.3`** (older than local `target/release/rustress` which is `0.2.0`).
- **Release binary size (confirmed):** `target/release/rustress` = **`8.7 MB`** stripped (`opt-level = 3`, `lto = "thin"`).
- **Last verified gates (at `5760db3`):**
  - `./scripts/lint-gates.sh`: **17/17 PASS**
  - `./scripts/safe-cargo.sh fmt --check`: **PASS**
  - `./scripts/safe-cargo.sh clippy --all-targets -- -D warnings`: **PASS (0 warnings)**
  - `./scripts/safe-cargo.sh test --lib --test tui_test`: **237/237 `lib`, 22/22 `tui_test`**
  - `./scripts/safe-cargo.sh build --release`: **PASS**
  - Earlier full-suite gate at `8b1261f`: `test --all-targets`, `test --doc`, `build --examples`, `doc --no-deps`, and `publish --dry-run` all exited `0`.

---

## 2. Fresh-System Footprint & Stored Artifacts (Confirmed)

On a fresh install (`cargo install rustress` or copying the binary):

| Artifact | Location | Size / Bound | When Created |
|---|---|---|---|
| Binary | `$CARGO_HOME/bin/rustress` (or chosen path) | **8.7 MB** | On install |
| TUI theme config | `$XDG_CONFIG_HOME/rustress/tui.toml` (fallback `~/.config/rustress/tui.toml`; override `RUSTRESS_TUI_CONFIG_DIR`) | < 1 KB | Only when picking a theme in TUI |
| Run history store | `$XDG_DATA_HOME/rustress/runs/*.json` (fallback `~/.local/share/rustress/runs/`; override `RUSTRESS_DATA_DIR`) | Bounded: max **500** entries / **50 MiB** total / **1 MiB** per file (`src/core/constants.rs`) | After a completed TUI run with `requests > 0` |
| Explicit exports | `<prefix>_<ts>.csv`, `.json`, `_summary.json` | Bounded by `RESULT_RING_CAPACITY` (50k ring) for CSV/JSON; ~1 KB for summary | Only when `--out <prefix>` is passed |

**Zero hidden files, zero daemons, zero background services, zero `.rustress/` directory.** Note: 11 old test files from before `tests/tui_test.rs` isolation still sit in `~/.local/share/rustress/runs/` (owner can clear with `rm -f ~/.local/share/rustress/runs/*.json`).

---

## 3. Open Bugs & UX Defects Reported by Owner (Must Fix Next)

From the owner's latest live screenshot (`120+` col terminal, `target/release/rustress` `0.2.0`):

1. **Bottom footer bar clutter (`src/tui/app.rs`, `src/tui/commands.rs`):** *decision locked* — minimal footer (bottom-left Run + `Shift+←/→` nav; bottom-right `?` Help) per ADR-0009 amendment 2026-12-19. Implementation tracked in `docs/backlog.md` D8.
2. **`LOAD MODEL` radio rows focus-only on click (`src/tui/views/runner.rs`):** *implementation pending, backlog D8* (mechanism in `.scratch/report.md` Q2). Original note:
   - Clicking the `(*) RPS` or `( ) VUs` radio rows does not toggle/select them; currently only `Space` works when the box is focused.
   - Make both radio rows clickable directly via mouse AND clearly indicate `Click / Space`.
3. **Hardcoded constants vs user-configurable settings:** *decided* — ADR-0010 locks all-TOML unified `~/.config/rustress/config.toml` absorbing `tui.toml`, precedence, and the tunable-vs-structural constants boundary (full table in ADR-0010 §5 / `.scratch/report.md` Q7). Implementation is 0.3.0 work.
4. **Setup visual nit from latest screenshot:**
   - Default `URL:` value showed `??` — *answered* (`.scratch/report.md` Q1): `?` help is disabled in text fields, so `?` presses type into the focused URL. No startup input synthesis exists; zero-keypress `??` remains UNKNOWN.
   - Flat horizontal lines in `TRAFFIC SCHEDULE` preview at `Ramp Up=0, Ramp Down=0` look slightly noisy with horizontal gaps between every row on tall terminals — consider a cleaner solid block or thinner outline curve.
5. **History `README` / UX review:** Owner still finds the overall TUI unintuitive/hassle to use; next agent should do a real UX simplification pass **with the owner** before changing more code.

---

## 4. Pending Work & Unanswered Questions

### Pending Technical Items
- **Install competitor tools & run full eval campaign:** `k6`, `oha`, `vegeta`, and `wrk2` are **not installed** locally. (Do **not** ask for or store passwords in docs.) Run `benches/eval` comparing `0.2.0` vs `/home/addy/.local/bin/rustress` (`0.1.3`) vs installed competitors and regenerate `docs/eval/report.md` from real JSONL outputs.
- **Fix eval `S17` (`benches/eval/target.rs`):** root cause + decision recorded (ADR-0012 §3, `.scratch/report2.md` Q6); implementation in `docs/backlog.md` D3.
- **Chaos & breaking-point testing (cloud/VM recommended):**
  - Not yet run: 1M RPS sweeps, multi-hour soak tests, `tc netem` latency/packet-loss/TCP-reset chaos, live cgroup OOM-kill recovery.
  - Recommended setup: two isolated cloud VMs/containers (generator separated from target), container `--memory`/`--cpus` caps + RuStress `--sandbox=strict --max-rss-mb <N> --cpus <N>`.
- **`pin-project-lite v0.2.17` yanked warning** in `Cargo.lock` (reported during `cargo publish --dry-run`).
- **Remove 11 stale test runs** from `~/.local/share/rustress/runs/` (optional owner cleanup).

### Owner Questions Still Open for Next Agent
1. Where and how to run the breaking-point/chaos tests (local cgroup vs cloud VM) and whether to install `k6`/`oha`/`vegeta`/`wrk2` locally for the eval comparison. (Parity/regression rules for that campaign are locked in ADR-0012.)
2. Approval gate before pushing `master` to GitHub or publishing `0.2.0` to crates.io. (Tracked as `docs/backlog.md` A1.)
~~Closed 2026-12-19: unified-config format/constants boundary → ADR-0010; minimal footer → ADR-0009 amendment; VU ramping → already implemented for spawn (`ramp_up_secs/num_users`, `.scratch/report.md` Q12), ramp-down thinning remains open in backlog via RN-23.~~

---

## 5. Spec & Doc Alignment Status

Updated and aligned with current code as of this handoff:
- `README.md` — `0.2.0` flags, sandbox, thresholds, `--json`, 3-view TUI, history store, 11 themes; 3 dark screenshots integrated inline (`public/screenshots/{setup-dark,live-dashboard,history}.png`); light/Tokyo Night images removed.
- `PRODUCT.md` — version `0.2.0` (local only).
- `DESIGN.md` — charcoal dark (`#1C1C1B` / `#262624`), cream light (`#F5F2EB` / `#ECE7DD`), `RuStress` dual-tone wordmark, AA-safe `#F8723E` / `#F57478`, 11 themes.
- `CHANGELOG.md` — `[0.2.0]` section complete.
- `docs/adr/0001-sandbox-resource-ceiling.md`, `0002-flag-terminology.md`, `0009-tui-views-and-history-store.md` — aligned (+ dated amendments 2026-12-19); `0010`/`0011`/`0012` added 2026-12-19 (accepted, implementation 0.3.0).
- `docs/specs/*.md` — aligned with `0.2.0` local implementation (`cli-and-sandbox-spec.md` folded into `cli-spec.md` 2026-12-19).
- `docs/work_log.md` — ledger updated through `2026-12-19`.
- **Stale doc note:** `docs/eval/report.md` still reflects the pre-`0.1.9` campaign until the next agent runs a fresh `benches/eval` campaign.
