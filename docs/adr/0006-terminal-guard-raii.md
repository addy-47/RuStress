# ADR-0006 — TerminalGuard RAII owns all terminal state

- **Boundary:** tui. **Spec:** docs/tui/SPEC.md.

- **Status:** Accepted (retroactive record, 2026-12-12).
- **Context:** A TUI that exits in raw mode costs the user their shell. Manual teardown at the end of `run()` is skipped by `?`, early returns, and panics.

## Decision

All terminal takeover (raw mode, alternate screen, mouse capture) lives behind one type, `tui::TerminalGuard`. The guard is constructed before the alternate screen is entered, so a failed `execute!` still tears down. Teardown lives in `Drop` — never a trailing statement. `panic = "abort"` is banned in every Cargo profile because abort skips destructors. Headless mode never touches the terminal. A structural test asserts the takeover calls exist only in `guard.rs`.

## Rejected alternatives

- End-of-function cleanup statements (skipped by `?`/panic).
- `panic = "abort"` release profiles (faster/smaller, but skips `Drop`).
- Scattered `enable_raw_mode` calls per view (multiple owners, drift).

## Consequences

Quit paths must cancel the run and await drain *before* the guard drops. External SIGINT/SIGTERM originally had no handler, so `Drop` could be skipped (audit F-01). Phase 1 hardening closes this with a shared signal-shutdown path that drains before the guard drops; the sandbox supervisor pattern (ADR-0001, Phase 2) remains future work.

## Amendment (2026-12-19, doc-hardening retro)

- **Backlog E1 closed:** the sandbox supervisor pattern shipped in 0.2.0 (ADR-0001); the "remains future work" sentence above is superseded. See the ADR-0001 amendment for the residual SIGKILL-restore gap.
- **Bracketed paste joins the RAII scope:** `EnableBracketedPaste`/`DisableBracketedPaste` belong to `TerminalGuard` alongside raw mode, alternate screen, and mouse capture (0.2.0 has none — multi-line pastes arrive as keystrokes and shift field focus). Paste delivery to form fields is 0.3.0 work (`docs/tui/RULES.md` §5), gated by a structural test (paste calls only in `guard.rs`) and a multi-line `Event::Paste` focus test.
