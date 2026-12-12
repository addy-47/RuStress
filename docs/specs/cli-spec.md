# RuStress CLI Specification — Version 0.1.2

> **Phase 1 target (0.1.3) — source of truth.** The block below supersedes 0.1.2 descriptions where they conflict. Locked decisions: exit codes `0` valid / `1` runtime-or-invalid (`dropped_scheduled > 0`) / `2` CLI-config / `130` signal-after-drain; `--rate` forces `Mode::Rps`, `--rate` conflicts with `--users`; `--think-time` and `--command` flags added; `-H` without `:` exits `2`; headless banner/preamble on stderr; ANSI stripped when not a TTY or `NO_COLOR`; TUI launch needs stdin+stdout TTY, else usage hint on stderr + exit `2`; `Cli::build_config()` (named in the spec as `into_config()`, renamed in ticket 12 for clippy's `wrong_self_convention` once `cli` became binary-only) returns `Result<_, CliError>` (no `process::exit` in parser); headless monitor breaks when the engine handle finishes; bound-flag help states default, maximum, and memory consequence (pool help no longer claims pool idle is the memory knob — `max_concurrency` dominates). `--json` remains Phase 2 (`docs/`).


| Item | Value |
| :--- | :--- |
| Version | `0.1.2` (`Cargo.toml:3`) |
| Status | Current-state (as-is) |
| Seam | CLI |
| Source files | `src/cli/args.rs`, `src/cli/mod.rs`, `src/cli/commands/mod.rs`, `src/cli/commands/headless.rs`, `src/cli/commands/report.rs`, `src/cli/commands/dummy.rs`, `src/cli/commands/tui_mode.rs`, `src/main.rs` |
| Context files | `PRODUCT.md`, `.agents/rules/cli-and-tui.md`, `.agents/rules/load-testing-domain.md` §4 |

The code is the single source of truth.
This spec describes the code as it is today.
A rule document does not override the code.
Section 10 lists every observed disagreement.

## 1. Intent and Scope

### Intent

The CLI parses flags.
The CLI loads a config file if the user names one.
The CLI merges CLI flags over the config.
The CLI dispatches to one run path.
The CLI prints text results to stdout.
The CLI prints two early errors to stderr.

### In scope

This spec covers flag definitions in `src/cli/args.rs`.
This spec covers `Cli::into_config` in `src/cli/args.rs:132`.
This spec covers dispatch in `src/main.rs:10`.
This spec covers headless printing in `src/cli/commands/headless.rs`.
This spec covers report printing in `src/cli/commands/report.rs`.
This spec covers dummy wiring in `src/cli/commands/dummy.rs`.
This spec covers TUI summary printing in `src/cli/commands/tui_mode.rs`.

### Out of scope

This spec does not cover engine scheduling.
This spec does not cover `Config::validate` rules.
This spec does not cover TUI rendering.
This spec does not cover export file formats.
This spec does not cover the dummy server routes.
This spec does not cover future behaviour in `0.1.3`.

## 2. Vocabulary

**Headless mode.** The non-TUI run path.
The function is `run_headless(cfg, quiet)` at `src/cli/commands/headless.rs:17`.
Headless mode spawns the engine in the background.
Headless mode prints a progress bar unless `quiet` is true.
Headless mode always prints the final summary.

**TUI mode selection.** The dispatch rule in `src/main.rs:21`.
TUI mode runs only when no subcommand exists.
TUI mode also requires an empty `cfg.url`.
TUI mode also requires `cfg.command` to be `None`.
The `quiet` value does not affect TUI selection.
The `quiet` value is not passed to `run_tui` at `src/cli/commands/tui_mode.rs:10`.

**Quiet / no-progress.** One boolean flag has three spellings.
The spellings are `-q`, `--quiet`, and `--no-progress`.
The definition is at `src/cli/args.rs:81`.
`quiet` hides the progress bar.
`quiet` hides the configuration preamble.
`quiet` hides the headless banner.
`quiet` never hides the final summary.
`quiet` never hides the measurement warning.

**Dummy subcommand.** The `dummy` subcommand starts the built-in test server.
The definition is at `src/cli/args.rs:117`.
The port default is `8080` at `src/cli/args.rs:119`.

**Report subcommand.** The `report` subcommand reads one results file.
The definition is at `src/cli/args.rs:123`.
The input flag is required at `src/cli/args.rs:125`.

## 3. User Stories

**CL-1.** An operator runs a headless load test with a URL.
The operator expects a final summary on stdout.
**CL-2.** An operator runs with `--quiet` in a script.
The operator expects no preamble and no progress bar.
The operator still expects the summary and the shed warning.
**CL-3.** An operator runs with no URL and no subcommand.
The operator expects the interactive TUI to start.
**CL-4.** An operator supplies `--config <path>`.
The operator expects missing or malformed files to fail hard.
**CL-5.** An operator supplies CLI flags and a config file.
The operator expects passed CLI flags to override the file.
**CL-6.** An operator supplies `--users`.
The operator expects closed-loop mode.
**CL-7.** An operator supplies `--cookie`.
The operator expects one merged `Cookie` header.
**CL-8.** An operator supplies `-H` headers.
The operator expects trimmed keys and values in the config.
**CL-9.** An operator runs `dummy`.
The operator expects a local test server on the given port.
**CL-10.** An operator runs `report -i <file>`.
The operator expects a printed summary from the file.
**CL-11.** An operator pipes headless stdout to a log file.
The operator expects no ANSI banner in the log.
**CL-12.** An operator exceeds the concurrency ceiling.
The operator expects a `MEASUREMENT INVALID` warning.

## 4. Behaviour Rules

### 4.1 Full flag table (as-is, from `args.rs`)

All top-level flags are optional.
Each `Option<T>` flag defaults to `None` when absent.
`quiet` defaults to `false`.
`header` and `cookie` default to empty vectors.
Defaults for merged values come from the config file or `Config::default()`.

| Flag | Short | Type | Default source | Effect in `into_config` |
| :--- | :--- | :--- | :--- | :--- |
| `--url` | `-u` (`args.rs:35`) | `Option<String>` | `Config.url = ""` (`config.rs:110`) | Overrides `cfg.url` if `Some` (`args.rs:146`) |
| `--method` | `-m` (`args.rs:39`) | `Option<String>` | `Config.method = GET` (`constants.rs:74`) | Overrides `cfg.method` if `Some` (`args.rs:154`) |
| `--body` | `-b` (`args.rs:43`) | `Option<String>` | `Config.body = None` (`config.rs:112`) | Sets `cfg.body = Some(..)` if `Some` (`args.rs:157`) |
| `--rate` | `-r` (`args.rs:47`) | `Option<u32>` | `Config.target_rps = 100` (`constants.rs:83`) | Sets `cfg.target_rps` if `Some` (`args.rs:164`) |
| `--users` | `-n` (`args.rs:51`) | `Option<u32>` | `Config.num_users = 10` (`constants.rs:86`) | Sets `cfg.num_users` and `cfg.mode = Mode::Users` (`args.rs:167`) |
| `--duration` | `-d` (`args.rs:55`) | `Option<u64>` | `steady_dur_secs = 30` (`constants.rs:80`) | Sets `cfg.steady_dur_secs` if `Some` (`args.rs:171`) |
| `--ramp-up` | none (`args.rs:59`) | `Option<u64>` | `ramp_up_secs = 0` (`config.rs:116`) | Sets `cfg.ramp_up_secs` if `Some` (`args.rs:174`) |
| `--ramp-down` | none (`args.rs:63`) | `Option<u64>` | `ramp_down_secs = 0` (`config.rs:117`) | Sets `cfg.ramp_down_secs` if `Some` (`args.rs:177`) |
| `--timeout` | none (`args.rs:67`) | `Option<u64>` | `timeout_secs = 30` (`constants.rs:77`) | Sets `cfg.timeout_secs` if `Some` (`args.rs:180`) |
| `--header` | `-H` (`args.rs:71`) | `Vec<String>`, append | empty (`args.rs:72`) | Inserts trimmed pairs (`args.rs:195`) |
| `--cookie` | none (`args.rs:75`) | `Vec<String>` | empty (`args.rs:76`) | Merges into one `Cookie` header (`args.rs:204`) |
| `--quiet` | `-q` (`args.rs:81`) | `bool` | `false` | Passed to headless only (`main.rs:18`) |
| `--no-progress` | alias of `--quiet` (`args.rs:81`) | `bool` | `false` | Same field as `--quiet` |
| `--out` | none (`args.rs:85`) | `Option<String>` | `out_prefix = None` (`config.rs:123`) | Sets `cfg.out_prefix` if `Some` (`args.rs:160`) |
| `--max-concurrency` | none (`args.rs:89`) | `Option<u32>` | `128` (`constants.rs:150`) | Sets `cfg.max_concurrency` if `Some` (`args.rs:183`) |
| `--pool-max-idle-per-host` | none (`args.rs:98`) | `Option<u32>` | `64` (`constants.rs:176`) | Sets `cfg.pool_max_idle_per_host` if `Some` (`args.rs:186`) |
| `--pool-idle-timeout` | none (`args.rs:102`) | `Option<u64>` | `15` (`constants.rs:183`) | Sets `cfg.pool_idle_timeout_secs` if `Some` (`args.rs:189`) |
| `--config` | none (`args.rs:106`) | `Option<String>` | none; use `Config::default()` (`args.rs:142`) | Selects the TOML file (`args.rs:134`) |

Subcommand flags:

| Subcommand | Flag | Short | Type | Default source | Effect |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `dummy` (`args.rs:117`) | `--port` | `-p` (`args.rs:119`) | `u16` | `8080` (`args.rs:119`) | Passed to `DummyServer::new` (`dummy.rs:5`) |
| `report` (`args.rs:123`) | `--input` | `-i` (`args.rs:125`) | `String`, required | none | Passed to `report::run` (`main.rs:15`) |

The parser name is `rustress` (`args.rs:29`).
The parser version is `VERSION` (`args.rs:30`).
The parser sets `about = None` (`args.rs:31`).
The parser sets `before_help = HELP_BANNER` (`args.rs:32`).

### 4.2 Precedence as implemented, field by field

The base config is the named TOML file or `Config::default()`.
The base selection is at `src/cli/args.rs:134`.
CLI flags override the base only when `Some`.
Each `Option` check is at `src/cli/args.rs:146` to `src/cli/args.rs:191`.
An absent flag never erases a file value.
This rule is explicit for `body` and `out_prefix` at `src/cli/args.rs:150`.

The `url` field follows CLI over file over default.
The `method` field follows CLI over file over default.
The `body` field follows CLI over file over `None`.
The `out_prefix` field follows CLI over file over `None`.
The `target_rps` field follows CLI over file over default.
The `num_users` field follows CLI over file over default.
The `steady_dur_secs` field follows CLI over file over default.
The `ramp_up_secs` field follows CLI over file over `0`.
The `ramp_down_secs` field follows CLI over file over `0`.
The `timeout_secs` field follows CLI over file over default.
The `max_concurrency` field follows CLI over file over default.
The `pool_max_idle_per_host` field follows CLI over file over default.
The `pool_idle_timeout_secs` field follows CLI over file over default.

The `mode` field has asymmetric rules.
`--users` sets `cfg.mode = Mode::Users` at `src/cli/args.rs:169`.
`--rate` does not set `cfg.mode` at `src/cli/args.rs:164`.
A file value of `mode = "users"` survives a CLI `--rate`.
No CLI flag sets `Mode::Rps` directly.
The `headers` field merges instead of replacing.
Each `-H` value inserts into `cfg.headers` at `src/cli/args.rs:197`.
File headers survive unless a `-H` key matches exactly.
The `cookie` handling replaces all case variants.
The removal is at `src/cli/args.rs:215`.
The insert key is the literal `"Cookie"` at `src/cli/args.rs:217`.

No environment tier exists in the CLI seam.
No `#[arg(env = ...)]` attribute appears in `src/cli/args.rs`.
No `std::env::var` call appears in `src/cli/`.
Precedence is CLI over config file over defaults only.

### 4.3 Exit paths actually present

Only two `process::exit` calls exist in `src/`.
The first is config load failure at `src/cli/args.rs:139`.
The code is `2` at `src/cli/args.rs:139`.
The second is cookie parse failure at `src/cli/args.rs:211`.
The code is `2` at `src/cli/args.rs:211`.
No `exit(1)` call exists in the seam.
No `exit(130)` call exists in the seam.

`main` returns `anyhow::Result<()>` at `src/main.rs:7`.
The dummy path propagates errors with `?` at `src/main.rs:12`.
The report path propagates errors with `?` at `src/main.rs:15`.
The TUI path propagates errors with `?` at `src/main.rs:22`.
The headless path propagates errors with `?` at `src/main.rs:24`.
A returned `Err` from `main` exits with code `1` per Rust semantics.
The diagnostic for a returned `Err` is the `Debug` form on stderr.
That format is Rust runtime behaviour, not seam code.

`run_headless` returns `Ok(())` at `src/cli/commands/headless.rs:135`.
A shed-saturated run therefore exits `0`.
The shed warning does not change the exit code.
`run_tui` returns `Ok(())` at `src/cli/commands/tui_mode.rs:24`.
`run` for report returns `Ok(())` at `src/cli/commands/report.rs:19`.

Clap itself handles parse errors, `--help`, and `--version`.
Those paths are framework behaviour.
No explicit seam code sets codes for them.

### 4.4 Cookie parsing rules

`--cookie` accepts repeatable values.
Each value splits on `;` at `src/cli/args.rs:230`.
Each segment is trimmed at `src/cli/args.rs:231`.
Empty segments are skipped at `src/cli/args.rs:232`.
Each segment splits once on `=` at `src/cli/args.rs:236`.
A missing `=` is an error at `src/cli/args.rs:237`.
Name and value are trimmed at `src/cli/args.rs:238`.
An empty name is an error at `src/cli/args.rs:240`.
An empty value is an error at `src/cli/args.rs:240`.
`\r` or `\n` in name or value is an error at `src/cli/args.rs:242`.
The error text contains `invalid --cookie` at `src/cli/args.rs:237`.
Pairs join with `"; "` at `src/cli/args.rs:217`.
Pair order follows flag order and segment order.
Any cookie error prints to stderr and exits `2`.
The print is at `src/cli/args.rs:210`.
The exit is at `src/cli/args.rs:211`.

### 4.5 Header parsing rules

`-H` accepts repeatable values with action Append at `src/cli/args.rs:71`.
Each value splits once on `:` at `src/cli/args.rs:196`.
Key and value are trimmed at `src/cli/args.rs:198`.
A value without `:` inserts the whole string as the key.
The value in that case is the empty string at `src/cli/args.rs:196`.
The insert is unconditional at `src/cli/args.rs:197`.
A missing colon is not an error.
Example: `-H X-Bare` stores `X-Bare` with value `""`.
Later `-H` values overwrite earlier identical keys.
`--cookie` runs after `-H` at `src/cli/args.rs:204`.
`--cookie` therefore wins over `-H Cookie`.

### 4.6 Config file load failure

`--config` names one TOML path at `src/cli/args.rs:106`.
The file is read with `read_to_string` at `src/cli/args.rs:263`.
A read failure becomes `failed to read config file` at `src/cli/args.rs:264`.
The file parses as `Config` at `src/cli/args.rs:265`.
A parse failure becomes `failed to parse config file` at `src/cli/args.rs:266`.
`into_config` prints the error with `eprintln!` at `src/cli/args.rs:138`.
`into_config` then exits with code `2` at `src/cli/args.rs:139`.
No fallback to defaults occurs on failure.
Exit happens before any run path starts.

### 4.7 Headless run flow

`run_headless` takes `cfg` and `quiet` at `src/cli/commands/headless.rs:17`.
The banner prints only if `!quiet` and stdout is a TTY.
The check is at `src/cli/commands/headless.rs:21`.
The banner text comes from `crate::tui::banner()` at `src/cli/commands/headless.rs:22`.
The preamble prints only if `!quiet` at `src/cli/commands/headless.rs:24`.
The preamble prints URL, method, and mode.
The preamble prints target RPS or users by mode.
The preamble prints steady duration always.
The preamble prints ramp values only when greater than `0`.
The channel capacity is `STATS_CHANNEL_CAPACITY` at `src/cli/commands/headless.rs:43`.
`LoadEngine::new` receives a clone of `cfg` at `src/cli/commands/headless.rs:44`.
Engine errors propagate with `?` at `src/cli/commands/headless.rs:44`.
The engine runs in a spawned task at `src/cli/commands/headless.rs:51`.
Total duration comes from `cfg.total_duration()` at `src/cli/commands/headless.rs:55`.
A hidden progress bar is used when `quiet` is true at `src/cli/commands/headless.rs:60`.
A visible progress bar is used otherwise at `src/cli/commands/headless.rs:63`.
The bar template is set at `src/cli/commands/headless.rs:66`.
The seam sets no draw target for the bar.
The monitor loop drains all pending snapshots at `src/cli/commands/headless.rs:89`.
The loop keeps only the newest snapshot at `src/cli/commands/headless.rs:90`.
The loop breaks at `elapsed >= total_dur` at `src/cli/commands/headless.rs:104`.
The loop sleeps `PROGRESS_UPDATE_INTERVAL_MS` at `src/cli/commands/headless.rs:108`.
Cancellation fires at `src/cli/commands/headless.rs:117`.
The engine handle is awaited at `src/cli/commands/headless.rs:118`.
The bar finishes with message `Complete` at `src/cli/commands/headless.rs:120`.
A blank line prints after the bar only if `!quiet` at `src/cli/commands/headless.rs:121`.
The summary prints from `stats.snapshot()` at `src/cli/commands/headless.rs:126`.
The summary is never gated by `quiet` at `src/cli/commands/headless.rs:125`.
Export runs only if `cfg.out_prefix` is `Some` at `src/cli/commands/headless.rs:130`.
Export errors propagate with `?` at `src/cli/commands/headless.rs:132`.

The summary prints request, success, and failure counts.
The summary prints success rate only if `total > 0` at `src/cli/commands/headless.rs:150`.
The summary prints percentiles with `Latency` labels.
The values are `p50_service_ms` through `max_service_ms` at `src/cli/commands/headless.rs:156`.
The summary prints average queue wait at `src/cli/commands/headless.rs:161`.
The shed warning prints if `dropped_scheduled > 0` at `src/cli/commands/headless.rs:166`.
The warning header is `MEASUREMENT INVALID` at `src/cli/commands/headless.rs:169`.
The eviction note prints if `dropped_results > 0` at `src/cli/commands/headless.rs:178`.
Error counts print if non-empty at `src/cli/commands/headless.rs:187`.
Status codes print if non-empty at `src/cli/commands/headless.rs:195`.
Export writes CSV, JSON, and summary JSON files.
Filenames use prefix plus UTC timestamp at `src/cli/commands/headless.rs:211`.
Each export prints an `Exported:` line to stdout.

### 4.8 Report subcommand input handling

`report::run` takes one input path at `src/cli/commands/report.rs:6`.
A missing file fails with `Input file not found` at `src/cli/commands/report.rs:9`.
The extension match is case-sensitive at `src/cli/commands/report.rs:13`.
Extension `csv` selects the CSV path at `src/cli/commands/report.rs:14`.
Extension `json` selects the JSON path at `src/cli/commands/report.rs:15`.
Any other extension fails at `src/cli/commands/report.rs:16`.
A missing extension yields `""` and fails at `src/cli/commands/report.rs:16`.

CSV reading uses positional columns.
Column `1` is elapsed microseconds at `src/cli/commands/report.rs:35`.
Column `3` is the status code at `src/cli/commands/report.rs:36`.
Column `7` is the success flag at `src/cli/commands/report.rs:37`.
Column `8` is the error text at `src/cli/commands/report.rs:41`.
Unparseable numbers default to `0` at `src/cli/commands/report.rs:35`.
An unparseable success flag defaults to `false` at `src/cli/commands/report.rs:40`.
JSON reading deserialises `Vec<ExperimentResult>` at `src/cli/commands/report.rs:77`.
JSON latencies use `service_time.as_micros()` at `src/cli/commands/report.rs:85`.
The report summary prints to stdout at `src/cli/commands/report.rs:119`.
Status codes print sorted by code at `src/cli/commands/report.rs:147`.
Percentiles use rounded index math at `src/cli/commands/report.rs:168`.

### 4.9 Dummy subcommand wiring

`main` matches `Commands::Dummy { port }` at `src/main.rs:11`.
The call is `commands::dummy::run(port).await?` at `src/main.rs:12`.
`dummy::run` builds `DummyServer::new(port)` at `src/cli/commands/dummy.rs:5`.
`dummy::run` awaits `server.run()` at `src/cli/commands/dummy.rs:6`.
Dummy errors propagate to `main` and exit `1`.
Top-level flags do not affect the dummy path.

### 4.10 Dispatch logic

`main` parses once at `src/main.rs:8`.
A `Some(Dummy)` match runs the dummy path at `src/main.rs:11`.
A `Some(Report)` match runs the report path at `src/main.rs:14`.
The `None` arm reads `cli.quiet` at `src/main.rs:18`.
The `None` arm calls `cli.into_config()` at `src/main.rs:19`.
TUI runs if `cfg.url.is_empty() && cfg.command.is_none()`.
That check is at `src/main.rs:21`.
Headless runs in all other `None` cases at `src/main.rs:24`.
`cfg.command` is the `Config` script field, not the subcommand.
No CLI flag sets `Config.command`.
A config file can set `command` and force headless with no URL.
An empty `--url ""` also selects TUI when `command` is `None`.
No TTY check guards the TUI branch in `main.rs`.
Top-level flags are parsed but unused on subcommand paths.

### 4.11 TTY and ANSI behaviour

The headless banner checks `stdout().is_terminal()` at `src/cli/commands/headless.rs:21`.
The headless preamble does not check TTY.
The preamble checks only `quiet` at `src/cli/commands/headless.rs:24`.
The progress bar checks only `quiet` in the seam at `src/cli/commands/headless.rs:60`.
The help banner is a literal string at `src/cli/args.rs:5`.
The help banner contains ANSI escapes at `src/cli/args.rs:6`.
The help banner applies via `before_help` at `src/cli/args.rs:32`.
No TTY condition surrounds the help banner constant.
No colour suppression logic exists in `src/cli/`.

### 4.12 `NO_COLOR` and `--json` support

No `NO_COLOR` handling exists in `src/cli/`.
No `--json` flag exists in the `Cli` struct.
The `Cli` struct ends at `src/cli/args.rs:112`.
JSON export files exist under `--out`.
JSON summary mode for stdout does not exist.
Both features are absent in `0.1.2`.

## 5. Interface Shape

### `Cli` struct (`src/cli/args.rs:33`)

`Cli` derives `Parser` and `Debug` at `src/cli/args.rs:28`.
Fields are `url`, `method`, `body`, `rate`, `users`, `duration`.
Fields continue with `ramp_up`, `ramp_down`, `timeout`.
Fields continue with `header`, `cookie`, `quiet`, `out`.
Fields continue with `max_concurrency`, `pool_max_idle_per_host`.
Fields continue with `pool_idle_timeout`, `config`, `command`.
`command` is `Option<Commands>` at `src/cli/args.rs:111`.

### `Commands` enum (`src/cli/args.rs:115`)

`Commands` derives `Subcommand` and `Debug` at `src/cli/args.rs:114`.
Variant `Dummy` carries `port: u16` at `src/cli/args.rs:120`.
Variant `Report` carries `input: String` at `src/cli/args.rs:126`.

### `into_config` (`src/cli/args.rs:132`)

Signature: `pub fn into_config(&self) -> Config`.
The method loads the named file or defaults.
The method applies each present CLI override.
The method parses headers into `cfg.headers`.
The method parses cookies into one `Cookie` header.
The method may exit the process with code `2`.
The method returns no `Result`.

### Command functions

`pub async fn run_headless(cfg: Config, quiet: bool) -> anyhow::Result<()>` (`headless.rs:17`).
`pub async fn run_tui(cfg: Config) -> anyhow::Result<()>` (`tui_mode.rs:10`).
`pub fn run(input: &str) -> anyhow::Result<()>` (`report.rs:6`).
`pub async fn run(port: u16) -> anyhow::Result<()>` (`dummy.rs:4`).
`src/cli/mod.rs:6` re-exports `Cli` and `Commands`.

## 6. Constants and Bounds in the Seam

| Literal / constant | Value | Location |
| :--- | :--- | :--- |
| Help banner ANSI escapes | gradient codes | `args.rs:5` |
| Config and cookie exit code | `2` | `args.rs:139`, `args.rs:211` |
| Dummy default port | `8080` | `args.rs:119` |
| Progress bar length | `100` | `headless.rs:63` |
| Progress bar width | `40` cells | `headless.rs:66` |
| Separator length | `60` characters | `headless.rs:144`, `report.rs:120`, `tui_mode.rs:31` |
| Export timestamp format | `%Y%m%d-%H%M%S` | `headless.rs:211` |
| Stats channel capacity | `64` via constant | `headless.rs:43`, `constants.rs:116` |
| Progress interval | `200` ms via constant | `headless.rs:108`, `constants.rs:197` |

Merged defaults come from `src/core/constants.rs`.
Method default is `GET` at `constants.rs:74`.
Timeout default is `30` at `constants.rs:77`.
Duration default is `30` at `constants.rs:80`.
Target RPS default is `100` at `constants.rs:83`.
Users default is `10` at `constants.rs:86`.
Max concurrency default is `128` at `constants.rs:150`.
Pool idle per host default is `64` at `constants.rs:176`.
Pool idle timeout default is `15` at `constants.rs:183`.
No seam-local bound checks exist besides cookie validation.

## 7. Errors and Failure Paths

Config read error: prints to stderr, exits `2` (`args.rs:138`).
Config parse error: prints to stderr, exits `2` (`args.rs:138`).
Cookie error: prints to stderr, exits `2` (`args.rs:210`).
Header without colon: stores empty value, no error (`args.rs:196`).
Engine construction error: propagates `?`, exits `1` (`headless.rs:44`).
Export error: propagates `?`, exits `1` (`headless.rs:132`).
Report missing file: `bail!`, exits `1` (`report.rs:9`).
Report bad extension: `bail!`, exits `1` (`report.rs:16`).
Report CSV or JSON parse error: propagates `?`, exits `1`.
Dummy server error: propagates `?`, exits `1` (`dummy.rs:6`).
TUI error: propagates `?`, exits `1` (`tui_mode.rs:11`).
Shed-saturated run: prints warning, exits `0` (`headless.rs:166`).

## 8. Verification Map (observed coverage only)

Unit tests in `src/cli/args.rs:269` cover cookie parsing.
Tests cover multi-pair values at `args.rs:273`.
Tests cover base64 padding at `args.rs:279`.
Tests cover missing `=` at `args.rs:285`.
Tests cover empty name and value at `args.rs:290`.
Tests cover control characters at `args.rs:297`.

`tests/config_test.rs` covers config survival at `config_test.rs:237`.
Tests cover explicit flag override at `config_test.rs:278`.
Tests cover `--users` mode selection at `config_test.rs:312`.
Tests cover `-H` trimming at `config_test.rs:322`.
Tests cover cookie merge order at `config_test.rs:347`.
Tests cover cookie replacement of `-H` at `config_test.rs:367`.
Tests cover header without colon at `config_test.rs:401`.
Tests cover `--quiet` and `--no-progress` at `config_test.rs:409`.

`tests/cli_output_test.rs` covers quiet stdout at `cli_output_test.rs:56`.
Tests cover banner suppression on a pipe at `cli_output_test.rs:89`.
Tests cover shed warning under quiet at `cli_output_test.rs:119`.
Tests cover cookie bytes on the wire at `cli_output_test.rs:148`.
Tests cover malformed cookie failure at `cli_output_test.rs:184`.
No observed test covers the report subcommand in the seam files.
No observed test covers the dummy subcommand port default.
No observed test covers exit code `130`.
No observed test covers environment precedence.

## 9. Observed Deviations vs Rules

### vs `.agents/rules/cli-and-tui.md`

D1. Environment tier is absent.
Canonical order requires CLI over environment over config over defaults (`cli-and-tui.md:28`).
Code implements CLI over config over defaults only (`args.rs:134`).

D2. Exit code `0` does not mean valid.
The table defines `0` as valid (`cli-and-tui.md:19`).
A shed run prints `MEASUREMENT INVALID` and returns `Ok` (`headless.rs:166`, `headless.rs:135`).

D3. Exit code `130` is absent.
The table defines `130` for interruption (`cli-and-tui.md:22`).
No `exit(130)` exists in `src/` (grep, Section 4.3).

D4. Banner and preamble go to stdout.
The rule requires banners and progress on stderr or suppression (`cli-and-tui.md:11`).
Headless prints both with `println!` (`headless.rs:22`, `headless.rs:25`).

D5. Help banner ignores TTY state.
The rule requires ANSI disable when stdout is not a TTY (`cli-and-tui.md:12`).
The banner literal has no TTY guard (`args.rs:5`, `args.rs:32`).

D6. `NO_COLOR` and `--json` stdout mode are absent.
The rule records this as a known gap (`cli-and-tui.md:12`).
No handling exists in `src/cli/` (Section 4.12).

D7. TUI dispatch has no TTY guard in `main.rs`.
Headless is defined as the CI mode (`cli-and-tui.md:47`).
The TUI branch checks only URL and command (`main.rs:21`).

### vs `.agents/rules/load-testing-domain.md`

D8. `think_time_ms` has no CLI flag.
The rule names this gap explicitly (`load-testing-domain.md:16`).
No flag exists in the `Cli` struct (`args.rs:33`).

D9. `Config.command` has no CLI flag.
The rule requires each `Config` field on the CLI (`load-testing-domain.md:49`).
The script command is reachable only via config file (`config.rs:74`).

D10. Mode selection is asymmetric.
`--users` forces `Mode::Users` (`args.rs:169`).
`--rate` never forces `Mode::Rps` (`args.rs:164`).

D11. Durations are bare seconds.
The rule wants Go-style durations (`load-testing-domain.md:43`).
All duration flags are integer seconds (`args.rs:55`).

D12. Bound flags omit default and maximum in help.
The rule requires default, maximum, and memory consequence (`load-testing-domain.md:50`).
`--max-concurrency` help states only open-loop scope (`args.rs:88`).
Pool flags state no numeric default or maximum (`args.rs:92`).

D13. Summary labels service times as latency.
The rule forbids conflating the two (`load-testing-domain.md:55`).
Headless prints `p50_service_ms` under a `Latency` label (`headless.rs:156`).

## 10. Open Questions

Q1. Should a shed run exit non-zero in `0.1.3`?
The rule notes distinct codes are needed (`cli-and-tui.md:24`).
This spec records the question only.

Q2. Which environment names should the env tier use?
No names exist in code today.
The canonical order names no variables.

Q3. Should `--rate` force open-loop mode?
Code today preserves a file `Users` mode.
Intent is not stated in code.

Q4. Should `-H` without `:` fail hard?
Code today stores an empty value.
The adjacent comment claims silent drops were the old defect (`args.rs:193`).

Q5. Should the help banner check TTY or `NO_COLOR`?
Code today emits ANSI unconditionally.
Clap colour handling interaction is unverified here.

Q6. Should `Config.command` gain a CLI flag?
The field exists in config only today.
No seam code states intent.

## 11. Appendix: Candidate ADRs Embodied in This Seam

- Exit-code contract: shed validity, interruption `130`, and runtime `1` need one decision.
- Configuration precedence contract: env tier, complete `Config` flag coverage, and mode forcing need one decision.
- Output contract: stdout versus stderr, `NO_COLOR`, and `--json` summary need one decision.
