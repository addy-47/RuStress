# RuStress TUI Design — Token & Visual Contract

> Source of truth for TUI theme tokens, typography, and visual copy. Locked for 0.2.0 (2026-12-19). Code lives in `src/tui/theme.rs` and `src/tui/banner.rs`; this document is the contract the code must match.

## Identity

RuStress is an austere platform-engineer load-testing tool. It measures targets without endangering the host.

- **Copy tone:** terse, factual, engineering vocabulary. No slang, no playful labels (no "Toaster" style copy).
- **Glyphs:** pure Unicode and ASCII only. Zero emojis. Zero Nerd Font assumptions.
- **Branding:** header wordmark renders `ru` (muted `subtle`) + `STRESS` (primary ember) inside a subtle dual-tone frame.
- **Known code fix (0.1.5+):** `src/tui/banner.rs` block art must spell `RUSTRESS` cleanly (note existing typo audit item).

## Built-in Themes

| Theme | Background | Surface strategy | Purpose |
|---|---|---|---|
| `rustress` (default) | Opaque dark slate `#0E1116` | Opaque surfaces (`surface`, `highlight`) | Consistent readability on any terminal |
| `rustress-light` | Opaque light `#F6F8FA` | Opaque surfaces (`surface`, `highlight`) | Light-room readability (no `Color::Reset`) |
| `terminal` | Transparent (`Color::Reset`) | Inherits ANSI 0–15 palette | Users who want their own terminal colors |
| `mono` | All `Color::Reset` | `Modifier::BOLD` / `Modifier::REVERSED` only | `NO_COLOR` and strict monochrome terminals |

## Dark Default (`rustress`) Tokens

All foreground and `on_accent` pairings are checked against **WCAG AA >= 4.5:1**.

| Token | Hex | Role | Contrast check |
|---|---|---|---|
| `bg` | `#0E1116` | Canvas background | — |
| `surface` | `#161B22` | Card / panel / dialog background | — |
| `highlight` | `#1C232D` | Selected row / active input background | — |
| `border` | `#2A3542` | Quiet structural frame | — |
| `text` | `#DCE1EB` | Primary foreground | 14.42:1 on `bg`, 13.19:1 on `surface` |
| `subtle` | `#7A869A` | Secondary labels / muted `ru` | 5.14:1 on `bg`, 4.70:1 on `surface` (4.30:1 on `highlight` — use `text` or `#8390A5` on `highlight`) |
| `primary` (ember) | `#F05A28` | Action, focus, `STRESS`, primary series | 5.58:1 on `bg`, 5.11:1 on `surface`, 4.67:1 on `highlight` |
| `secondary` (teal) | `#00CBBD` | Live data, success state | 9.26:1 on `bg`, 8.47:1 on `surface` |
| `warn` (amber) | `#E8A33D` | Warning, draining, degraded state | 8.77:1 on `bg`, 8.02:1 on `surface` |
| `error` (red) | `#EC5A5F` (AA-safe variant of `#E5484D`) | Error, failure, INVALID badge | 5.58:1 on `bg`, 5.10:1 on `surface`, 4.67:1 on `highlight` |
| `on_accent` | `#0E1116` | Text on filled accent/status chips | 5.58:1 on `primary`, 9.26:1 on `secondary`, 8.77:1 on `warn`, 5.58:1 on `error` |

Note: `#E5484D` gives 4.83:1 on `bg` and 4.42:1 on `surface` (just under 4.5:1); `src/tui/theme.rs` uses `#EC5A5F` so every surface passes WCAG AA strictly. Dark text (`#0E1116`) on bright ember, teal, amber, and red is mandatory for filled chips — never white text on bright accents.

## Light (`rustress-light`) Tokens

Opaque light palette with zero `Color::Reset` tokens. Every pairing passes WCAG AA >= 5.1:1.

| Token | Hex | Role | Contrast check |
|---|---|---|---|
| `bg` | `#F6F8FA` | Canvas background | — |
| `surface` | `#FFFFFF` | Card / panel / dialog background | — |
| `highlight` | `#EAEFF5` | Selected row / active input background | — |
| `border` | `#CBD5E1` | Quiet structural frame | — |
| `text` | `#171C24` | Primary foreground | 16.06:1 on `bg`, 17.10:1 on `surface` |
| `subtle` | `#546174` | Secondary labels / muted `ru` | 5.91:1 on `bg`, 6.29:1 on `surface`, 5.44:1 on `highlight` |
| `primary` (ember) | `#B23A12` | Action, focus, `STRESS` | 5.62:1 on `bg`, 5.99:1 on `surface`, 5.18:1 on `highlight` |
| `secondary` (teal) | `#00695F` | Live data, success state | 6.19:1 on `bg`, 6.59:1 on `surface`, 5.70:1 on `highlight` |
| `warn` (amber) | `#8A5300` | Warning, draining, degraded state | 5.95:1 on `bg`, 6.33:1 on `surface`, 5.47:1 on `highlight` |
| `error` (red) | `#B91C2C` | Error, failure, INVALID badge | 6.04:1 on `bg`, 6.43:1 on `surface`, 5.56:1 on `highlight` |
| `on_accent` | `#FFFFFF` | Text on filled dark accents | >= 5.99:1 on all four accents |

## Semantic Rules

- **Color carries meaning only:** `primary` = action/focus, `secondary` = live data/success, `warn` = draining/caution, `error` = failure/invalid. Decorative gradients appear only in the startup banner.
- **Measurement validity is chrome:** `INVALID` always renders with the `error` token plus an explicit text label — never color alone.
- **Color-independent focus:** focused controls show both a border/modifier change and a `>` / `▶` marker so `mono` remains fully operable.
- **Single token source:** no raw color literals outside `src/tui/theme.rs`.

## Typography & Layout (Terminal)

- Monospace only. Hierarchy uses weight (`BOLD`), case, and spacing — never fake sizes.
- Numeric telemetry is right-aligned in fixed columns.
- Status bar wraps or truncates cleanly at **80×24** without ever dropping quit keys (`Esc`/`Ctrl+C`/`Ctrl+Q`).
