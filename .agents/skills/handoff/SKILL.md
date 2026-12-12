---
name: handoff
description: Capture thread state, decisions, dead ends, and the exact next step into a concise handoff artifact so a fresh session can resume without re-deriving context. Trigger on "prepare handoff", "wrap up this session", "summarize for new thread", or "create thread handover".
---

Produce a self-contained `handoff.md` for a fresh agent (or human) with zero prior thread history.

## What earns a place
Do not duplicate what already lives in the repo (`git diff`, plan files, specs,  `work_log.md`) — point to those files instead. Capture only what would be lost when this thread closes:

1. **Where we are:** Current state in 2–4 lines, exact stopping point, and what is verified vs. unverified (cite the check run, or explicitly mark unverified).
2. **Authoritative pointers:** Exact paths to the active spec, plan, modified files, or work log the next session must read first.
3. **Decisions & dead ends:** Key choices made *and why*, plus failed approaches or rejected hypotheses so the next session does not retry them.
4. **Landmines & open blockers:** Unresolved bugs, unconfirmed assumptions, or deferred risks that will bite the next agent if hidden.
5. **Next concrete step:** The single immediate action to start the next session — specific enough to execute without re-exploring.

## Rules
- **Fluid shape:** Use only the sections that have real content. Omit empty sections rather than writing "None" across a rigid template.
- **Zero hand-waving:** Name exact files, symbols, commands, and error messages. "Fixed the auth bug" is useless; "`src/auth/token.go` — fixed nil panic on expired refresh; `go test ./src/auth/...` passed" is actionable.
- **No harness lock-in:** Do not emit rigid `ROLE: @... / PLAN: ...` boilerplate. Write plain Markdown that works in any agent or for a human.

Present `handoff.md` and wait for confirmation before closing the thread.