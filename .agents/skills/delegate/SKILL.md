---
name: delegate
description: Delegate a task to another CLI coding harness as a separate process. Use when the user wants work run in a different CLI agent (agy, opencode, claude, codex, gemini, etc.), wants an isolated subagent process, or asks to "delegate this", "run this in another agent", or "spawn a subagent". Discovers available harnesses, confirms the target harness, verifies its flags locally, then runs and tracks the session.
disable-model-invocation: true
---

# Delegate

Use this skill to delegate work to a CLI coding harness. Do not guess CLI flags or session semantics from memory.

## 1. Choose the harness

1. If the user named a harness, use it.
2. Otherwise, detect installed candidates:

```sh
for c in agy opencode claude codex gemini aider; do command -v "$c" >/dev/null && echo "found: $c"; done
```

3. If this environment already has a native subagent tool and it fits the task, prefer it. Use CLI delegation when the user asked for a specific CLI, needs a separate OS process, or needs a different harness.
4. If more than one harness is plausible, ask one question: which harness to use, with your recommended default.

## 2. Learn the harness before running it

Inspect the real local interface. Do not reuse remembered flags.

```sh
<cmd> --help
<cmd> <subcommand> --help
```

Confirm these facts before the first run:
- non-interactive prompt flag (`-p`, `run`, positional prompt, or other)
- model selection flag and accepted model names
- session/conversation resume flag and where the session ID appears
- permission/sandbox/approval flag
- working directory behavior
- output/log location

If the harness has local docs or config, read them.

## 3. Build the delegation packet

Write a fresh task prompt. Do not reuse an old prompt.

Include:
- role/persona (if any)
- the exact task and success condition
- constraints (read-only, no destructive commands, files in scope)
- what to report back (summary, files changed, risks, session ID)

Template:

```text
Role: <role or "none">
Task: <specific task>
Constraints: <scope, permissions, time/budget>
Report back: <what the main agent needs>
```

## 4. Run and capture the session

Run the command from the correct working directory. Capture the session/conversation ID from output.

Store and report:
- harness and exact command
- session/conversation ID
- working directory
- how to resume
- where output/logs are saved

For follow-up work, resume the same session instead of starting a new one unless the user asks for a fresh session.

## 5. Example templates (verify locally)

These are starting points only. Confirm flags with `--help` on the machine before use.

### Antigravity CLI (`agy`)

```sh
# First turn
agy chat -m <model> --mode agent -p "<task>"

# Resume
agy chat --conversation <conversation_id> -p "<follow-up>"
```

Check `agy chat --help` for permission/sandbox flags and output options.

### OpenCode CLI (`opencode`)

```sh
# Discover interface
opencode --help
opencode run --help

# First turn (confirm exact non-interactive form locally)
opencode run "<task>"

# Resume (confirm exact session flag locally)
opencode run --session <session_id> "<follow-up>"
```

Check how OpenCode prints the session ID and whether model/agent flags are needed.

### Claude Code (`claude`)

```sh
# Discover interface
claude --help

# First turn (confirm exact flags locally)
claude -p "<task>"

# Resume (confirm exact resume flag locally)
claude --resume <session_id> -p "<follow-up>"
```

Check permission/approval flags before using them.

## 6. Boundaries

- Do not delegate secrets into prompts.
- Do not claim the delegated task succeeded until you have its output or session result.
- If the harness is missing, blocked, or its flags are unclear, report the blocker and ask for the needed input.