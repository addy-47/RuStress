# ADR-0011 — Saved Collections, cURL import, and credential hygiene

- **Boundary:** tui+engine. **Spec:** docs/tui/SPEC.md, docs/engine/SPEC.md.

- **Status:** Accepted (owner decisions 2026-12-19: all-TOML, global XDG only). Implementation: 0.3.0. Specs to lock before tickets: new collections seam spec or `docs/tui/SPEC.md` amendment + `docs/engine/SPEC.md` bounds.
- **Context:** RuStress has no saved-requests concept: the Setup form is transient, history stores run summaries only (no headers/cookies/body — by omission, ADR-0009), and there is no cURL import. Postman/Bruno-style collections are the requested workflow. Collections will hold real auth headers and bearer tokens at rest, and 0.2.0 has **no** explicit file permissions anywhere in `src/` (umask defaults only) and one non-atomic write path (`tui.toml`).

## Decision

1. **Storage:** global XDG store only — `$XDG_DATA_HOME/rustress/collections/` (fallback `~/.local/share/rustress/collections/`), beside the ADR-0009 history store. **No project-local discovery** (owner decision): nothing auto-loads collection files from the working tree, so credentials cannot leak into git by discovery accident. Sharing happens by explicit user export.
2. **Format:** TOML documents (owner decision: all-TOML, one parser). One file per collection (or one file with named entries — spec locks this before tickets); schema carries name, method, URL template, headers, body, and load fields (`vus`/`arrival-rate`, think time, stages) mirroring `Config`.
3. **Bounds (engine RULES architecture §6 pattern):** named constants in `core/constants.rs` before any code: max collections, max entries per collection, max bytes per entry, and an **aggregate** byte cap across the store, each with entry×size worst case stated. Oldest/last-used pruning mirrors history only if the spec says so explicitly.
4. **Writes:** atomic temp-file+rename through the shared helper (ADR-0010), and **0600 Unix permissions** on credential-bearing files/dirs (explicit `set_permissions`, verified by test on Unix). This is the first credential store; the hygiene bar is set here, not retrofitted.
5. **Credential rules:** headers/cookies are stored as entered (collections are useless redacted); they are never logged, never included in history entries, reports, or `tracing` spans (existing rule, now load-bearing). URLs with embedded credentials are stored verbatim — spec must warn at save time. Export/share is an explicit user action.
6. **cURL import:** paste/import parses a cURL command into a new collection entry. Parser choice is locked by spec before tickets, constrained to: existing lockfile transitives already present (`shlex` via clap's tree) preferred; any new crate (`curl-parser` class) requires a dependency-budget note (binary size + compile time under the 6 GB `safe-cargo.sh` cap) and the >80-line custom-parser challenge applies to hand-rolled alternatives. Imported headers/cookies land in the entry, editable before save; multi-line paste delivery depends on the bracketed-paste work (ADR-0006 amendment).

## Consequences

- (+) Credentials-at-rest gets one enforced standard (0600 + atomic + bounded) instead of three ad-hoc paths.
- (−) Global-only discovery means no team-shared collections in-repo; accepted deliberately (leak risk outranks convenience).
- (−) TOML-only excludes Bruno/Postman-native formats; import/export converters are out of scope unless spec'd later.

## Amendment (2026-12-20 — Bruno OpenCollection YAML import)

- **Internal storage stays TOML-only** (atomic `0o600`, global XDG only, no project-local auto-discovery).
- **Explicit Bruno OpenCollection v1.0.0 YAML import** is added as an explicit user action (`Ctrl+P → Import Bruno Collection` / Collections `[Import]` button): reads `opencollection.yml`, `folder.yml`, and `<request>.yml` from a user-supplied directory (bounded by `MAX_COLLECTION_ENTRIES` / `MAX_COLLECTION_ENTRY_BYTES` / `MAX_COLLECTION_TOTAL_BYTES`), importing folders, method, URL, headers, query params, and body into the `0o600` XDG TOML store.
- **Parser:** use a maintained serde YAML crate (`serde_yaml_ng`), budget-checked under `safe-cargo.sh` 6 GB cap. No hand-rolled YAML parser.
- **No JS/Python scripting:** `PRODUCT.md` §6 excludes k6/Locust-style scripting. Only declarative `Vars` (`key = value` substitution for `{{var}}` placeholders like `{{local_url}}`) are supported in the Setup `Vars` tab.
