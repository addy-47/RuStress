# RuStress TUI Design — Token & Visual Contract

> Source of truth for TUI theme tokens, typography, and visual copy. Locked for 0.2.0 (2026-12-19). Code lives in `src/tui/theme.rs` and `src/tui/banner.rs`; this document is the contract the code must match.

## Identity

RuStress is an austere platform-engineer load-testing tool. It measures targets without endangering the host.

- **Copy tone:** terse, factual, engineering vocabulary. No slang, no playful labels (no "Toaster" style copy).
- **Glyphs:** pure Unicode and ASCII only. Zero emojis. Zero Nerd Font assumptions.
- **Branding:** header wordmark renders `Ru` (bold `primary` ember) + `S` (bold `secondary` cyan) + `tress` (muted `secondary` cyan / `text`), matching `README.md`.
- **Banner:** `src/tui/banner.rs` block art spells `RUSTRESS` cleanly (66 columns).

## Built-in Themes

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

## Dark Default (`rustress`) Tokens — Charcoal Gray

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

## Light (`rustress-light`) Tokens — Warm Cream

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

## Semantic Rules

- **Color carries meaning only:** `primary` = action/focus, `secondary` = live data/success, `warn` = draining/caution, `error` = failure/invalid. Decorative gradients appear only in the startup banner.
- **Measurement validity is chrome:** `INVALID` always renders with the `error` token plus an explicit text label — never color alone.
- **Color-independent focus:** focused controls show both a border/modifier change and a `>` / `▶` marker so `mono` remains fully operable.
- **Single token source:** no raw color literals outside `src/tui/theme.rs`.

## Typography & Layout (Terminal)

- Monospace only. Hierarchy uses weight (`BOLD`), case, and spacing — never fake sizes.
- Numeric telemetry is right-aligned in fixed columns.
- Status bar wraps or truncates cleanly at **80×24** without ever dropping quit keys (`Esc`/`Ctrl+C`/`Ctrl+Q`).
