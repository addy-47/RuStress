# RuStress TUI Design — tokens from the logo

> Source of truth for TUI theme tokens. Derived 2026-12-13 from `public/logo.png` (measured dominant saturated colors) and the revamp plan in `.scratch/production-013/TUI-REVAMP-PLAN.md`. Code lives in `src/tui/theme.rs`; this file is the design contract the code must match.

## Identity

RuStress measures targets without endangering the host. The visual identity is **ember on transparency**: the tool borrows the user's terminal background and brings two signal colors — ember orange for action/attention, teal for live data. No filled dark panels by default; panels are borders and spacing on the terminal's own background.

## Core tokens (dark `rustress` default theme)

| Token | Value | Source |
|---|---|---|
| accent (ember) | `#E25827` | logo dominant saturated |
| accent2 (teal) | `#00CBBD` | logo secondary saturated |
| text | terminal default fg (`Reset`) | transparency principle |
| bg / surface | `Reset` | terminal background shows through |
| success / warn / error | teal / amber `#E8A33D` / ember-red `#E5484D` | semantic, distinguishable on any bg |
| border | teal darkened 55% | quiet structure |
| subtle | text at reduced emphasis (ANSI dim palette) | secondary copy |

Light sibling `rustress-light`: same hues darkened (ember `#B23A12`, teal `#00695F`) for contrast on white. `terminal` theme: ANSI indexed 0–15 semantic mapping, follows the user's palette exactly. `mono`: all `Reset`, emphasis by bold/reverse only (`NO_COLOR`).

## Rules

- Color carries meaning only: accent = action/focus, accent2 = live data, success/warn/error = run state. Decorative gradients only in the startup banner, derived from accent→accent2.
- Measurement validity is chrome, not decoration: INVALID state always uses error token + text label (never color alone).
- Focus must be visible without color (border + bold/`▶` marker) so `mono` stays usable.
- No color literals outside theme definitions (lint-greppable; Ticket 09 established this).

## Typography (terminal)

Monospace only. Hierarchy by weight (bold), case, and spacing — never by invented sizes. Numeric telemetry right-aligned in fixed columns.
