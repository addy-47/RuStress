# RuStress Examples — Headless CLI Scenarios

Runnable `rustress` command lines for common load-testing scenarios, with the flags that matter for each and what to watch in the result. All examples are headless (no TUI); see [README.md](README.md) for the full flag reference, load-model theory, and report formats.

> **Reading every result:** check `MEASUREMENT INVALID` / `measurement_valid` first (`dropped_scheduled > 0` voids the latency numbers), then success/failure counts, then p50/p90/p95/p99. See [Reports](README.md#reports).

## Which flags for which scenario

| Scenario | Model | Key flags | Watch |
|---|---|---|---|
| Smoke test | either | low rate/VUs, short `--duration` | exit `0`, no errors |
| Baseline throughput | open | `--arrival-rate`, ramps, `--out` | p95/p99 at steady rate |
| Breaking point | open | `--stage` profile past peak | first saturation / error rise |
| Realistic user sim | closed | `--vus`, `--think-time`, headers/cookies | p99, error mix |
| Spike | open | `--stage` with instant step | p99 during/after step |
| Soak / endurance | either | long `--duration`, small body | drift in p99, RSS stability |
| CI gate | open or closed | `--quiet --json`, `--threshold` | exit code only |
| Huge response bodies | open | low `--max-concurrency` | peak RSS, `dropped_scheduled` |

## 0. Rehearse against the built-in dummy target

```bash
# Terminal 1
rustress dummy --port 9090

# Terminal 2 — routes: /fast /medium /slow /spike /error /big /big-ok /sized?bytes=N
rustress --url http://127.0.0.1:9090/fast --arrival-rate 50 --duration 10s --quiet
```

## 1. Smoke test — does it run at all?

```bash
rustress --url http://127.0.0.1:9090/medium \
  --arrival-rate 10 --duration 30s --quiet
```

Expect exit `0`, all requests successful. Any failure here is a config/target problem, not a load problem.

## 2. Baseline open-loop run with ramps and a report

```bash
rustress --url https://api.example.com/profile \
  --arrival-rate 200 --duration 5m \
  --ramp-up 30s --ramp-down 30s \
  --quiet --out baseline
```

Writes `baseline_<timestamp>.csv/.json/_summary.json`. Totals live in `_summary.json` (from counters, never the sample ring); the steady 5 m is where p95/p99 describe the target.

## 3. Breaking point — multi-stage profile past peak

```bash
rustress --url https://api.example.com/search \
  --stage 30s:100 --stage 60s:500 --stage 60s:1000 --stage 30s:2000 \
  --quiet --out breakingpoint
```

Each `--stage <dur>:<target>` step is repeatable and conflicts with `--duration`/`--ramp-up`/`--ramp-down` and closed-loop flags (exit `2`). Find where errors rise or `dropped_scheduled` appears — that is the generator/target knee; back off one step for a sustainable rate.

## 4. Closed-loop user simulation (VUs, think time, templated auth)

```bash
rustress --url https://api.example.com/profile \
  --vus 100 --duration 10m --think-time 500ms \
  -H "Authorization: Bearer {{ random_line('tokens.txt') }}" \
  --cookie "session=abc123; theme=dark" \
  --quiet --out usersim
```

`--vus` and `--arrival-rate` conflict (exit `2`), as do a canonical flag and its deprecated alias (`--rate`, `--users`). Think time is Go-duration or bare ms (`500ms` = 500 ms). Templated header values render per request.

## 5. Spike — sudden step change

```bash
rustress --url https://api.example.com/checkout \
  --stage 10s:20 --stage 5s:800 --stage 60s:800 --stage 10s:20 \
  --quiet --out spike
```

The near-instant `20 → 800` step shows p99 behaviour under sudden offered-load change, and how fast the target recovers in the final step.

## 6. Soak / endurance — leaks and drift

```bash
rustress --url https://api.example.com/feed \
  --arrival-rate 100 --duration 2h \
  --quiet --out soak
```

Long steady phase, small bodies. Watch p99 drift over time and host RSS: RuStress memory is a function of `--max-concurrency`, not request count, so growth over 2 h points at the target or the host, not retained results.

## 7. CI gate — machine-readable output and thresholds

```bash
rustress --url https://staging.example.com/api \
  --arrival-rate 300 --duration 60s \
  --json --quiet \
  --threshold p95<500ms --threshold errors<1% --threshold dropped=0 \
  --out ci_run
echo "exit=$?"
```

`--quiet --json` prints only the JSON summary on stdout. Thresholds evaluate on the post-drain snapshot: breach exits `1` naming each breach, malformed expression exits `2` before any worker spawns. Exit codes: `0` pass, `1` failure/invalid/breach, `2` bad flags/config, `130` interrupted after drain.

## 8. Large bodies — protect the host

```bash
rustress dummy --port 9090 &   # serves 8 MB /big and /big-ok

rustress --url http://127.0.0.1:9090/big-ok \
  --arrival-rate 100 --duration 30s --max-concurrency 32 \
  --quiet --out bigbodies
```

Each in-flight request may retain a read buffer grown to the body (measured ≈750 KB/in-flight on 8 MB bodies; 1000 in-flight ≈ 750 MB RSS). `--max-concurrency` is the dominant knob — lower it for large bodies. `--pool-max-idle-per-host` (retained idle sockets) is secondary. If the summary says `MEASUREMENT INVALID`, the generator shed work: lower `--arrival-rate`, then re-run.

## 9. Templated POSTs and file bodies

```bash
rustress --url http://api.example.com/update \
  --method POST \
  --body @payload.json \
  -H 'Content-Type: application/json' \
  --arrival-rate 50 --duration 60s --quiet
```

`--body @file` loads the file once at construction. Inline templates render per request, e.g. `--body '{"id":"{{ uuid() }}","n":{{ random_int(1,5) }}}'`. Header/cookie values are credentials: malformed `-H`/`--cookie` exits `2` naming the flag and reason only — never the value.

## 10. Config file and environment precedence

```toml
# rustress.toml
url = "https://api.example.com/profile"
target_rps = 200
steady_dur_secs = 60
timeout_secs = 10
max_concurrency = 64

[headers]
"X-Team" = "checkout"
```

```bash
rustress --config rustress.toml --quiet            # file values
RUSTRESS_ARRIVAL_RATE=500 rustress --config rustress.toml --quiet   # env overrides file
rustress --config rustress.toml --arrival-rate 1000 --quiet         # CLI overrides env
```

Precedence: **CLI > `RUSTRESS_*` env > config file > defaults**, and only values actually passed override lower tiers. Unknown TOML keys are rejected (exit `2`); a named-but-unreadable `--config` is a hard error, never silent defaults. Inspect an older report with `rustress report -i <file.csv|file.json>`.
