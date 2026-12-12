# TUI Specification — RuStress 0.1.2

> **Phase 1 target (0.1.3) — source of truth.** The block below supersedes 0.1.2 descriptions where they conflict. Locked decisions: process signals (SIGINT/SIGTERM) break the loop, join the input task, drain, then `TerminalGuard::drop` restores — the Ctrl+C key event is not the only clean exit; global `1`/`2` keys and display-only `+/-` removed so form fields accept digits; `Esc` quits from Dashboard; `Ctrl+R` refreshes dashboard config from the restarted run (no stale drain timer); dashboard starts `IDLE`; `Resize` sets dirty; full input channel drops one event, closed channel ends input; `get_config()` preserves CLI timeout/concurrency/pool values; brand string reads `RUSTRESS`. No visual overhaul in Phase 1 (Phase 2).


| Field | Value |
| :--- | :--- |
| Version | 0.1.2 (`Cargo.toml:3`) |
| Status | Current-state (as-is) |
| Seam | TUI (`src/tui/`) |
| Source files | `src/tui/mod.rs`, `src/tui/guard.rs`, `src/tui/app.rs`, `src/tui/event.rs`, `src/tui/theme.rs`, `src/tui/banner.rs`, `src/tui/views/mod.rs`, `src/tui/views/dashboard.rs`, `src/tui/views/runner.rs`, `src/tui/views/helpers.rs` |
| Wiring read, not specced | `src/cli/commands/tui_mode.rs`, `src/runner/controller.rs` (only the calls the TUI makes) |
| Source of truth | Code. Where code and rules disagree, this spec states the code and flags the disagreement in §10. |

## 1. Intent and scope

The TUI is the interactive observation surface of RuStress.
The operator edits a run configuration in a form.
The operator starts a real load run from the form.
The operator watches live counters on a dashboard.
The operator stops the run, or quits, and the terminal returns to the shell.

In scope:

- Terminal takeover and restoration (`TerminalGuard`).
- The configurator form view (`RunnerView`), also titled "Config".
- The dashboard view (`DashboardView`).
- Key and mouse handling in both views.
- The run lifecycle as the TUI drives it: start, poll, stop, drain, shutdown.
- Rendering of the shed-requests warning.
- Focus, resize, and redraw behaviour.

Out of scope:

- CLI dispatch and flag parsing (`src/cli/`). Only traced where it wires into the TUI.
- The load engine, scheduler, and metrics internals (`src/runner/`, `src/metrics/`). Only the `RunController` calls the TUI makes are specced.
- Post-run summary printing, except the one wiring fact in §5.9.
- Any behaviour the code does not implement yet, such as engine-side `+/-` adjustment.

## 2. Vocabulary

- **Configurator / form view**: `RunnerView` (`src/tui/views/runner.rs`), shown under the "Config" tab. It holds ten text inputs.
- **Dashboard view**: `DashboardView` (`src/tui/views/dashboard.rs`), shown under the "Dashboard" tab. It renders one `StatsSnapshot` plus derived history.
- **TerminalGuard**: the RAII owner of raw mode, the alternate screen, and mouse capture (`src/tui/guard.rs`).
- **Drain state**: the `draining` boolean on `App` and the `"DRAINING"` dashboard status. The engine has been told to stop. In-flight requests finish before the status becomes `"FINISHED"`.
- **RunController**: `runner::RunController`. It owns at most one run: engine build, spawn, cancel, drain, join (`src/runner/controller.rs:34-41`).
- **Snapshot**: `StatsSnapshot`, a point-in-time copy of the authoritative counters (`src/core/snapshot.rs:6-39`).

## 3. App states

`App` carries three orthogonal pieces of state (`src/tui/app.rs:23-36`):

1. `view`: `AppView::Runner` or `AppView::Dashboard` (`src/tui/app.rs:17-21`).
2. `run_active: bool` and `draining: bool`.
3. `dash_view.status: String`: one of `"RUNNING"`, `"DRAINING"`, `"FINISHED"`, or any other string passed to the badge renderer.

```text
                    Ctrl+R (valid form, controller.start Ok)
        Runner  ------------------------------------------->  Dashboard
          ^    \                                                  |
          |     \  '2' / Shift+Left/Right / Tab / BackTab         | elapsed >= dur
          |      ------------------------------------------->     v
          |                                                DRAINING (draining=true,
          |                                                 controller.stop())
          |                                                    |
          |     '1' / Shift+Left/Right / Tab / BackTab         | handle_stats sees
          +--------------------------------------------------  !controller.is_running()
                                                               v
                                                           FINISHED
                                                       (run_active=false)

     Any view: Ctrl+C / Ctrl+Q / Esc (Runner only) -> run_tui breaks loop
               -> event thread joined -> controller.shutdown().await -> Ok(stats)
     Dashboard, run_active: Ctrl+S -> stop_run() -> DRAINING
```

State facts the diagram cannot show:

- The dashboard status starts as `"RUNNING"` at construction, before any run exists (`src/tui/views/dashboard.rs:122`).
- The view starts as `AppView::Runner` (`src/tui/app.rs:50`).
- `FINISHED` is set only inside `handle_stats` (`src/tui/app.rs:183-188`). No snapshot means no transition.

## 4. User stories

- **TU-1**: As an operator, I edit URL, method, headers, body, mode, target, duration, ramps, and think time, then start the run, so the dashboard shows real traffic.
- **TU-2**: As an operator, I move between form fields with the keyboard and mouse, so I can correct any field before starting.
- **TU-3**: As an operator, I switch between the form and the dashboard without stopping a run, so I can inspect either view at any time.
- **TU-4**: As an operator, I stop a run early, so in-flight requests drain and the dashboard reports `FINISHED`.
- **TU-5**: As an operator, I quit at any time, so the run is cancelled and drained, and my shell works normally afterwards.
- **TU-6**: As an operator, I see a warning when the generator sheds scheduled requests, so I do not trust invalid latency figures.
- **TU-7**: As an operator, I get a named error for a bad form value, so no run executes against numbers I did not enter.
- **TU-8**: As an operator, I resize the terminal, so views re-layout or show a minimum-size notice instead of corrupting the screen.

## 5. Behaviour rules

### 5.1 TerminalGuard construction and teardown

- `TerminalGuard::enter()` MUST call `enable_raw_mode()` first (`src/tui/guard.rs:32`).
- `enter()` MUST construct the guard before entering the alternate screen (`src/tui/guard.rs:38-41`, comment at `:34-37`).
- `enter()` MUST then execute `EnterAlternateScreen` and `EnableMouseCapture` in one `execute!` (`src/tui/guard.rs:43-47`).
- If the `execute!` call fails, the `?` MUST drop the guard (`src/tui/guard.rs:47`). The drop disables raw mode.
- `terminal()` MUST build a `ratatui::Terminal<CrosstermBackend<Stdout>>` over a fresh `io::stdout()` handle, not the guard's stored handle (`src/tui/guard.rs:57-59`).
- `Drop` MUST do nothing when `active` is false (`src/tui/guard.rs:64-66`). It sets `active = false` before teardown (`:67`).
- `Drop` MUST, in this order: call `disable_raw_mode()` (`:71`); execute `LeaveAlternateScreen`, `DisableMouseCapture`, and `cursor::Show` (`:72-77`); flush stdout (`:78`).
- `Drop` MUST discard every teardown result (`let _ =`, `:69-78`). Teardown failure must not panic and must not mask an earlier error.
- No code sets `active` back to true or false outside `enter()` and `Drop`.

### 5.2 Exactly which crossterm calls exist in the seam

Grep of `src/tui/` for crossterm takeover and input calls gives this complete list:

| Call | Location |
| :--- | :--- |
| `enable_raw_mode()` | `guard.rs:32` only |
| `execute!(EnterAlternateScreen, EnableMouseCapture)` | `guard.rs:43-47` only |
| `disable_raw_mode()` | `guard.rs:71` only |
| `execute!(LeaveAlternateScreen, DisableMouseCapture, cursor::Show)` | `guard.rs:72-77` only |
| `crossterm::event::poll(timeout)` | `event.rs:33`, `event.rs:59` |
| `crossterm::event::read()` | `event.rs:38`, `event.rs:60` |
| `Event::Key` construction for `tui-input` | `views/runner.rs:377` |

- No other `enable_raw_mode`, `EnterAlternateScreen`, or `EnableMouseCapture` call exists in the crate. `tests/structural_safety_test.rs:78-97` asserts this.
- The seam contains no title, bracketed-paste, focus-change, or keyboard-enhancement calls.
- Text editing key handling is delegated to `tui_input::backend::crossterm::EventHandler` (`views/runner.rs:9`, `:379`). That call is inside the `tui-input` crate, not in this seam.

### 5.3 Event loop and redraw

- `run_tui` MUST enter the guard first, then build the ratatui terminal, then build `App` (`src/tui/app.rs:362-365`).
- Terminal input MUST run on a blocking thread spawned by `EventLoop::spawn` (`src/tui/event.rs:54`). The channel capacity is `STATS_CHANNEL_CAPACITY` = 64 (`src/core/constants.rs:116`, used at `src/tui/event.rs:52`).
- The input thread MUST poll with a 10 ms timeout (`src/tui/event.rs:27`, `:59`).
- The main loop MUST redraw only when `dirty` is true (`src/tui/app.rs:376`, `:381-390`). It starts dirty.
- The main loop MUST bound each iteration with a 10 ms sleep in the same `tokio::select!` as the event receive (`src/tui/app.rs:409`).
- A key event MUST set `dirty = true` unless it quits (`src/tui/app.rs:396-401`). A mouse event MUST set `dirty = true` (`:402-405`).
- Any other event MUST NOT set `dirty` (`src/tui/app.rs:406`). This includes `Event::Resize`. See §5.8.
- After each select iteration, the loop MUST drain one newest snapshot via `controller.poll()` and set `dirty = true` if one existed (`src/tui/app.rs:412-415`).
- A closed event channel (`None`) MUST break the loop (`src/tui/app.rs:407`).

### 5.4 Global keys (checked before either view, `src/tui/app.rs:66-105`)

| Key | Effect |
| :--- | :--- |
| Ctrl+C, Ctrl+Q | Return `true` from `handle_key`: quit. Matches any modifiers that contain CONTROL (`:68-72`). |
| Ctrl+S, only if `run_active` | Call `stop_run()`, return `false` (`:73-78`). |
| `1` (any modifiers) | Set view to Runner, return `false` (`:80-83`). |
| `2` (any modifiers) | Set view to Dashboard, return `false` (`:84-87`). |
| Tab, only in Dashboard | Set view to Runner (`:88-91`). |
| BackTab, only in Dashboard | Set view to Runner (`:92-95`). |
| Shift+Left, Shift+Right (exact SHIFT) | Toggle view (`:96-103`). |

Consequences that follow from the code:

- The `1` and `2` arms run before the form handler. Typing `1` or `2` into a form field does not reach the field. `2` switches to the Dashboard. `1` stays on the form and discards the keypress.
- Ctrl+S with no active run falls through to the view handler. In the Runner view the key reaches `tui-input`.
- Ctrl+R is not a global key. It works only in the Runner view (§5.5).

### 5.5 Form (Runner) keys (`src/tui/views/runner.rs:321-382`)

| Key | Effect |
| :--- | :--- |
| Tab, Down | `focus_next()` (`:334-337`) |
| BackTab, Up | `focus_prev()` (`:338-341`) |
| Right | `focused_field += 5` if `current < 5 && current + 5 < visible.len()` (`:342-348`) |
| Left | `focused_field -= 5` if `current >= 5` (`:349-355`) |
| Enter | `focus_next()` if not on the last visible field; no wrap, no start (`:356-361`) |
| Esc | Return `true`: quit (`:362`) |
| Space | Toggle load mode, unless the focused field is Headers or Body (`:364-371`). In Headers/Body the key falls through to text input. |
| All other keys | Passed to `tui-input` for the focused field, then `validate()` runs (`:375-381`) |

Focus rules:

- Visible fields are the ten `FormField` values, minus `ThinkTime` in RPS mode (`src/tui/views/runner.rs:114-134`).
- `focus_next` and `focus_prev` MUST wrap around the visible list (`:284-304`).
- Navigation keys MUST NOT call `validate()`. Only text-input keys do.
- `toggle_load_mode()` MUST flip `rps`/`users`, rewrite inputs 4 and 5, and reset `focused_field` to 0 (`:306-317`).
- Left/Right without SHIFT are column jumps, not cursor movement. The cursor never receives them.

Start rule (in `App`, not in `RunnerView`):

- Ctrl+R in the Runner view MUST call `runner_view.get_config()` (`src/tui/app.rs:112-119`).
- On `Err(errors)`, `App` MUST set `status_msg` to `cannot start: <errors joined by "; ">` and stay on the form (`:115-118`).
- On `Ok(cfg)`, `App` MUST call `controller.start(config)` (`:120`).
- On controller `Ok`, `App` MUST set `run_active = true`, `draining = false`, dashboard status `"RUNNING"`, `start_time = now`, clear `status_msg`, and switch to the Dashboard (`:121-128`).
- On controller `Err(errors)`, `App` MUST set the same `cannot start:` status message and stay (`:129-131`).
- `controller.start` refuses a second run while one is in flight (`src/runner/controller.rs:55-57`).
- Starting from the form DOES start the real engine. Trace: `controller.start` builds `LoadEngine::new(cfg, tx)` and `tokio::spawn`s `engine.run(cancel)` (`src/runner/controller.rs:59-69`). The CLI shell only forwards the final stats (`src/cli/commands/tui_mode.rs:10-22`).

### 5.6 Dashboard keys (`src/tui/app.rs:138-151`)

- `+` or `=` MUST add 10.0 to `dash_view.target_value` (`:141-144`).
- `-` or `_` MUST subtract 10.0, floored at 0.0 via `.max(0.0)` (`:145-148`).
- Every other key code MUST be ignored and return `false` (`:149`).
- `+/-` adjustment is display-only. The code comment states this: "Draft logic, will integrate with engine next" (`:139`). No call reaches `RunController`, `LoadEngine`, or any scheduler setting.
- `target_value` is rendered in the status line (`src/tui/views/dashboard.rs:198-202`) and used only as a sparkline maximum fallback (`:267`, `:410`).
- `target_value` starts at the CLI config's `target_rps`, even in Users mode (`:120`, set from `src/tui/app.rs:46`).

### 5.7 Mouse

- Mouse events MUST be ignored unless the view is Runner (`src/tui/app.rs:155-164`).
- In the Runner view, `App` MUST subtract 1 from `mouse.row` when `row > 0`, then forward (`:158-162`). A click on row 0 reaches nothing.
- `RunnerView::handle_mouse` MUST act only on `MouseEventKind::Down(_)` (`src/tui/views/runner.rs:386`).
- It MUST map row `(row - 1) / 2` and column `column / max(width / 2, 1)` to a field index (`:390-403`). Rows 0–4 map to fields; column 1 adds 5.
- A mouse event in the Dashboard view still sets `dirty = true` in the run loop (`src/tui/app.rs:402-405`).

### 5.8 Resize

- The event thread forwards resize events like any other event (`src/tui/event.rs:59-66`).
- `run_tui` MUST ignore them: the `Some(_)` arm does nothing and does not set `dirty` (`src/tui/app.rs:406`).
- On the next dirty redraw, `App::render` MUST copy `frame.area()` into `width`/`height` and call `resize()` on both views (`src/tui/app.rs:198-202`).
- Observed consequence: with no run active and no key or mouse event, a resize has no visible effect until the next snapshot or keypress. During a run, snapshots arrive continuously, so the resize lands on the next snapshot redraw.
- `RunnerView::render` MUST show "Terminal too small — resize to at least 70×16" when `width < 70 || height < 16` (`src/tui/views/runner.rs:490-503`).
- `DashboardView::render` MUST show "Terminal too small — resize to at least 60×16" when `width < 60 || height < 16` (`src/tui/views/dashboard.rs:145-158`).

### 5.9 Dashboard data source

- The dashboard MUST read `StatsSnapshot` values from `RunController::poll()`, not from the retention ring (`src/tui/app.rs:412-415`, `src/runner/controller.rs:85-92`).
- `poll()` MUST drain the bounded channel (capacity 64) and return only the newest snapshot (`src/runner/controller.rs:88-91`).
- `App::handle_stats` MUST pass the snapshot to `dash_view.update_stats` (`src/tui/app.rs:166-167`).
- `update_stats` MUST store the snapshot, and sample history at most once per second (`src/tui/views/dashboard.rs:129-137`).
- History MUST keep at most 60 samples per series (`:123`). Each push trims from the front with `remove(0)` (`:78-89`).
- Rendered latencies are the service-time fields `p50_service_ms` … `max_service_ms` (`:251-255`), labelled P50/P90/P95/P99/Max.
- Phase and progress MUST come from wall-clock elapsed time against the constructed duration, not from the engine (`:13-31`, `:160-162`).
- The dashboard duration, ramps, target, and mode string MUST come from the config passed to `App::new` (`src/tui/app.rs:42-48`). A later form edit does not update them. Ctrl+R start resets only `start_time` and status (`:124-125`); it does not reset stats, history, `target_value`, mode, or duration.
- Average RPS MUST be `requests / elapsed` since `start_time`, a cumulative mean (`src/tui/views/dashboard.rs:164-168`). History RPS uses the same cumulative formula (`:67-71`).
- Wiring after quit: `run_tui` returns `controller.stats().cloned()` (`src/tui/app.rs:429`). The CLI shell snapshots it for the post-run summary (`src/cli/commands/tui_mode.rs:17-21`). Totals never come from the ring.

### 5.10 Shed (invalid measurement) notice

- When `s.dropped_scheduled > 0`, `render_shed_notice` MUST draw one line of warning text (`src/tui/views/dashboard.rs:295-320`).
- The text MUST contain the count: `⚠ N REQUEST(S) SHED — generator saturated; raise --max-concurrency or lower the rate` (`:300-303`).
- The strip MUST sit at the top-left of the full frame area (`:309-314`, called with `frame.area()` at `:286`). It paints over the header row.
- The strip width MUST be `min(notice length, area.width)`. Width under 20 MUST skip the notice (`:304-307`).
- The notice renders only in the Dashboard view. The Runner view shows no shed warning.
- No other validity marker exists in the seam. `dropped_results` is not rendered in the TUI.

### 5.11 Stop, drain, quit, shutdown

- `stop_run()` MUST call `controller.stop()`, set `draining = true`, set status `"DRAINING"`, and set `status_msg` to `"Stopping..."` (`src/tui/app.rs:191-196`).
- `controller.stop()` MUST only cancel the run token; the drain barrier still applies (`src/runner/controller.rs:96-100`).
- In `handle_stats`, if `run_active && !draining` and elapsed ≥ dashboard duration, `App` MUST enter drain the same way `stop_run` does, with message `"Draining: waiting for in-flight requests..."` (`src/tui/app.rs:169-177`).
- In `handle_stats`, if `draining && !controller.is_running()`, `App` MUST set `run_active = false`, `draining = false`, status `"FINISHED"`, and message `"Test completed."` (`:183-188`).
- `FINISHED` MUST NOT be decided by `inflight == 0` (comment at `:179-182`).
- On quit (Ctrl+C, Ctrl+Q, Esc in Runner, channel close, or draw error), `run_tui` MUST, in order: cancel the event token and await the input task (`:420-421`); call `controller.shutdown().await` (`:427`); clone the stats (`:429`); then return, dropping the guard (`:432-435`).
- `shutdown()` MUST stop the run and await its task handle (`src/runner/controller.rs:106-113`).
- `RunController::drop` MUST call `stop()` (`src/runner/controller.rs:126-132`). It cancels; it does not await the task.

### 5.12 Form validation: reported versus coerced

`validate()` (`src/tui/views/runner.rs:251-277`) checks exactly three fields:

- URL: non-empty (`:254-256`) and starts with `http` (`:257-262`).
- Target: parses as `u32` (`:264-268`).
- Duration: parses as `u64` (`:270-276`).

`get_config()` (`src/tui/views/runner.rs:411-485`):

- MUST report, never coerce, a malformed header line (`parse_headers`, `:149-169`): missing `:` or an invalid header name is an error.
- MUST report, never coerce, a non-numeric Target, Duration, Ramp Up, Ramp Down, or Think Time (`parse_field`, `:172-184`). The first failing numeric field returns `Err` immediately (`:431-450`); later fields are not checked in that call.
- MUST prepend any stored `validate()` errors, collected from a `HashMap`, so their order is not defined (`:423`).
- MUST run `Config` validation only through the engine: `get_config` performs no URL check of its own beyond the stored errors. A bad URL typed but never validated (navigation keys and Ctrl+R do not call `validate()`) reaches `controller.start`, where `LoadEngine::new` rejects it (`src/runner/controller.rs:60`).
- MUST coerce these values silently: empty method → `"GET"` (`:464-468`); Users mode target ignored for `target_rps` = 100 (`:471`); RPS mode `num_users` = 10 (`:460`); empty body → `None` (`:416`).
- MUST hardcode values the form does not expose: `timeout_secs: 30` (`:475`), `max_concurrency: 1000` (`:481`), `pool_max_idle_per_host: 64` (`:482`), `pool_idle_timeout_secs: 15` (`:483`), `command: None`, `out_prefix: None` (`:479-480`). Values from the initial config for these fields are discarded.
- On screen, a field error MUST render the label and value in red, and the info box MUST show `CAUTION:` plus the message for the focused field (`:552-580`, `:663-673`).
- On start failure, the error MUST appear in the centered status overlay (`src/tui/app.rs:115-118`, `:324-354`). The overlay width is `min(msg.len() + 6, 60)`, height 3, and it is skipped entirely when the frame is smaller than the unclamped width (`:325-330`).
- `status_msg` MUST persist across redraws until a successful start clears it (`:126`) or `handle_stats`/`stop_run` replaces it.

## 6. Interface shape

Public surface of the seam (`src/tui/mod.rs:3-14`): `app`, `banner`, `event`, `guard`, `theme`, `views`; re-exports `App`, `run_tui`, `banner`, `short_banner`, `EventLoop`, `TerminalGuard`, `Theme`.

| Type / function | Meaning | Key signatures |
| :--- | :--- | :--- |
| `TerminalGuard` | RAII owner of terminal takeover (`guard.rs:23-26`) | `enter() -> io::Result<Self>` (`:30`); `terminal(&self) -> io::Result<Terminal<CrosstermBackend<Stdout>>>` (`:57`); `Drop` (`:62`) |
| `App` | Root state: view, both sub-views, theme, status, controller, size (`app.rs:23-36`) | `new(cfg: Config) -> Self` (`:39`); `handle_key(KeyEvent) -> bool` — true means quit (`:63`); `handle_mouse(MouseEvent)` (`:155`); `handle_stats(StatsSnapshot)` (`:166`); `stop_run()` (`:191`); `render(&mut Frame, Rect)` (`:198`) |
| `AppView` | Which view is visible (`:17-21`) | `Runner`, `Dashboard` |
| `run_tui` | The whole interactive loop (`:356-358`) | `async fn run_tui(cfg: Config) -> anyhow::Result<Option<Arc<RunStats>>>` |
| `EventLoop` | Blocking-thread terminal input (`event.rs:16-22`) | `new() -> Self` (`:25`); `has_input() -> bool` (`:32`); `next_event() -> Option<Event>` (`:37`); `spawn(self, CancellationToken) -> (Receiver<Event>, JoinHandle<()>)` (`:48-51`) |
| `RunnerView` | Form state (`runner.rs:187-194`) | `new(Config)` (`:197`); `validate()` (`:251`); `resize(u16, u16)` (`:279`); `focus_next()` / `focus_prev()` (`:284`, `:293`); `toggle_load_mode()` (`:306`); `handle_input(KeyEvent) -> bool` (`:321`); `handle_mouse(MouseEvent)` (`:384`); `get_config() -> Result<Config, Vec<String>>` (`:411`); `render(&mut Frame, Rect, &Theme)` (`:487`) |
| `FormField` | The ten fields, in order (`:17-28`) | `Url, Method, Headers, Body, LoadMode, Target, Duration, RampUp, RampDown, ThinkTime` |
| `DashboardView` | Dashboard state (`dashboard.rs:94-108`) | `new(ramp_up, steady, ramp_down, target_rps, mode)` (`:111`); `update_stats(StatsSnapshot)` (`:129`); `resize(u16, u16)` (`:139`); `render(&self, &mut Frame, Rect, &Theme)` (`:144`) |
| `LatencyHistory` | Bounded sparkline series (`:43-91`) | `new(max_len)`; `push(&StatsSnapshot, elapsed_secs)` |
| `Theme` | Colour palette and style factories (`theme.rs:4-19`) | `dark()` (`:22`), `light()` (`:41`), `detect_dark_mode() -> bool` (`:60`), `Default` = detected (`:146-154`) |
| `banner()` / `short_banner()` | Help-screen ASCII art (`banner.rs:4`, `:18`) | `fn() -> String`. Not called by any TUI rendering code. |

Notes:

- `EventLoop::has_input` and `next_event` have no caller in `src/` (grep). Only `spawn` is used by `run_tui`.
- `DashboardView::render` takes `&self`; `RunnerView::render` takes `&mut self`.
- The header brand string is the literal `" STEADYQ "` (`src/tui/app.rs:264`), not the crate name.
- Help bar bindings differ per tab and are data in `render_help_bar` (`src/tui/app.rs:280-296`). §5.4–5.6 are the implemented truth; the help bar is a subset (§10).

## 7. Constants and bounds

| Bound | Value | Location |
| :--- | :--- | :--- |
| Event channel capacity | 64 (`STATS_CHANNEL_CAPACITY`) | `src/core/constants.rs:116`; used `src/tui/event.rs:52` |
| Input poll timeout | 10 ms | `src/tui/event.rs:27` |
| Main-loop sleep | 10 ms | `src/tui/app.rs:409` |
| Latency history length | 60 samples, 4 series | `src/tui/views/dashboard.rs:123` |
| History sampling interval | 1.0 s | `src/tui/views/dashboard.rs:63-66`, `:132` |
| Default App size | 80×24 | `src/tui/app.rs:58-59` |
| Runner minimum size | 70×16 | `src/tui/views/runner.rs:490` |
| Dashboard minimum size | 60×16 | `src/tui/views/dashboard.rs:145` |
| App layout | 3 / Min(10) / 3 | `src/tui/app.rs:211-215` |
| Status overlay | height 3, width ≤ 60 | `src/tui/app.rs:325-330` |
| Shed strip minimum width | 20 cells | `src/tui/views/dashboard.rs:305` |
| `+/-` step | 10.0, floor 0.0 | `src/tui/app.rs:142`, `:146` |
| Status-code bar cap | 40 blocks | `src/tui/views/dashboard.rs:469` |
| Form hardcodes | timeout 30, concurrency 1000, pool 64, idle 15 s | `src/tui/views/runner.rs:475`, `:481-483` |

The seam adds no other named bound. History trim is the front-removal loop at `src/tui/views/dashboard.rs:78-89`.

## 8. Errors and failure paths

- **Raw-mode failure**: `enable_raw_mode()?` returns before the guard exists (`src/tui/guard.rs:32`). No takeover has happened, so no restore is needed. `run_tui` propagates the error (`src/tui/app.rs:362`).
- **Alternate-screen failure**: `execute!(...)?` drops the constructed guard (`src/tui/guard.rs:43-47`). Drop runs the full teardown, including leaving an alternate screen that was never entered.
- **Terminal build failure**: `guard.terminal()?` propagates and drops the guard (`src/tui/app.rs:363`).
- **Draw failure**: stored in `draw_error`, the loop breaks, the event thread is cancelled and joined, the controller is shut down, and the error returns after teardown scheduling (`src/tui/app.rs:382-389`, `:420-435`). The comment at `:377-378` states the intent.
- **Event read failure** (spawn path): the input thread breaks (`src/tui/event.rs:68`). Its sender drops, the receiver drains queued events, then `None` breaks the main loop (`src/tui/app.rs:407`). The run ends as `Ok(stats)`, not as an error.
- **Event poll failure**: swallowed as `false` by `unwrap_or(false)` (`src/tui/event.rs:33`, `:59`). The thread keeps polling.
- **Full event channel**: `try_send` error breaks the input thread (`src/tui/event.rs:64-66`). The comment says an event is dropped, but the code breaks the thread. After queued events drain, the main loop exits. See §10.
- **`has_input` / `next_event` failures**: swallowed (`unwrap_or(false)`, `.ok()`). These methods are unused in production paths (§6).
- **Panic paths**: `Drop` runs on unwind, so the guard restores the terminal and `RunController::drop` cancels the run. `panic = "abort"` would skip both; `tests/structural_safety_test.rs:126-140` asserts no profile sets it.
- **Residual panic risks in code**: unchecked index arithmetic exists but is bounded: form inputs are index-fixed (`src/tui/views/runner.rs:375-379`); mouse column math guards zero width with `.max(1)` (`:390`); the status overlay casts `msg.len() + 6` to `u16` (`src/tui/app.rs:325`).
- **Signals**: the seam contains no signal handler (grep: no `signal`/`ctrlc` match in `src/tui/`). Ctrl+C works only because raw mode turns it into a key event (§5.4). An external SIGINT, SIGTERM, or SIGKILL skips `Drop`. See §10.

## 9. Verification map (observed coverage only)

Unit tests inside the seam:

| Test | Location | Covers |
| :--- | :--- | :--- |
| `headers_typed_into_the_form_reach_the_config` | `src/tui/views/runner.rs:692-702` | `get_config` header parsing (TU-7) |
| `config_file_headers_are_shown_in_the_form` | `src/tui/views/runner.rs:704-712` | Initial headers rendered back into the form |
| `a_malformed_header_is_reported_instead_of_dropped` | `src/tui/views/runner.rs:714-725` | Malformed header error (TU-7) |
| `an_invalid_number_is_reported_instead_of_coerced` | `src/tui/views/runner.rs:727-733` | Bad Duration error (TU-7) |
| `test_banner_contains_rustress`, `test_banner_has_version`, `test_short_banner_not_empty` | `src/tui/banner.rs:27-43` | Banner strings only |

Integration tests:

| Test | Location | Covers |
| :--- | :--- | :--- |
| `starting_a_run_generates_real_traffic` | `tests/tui_run_test.rs:66-112` | `RunController::start` generates traffic against the real dummy server (TU-1, engine half) |
| `a_stopped_run_drains_and_keeps_its_counters` | `tests/tui_run_test.rs:114-156` | Stop drains, counters survive (TU-4, controller half) |
| `a_second_start_is_refused_rather_than_silently_replacing_the_run` | `tests/tui_run_test.rs:158-179` | Double-start refusal (§5.5) |
| `dropping_the_controller_cancels_an_in_flight_run` | `tests/tui_run_test.rs:186-217` | Controller `Drop` cancels (§5.11) |
| `terminal_takeover_is_confined_to_the_tui_guard` | `tests/structural_safety_test.rs:78-97` | §5.2 confinement |
| `the_terminal_guard_restores_from_drop` | `tests/structural_safety_test.rs:105-119` | `Drop` contains `disable_raw_mode` and `LeaveAlternateScreen` |
| `no_profile_aborts_on_panic` | `tests/structural_safety_test.rs:126-140` | `panic = "abort"` ban |

Confirmed gaps (no test found in `src/tui/` or `tests/tui_run_test.rs`):

- No test drives `App::handle_key`, `RunnerView::handle_input`, or either `render` method. There is no TTY in CI, and no fake terminal is used.
- No test covers: global `1`/`2` keys, Esc on the Dashboard, `+/-` behaviour, mouse mapping, resize handling, `FINISHED`/`DRAINING` transitions in `App`, the shed notice rendering, theme detection, or the event thread.
- The `tui_run_test.rs` header states the reason: the tests exercise `RunController`, "the thing the terminal drives", not the terminal itself (`tests/tui_run_test.rs:17-23`).

## 10. Observed deviations vs `.agents/rules/cli-and-tui.md`

Each item states the rule, then the code fact with file:line.

1. **Rule §5: "SIGINT must restore the terminal."** Code: no signal handler exists in `src/tui/` (grep, §8). Only a raw-mode Ctrl+C *key event* restores, via the normal loop exit (`src/tui/app.rs:68-72`). An external SIGINT/SIGTERM sent to the process skips `Drop`.
2. **Help bar vs implemented keys.** The Dashboard help bar advertises `Esc → Exit` (`src/tui/app.rs:294`), but the Dashboard handler ignores Esc (`:138-151`). Esc quits only from the Runner view (`src/tui/views/runner.rs:362`).
3. **`1`/`2` view keys swallow form input.** `App` intercepts `1` and `2` before the form (`src/tui/app.rs:80-87`). An operator cannot type `1` or `2` in any field. The digits appear in neither help bar (`:281-296`).
4. **`+/-` adjusts display only.** The Dashboard help bar advertises `+/- → Adj.` (`src/tui/app.rs:293`). The handler mutates `target_value` only; the comment admits "Draft logic, will integrate with engine next" (`:139-148`). See §5.6.
5. **Dashboard shows RUNNING before any run.** `DashboardView::new` sets status `"RUNNING"` (`src/tui/views/dashboard.rs:122`) and starts `start_time` at construction (`:114`). Pressing `2` before Ctrl+R shows a running dashboard with zeroed counters and a ticking elapsed clock.
6. **Dashboard configuration is frozen at App construction.** Duration, ramps, target, and mode come from the CLI config (`src/tui/app.rs:42-48`). Ctrl+R start does not refresh them (`:120-128`). If the operator edits Duration or Target in the form, the dashboard progress, phase, drain trigger, and `+/-` baseline still use the old values. The drain trigger at `:171` compares against this stale duration.
7. **Resize events do not redraw.** `run_tui` ignores all non-key, non-mouse events (`src/tui/app.rs:406`), including `Event::Resize`. Views resize only on the next dirty frame (§5.8). TU-8 holds only when traffic or input is flowing.
8. **Full input channel kills the input thread.** The comment says a full channel "drops an input event" (`src/tui/event.rs:62-63`). The code breaks the thread on `try_send` error (`:64-66`), which ends the whole TUI after queued events drain (§8).
9. **Form validation is partial.** Rule §3 requires validating everything at startup before spawning. `validate()` checks URL, Target, and Duration only (`src/tui/views/runner.rs:251-277`). Ramp Up, Ramp Down, and Think Time are checked only inside `get_config` (§5.12), and the stored URL error exists only after a text keypress triggers `validate()`.
10. **Form start discards initial config values.** `get_config` hardcodes timeout, concurrency, and pool settings (§5.12), so CLI/config-file values for those fields never reach a TUI-started run. This cuts against the §3 precedence rule (CLI > config file > defaults) for those fields.
11. **Help bar omits implemented quit keys.** Ctrl+C and Ctrl+Q quit (`src/tui/app.rs:68-72`) but appear in neither help bar. The Config help bar shows `Esc → Exit` (`:287`), which is correct for that view only.
12. **Brand string mismatch.** The header renders `" STEADYQ "` (`src/tui/app.rs:264`). The crate and banner say RUSTRESS (`src/tui/banner.rs:7-13`). This is cosmetic; no rule covers it. Recorded as observed fact.
13. **Shed notice paints over the header.** `render_shed_notice` draws at the top-left of the full frame (`src/tui/views/dashboard.rs:286`, `:309-314`). The TU-6 requirement (visible warning) holds, but the strip overwrites the brand and tab row while active.

Conforming facts, for balance:

- All takeover calls live in `src/tui/guard.rs` (§5.2), and teardown lives in `Drop` (§5.1). Rule §5 holds for `?`, early return, and unwind paths.
- The render/input loop does not block on the network or on run tasks during operation: input runs on its own thread, snapshots are polled with `try_recv`, and each loop iteration is bounded by the 10 ms sleep (`src/tui/app.rs:392-415`). Blocking awaits (`event_task`, `shutdown`) occur only on the exit path (`:420-427`).
- The dashboard reads totals from `StatsSnapshot` counters, never from the ring (§5.9). This matches `telemetry-seams.md` §1.
- `dropped_scheduled > 0` renders a visible warning in the TUI (§5.10), matching `telemetry-seams.md` §2. The headless summary path is in `src/cli/commands/tui_mode.rs:50-57`, outside this seam.

## 11. Open questions

Each question is open. This spec does not guess the answer.

- **OQ-1**: Should `+/-` drive the engine (target rate or users) in a later version? No controller API for live adjustment exists today (`src/runner/controller.rs`). Product decision needed.
- **OQ-2**: Should Esc quit from the Dashboard as the help bar advertises, or is the help bar wrong? (`src/tui/app.rs:294` vs `:138-151`.)
- **OQ-3**: Are `1`/`2` intended as global view keys, knowing they block typing those digits in the form? (`src/tui/app.rs:80-87`.)
- **OQ-4**: Should Ctrl+R refresh the dashboard duration, mode, and target from the form config, and reset stats and history? Today it resets only `start_time` and status (`:124-125`).
- **OQ-5**: Should a resize event set `dirty`? Today it does not (`:406`).
- **OQ-6**: Should a full input channel drop one event, as the comment says, or end the session, as the code does? (`src/tui/event.rs:62-66`.)
- **OQ-7**: Is external-signal restoration (SIGTERM/SIGINT to the process) in scope for the TUI, or only the raw-mode Ctrl+C key path? No handler exists (§8).
- **OQ-8**: Should `get_config` preserve timeout, concurrency, and pool values from the initial config instead of hardcoding them? (`src/tui/views/runner.rs:475-483`.)
- **OQ-9**: Is the `"STEADYQ"` header brand intentional? (`src/tui/app.rs:264`.)
- **OQ-10**: Should the dashboard explain measurement invalidity beyond the shed strip, for example when `dropped_results > 0`? Today the TUI does not render that field (§5.10).

## 12. Appendix: candidate ADRs embodied in this seam

- **ADR candidate A — TerminalGuard RAII**: All terminal takeover sits behind one guard; construction order guarantees cleanup on partial failure; teardown lives in `Drop`; `panic = "abort"` is banned. Evidence: `src/tui/guard.rs`, `tests/structural_safety_test.rs:78-140`.
- **ADR candidate B — RunController separation**: The TUI drives a terminal-free `RunController` instead of owning engine lifecycle in the event loop. This seam exists so run behaviour is testable without a TTY against a real server. Evidence: `src/runner/controller.rs:1-21`, `tests/tui_run_test.rs`, `src/tui/app.rs:33`, `:366-368`.
- **ADR candidate C — Snapshot-fed, dirty-only rendering**: The dashboard consumes `StatsSnapshot` frames from a bounded channel (newest wins), never the retention ring; the loop redraws only on state change and polls snapshots without blocking. Evidence: `src/tui/app.rs:372-415`, `src/tui/event.rs:41-47`, `src/runner/controller.rs:80-92`.
