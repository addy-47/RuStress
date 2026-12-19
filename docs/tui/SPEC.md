# TUI SPEC — RuStress

Behavioural contract for the terminal observation surface: `TerminalGuard`, the 3 views, Quick Guide, bounded history store, themes, and keys. Theme tokens are folded into this SPEC as the theme-token section; there is no separate design document.

Read access: system architect (read/write) and reviewer in read-only mode. Backend, test, and QA agents do not read this file; they work from the ticket and `docs/tui/RULES.md`.

## Decision records (ADR entrypoint)

This SPEC is the entrypoint. Follow a row to the decision record that governs this boundary.
Only the system architect writes specs and ADRs. The reviewer reads this table read-only.

| ADR | Governs |
|---|---|
| [ADR-0006](../adr/0006-terminal-guard-raii.md) | TerminalGuard RAII owns all terminal state |
| [ADR-0009](../adr/0009-tui-views-and-history-store.md) | TUI views, Quick Guide modal, bounded history store |
| [ADR-0010](../adr/0010-unified-config-and-constants-boundary.md) | Unified config (TUI theme half) |
| [ADR-0011](../adr/0011-collections-curl-import-and-credential-hygiene.md) | Collections and cURL import (TUI surface) |

## TUI contract

### Intent and scope

The TUI is the terminal observation and run-management surface over `RunController`. It never reaches into engine internals, and every control it advertises must do what it says. Visual tokens and copy rules live in docs/tui/SPEC.md; view count, Quick Guide, and history store decisions live in ADR-0009.

0.2.0 contracts below are active and shipped.

### User stories

- **US-TU1** As an operator, I want to configure and start a run without leaving the terminal, so rehearsal needs no command-line archaeology.
- **US-TU2** As an operator, I want the dashboard to show the run I actually started, so all numbers describe current work.
- **US-TU3** As an operator, I want quitting from any state to restore my shell, so a load test can never brick the terminal.
- **US-TU4** As an operator, I want to inspect, compare, export, and re-run past runs without hunting for timestamped files.

### Behaviour rules

#### Terminal safety

- **TU-1 (MUST)** All terminal takeover (raw mode, alternate screen, mouse capture, and `EnableBracketedPaste`/`DisableBracketedPaste`) lives behind `TerminalGuard` (`tui/guard.rs`); teardown is in `Drop`. No other module issues raw-mode, alternate-screen, mouse-capture, or bracketed-paste calls. `panic = "abort"` is banned in every profile.
- **TU-2 (MUST)** Process signals (SIGINT/SIGTERM) and the Ctrl+C key both break the loop, drain the run through controller shutdown, restore the terminal, and exit 130. Signal handlers register eagerly, before terminal takeover.
- **TU-3 (MUST)** A second signal during drain force-quits: OS signal or second Ctrl+C key byte (raw mode delivers a byte, not SIGINT). The input task stays alive during shutdown precisely so that key arm exists; it is cancelled only after drain completes. Force-quit drops the guard explicitly before returning.
- **TU-4 (MUST)** The render/input loop never blocks on network or worker tasks. Input runs on a dedicated thread feeding a bounded channel: a full channel drops one event (input thread survives); a closed channel ends input.

#### Views & Quick Guide (ADR-0009)

- **TU-5 (MUST)** Form fields accept all printable input, including digits `1`, `2`, and `3`. There are no global digit view-switch keys while a text input is focused, and no display-only `+`/`-` steering claims. Help bars advertise only keys that work, including quit keys (`Esc`/`Ctrl+C`/`Ctrl+Q`).
- **TU-6 (MUST)** `Esc` closes the top dialog/overlay (including `status_msg`) if one is open; otherwise `Esc` quits from root views. `Ctrl+S` stops the current run. `Ctrl+R` starts/restarts from any view.
- **TU-7 (MUST)** Restart refreshes the dashboard from the new run's config (duration, ramps, target, mode, stats, history): no stale timers, no inherited counters.
- **TU-8 (MUST)** Dashboard initial status is `IDLE`. States progress `IDLE → RUNNING → DRAINING → FINISHED` (or `FAILED` on engine panic, with the failure text shown).
- **TU-9 (MUST)** Completion is checked every loop tick and every render, not only on stats frames: a finished controller always reaches `FINISHED`/`FAILED`. `Resize` marks the frame dirty.
- **TU-10 (MUST)** Natural duration expiry moves the dashboard to `DRAINING` without cancelling: in-flight work completes. Only explicit stop/quit/signal cancels.
- **TU-21 (MUST)** Exactly **3 top-level views**:
  1. **`[1] Setup`** — config form, presets, traffic profile preview, and a working inline help/error box.
  2. **`[2] Live Dashboard`** — live RPS, service-time, and end-to-end latency sparklines, status breakdown, bytes, errors, measurement validity, and progress.
  3. **`[3] History & Reports`** — list, inspect, compare, export, and re-run past runs from the local store or imported `--out` files.
- **TU-22 (MUST)** **Quick Guide modal** is a dialog (TU-16), **not** a 4th view. There is **no auto-popping onboarding tour**. Triggers: `?` (across all 3 views whenever `!text_field_focused && !inline_edit_open`, including non-text Setup controls like Method pills, Load Model radios, Collections, and Schedule buttons), `F1` (always, even inside text inputs), `Ctrl+B h`, and Command Palette (`Ctrl+P`). `Ctrl+?` is intentionally **not** bound by default because standard terminal encoding without the kitty keyboard protocol cannot reliably distinguish it from `Ctrl+_` (`0x1F`). Quick Guide includes a **collapsed-by-default `[▸ Advanced: Templates & Scripts]`** expandable section documenting template helpers (`{{ uuid() }}`, `random_int`, `random_choice`), `@file`, cURL paste import, `--stage`, and `--command`.

#### Bounded History Store (ADR-0009)

- **TU-23 (MUST)** Local run history lives under `$XDG_DATA_HOME/rustress/runs/` (fallback `~/.local/share/rustress/runs/`), bounded by named constants in `core/constants.rs`: `MAX_HISTORY_ENTRIES = 500` and `MAX_HISTORY_TOTAL_BYTES = 52_428_800` (50 MiB). Oldest entries are pruned automatically on write.
- **TU-24 (MUST)** Every stored run summary persists metadata: `url`, `method`, `mode`, `target`, `duration`, `timestamp`, `measurement_valid`, plus optional bounded replay samples (`sparkline_rps`, `sparkline_p99_ms`, each capped at `MAX_HISTORY_SPARKLINE_POINTS = 60` with `#[serde(default)]`). View `[3]` provides always-visible clickable `[Load] [Export] [Delete]` chips, URL/method filter, cross-run endpoint trend sparkline, side-by-side two-run compare, and replay charts (plus Distribution & Status bars). View `[2]` provides a clickable `[Export]` chip once a run has data. Operators can also import/inspect external `--out` files in View `[3]`.

#### Command Registry, Overlays, Mouse & Themes

- **TU-14 (MUST)** Every advertisable key action is defined once in a command registry (id, title, group, keybind, handler). Help text, status-bar hints, and the palette are generated from the registry.
- **TU-15 (MUST)** `Ctrl+B` is the leader key: next keypress is a command chord (timeout ~2s, `Esc` cancels). Leader chords never fire while a text field has focus.
- **TU-16 (MUST)** Overlays are dialogs on a stack rendered over the current view: focus-trapped, `Esc`/back closes, click-outside closes, mouse wheel scrolls list dialogs. Dialogs **dim the rendered background buffer** outside `dialog.area` (applying `Modifier::DIM` and/or RGB blend toward `theme.bg` on truecolor themes; character-cell terminals do not perform Gaussian blur). Destructive deletes (saved request, folder with member count, or History entry) open a **confirmation modal defaulting to `No`**; single `d`/`Delete` never deletes immediately. Dialogs never block the loop (TU-4) or delay signal drain (TU-2/TU-3).
- **TU-17 (MUST)** `Ctrl+P` opens a fuzzy command palette over registry commands; `?`/`F1`/`Ctrl+B h` open the filterable Quick Guide/help dialog. Selecting **Quit** via mouse click in the palette must propagate quit cleanly (never swallowed by dialog close).
- **TU-18 (MUST)** Mouse: form fields, view tabs, dialog rows, and palette/help rows are clickable; wheel scrolls dialogs and dashboard panels. Mouse capture stays behind `TerminalGuard` (TU-1).
- **TU-19 (MUST)** Themes per docs/tui/SPEC.md (single token source of truth; this spec carries no copy of the hex values): 11 built-ins — `rustress` (default, opaque charcoal), `rustress-light` (opaque warm cream, no `Color::Reset`), `one-dark`, `monokai`, `everforest`, `tokyo-night`, `nord`, `dracula`, `catppuccin`, `terminal` (transparent ANSI 0–15), `mono` (all `Color::Reset`, bold/reverse only for `NO_COLOR`). Selection precedence: `NO_COLOR` (non-empty) → `mono` > persisted picker choice > `RUSTRESS_THEME` > config `theme.name` > `COLORFGBG` > `rustress`. No raw color literals outside `src/tui/theme.rs`. Header wordmark renders `Ru` (ember) + `S` (cyan) + `tress`; `banner.rs` block art must spell `RUSTRESS`.
- **TU-20 (MUST)** Status footer is a **single clean line** (0.3.0, ADR-0009 amendment): **bottom-left** shows `Ctrl+R Run` and `Shift+←/→ Views`; **middle/right (dimmed)** shows `theme:<name>` and run/validity state (`INVALID` always as explicit error text label, never color alone); **far bottom-right** shows clickable `? Help`. No redundant second footer line. Fits cleanly on one line at **80×24** (dropping `theme:<name>` first if width is tight). `F1` opens the Quick Guide even while a text input is focused.
- **TU-25 (MUST)** Transient `status_msg` overlay must be dismissible via `Esc` and must never permanently cover live sparklines.

#### Configuration honesty

- **TU-11 (MUST)** `get_config()` preserves values the form cannot edit (timeout, max concurrency, pool settings, out_prefix) from the launch config. Invalid numeric input is reported in the status line, never silently replaced.
- **TU-12 (MUST)** A run launched from the TUI with `out_prefix` set exports its reports on exit (including drained-signal partial results), mirroring headless. Force-quit during drain exports nothing — restoration outranks the report.
- **TU-13 (MUST)** The shed notice (`measurement_valid == false`) is visible on the dashboard without painting over the header row.

### Decisions

- Observation-only steering (`C1` closed as out-of-scope for 0.3.0): the dashboard cannot adjust a running load, preventing mid-run mutation from invalidating latency measurements.
- Pure Unicode/ASCII glyphs only; austere platform-engineer copy (docs/tui/SPEC.md).

### Verification

- Key-seam tests at `App::handle_key` (digits in fields, `Esc` dismiss/quit, palette mouse click quit propagation, `Ctrl+R` refresh, `get_config` preservation).
- PTY tests: signal exit 130 with terminal restored; second-Ctrl+C force-quit; 80×24 status bar retains quit keys; TUI `--out` artifacts on completion and drained signal.
- Structural test: terminal takeover calls exist only in `guard.rs`.
- Contrast test: `rustress` and `rustress-light` tokens meet WCAG AA >= 4.5:1 (docs/tui/SPEC.md).

## Theme tokens and visual contract

Folded verbatim from the former root design document. Code lives in `src/tui/theme.rs` and `src/tui/banner.rs`; this section is the contract the code must match.


> Source of truth for TUI theme tokens, typography, and visual copy. Locked for 0.2.0 (2026-12-19). Code lives in `src/tui/theme.rs` and `src/tui/banner.rs`; this document is the contract the code must match.

### Identity

RuStress is an austere platform-engineer load-testing tool. It measures targets without endangering the host.

- **Copy tone:** terse, factual, engineering vocabulary. No slang, no playful labels (no "Toaster" style copy).
- **Glyphs:** pure Unicode and ASCII only. Zero emojis. Zero Nerd Font assumptions.
- **Branding:** header wordmark renders `Ru` (bold `primary` ember) + `S` (bold `secondary` cyan) + `tress` (muted `secondary` cyan / `text`), matching `README.md`.
- **Banner:** `src/tui/banner.rs` block art spells `RUSTRESS` cleanly (66 columns).

### Built-in Themes

| Theme | Background | Surface strategy | Purpose |
|---|---|---|---|
| `rustress` (default) | Opaque charcoal gray `#1C1C1B` | Opaque surfaces (`surface`, `highlight`) | Consistent readability (Claude Code dark style) |
| `rustress-light` | Opaque warm cream `#F5F2EB` | Opaque surfaces (`surface`, `highlight`) | Light-room readability (Claude Code light style) |
| `one-dark` | Opaque dark | Opaque surfaces | Classic One Dark palette |
| `monokai` | Opaque dark | Opaque surfaces | Classic Monokai palette |
| `everforest` | Opaque dark | Opaque surfaces | Everforest Dark palette |
| `tokyo-night` | Opaque dark | Opaque surfaces | Tokyo Night palette |
| `nord` | Opaque dark | Opaque surfaces | Nord palette |
| `dracula` | Opaque dark | Opaque surfaces | Dracula palette |
| `catppuccin` | Opaque dark | Opaque surfaces | Catppuccin Mocha palette |
| `terminal` | Transparent (`Color::Reset`) | Inherits ANSI 0–15 palette | Users who want their own terminal colors |
| `mono` | All `Color::Reset` | `Modifier::BOLD` / `Modifier::REVERSED` only | `NO_COLOR` and strict monochrome terminals |

### Dark Default (`rustress`) Tokens — Charcoal Gray

All foreground and `on_accent` pairings are checked against **WCAG AA >= 4.5:1**.

| Token | Hex | Role |
|---|---|---|
| `bg` | `#1C1C1B` | Opaque charcoal gray canvas background |
| `surface` | `#262624` | Opaque card / panel / dialog background |
| `highlight` | `#30302E` | Selected row / active input background |
| `border` | `#42423E` | Quiet structural frame |
| `text` | `#EBE9E4` | Primary foreground |
| `subtle` | `#9A9892` | Secondary labels, axis ticks |
| `primary` (ember) | `#F8723E` | Brand `Ru`, action, focus, primary series |
| `secondary` (cyan) | `#00CBBD` | Brand `Stress`, live data, success state |
| `warn` (amber) | `#E8A33D` | Warning, draining, degraded state |
| `error` (red) | `#F57478` | Error, failure, INVALID badge |
| `on_accent` | `#1C1C1B` | High-contrast dark ink on filled accent chips |

### Light (`rustress-light`) Tokens — Warm Cream

Opaque warm cream palette with zero `Color::Reset` tokens. Every pairing passes WCAG AA >= 4.5:1. Token values synced to `src/tui/theme.rs` 2026-12-19 (ratios recomputed from the shipped hex values).

| Token | Hex | Role |
|---|---|---|
| `bg` | `#F5F2EB` | Opaque warm cream canvas background |
| `surface` | `#ECE7DD` | Opaque card / panel / dialog background |
| `highlight` | `#E1DACF` | Selected row / active input background |
| `border` | `#C4BCAE` | Quiet structural frame |
| `text` | `#1F1E1C` | Primary foreground |
| `subtle` | `#545048` | Secondary labels / muted `ru` | 7.17:1 on `bg`, 6.51:1 on `surface`, 5.78:1 on `highlight` |
| `primary` (ember) | `#A6340E` | Action, focus, `Ru` | 6.02:1 on `bg`, 5.46:1 on `surface`, 4.85:1 on `highlight` |
| `secondary` (teal) | `#005F56` | Live data, success state | 6.78:1 on `bg`, 6.15:1 on `surface`, 5.46:1 on `highlight` |
| `warn` (amber) | `#7A4800` | Warning, draining, degraded state | 6.82:1 on `bg`, 6.19:1 on `surface`, 5.49:1 on `highlight` |
| `error` (red) | `#A81826` | Error, failure, INVALID badge | 6.65:1 on `bg`, 6.04:1 on `surface`, 5.36:1 on `highlight` |
| `on_accent` | `#F5F2EB` | Text on filled dark accents | >= 6.02:1 on all four accents |

### Semantic Rules

- **Color carries meaning only:** `primary` = action/focus, `secondary` = live data/success, `warn` = draining/caution, `error` = failure/invalid. Decorative gradients appear only in the startup banner.
- **Measurement validity is chrome:** `INVALID` always renders with the `error` token plus an explicit text label — never color alone.
- **Color-independent focus:** focused controls show both a border/modifier change and a `>` / `▶` marker so `mono` remains fully operable.
- **Single token source:** no raw color literals outside `src/tui/theme.rs`.

### Typography & Layout (Terminal)

- Monospace only. Hierarchy uses weight (`BOLD`), case, and spacing — never fake sizes.
- Numeric telemetry is right-aligned in fixed columns.
- Status bar fits cleanly on one line at **80×24** per TU-20.

### Setup Workbench (0.3.0, ADR-0011)

- **Three-pane responsive layout** in `[1] Setup`:
  - **Left — Collections & Folders sidebar (~24–26 cols, toggleable via `[Collections]` / `Ctrl+P`):** default open at `>=130` cols, collapsed at `<130` cols. Displays expandable/collapsible folder dropdowns (`▾` / `▸`) containing saved requests (name, method badge, and compact/redacted URL path hint when space allows or on the selected row). Backed by `rustress::collections` (`0o600`, global XDG only, no project-local discovery). Uses an explicit **`[+ New]` choice modal** (`New Folder` / `New Request`, following ATAC MIT UX pattern) alongside `[Save]`, `[Ren]`, `[Del]`, `[Load]`. Deleting a request or folder requires a **confirmation modal defaulting to `No`** (folders display the count of member requests to be removed). Warns if URL contains embedded credentials.
  - **Center — Request (flex, titled `REQUEST`, never `REQUEST SPEC`):** owns primary focus. Top inline **Run strip** above URL holds clickable **Load Model radios** (`RPS` / `VUs`), `Target`, **`Duration (s)`** (never `Steady (s)`), and a clickable **`[▶ Run]`** button so operators never need to memorize `Ctrl+R`. Below sit URL bar, Method selector, and **dynamic sub-tabs: `Params | Headers | Body | Vars`**. Defaults to `Params` for `GET`/`HEAD`/`DELETE` (avoiding wasted empty `Body` space) and `Body` for `POST`/`PUT`/`PATCH`; `Body` shows concise multi-line template tips & examples when empty (`{{ uuid() }}`, `random_int`, `random_choice`, `@file.json`); `Vars` holds declarative `key = value` substitutions (no JS scripting, per `PRODUCT.md` §6). Wraps cleanly at `80×24`, `120×34`, and `200×50` with non-clipping copy.
  - **Right — Load Profile Drawer (titled `LOAD PROFILE`, never `TRAFFIC SCHEDULE`; toggleable via `[Profile ▸]` / `[◂ Profile]`):** when collapsed, Setup shows a 1-line summary bar (`RPS: N · Dur Xs · up/down · [Edit Profile ▸]`). When open, shows `Target RPS`/`Virtual Users`, `Duration (s)`, `Ramp Up (s)`, `Ramp Down (s)`, and `Think Time (ms)` (Users mode) — each with a **concise 1-line description** — followed by the **`Planned Load (over time)` curve anchored at the bottom** (reflecting ramps in **both** RPS and Users modes). Multi-stage `--stage <dur>:<target>` editor remains available for RPS mode with clear active-profile banner.
- **Padding & surface integrity (all 3 views):** every bordered card/panel in `Setup`, `Dashboard`, and `History` applies inner padding (`>= 1` horizontal col; `>= 1` vertical row on spacious `>= 120×34` terminals) so text never touches borders, and fills `theme.surface` strictly inside its inner rect (zero horizontal band bleed outside card borders).
- **Direct cURL paste import:** uses `shlex` (zero `pest` dep) covering `-X`/`--request`, `-H`/`--header`, `-d`/`--data`/`--data-raw`/`--data-binary`, `-b`/`--cookie`, `-u`/`--user`, `-k`/`--insecure`, `--http2`. Auto-parses `curl ` pastes in Setup (outside Body) and via `Ctrl+P → Import cURL`; emits a non-blocking status toast (`Imported cURL: METHOD path · N headers`).
- **Focus & theme rules:** pane-aware `Tab`/`Shift+Tab` + mouse click focus with `>` / `▶` + border accent indicator; every pane/dropdown/popover paints opaque `theme.*` tokens (zero raw `Color::*`, zero `Color::Reset` on opaque themes).
