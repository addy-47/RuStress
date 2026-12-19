# ADR-0010 — Unified user config and the constants boundary

- **Boundary:** engine+cli+tui. **Spec:** docs/engine/SPEC.md, docs/cli/SPEC.md, docs/tui/SPEC.md.

- **Status:** Accepted (owner decision 2026-12-19). Implementation: 0.3.0. Specs to lock before tickets: `docs/cli/SPEC.md`, `docs/engine/SPEC.md`, `docs/tui/SPEC.md`.
- **Context:** Configuration today is split-brain at the theme layer. Load-test config is unified (`CLI > RUSTRESS_* env > --config file > defaults`, one `Config` builder for headless and TUI), but `tui.toml` is a separate path, hand parser, and env set, never merged into `Config`. Its write-back is a lossy read-modify-write (read failure rewrites the file with only the new key; non-atomic). Semantic bounds in non-form fields also dead-end inside the TUI: validation is skipped at interactive launch, and Start errors repeat with no in-form remedy. There is no user-level config auto-load at all.

## Decision

1. **One user config file:** `~/.config/rustress/config.toml` (`$XDG_CONFIG_HOME/rustress/config.toml`), **TOML only** (owner decision: one parser, existing `toml` dep and `Config` serde shape; no YAML dependency). It absorbs `tui.toml` (theme keys move under a `[tui]` table or equivalent `Config` field) and is auto-loaded when no `--config` names another file.
2. **Locked precedence (highest first):** CLI flags > `RUSTRESS_*` env > explicit `--config <path>` > user config file > built-in defaults. Only values actually passed override lower tiers (existing rule, unchanged). An explicit `--config` that is missing/unreadable remains a hard error (exit 2).
3. **Atomic writes:** every write to the user config (theme picker, future settings UI) goes through one shared atomic temp-file+rename helper with an explicit failure surface — never `unwrap_or_default()`-and-truncate. A failed write is reported in the status line, not silently dropped (gate 22 track).
4. **Recoverable TUI validation:** interactive launch surfaces config errors in the TUI (including non-form fields: timeout, pool, TLS, sandbox) with the offending field named and editable or explicitly locked — never a hard exit after terminal takeover and never a dead-end repeat error. Headless keeps exit 2 before spawn.
5. **Constants boundary (the Q7 table, locked):** user-tunable values are exactly the `Config` fields with `DEFAULT_*`/`MAX_ALLOWED_*` pairs in `src/core/constants.rs` (timeout, duration, target_rps, num_users, max_concurrency, pool sizes/timeouts, think time, header count, ramp stages, sandbox ceilings). Everything else stays compile-time host-safety: capture/drain caps, result ring, template-cache entry+aggregate caps, error-key budget, stats channel, histogram geometry, history-store disk bounds. Exposing a structural ceiling as a config knob requires amending this ADR.

## Consequences

- (+) One file to back up, one parser, no theme split-brain; CI behaviour (exit 2) unchanged.
- (−) `tui.toml` migration: existing `persisted_theme`/`theme.name` must be read once from the old path and folded in, then the old file left untouched (never deleted silently).
- (−) Post-TUI summary/export must use the executed `Config`, not the launch clone (same fix as `docs/tui/RULES.md` §5 hidden-field honesty).
