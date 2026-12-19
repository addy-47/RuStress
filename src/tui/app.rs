use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use tokio_util::sync::CancellationToken;

use std::time::{Duration, Instant};

use super::EventLoop;
use super::TerminalGuard;
use super::Theme;
use super::commands::{
    CommandId, Dispatch, HintContext, KeyCtx, by_leader_key, dispatch_key, hints_for,
    leader_hint_line,
};
use super::dialogs::{DialogOutcome, DialogStack, DialogState};
use super::theme::ThemeName;
use crate::core::config::{Config, Mode};
use crate::core::error::RunnerError;
use crate::core::snapshot::StatsSnapshot;
use crate::history::{HistoryEntry, HistoryStore};
use crate::runner::controller::ShutdownSignals;
use crate::runner::{RunController, RunStats};
use crate::tui::views::helpers::vertical_chunks;
use crate::tui::views::history::HistoryAction;
use crate::tui::views::{DashboardView, HistoryView, RunnerView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    Runner,
    Dashboard,
    History,
}

/// Non-form config problems worth surfacing on TUI entry.
///
/// A blank target is the normal starting state of a plain `rustress` launch,
/// so the "either url or command" rule is omitted; everything else (a zero
/// rate, stages in Users mode, an invalid header from a config file) is shown
/// inside the TUI instead of hard-exiting after the terminal was taken over.
fn startup_notice(cfg: &Config) -> Option<String> {
    let err = cfg.validate().err()?;
    let messages: Vec<&str> = err
        .messages()
        .iter()
        .filter(|message| !message.contains("either url or command"))
        .map(String::as_str)
        .collect();
    if messages.is_empty() {
        None
    } else {
        Some(format!("config: {}", messages.join("; ")))
    }
}

pub struct App {
    pub view: AppView,
    pub runner_view: RunnerView,
    pub dash_view: DashboardView,
    pub history_view: HistoryView,
    pub theme: Theme,
    pub status_msg: Option<String>,
    /// Transient non-blocking status toast: `(message, deadline)`.
    pub toast: Option<(String, Instant)>,
    pub run_active: bool,
    pub draining: bool,
    /// Owns the actual load run. The dashboard used to render "RUNNING" with
    /// no traffic behind it because the engine was constructed and dropped.
    pub controller: RunController,
    /// Config snapshot of the currently running / most recent run for history persistence.
    pub last_run_config: Option<Config>,
    /// Finished-with-error outcome of the last run, when it failed.
    /// `check_completion` fills this from the controller; `run_tui`
    /// returns it as an error so the process exits nonzero.
    pub run_failure: Option<String>,
    pub width: u16,
    pub height: u16,
    /// Open dialogs (TU-16); only the top dialog receives input.
    pub dialogs: DialogStack,
    /// Leader (`Ctrl+B`) deadline (TU-15); `None` when not armed.
    pub leader_until: Option<Instant>,
    /// Theme active before the picker opened, for Esc revert (TU-19).
    pub theme_before_picker: Option<ThemeName>,
    /// Header tab hit rects from the last render (TU-18).
    pub tab_rects: Vec<(AppView, Rect)>,
    /// Footer `? Help` hit rect from the last render.
    pub help_rect: Rect,
    /// `NO_COLOR` snapshot from process start (forces mono, TU-19).
    pub no_color: bool,
}

impl App {
    pub fn new(cfg: Config) -> Self {
        let theme = Theme::default();
        let runner_view = RunnerView::new(cfg.clone());
        let dash_target = match cfg.mode {
            Mode::Users => cfg.num_users,
            Mode::Rps => cfg.target_rps,
        };
        let dash_view = DashboardView::new(
            cfg.ramp_up_secs,
            cfg.steady_dur_secs,
            cfg.ramp_down_secs,
            dash_target,
            format!("{:?}", cfg.mode).to_lowercase(),
        );
        let history_view = HistoryView::new(HistoryStore::default_location());
        Self {
            view: AppView::Runner,
            runner_view,
            dash_view,
            history_view,
            theme,
            status_msg: startup_notice(&cfg),
            toast: None,
            run_active: false,
            draining: false,
            controller: RunController::new(),
            last_run_config: None,
            run_failure: None,
            width: 80,
            height: 24,
            dialogs: DialogStack::new(),
            leader_until: None,
            theme_before_picker: None,
            tab_rects: Vec::new(),
            help_rect: Rect::default(),
            no_color: std::env::var("NO_COLOR").is_ok_and(|value| !value.is_empty()),
        }
    }

    /// True while a text field owns printable input (TU-15): runner text
    /// inputs (not Method/LoadMode/unprompted Collections), History filter,
    /// and open dialogs.
    pub fn text_field_focused(&self) -> bool {
        self.dialogs.is_open()
            || (self.view == AppView::Runner && self.runner_view.text_field_focused())
            || (self.view == AppView::History && self.history_view.filter_active)
    }

    fn expire_leader(&mut self) {
        if self
            .leader_until
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.leader_until = None;
        }
    }

    /// Time-driven upkeep between terminal events. Returns true when the
    /// visible state changed and a redraw is needed.
    ///
    /// A leader chord that outlives its deadline must not keep its hint
    /// painted until the next keypress (D6): the event loop calls this on
    /// every tick, and `handle_key` also expires before dispatching so a
    /// stale chord can never consume a key.
    pub fn tick(&mut self) -> bool {
        let armed = self.leader_until.is_some();
        self.expire_leader();
        let mut dirty = armed && self.leader_until.is_none();
        if self
            .toast
            .as_ref()
            .is_some_and(|(_message, deadline)| Instant::now() >= *deadline)
        {
            self.toast = None;
            dirty = true;
        }
        dirty
    }

    /// Show a transient status toast that never traps input.
    pub fn set_toast(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), Instant::now() + Duration::from_secs(4)));
    }

    /// Execute a registry command. Returns true when the app should quit.
    pub fn execute_command(&mut self, id: CommandId) -> bool {
        match id {
            CommandId::Quit => true,
            CommandId::StartRun => {
                self.try_start_run();
                false
            }
            CommandId::StopRun => {
                if self.run_active {
                    self.stop_run();
                }
                false
            }
            CommandId::SwitchToConfig => {
                self.view = AppView::Runner;
                false
            }
            CommandId::SwitchToDashboard => {
                self.view = AppView::Dashboard;
                false
            }
            CommandId::SwitchToHistory => {
                self.history_view.refresh();
                self.view = AppView::History;
                false
            }
            CommandId::NextView => {
                self.view = match self.view {
                    AppView::Runner => AppView::Dashboard,
                    AppView::Dashboard => {
                        self.history_view.refresh();
                        AppView::History
                    }
                    AppView::History => AppView::Runner,
                };
                false
            }
            CommandId::PrevView => {
                self.view = match self.view {
                    AppView::Runner => {
                        self.history_view.refresh();
                        AppView::History
                    }
                    AppView::Dashboard => AppView::Runner,
                    AppView::History => AppView::Dashboard,
                };
                false
            }
            CommandId::NextField => {
                if self.view == AppView::Runner {
                    self.runner_view.focus_next();
                }
                false
            }
            CommandId::PrevField => {
                if self.view == AppView::Runner {
                    self.runner_view.focus_prev();
                }
                false
            }
            CommandId::ToggleMode => {
                // Space toggles only outside Headers/Body (TU-5 honesty).
                if self.view == AppView::Runner && self.runner_view.space_toggles() {
                    self.runner_view.toggle_load_mode();
                }
                false
            }
            CommandId::OpenHelp => {
                self.dialogs.push(DialogState::help());
                false
            }
            CommandId::OpenPalette => {
                if !self.dialogs.top_is_palette() {
                    self.dialogs.push(DialogState::palette());
                }
                false
            }
            CommandId::CycleTheme => {
                if self.no_color_active() {
                    self.status_msg = Some("Theme: mono (NO_COLOR)".to_string());
                    return false;
                }
                let builtins = ThemeName::builtins();
                let next = builtins
                    .iter()
                    .position(|name| *name == self.theme.name)
                    .map(|index| builtins[(index + 1) % builtins.len()])
                    .unwrap_or(ThemeName::Rustress);
                self.set_theme(next, true);
                self.status_msg = Some(format!("Theme: {}", self.theme.name.as_str()));
                false
            }
            CommandId::OpenThemePicker => {
                if self.no_color_active() {
                    self.status_msg = Some("Theme: mono (NO_COLOR)".to_string());
                    return false;
                }
                self.open_theme_picker();
                false
            }
            CommandId::ImportCurl => {
                self.view = AppView::Runner;
                self.runner_view.open_curl_prompt();
                false
            }
            CommandId::ImportBruno => {
                self.view = AppView::Runner;
                self.runner_view.open_bruno_import_prompt();
                false
            }
            CommandId::ToggleCollections => {
                self.runner_view.toggle_collections();
                false
            }
            CommandId::ToggleSchedule => {
                self.runner_view.toggle_schedule();
                false
            }
        }
    }

    fn open_theme_picker(&mut self) {
        self.theme_before_picker = Some(self.theme.name);
        self.dialogs
            .push(DialogState::theme_picker(self.theme.name));
    }

    /// Apply the theme picker's live preview to the current frame.
    fn sync_theme_preview(&mut self) {
        let preview = self.dialogs.top().and_then(|top| top.preview_theme());
        if let Some(name) = preview
            && name != self.theme.name
        {
            self.set_theme(name, false);
        }
    }

    fn apply_dialog_outcome(&mut self, outcome: DialogOutcome) -> bool {
        match outcome {
            DialogOutcome::None => false,
            DialogOutcome::Close => {
                let was_picker = self.dialogs.top_is_theme_picker();
                self.dialogs.pop();
                if was_picker && let Some(previous) = self.theme_before_picker.take() {
                    self.set_theme(previous, false);
                }
                false
            }
            DialogOutcome::RunCommand(id) => {
                self.dialogs.pop();
                self.execute_command(id)
            }
            DialogOutcome::PickTheme(name) => {
                self.dialogs.pop();
                self.theme_before_picker = None;
                self.set_theme(name, true);
                self.status_msg = Some(format!("Theme: {}", self.theme.name.as_str()));
                false
            }
        }
    }

    /// True when `NO_COLOR` is set non-empty (forces mono, TU-19).
    pub fn no_color_active(&self) -> bool {
        self.no_color
    }

    /// Current effective-context facts for registry dispatch/hints.
    pub fn key_ctx(&self) -> KeyCtx {
        KeyCtx {
            view: match self.view {
                AppView::Runner => HintContext::Config,
                AppView::Dashboard => HintContext::Dashboard,
                AppView::History => HintContext::History,
            },
            dialog: self.dialogs.top_ref().map(|top| top.kind()),
            run_active: self.run_active,
            space_toggles: self.runner_view.space_toggles(),
            no_color: self.no_color_active(),
            text_field_focused: self.text_field_focused(),
            inline_edit_open: match self.view {
                AppView::Runner => self.runner_view.inline_edit_open(),
                AppView::History => self.history_view.has_overlay(),
                AppView::Dashboard => false,
            },
        }
    }

    /// Switch the active theme, optionally persisting the picker choice.
    /// Runtime changes resolve through TU-19 precedence: `NO_COLOR`
    /// forces mono and nothing is persisted. Persist failures are
    /// logged, never swallowed.
    pub fn set_theme(&mut self, name: ThemeName, persist: bool) {
        let effective = if self.no_color_active() {
            ThemeName::Mono
        } else {
            name
        };
        self.theme = Theme::from_name(effective);
        if persist
            && effective == name
            && let Err(error) = super::theme::persist_theme(effective)
        {
            tracing::error!("failed to persist theme choice: {error}");
        }
    }

    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};

        self.expire_leader();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // TU-2: Ctrl+C / Ctrl+Q quit through every layer (leader, dialog).
        if ctrl && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('q')) {
            return self.execute_command(CommandId::Quit);
        }

        // TU-15 leader chord: the next key after Ctrl+B is a command.
        if self.leader_until.is_some() {
            self.leader_until = None;
            return match key.code {
                KeyCode::Esc => false,
                KeyCode::Char(ch) => match by_leader_key(ch.to_ascii_lowercase()) {
                    Some(def) => self.execute_command(def.id),
                    None => false,
                },
                _ => false,
            };
        }

        // TU-16: an open dialog traps keys first (Ctrl+P/Ctrl+T/Tabs
        // and friends cannot fire or nest over a dialog); Esc closes
        // it (not quit). Ctrl+C/Ctrl+Q above beat the trap (TU-2).
        if self.dialogs.is_open() {
            let outcome = match self.dialogs.top().map(|top| top.handle_key(key)) {
                Some(outcome) => outcome,
                None => DialogOutcome::None,
            };
            if outcome == DialogOutcome::None {
                self.sync_theme_preview();
            }
            return self.apply_dialog_outcome(outcome);
        }

        // TU-6 / TU-25: Esc dismisses a visible status overlay before quitting.
        if key.code == KeyCode::Esc && self.status_msg.is_some() {
            self.status_msg = None;
            return false;
        }

        // Registry dispatch is the single source for global keys
        // (Ctrl+P/T/R/S, Ctrl+B leader arm, Shift+Arrows, Tab in
        // Dashboard, root Esc, F1/'?' Quick Guide). TU-6 behaviour is
        // preserved through the registry; field-local keys (Tab in
        // the form, digits, Space) fall through to the view below.
        let ctx = self.key_ctx();
        match dispatch_key(key, &ctx) {
            Some(Dispatch::Command(id)) => return self.execute_command(id),
            Some(Dispatch::ArmLeader) => {
                self.leader_until = Some(Instant::now() + Duration::from_secs(2));
                return false;
            }
            Some(Dispatch::Consume) => return false,
            None => {}
        }

        let outcome = match self.view {
            AppView::Runner => self.runner_view.handle_input(key),
            AppView::Dashboard => matches!(key.code, KeyCode::Esc),
            AppView::History => match self.history_view.handle_key(key) {
                HistoryAction::ReloadConfig(id) => {
                    if let Some(entry) = self
                        .history_view
                        .entries
                        .iter()
                        .find(|e| e.id == id)
                        .cloned()
                    {
                        let cfg = entry.to_config(&self.runner_view.base_config);
                        self.runner_view.apply_config(cfg);
                        self.view = AppView::Runner;
                        self.status_msg = None;
                    }
                    false
                }
                HistoryAction::Notice(msg) => {
                    self.history_view.notice = Some(msg);
                    false
                }
                HistoryAction::None => matches!(key.code, KeyCode::Esc),
            },
        };
        if let Some(message) = self.runner_view.take_toast() {
            self.set_toast(message);
        }
        outcome
    }

    /// Route one terminal event. Returns true when the app should quit.
    ///
    /// Pasted text is inserted as data, never replayed as key events: a
    /// newline inside a paste is not Enter and a tab is not Tab, so a
    /// multi-line paste cannot jump focus or trigger a quit.
    pub fn handle_event(&mut self, event: crossterm::event::Event) -> bool {
        use crossterm::event::Event;
        match event {
            Event::Paste(text) => {
                if !self.dialogs.is_open()
                    && self.view == AppView::Runner
                    && let Some(message) = self.runner_view.handle_paste(&text)
                {
                    self.set_toast(message);
                }
                false
            }
            Event::Key(key) => self.handle_key(key),
            Event::Mouse(mouse) => self.handle_mouse(mouse),
            _ => false,
        }
    }

    fn try_start_run(&mut self) {
        let config = match self.runner_view.get_config() {
            Ok(cfg) => cfg,
            Err(errors) => {
                self.status_msg = Some(format!("cannot start: {}", errors.messages().join("; ")));
                return;
            }
        };
        let refresh = config.clone();
        match self.controller.start(config) {
            Ok(()) => {
                self.run_active = true;
                self.draining = false;
                self.last_run_config = Some(refresh.clone());
                // A previous run's failure must not poison this run's exit.
                self.run_failure = None;
                self.dash_view.refresh_from_config(&refresh);
                self.status_msg = None;
                self.view = AppView::Dashboard;
            }
            Err(errors) => {
                // Non-form validation failures (stages in Users mode, a bad
                // header from a config file, target_rps = 0) are recoverable:
                // stay on the form so the operator can fix or retry Ctrl+R.
                self.status_msg = Some(format!("cannot start: {errors}"));
                self.view = AppView::Runner;
            }
        }
    }

    /// Handle a mouse event. Returns `true` when the app should quit
    /// (e.g. clicking Quit inside the Command Palette).
    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> bool {
        // TU-16/18: an open dialog receives mouse first (click rows,
        // wheel scroll, click-outside closes).
        if self.dialogs.is_open() {
            let outcome = match self.dialogs.top().map(|top| top.handle_mouse(mouse)) {
                Some(outcome) => outcome,
                None => DialogOutcome::None,
            };
            if outcome == DialogOutcome::None {
                self.sync_theme_preview();
            }
            return self.apply_dialog_outcome(outcome);
        }
        // The footer's `? Help` is clickable in every view: a fresh launch
        // focuses the URL field, where `?` is field text (D10), so the
        // pointer is the discoverable path to the Quick Guide.
        if mouse.kind == crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left)
        {
            let help = self.help_rect;
            let inside = mouse.column >= help.x
                && mouse.column < help.x.saturating_add(help.width)
                && mouse.row >= help.y
                && mouse.row < help.y.saturating_add(help.height);
            if inside {
                self.dialogs.push(DialogState::help());
                return false;
            }
        }
        // TU-18: header tabs are clickable in every view.
        if mouse.kind == crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left)
        {
            for (view, rect) in &self.tab_rects {
                let inside = mouse.column >= rect.x
                    && mouse.column < rect.x.saturating_add(rect.width)
                    && mouse.row >= rect.y
                    && mouse.row < rect.y.saturating_add(rect.height);
                if inside {
                    let chosen = *view;
                    if chosen == AppView::History {
                        self.history_view.refresh();
                    }
                    self.view = chosen;
                    return false;
                }
            }
        }
        match self.view {
            AppView::Runner => {
                self.runner_view.handle_mouse(mouse);
                if self.runner_view.take_run_request() {
                    self.try_start_run();
                }
                if let Some(message) = self.runner_view.take_toast() {
                    self.set_toast(message);
                }
            }
            AppView::Dashboard => {
                if mouse.kind
                    == crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left)
                    && self.dash_view.export_hit(mouse.column, mouse.row)
                {
                    let msg = self.export_dashboard_summary();
                    self.set_toast(msg);
                } else {
                    self.dash_view.handle_mouse(mouse);
                }
            }
            AppView::History => match self.history_view.handle_mouse(mouse) {
                HistoryAction::ReloadConfig(id) => {
                    if let Some(entry) = self
                        .history_view
                        .entries
                        .iter()
                        .find(|e| e.id == id)
                        .cloned()
                    {
                        let cfg = entry.to_config(&self.runner_view.base_config);
                        self.runner_view.apply_config(cfg);
                        self.view = AppView::Runner;
                        self.status_msg = None;
                    }
                }
                HistoryAction::Notice(msg) => {
                    self.history_view.notice = Some(msg.clone());
                    self.set_toast(msg);
                }
                HistoryAction::None => {}
            },
        }
        false
    }

    /// Export the current/latest dashboard run summary JSON via `HistoryStore::export_entry`
    /// (stripping embedded URL userinfo).
    pub fn export_dashboard_summary(&self) -> String {
        if !self.dash_view.has_exportable_data() {
            return "no run data to export".to_string();
        }
        let cfg = self
            .last_run_config
            .as_ref()
            .unwrap_or(&self.runner_view.base_config);
        let entry = HistoryEntry::from_run(cfg, &self.dash_view.stats).with_sparklines(
            &self.dash_view.latency_history.rps,
            &self.dash_view.latency_history.p99,
        );
        let valid_id = match crate::history::validate_id(&entry.id) {
            Ok(id) => id,
            Err(err) => return format!("export refused: {err}"),
        };
        let filename = format!("rustress-{valid_id}-summary.json");
        let dest = std::path::PathBuf::from(&filename);
        let result = match &self.history_view.store {
            Some(store) => store.export_entry(&entry, &dest),
            None => {
                let fallback = HistoryStore::new(std::env::temp_dir().join("rustress-export-tmp"));
                fallback.export_entry(&entry, &dest)
            }
        };
        match result {
            Ok(()) => format!("Exported {filename}"),
            Err(err) => format!("export failed: {err}"),
        }
    }

    pub fn handle_stats(&mut self, snap: StatsSnapshot) {
        self.dash_view.update_stats(snap);

        if self.run_active && !self.draining {
            let elapsed = self.dash_view.start_time.elapsed();
            if elapsed >= self.dash_view.duration {
                // Natural expiry only observes the drain (B3): the engine
                // stops dispatch itself and finishes in-flight requests.
                // controller.stop() is reserved for explicit Ctrl+S / quit /
                // signal, where the operator asked for a prompt stop.
                self.draining = true;
                self.dash_view.status = String::from("DRAINING");
                self.status_msg = Some("Draining: waiting for in-flight requests...".to_string());
            }
        }

        self.check_completion();
    }

    /// Transition an ended run to FINISHED. Returns true on the transition.
    ///
    /// FINISHED is decided by the run task completing, not by an in-flight
    /// count reaching zero. `inflight` is admitted at dispatch, so it can
    /// read 0 during a ramp before any request is admitted, which would
    /// report a finished run that has not started.
    ///
    /// The loop calls this every tick, not only when a snapshot arrives
    /// (B4): the run can finish between snapshot ticks, and no further
    /// snapshot is produced after that, so a poll-only check wedges the
    /// dashboard in DRAINING. `render` calls it too, so a frame can never
    /// be drawn from the wedged state.
    pub fn check_completion(&mut self) -> bool {
        if self.run_active && !self.controller.is_running() {
            self.run_active = false;
            self.draining = false;
            self.dash_view.freeze_elapsed();
            if let Some(failure) = self.controller.take_failure() {
                self.dash_view.status = String::from("FAILED");
                self.status_msg = Some(format!("Test failed: {failure}"));
                self.run_failure = Some(failure);
            } else {
                self.dash_view.status = String::from("FINISHED");
                // Do not block live sparklines with a center modal after normal completion.
                self.status_msg = None;
                self.run_failure = None;
            }
            if let (Some(cfg), Some(store)) = (&self.last_run_config, &self.history_view.store)
                && self.dash_view.stats.requests > 0
            {
                let entry = HistoryEntry::from_run(cfg, &self.dash_view.stats).with_sparklines(
                    &self.dash_view.latency_history.rps,
                    &self.dash_view.latency_history.p99,
                );
                if let Err(err) = store.save(&entry) {
                    tracing::error!("failed to save run history: {err}");
                    self.history_view.notice = Some(format!("history save failed: {err}"));
                } else {
                    self.history_view.refresh();
                }
            }
            true
        } else {
            false
        }
    }

    pub fn stop_run(&mut self) {
        self.controller.stop();
        self.draining = true;
        self.dash_view.status = String::from("DRAINING");
        self.status_msg = Some("Stopping...".to_string());
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect) {
        self.check_completion();
        self.width = area.width;
        self.height = area.height;
        self.runner_view.resize(area.width, area.height);
        self.dash_view.resize(area.width, area.height);

        // Paint the entire canvas opaque so zero terminal wallpaper bleeds through.
        frame.render_widget(
            Block::default().style(Style::default().bg(self.theme.bg).fg(self.theme.text)),
            area,
        );

        let chunks = vertical_chunks(
            area,
            vec![
                Constraint::Length(2), // Compact header + bottom divider
                Constraint::Min(10),   // Content
                Constraint::Length(2), // Status bar (top divider + one hint line)
            ],
        );

        self.tab_rects = render_header(
            frame,
            chunks[0],
            &self.theme,
            self.view,
            &self.dash_view.status,
        );

        match self.view {
            AppView::Runner => {
                self.runner_view.render(frame, chunks[1], &self.theme);
            }
            AppView::Dashboard => {
                self.dash_view.render(frame, chunks[1], &self.theme);
            }
            AppView::History => {
                self.history_view.render(frame, chunks[1], &self.theme);
            }
        }

        render_status_bar(frame, chunks[2], self);

        if let Some((message, _deadline)) = &self.toast {
            render_toast(frame, area, message, &self.theme);
        }

        if let Some(ref msg) = self.status_msg {
            render_status_overlay(frame, area, msg, &self.theme);
        }

        self.dialogs.render(frame, area, &self.theme);
    }
}

fn render_header(
    frame: &mut Frame<'_>,
    area: Rect,
    theme: &Theme,
    active_view: AppView,
    run_status: &str,
) -> Vec<(AppView, Rect)> {
    let tabs = [
        (AppView::Runner, "[1] Setup"),
        (AppView::Dashboard, "[2] Live Dashboard"),
        (AppView::History, "[3] History"),
    ];
    // Branding: " Ru" (ember bold) + "S" (cyan bold) + "tress " (cyan) = 10 cells + "│ " (2).
    let mut tab_rects = Vec::new();
    let mut x = area.x + 12;
    for (i, (view, label)) in tabs.iter().enumerate() {
        if i > 0 {
            x += 1;
        }
        let width = label.chars().count() as u16 + 2;
        tab_rects.push((
            *view,
            Rect {
                x,
                y: area.y,
                width,
                height: 1,
            },
        ));
        x += width;
    }

    let mut spans: Vec<Span> = vec![
        Span::styled(
            " Ru",
            Style::default()
                .fg(theme.primary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "S",
            Style::default()
                .fg(theme.secondary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("tress ", Style::default().fg(theme.secondary)),
        Span::styled("│ ", Style::default().fg(theme.border)),
    ];
    for (i, (view, label)) in tabs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        let style = if *view == active_view {
            theme.tab_active_style()
        } else {
            theme.tab_inactive_style()
        };
        spans.push(Span::styled(format!(" {label} "), style));
    }

    let (badge_text, badge_style) = theme.status_badge(run_status);
    let version = format!(" v{} ", crate::core::constants::VERSION);
    let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let badge_w = badge_text.chars().count();
    let ver_w = version.chars().count();
    let avail = area.width as usize;
    if used + badge_w + ver_w < avail {
        let gap = avail - used - badge_w - ver_w;
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(badge_text, badge_style));
        spans.push(Span::styled(version, theme.subtle_style()));
    } else if used + badge_w < avail {
        let gap = avail - used - badge_w;
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(badge_text, badge_style));
    }

    let block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.bg));

    let para = Paragraph::new(Line::from(spans)).block(block);
    frame.render_widget(para, area);
    tab_rects
}

/// TU-20 status bar. The root hint line is minimal and locked (ADR-0009
/// amendment): `Ctrl+R Run` and `Shift+←/→ Views` on the left, a clickable
/// `? Help` on the right. Every other binding lives in the Quick Guide. A
/// dialog traps keys, so its own hint line replaces the root one. Validity
/// reads `snap.measurement_valid` directly and renders as text, never colour
/// alone.
fn render_status_bar(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let ctx = app.key_ctx();

    let mut spans: Vec<Span> = Vec::new();
    let mut help_rect = Rect::default();
    if app.leader_until.is_some() {
        spans.push(Span::styled(
            " Leader: chord ",
            Style::default()
                .fg(theme.on_accent)
                .bg(theme.primary)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            leader_hint_line(),
            Style::default().fg(theme.text),
        ));
    } else if app.dialogs.is_open() {
        for (key, desc) in hints_for(&ctx) {
            let short_desc = match desc {
                "Start or restart run" => "Run",
                "Stop run" => "Stop",
                "Dashboard" => "Dash",
                "History" => "Hist",
                "Next view" => "Next",
                "Prev view" => "Prev",
                "Next field" => "Field",
                "Previous field" => "PrevF",
                "Toggle load mode" => "Mode",
                "Quick Guide (help)" => "Guide",
                "Command palette" => "Palette",
                "Cycle theme" => "Theme",
                "Theme picker" => "Picker",
                other => other,
            };
            spans.push(Span::styled(
                format!(" {key} "),
                Style::default()
                    .fg(theme.on_accent)
                    .bg(theme.secondary)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                format!(" {short_desc} "),
                Style::default().fg(theme.text),
            ));
        }
    } else {
        let key_style = Style::default()
            .fg(theme.on_accent)
            .bg(theme.secondary)
            .add_modifier(Modifier::BOLD);
        let desc_style = Style::default().fg(theme.text);
        spans.push(Span::styled(" Ctrl+R ", key_style));
        spans.push(Span::styled(" Run  ", desc_style));
        spans.push(Span::styled(" Shift+←/→ ", key_style));
        spans.push(Span::styled(" Views", desc_style));

        // One-line footer: theme and validity are the first things dropped
        // when the terminal narrows. A valid measurement says nothing (the
        // header already carries run state); only INVALID earns a badge.
        let help_w = " ? ".chars().count() + " Help".chars().count();
        let used: usize = spans.iter().map(|span| span.content.chars().count()).sum();
        let mut room = (area.width as usize).saturating_sub(used + help_w);

        let invalid_badge = " MEASUREMENT INVALID ";
        let invalid_w = invalid_badge.chars().count();
        let theme_label = format!(" theme:{} ", theme.name.as_str());
        let theme_w = theme_label.chars().count();
        let mut show_invalid = false;
        let mut show_theme = false;
        if !app.dash_view.stats.measurement_valid && invalid_w < room {
            show_invalid = true;
            room = room.saturating_sub(invalid_w);
        }
        if theme_w < room {
            show_theme = true;
        }

        let mut meta: Vec<Span> = Vec::new();
        if show_theme {
            meta.push(Span::styled(theme_label, theme.subtle_style()));
        }
        if show_invalid {
            meta.push(Span::styled(invalid_badge, theme.invalid_badge_style()));
        }
        let meta_w: usize = meta.iter().map(|span| span.content.chars().count()).sum();
        let gap = (area.width as usize).saturating_sub(used + meta_w + help_w);
        spans.extend(meta);
        spans.push(Span::raw(" ".repeat(gap)));
        help_rect = Rect {
            x: area.x + (used + meta_w + gap) as u16,
            y: area.y + 1,
            width: help_w as u16,
            height: 1,
        };
        spans.push(Span::styled(" ? ", key_style));
        spans.push(Span::styled(" Help", desc_style));
    }

    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.bg));

    let para = Paragraph::new(Line::from(spans)).block(block);
    frame.render_widget(para, area);
    app.help_rect = help_rect;
}

/// One-line non-blocking toast above the status bar; never traps input.
fn render_toast(frame: &mut Frame<'_>, area: Rect, message: &str, theme: &Theme) {
    if area.width < 12 || area.height < 6 {
        return;
    }
    let width = (message.chars().count() as u16 + 4).min(area.width.saturating_sub(2));
    let rect = Rect {
        x: area.x + area.width.saturating_sub(width + 2),
        y: area.y + area.height.saturating_sub(5),
        width,
        height: 1,
    };
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(Span::styled(
            format!(" {message} "),
            Style::default().fg(theme.text).bg(theme.highlight),
        )),
        rect,
    );
}

fn render_status_overlay(frame: &mut Frame<'_>, area: Rect, msg: &str, theme: &Theme) {
    if area.width < 10 || area.height < 3 {
        return;
    }
    let popup_width = (area.width.saturating_sub(8)).clamp(20, 64).min(area.width);
    let inner_width = popup_width.saturating_sub(2) as usize;
    let lines_needed = if inner_width > 0 {
        msg.chars().count().div_ceil(inner_width)
    } else {
        1
    };
    let popup_height = (lines_needed as u16 + 2)
        .clamp(3, 7)
        .min(area.height.saturating_sub(2).max(3));
    let popup_area = Rect {
        x: area.x + (area.width - popup_width) / 2,
        y: area.y + (area.height - popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };
    let is_error = {
        let lower = msg.to_ascii_lowercase();
        lower.starts_with("cannot start")
            || lower.starts_with("test failed")
            || lower.contains("failed")
            || lower.contains("error")
    };
    let (title, accent) = if is_error {
        (" Error (Esc dismisses) ", theme.error)
    } else {
        (" Notice (Esc dismisses) ", theme.warning)
    };
    frame.render_widget(Clear, popup_area);
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(accent).add_modifier(Modifier::BOLD))
        .style(Style::default().bg(theme.highlight).fg(accent));
    let para = Paragraph::new(msg)
        .style(Style::default().fg(accent).add_modifier(Modifier::BOLD))
        .wrap(ratatui::widgets::Wrap { trim: false })
        .block(block);
    frame.render_widget(para, popup_area);
}

/// What a TUI session produced, carried back to the CLI shell (B7).
///
/// `stats` is the run's counters handle when a run happened, so the shell
/// can export reports through the same path headless uses. `signalled`
/// marks a drained exit the operator interrupted (process signal or
/// Ctrl+C key): the shell exports the partial results, then reports the
/// SignalShutdown marker (exit 130), mirroring headless. A force-quit
/// during drain does not come back this way: it returns the
/// `RunnerError::SignalShutdown` error directly, with no export attempt,
/// because the run never drained and the terminal restoration outranks
/// the report.
pub struct TuiRunOutcome {
    pub stats: Option<std::sync::Arc<RunStats>>,
    pub signalled: bool,
    /// The Config of the last run actually started from the form.
    ///
    /// The launch clone is stale after in-TUI edits; the CLI shell prints and
    /// exports against this one. `None` when no run started.
    pub executed_config: Option<Config>,
}

/// Exit-tail precedence for `run_tui` (B1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TuiTail {
    Signalled,
    DrawError,
    RunFailure,
}

/// Pure precedence seam for the `run_tui` tail:
/// `Signalled > DrawError > RunFailure > None`.
fn tui_tail(signalled: bool, draw_error: bool, run_failure: bool) -> Option<TuiTail> {
    if signalled {
        Some(TuiTail::Signalled)
    } else if draw_error {
        Some(TuiTail::DrawError)
    } else if run_failure {
        Some(TuiTail::RunFailure)
    } else {
        None
    }
}

pub async fn run_tui(cfg: Config) -> Result<TuiRunOutcome, RunnerError> {
    // Register the process-signal streams eagerly, before the terminal is
    // taken over: on Unix, `signal()` installs the handler at creation, so a
    // SIGINT/SIGTERM landing during guard entry is captured, not fatal.
    let mut shutdown_signals = ShutdownSignals::new();
    // The guard owns raw mode, the alternate screen, and mouse capture. It is
    // dropped on every exit path, including `?` returns and panics, so the host
    // terminal is never left unusable.
    let guard = TerminalGuard::enter()?;
    let mut terminal = guard.terminal()?;

    let mut app = App::new(cfg);
    // The controller owns the run; the event loop only carries the frames it
    // produces, so the two are polled independently and neither can block the
    // other's progress.
    let event_cancel = CancellationToken::new();
    let (mut event_rx, event_task) = EventLoop::new().spawn(event_cancel.clone());

    // Redraw only when state actually changed. The await below bounds this loop
    // at ~100 Hz, and an unconditional full redraw at that rate competes with
    // the load generator for the same cores. Snapshots arrive at 10 Hz, so this
    // settles at 10 redraws per second.
    let mut dirty = true;
    // A broken pipe or resize error must not bypass the drain barrier below.
    // Store the error, break, tear down, then return it.
    let mut draw_error = None;
    // A process signal is not a Ctrl+C key event: in raw mode the key path
    // works, but an external SIGINT/SIGTERM never becomes a key. Race the
    // shared signal owner against the event loop so both break the same way,
    // and give the Ctrl+C key path the same exit contract (130 after drain).
    let mut signalled = false;

    loop {
        if dirty {
            if let Err(e) = terminal.draw(|frame| {
                app.render(frame, frame.area());
            }) {
                draw_error = Some(e);
                break;
            }
            dirty = false;
        }

        // The event source runs on a blocking thread, so this loop awaits
        // every iteration. A single-thread runtime can still poll the engine.
        tokio::select! {
            _ = shutdown_signals.wait() => {
                signalled = true;
                break;
            }
            maybe_event = event_rx.recv() => match maybe_event {
                Some(crossterm::event::Event::Key(key)) => {
                    let ctrl_c_key = key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL)
                        && key.code == crossterm::event::KeyCode::Char('c');
                    if app.handle_key(key) {
                        // Ctrl+C key quit shares the process-signal contract:
                        // exit 130 after drain, not a clean 0.
                        if ctrl_c_key {
                            signalled = true;
                        }
                        break;
                    }
                    dirty = true;
                }
                Some(crossterm::event::Event::Mouse(mouse)) => {
                    if app.handle_mouse(mouse) {
                        break;
                    }
                    dirty = true;
                }
                Some(crossterm::event::Event::Resize(..)) => {
                    dirty = true;
                }
                Some(event @ crossterm::event::Event::Paste(_)) => {
                    if app.handle_event(event) {
                        break;
                    }
                    dirty = true;
                }
                Some(_) => {}
                None => break,
            },
            _ = tokio::time::sleep(std::time::Duration::from_millis(10)) => {}
        }

        // Expire a stale leader hint even when no key arrives (D6).
        if app.tick() {
            dirty = true;
        }

        if let Some(snap) = app.controller.poll() {
            app.handle_stats(snap);
            dirty = true;
        }

        // Every tick, not only on a snapshot (B4): the run can finish
        // between snapshot ticks and produce no further frame.
        if app.check_completion() {
            dirty = true;
        }
    }

    // Drain the run *before* the guard drops. A run task still in flight
    // while the terminal is torn down would race the engine's own teardown,
    // and the post-run summary needs the counters to have stopped moving.
    // The input task stays alive for the whole drain (B5b): a second signal
    // force-quits, raced against both a fresh process-signal watch
    // (registered now, so it sees the *next* signal, not the one that broke
    // the loop) and a second Ctrl+C key event. The key arm is load-bearing:
    // in raw mode a second Ctrl+C arrives as byte 0x03, never as SIGINT, so
    // the process-signal arm alone would miss it. On either, the guard is
    // dropped explicitly — restoring the terminal immediately — and the run
    // reports SignalShutdown (130) without waiting for the drain. The input
    // task is cancelled only after the drain completes normally.
    let mut drain_signals = ShutdownSignals::new();
    let mut force_quit = false;
    {
        // Pinned so an ignored event cannot drop the shutdown future
        // mid-await and detach the run handle it owns.
        let shutdown_fut = app.controller.shutdown();
        tokio::pin!(shutdown_fut);
        let mut events_open = true;
        loop {
            tokio::select! {
                biased;
                () = &mut shutdown_fut => break,
                _ = drain_signals.wait() => {
                    force_quit = true;
                    break;
                }
                maybe_event = event_rx.recv(), if events_open => match maybe_event {
                    Some(crossterm::event::Event::Key(key))
                        if key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL)
                            && key.code == crossterm::event::KeyCode::Char('c') =>
                    {
                        force_quit = true;
                        break;
                    }
                    Some(_) => {}
                    None => {
                        events_open = false;
                    }
                },
            }
        }
    }

    if force_quit {
        // Stop the blocking input thread before restoring the terminal,
        // so it cannot deliver another event into a torn-down session.
        event_cancel.cancel();
        drop(terminal);
        drop(guard);
        return Err(RunnerError::SignalShutdown);
    }

    // The drain completed: now stop the blocking input thread.
    event_cancel.cancel();
    if let Err(e) = event_task.await {
        tracing::error!("terminal input task failed during shutdown: {e}");
    }

    let stats = app.controller.stats().cloned();

    // A run that finished during the drain may not have had its final
    // completion check yet (the loop broke on the quit key first).
    // Run it now so a recorded task failure surfaces on this path too.
    app.check_completion();

    // Teardown happens in TerminalGuard::drop when this function returns, on
    // every arm below. Exit precedence mirrors headless and runs through the
    // pure `tui_tail` seam (B1): signalled (130) outranks a draw failure (1),
    // which outranks a failed run (1), which outranks clean completion (0).
    // A signalled exit is reported in the outcome (B7) so the CLI shell can
    // export its partial results before mapping it to exit 130, even when
    // the run also failed or a draw failed: the operator's signal is the
    // reason the session ended. Under `Signalled` the masked draw/run
    // failures are logged instead of discarded silently. Without a signal,
    // a draw failure or a failed run task returns an error (exit 1) instead
    // of the success outcome, so a panic is never reported as a completed
    // test.
    match tui_tail(signalled, draw_error.is_some(), app.run_failure.is_some()) {
        Some(TuiTail::Signalled) => {
            if let Some(e) = &draw_error {
                tracing::error!("terminal draw failed before signalled shutdown: {e}");
            }
            if let Some(failure) = &app.run_failure {
                tracing::error!("load run failed before signalled shutdown: {failure}");
            }
            Ok(TuiRunOutcome {
                stats,
                signalled,
                executed_config: app.last_run_config.clone(),
            })
        }
        Some(TuiTail::DrawError) => Err(match draw_error {
            Some(e) => e.into(),
            None => RunnerError::Io(std::io::Error::other("terminal draw failed")),
        }),
        Some(TuiTail::RunFailure) => Err(match app.run_failure.take() {
            Some(failure) => {
                RunnerError::Io(std::io::Error::other(format!("load run failed: {failure}")))
            }
            None => RunnerError::Io(std::io::Error::other("load run failed")),
        }),
        None => Ok(TuiRunOutcome {
            stats,
            signalled,
            executed_config: app.last_run_config.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::commands::DialogKind;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(ch: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    #[test]
    fn leader_chord_fires_in_dashboard_and_esc_cancels() {
        let mut app = App::new(Config::default());
        app.view = AppView::Dashboard;
        assert!(!app.handle_key(ctrl('b')), "Ctrl+B arms, not quit");
        assert!(app.leader_until.is_some());
        assert!(
            !app.handle_key(key(KeyCode::Char('v'))),
            "chord cycles view"
        );
        assert_eq!(app.view, AppView::History);
        assert!(app.leader_until.is_none());

        let mut app = App::new(Config::default());
        app.view = AppView::Dashboard;
        app.handle_key(ctrl('b'));
        assert!(!app.handle_key(key(KeyCode::Esc)), "Esc cancels leader");
        assert_eq!(app.view, AppView::Dashboard);
        assert!(app.leader_until.is_none());

        let mut app = App::new(Config::default());
        app.view = AppView::Dashboard;
        app.handle_key(ctrl('b'));
        assert!(app.handle_key(key(KeyCode::Char('q'))), "leader q quits");
    }

    #[test]
    fn leader_never_fires_in_runner_field_and_digits_still_type() {
        let mut app = App::new(Config::default());
        let url_before = app.runner_view.inputs[0].1.value().to_string();
        assert!(!app.handle_key(ctrl('b')));
        assert!(app.leader_until.is_none(), "no leader in a text field");
        assert!(!app.handle_key(key(KeyCode::Char('1'))));
        assert_eq!(
            app.runner_view.inputs[0].1.value(),
            format!("{url_before}1")
        );
    }

    #[test]
    fn question_opens_help_only_outside_fields_and_esc_layers() {
        let mut app = App::new(Config::default());
        app.view = AppView::Dashboard;
        assert!(!app.handle_key(key(KeyCode::Char('?'))));
        assert!(app.dialogs.is_open());
        // Esc closes the dialog, not the app (TU-15/16 layering).
        assert!(!app.handle_key(key(KeyCode::Esc)));
        assert!(!app.dialogs.is_open());
        // Esc at the root still quits (TU-6).
        assert!(app.handle_key(key(KeyCode::Esc)));

        // In the runner form, '?' is field text.
        let mut app = App::new(Config::default());
        assert!(!app.handle_key(key(KeyCode::Char('?'))));
        assert!(!app.dialogs.is_open());
        assert!(app.runner_view.inputs[0].1.value().contains('?'));
    }

    #[test]
    fn ctrl_p_opens_palette_in_field_and_dashboard() {
        let mut app = App::new(Config::default());
        assert!(!app.handle_key(ctrl('p')), "palette opens in runner");
        assert!(app.dialogs.top_is_palette());
        assert!(!app.handle_key(key(KeyCode::Esc)));
        assert!(!app.dialogs.is_open());
        app.view = AppView::Dashboard;
        assert!(!app.handle_key(ctrl('p')));
        assert!(app.dialogs.top_is_palette());
    }

    /// Points the config dir at a fresh tempdir via the test-only
    /// thread-local seam, so no test ever touches the real user config.
    fn temp_config_dir() -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "rustress-review-test-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp config dir");
        crate::tui::theme::set_test_config_dir(Some(dir.clone()));
        dir
    }

    fn clear_temp_config_dir(dir: &std::path::Path) {
        crate::tui::theme::set_test_config_dir(None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn theme_picker_previews_then_esc_reverts_and_enter_persists() {
        let dir = temp_config_dir();
        // A manual config tier in the same file must survive picker writes.
        std::fs::write(dir.join("tui.toml"), "theme.name = \"mono\"\n").expect("seed config");
        let mut app = App::new(Config::default());
        app.set_theme(ThemeName::Rustress, false);
        app.open_theme_picker();
        assert!(!app.handle_key(key(KeyCode::Down)));
        assert_eq!(app.theme.name, ThemeName::RustressLight, "live preview");
        assert!(!app.handle_key(key(KeyCode::Esc)));
        assert_eq!(app.theme.name, ThemeName::Rustress, "Esc reverts");

        app.open_theme_picker();
        app.handle_key(key(KeyCode::Down));
        assert!(!app.handle_key(key(KeyCode::Enter)));
        assert_eq!(app.theme.name, ThemeName::RustressLight);
        assert_eq!(
            crate::tui::theme::load_persisted_theme().as_deref(),
            Some("rustress-light"),
            "picker persists under its own key"
        );
        assert_eq!(
            crate::tui::theme::load_config_theme().as_deref(),
            Some("mono"),
            "manual config tier preserved"
        );
        clear_temp_config_dir(&dir);
    }

    #[test]
    fn no_color_forces_mono_and_cycle_is_noop() {
        let dir = temp_config_dir();
        let mut app = App::new(Config::default());
        app.no_color = true;
        app.set_theme(ThemeName::Rustress, true);
        assert_eq!(app.theme.name, ThemeName::Mono, "NO_COLOR forces mono");
        assert_eq!(
            crate::tui::theme::load_persisted_theme(),
            None,
            "nothing persisted under NO_COLOR"
        );
        app.execute_command(CommandId::CycleTheme);
        assert_eq!(app.theme.name, ThemeName::Mono, "cycle is a no-op");
        assert!(!app.handle_key(ctrl('t')));
        assert_eq!(app.theme.name, ThemeName::Mono);
        clear_temp_config_dir(&dir);
    }

    #[test]
    fn help_enter_executes_nothing_and_ctrl_p_is_trapped() {
        let mut app = App::new(Config::default());
        app.view = AppView::Dashboard;
        app.handle_key(key(KeyCode::Char('?')));
        assert_eq!(
            app.dialogs.top().map(|top| top.kind()),
            Some(DialogKind::Help)
        );
        let view_before = app.view;
        assert!(!app.handle_key(key(KeyCode::Enter)));
        assert!(
            app.dialogs.is_open(),
            "help Enter stays open, executes nothing"
        );
        assert_eq!(app.view, view_before);
        // Ctrl+P must not fire or nest over an open dialog.
        assert!(!app.handle_key(ctrl('p')));
        assert_eq!(
            app.dialogs.top().map(|top| top.kind()),
            Some(DialogKind::Help)
        );
        assert_eq!(app.dialogs.depth(), 1);
    }

    fn mouse_at(
        kind: crossterm::event::MouseEventKind,
        column: u16,
        row: u16,
    ) -> crossterm::event::MouseEvent {
        crossterm::event::MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn render_once(app: &mut App) {
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                app.render(frame, area);
            })
            .expect("test draw");
    }

    #[test]
    fn header_tabs_and_form_fields_are_clickable() {
        use crossterm::event::{MouseButton, MouseEventKind};
        let mut app = App::new(Config::default());
        app.runner_view
            .select_request_tab(crate::tui::views::runner::RequestTab::Body);
        render_once(&mut app);
        // Click Body using its rendered hit rect.
        let body_rect = app
            .runner_view
            .field_rects
            .iter()
            .find(|(f, _)| *f == crate::tui::views::runner::FormField::Body)
            .map(|(_, r)| *r)
            .expect("body field rect");
        app.handle_mouse(mouse_at(
            MouseEventKind::Down(MouseButton::Left),
            body_rect.x + 1,
            body_rect.y,
        ));
        assert_eq!(app.runner_view.focused_field, 3);
        // Click each of the 3 tabs using their rendered hit rects.
        let dash_rect = app
            .tab_rects
            .iter()
            .find(|(v, _)| *v == AppView::Dashboard)
            .map(|(_, r)| *r)
            .expect("dashboard tab rect");
        app.handle_mouse(mouse_at(
            MouseEventKind::Down(MouseButton::Left),
            dash_rect.x + 1,
            dash_rect.y,
        ));
        assert_eq!(app.view, AppView::Dashboard);
        let hist_rect = app
            .tab_rects
            .iter()
            .find(|(v, _)| *v == AppView::History)
            .map(|(_, r)| *r)
            .expect("history tab rect");
        app.handle_mouse(mouse_at(
            MouseEventKind::Down(MouseButton::Left),
            hist_rect.x + 1,
            hist_rect.y,
        ));
        assert_eq!(app.view, AppView::History);
        let setup_rect = app
            .tab_rects
            .iter()
            .find(|(v, _)| *v == AppView::Runner)
            .map(|(_, r)| *r)
            .expect("setup tab rect");
        app.handle_mouse(mouse_at(
            MouseEventKind::Down(MouseButton::Left),
            setup_rect.x + 1,
            setup_rect.y,
        ));
        assert_eq!(app.view, AppView::Runner);
    }

    #[test]
    fn palette_mouse_click_quit_propagates() {
        use crossterm::event::{MouseButton, MouseEventKind};
        let mut app = App::new(Config::default());
        app.handle_key(ctrl('p'));
        assert!(app.dialogs.top_is_palette());
        render_once(&mut app);
        // Quit is the first entry in COMMANDS, so row_rects[0].
        let row = app.dialogs.top_ref().expect("palette open").row_rects[0];
        let should_quit = app.handle_mouse(mouse_at(
            MouseEventKind::Down(MouseButton::Left),
            row.x + 1,
            row.y,
        ));
        assert!(
            should_quit,
            "clicking Quit in Command Palette must propagate quit=true"
        );
    }

    #[test]
    fn esc_dismisses_status_msg_before_quitting() {
        let mut app = App::new(Config::default());
        app.status_msg = Some("cannot start: bad url".to_string());
        assert!(!app.handle_key(key(KeyCode::Esc)));
        assert!(app.status_msg.is_none());
        assert!(app.handle_key(key(KeyCode::Esc)));
    }

    #[test]
    fn f1_opens_quick_guide_from_setup_view() {
        let mut app = App::new(Config::default());
        assert_eq!(app.view, AppView::Runner);
        assert!(!app.handle_key(key(KeyCode::F(1))));
        assert!(app.dialogs.is_open());
        assert_eq!(
            app.dialogs.top_ref().map(|d| d.kind()),
            Some(DialogKind::Help)
        );
    }

    #[test]
    fn dashboard_wheel_scrolls_panels() {
        use crossterm::event::MouseEventKind;
        let mut app = App::new(Config::default());
        app.view = AppView::Dashboard;
        app.handle_mouse(mouse_at(MouseEventKind::ScrollDown, 10, 10));
        assert_eq!(app.dash_view.scroll_offset, 1);
        app.handle_mouse(mouse_at(MouseEventKind::ScrollUp, 10, 10));
        assert_eq!(app.dash_view.scroll_offset, 0);
    }

    fn render_text(app: &mut App) -> String {
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                app.render(frame, area);
            })
            .expect("test draw");
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn status_bar_shows_theme_and_validity_at_minimum_size() {
        let mut app = App::new(Config::default());
        app.set_theme(ThemeName::Rustress, false);
        let text = render_text(&mut app);
        // The status bar is the last two rows at 80x24 (top divider + line).
        let footer: String = text.chars().skip(80 * 22).take(80 * 2).collect();
        assert!(
            footer.contains("theme:rustress"),
            "theme name visible: {footer}"
        );
        assert!(
            !footer.contains("MEASUREMENT VALID"),
            "a valid measurement is silent: {footer}"
        );
        assert!(
            !footer.contains("IDLE"),
            "the footer must not repeat the header run state: {footer}"
        );
        // ADR-0009 amendment: the root footer is locked to these three hints;
        // every other binding lives in the Quick Guide.
        assert!(footer.contains("Ctrl+R"), "run hint visible");
        assert!(footer.contains("Shift+←/→"), "view hint visible");
        let normalized = footer.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            normalized.contains("? Help"),
            "help affordance visible: {normalized}"
        );
        assert!(
            !footer.contains("Esc/Ctrl+C/Ctrl+Q"),
            "the full registry line must not be painted in the minimal footer"
        );

        app.dash_view.stats = StatsSnapshot {
            dropped_scheduled: 3,
            measurement_valid: false,
            ..StatsSnapshot::default()
        };
        let text = render_text(&mut app);
        let footer: String = text.chars().skip(80 * 22).take(80 * 2).collect();
        assert!(
            footer.contains("MEASUREMENT INVALID"),
            "invalid state is a text label read from stats.measurement_valid: {footer}"
        );
    }

    #[test]
    fn status_bar_with_dialog_open_hides_trapped_keys() {
        let mut app = App::new(Config::default());
        app.set_theme(ThemeName::Rustress, false);
        app.view = AppView::Dashboard;
        app.dialogs.push(DialogState::help());
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                app.render(frame, area);
            })
            .expect("test draw");
        // Status bar occupies the last 3 rows (21..24 at 80x24).
        let buffer = terminal.backend().buffer().clone();
        let mut bar = String::new();
        for row in 21..24u16 {
            for col in 0..80u16 {
                bar.push_str(buffer[(col, row)].symbol());
            }
        }
        assert!(bar.contains("Ctrl+C"), "true quit hint stays: {bar}");
        assert!(bar.contains("Close"), "dialog hint line: {bar}");
        for trapped in ["Ctrl+R", "Ctrl+S", "Ctrl+P", "Ctrl+T", "Tab", "Space"] {
            assert!(
                !bar.contains(trapped),
                "trapped key {trapped} must not be advertised: {bar}"
            );
        }
    }

    #[test]
    fn ctrl_c_quits_through_open_dialog() {
        let mut app = App::new(Config::default());
        app.view = AppView::Dashboard;
        app.handle_key(key(KeyCode::Char('?')));
        assert!(app.dialogs.is_open());
        assert!(app.handle_key(ctrl('c')), "TU-2 quit beats dialog trap");
    }

    // MUTANT: swap the Signalled/DrawError precedence in `tui_tail`; the
    // rows with both flags set go red.
    #[test]
    fn tui_tail_precedence_truth_table() {
        let cases: [((bool, bool, bool), Option<TuiTail>); 8] = [
            ((false, false, false), None),
            ((false, false, true), Some(TuiTail::RunFailure)),
            ((false, true, false), Some(TuiTail::DrawError)),
            ((false, true, true), Some(TuiTail::DrawError)),
            ((true, false, false), Some(TuiTail::Signalled)),
            ((true, false, true), Some(TuiTail::Signalled)),
            ((true, true, false), Some(TuiTail::Signalled)),
            ((true, true, true), Some(TuiTail::Signalled)),
        ];
        for ((signalled, draw_error, run_failure), expected) in cases {
            assert_eq!(
                tui_tail(signalled, draw_error, run_failure),
                expected,
                "signalled={signalled} draw_error={draw_error} run_failure={run_failure}"
            );
        }
    }

    #[test]
    fn curl_paste_imports_and_sets_a_safe_toast() {
        let mut app = App::new(Config::default());
        let quit = app.handle_event(crossterm::event::Event::Paste(
            "curl -X POST http://127.0.0.1:9/v1/orders -H 'Authorization: Bearer SECRET' -H 'X-Trace: 42'"
                .to_string(),
        ));
        assert!(!quit);
        let (message, _deadline) = app.toast.clone().expect("toast");
        assert!(
            message.starts_with("Imported cURL: POST /v1/orders"),
            "{message}"
        );
        assert!(!message.contains("SECRET"), "{message}");
        assert_eq!(app.runner_view.inputs[1].1.value(), "POST");
    }

    #[test]
    fn palette_import_curl_opens_the_prompt() {
        let mut app = App::new(Config::default());
        app.execute_command(CommandId::ImportCurl);
        assert!(app.runner_view.curl_prompt.is_some());
    }

    #[test]
    fn palette_import_bruno_opens_the_collections_prompt() {
        let mut app = App::new(Config::default());
        app.execute_command(CommandId::ImportBruno);
        assert_eq!(app.view, AppView::Runner);
        assert!(app.runner_view.collections_open_effective());
        assert!(matches!(
            app.runner_view
                .collections
                .prompt
                .as_ref()
                .map(|prompt| prompt.kind),
            Some(crate::tui::views::collections::PromptKind::ImportBruno)
        ));
    }

    #[test]
    fn palette_toggles_sidebar_and_schedule() {
        let mut app = App::new(Config::default());
        let collections_before = app.runner_view.collections_open_effective();
        app.execute_command(CommandId::ToggleCollections);
        assert_ne!(
            app.runner_view.collections_open_effective(),
            collections_before
        );
        let schedule_before = app.runner_view.schedule_open();
        app.execute_command(CommandId::ToggleSchedule);
        assert_ne!(app.runner_view.schedule_open(), schedule_before);
    }

    #[test]
    fn esc_cancels_header_editing_instead_of_quitting() {
        let mut app = App::new(Config::default());
        app.runner_view.focused_field = 2; // Headers
        app.runner_view.headers.editing = true;
        assert!(
            !app.handle_key(key(KeyCode::Esc)),
            "the first Esc cancels the inline edit"
        );
        assert!(!app.runner_view.headers.editing);
        assert!(
            app.handle_key(key(KeyCode::Esc)),
            "the next Esc quits the app"
        );
    }

    #[test]
    fn esc_cancels_collection_prompt_instead_of_quitting() {
        let mut app = App::new(Config::default());
        app.runner_view.collections_focused = true;
        assert!(!app.handle_key(key(KeyCode::Char('s'))));
        assert!(app.runner_view.collections.prompt.is_some());
        assert!(
            !app.handle_key(key(KeyCode::Esc)),
            "Esc closes the prompt, not the app"
        );
        assert!(app.runner_view.collections.prompt.is_none());
        assert!(
            app.handle_key(key(KeyCode::Esc)),
            "the next Esc quits the app"
        );
    }
}
