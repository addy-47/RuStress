use indexmap::IndexMap;
use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use reqwest::header::HeaderName;
use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;
use tui_textarea::TextArea;

use super::helpers::vertical_chunks;
use crate::core::config::{Config, Mode};
use crate::core::error::ConfigError;
use crate::tui::theme::Theme;

/// Configuration form field indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormField {
    Url,
    Method,
    Headers,
    Body,
    LoadMode,
    Target,
    Duration,
    RampUp,
    RampDown,
    ThinkTime,
}

impl FormField {
    fn label(&self) -> &'static str {
        match self {
            FormField::Url => "URL",
            FormField::Method => "Method",
            FormField::Headers => "Headers",
            FormField::Body => "Body",
            FormField::LoadMode => "Load Mode",
            FormField::Target => "Target",
            FormField::Duration => "Duration",
            FormField::RampUp => "Ramp Up",
            FormField::RampDown => "Ramp Down",
            FormField::ThinkTime => "Think Time",
        }
    }

    fn hint(&self) -> &'static str {
        match self {
            FormField::Url => "The base URL for the target server",
            FormField::Method => "Select the HTTP request method",
            FormField::Headers => "Define custom headers (format: Key: Value)",
            FormField::Body => "Payload contents for POST/PUT requests",
            FormField::LoadMode => "The model used to generate pressure",
            FormField::Target => "The intensity of the load generation",
            FormField::Duration => "How long to maintain the steady pressure",
            FormField::RampUp => "Transition time to reach the full load",
            FormField::RampDown => "Gradual cool-down before finishing the test",
            FormField::ThinkTime => "Wait time between virtual user requests",
        }
    }

    fn detail(&self) -> &'static str {
        match self {
            FormField::Url => {
                "Specify the endpoint you want to pressure test. Ensure the protocol (http/https) is included for the engine to connect properly."
            }
            FormField::Method => {
                "Standard HTTP methods used for your API. Most load tests use GET for reading or POST for submitting data."
            }
            FormField::Headers => {
                "Add headers such as Authorization, API-Keys, or User-Agent. Each header must be on a new line and follow the standard 'Key: Value' format."
            }
            FormField::Body => {
                "For POST/PUT methods, enter raw data here. You can also specify a relative file path using @ (e.g., @data.json) to load large payloads from disk."
            }
            FormField::LoadMode => {
                "RPS (Open-Loop): Generates fixed requests per second regardless of server speed. USERS (Closed-Loop): Fixed number of concurrent clients looping requests."
            }
            FormField::Target => {
                "In RPS mode, this defines goal requests/sec. In USERS mode, it defines total concurrent virtual users simulated by the runner."
            }
            FormField::Duration => {
                "This is the duration for the 'top' of the test profile. Total test time equals Ramp-Up + Steady Duration + Ramp-Down."
            }
            FormField::RampUp => {
                "Essential for avoiding immediate connection spikes that might trigger firewall blocks or instant system failure. Smoothly builds traffic over time."
            }
            FormField::RampDown => {
                "Allows the server to clear its request queues and finish processing pending tasks gracefully before the engine stops reporting."
            }
            FormField::ThinkTime => {
                "Simulates real user behavior by adding a pause (in ms) between each iteration. Helps model realistic traffic for stateful applications."
            }
        }
    }

    fn example(&self) -> &'static str {
        match self {
            FormField::Url => "http://api.staging.local/v1/search",
            FormField::Method => "POST",
            FormField::Headers => "Authorization: Bearer <token>\nAccept: application/json",
            FormField::Body => "{\"query\": \"performance\", \"limit\": 10}",
            FormField::LoadMode => "Press SPACE to toggle between RPS and USERS",
            FormField::Target => "RPS: 500  |  USERS: 50",
            FormField::Duration => "60s (Recommended for initial baseline)",
            FormField::RampUp => "10s (Linear increase for better stability)",
            FormField::RampDown => "5s (Clear queues for accurate reporting)",
            FormField::ThinkTime => "150ms (Simulates typical browser delay)",
        }
    }
}

/// Think time only applies in closed-loop mode; every other field is always
/// visible.
fn is_field_visible(field: FormField, load_mode: &str) -> bool {
    field != FormField::ThinkTime || load_mode == "users"
}

fn visible_fields(load_mode: &str) -> Vec<FormField> {
    [
        FormField::Url,
        FormField::Method,
        FormField::Headers,
        FormField::Body,
        FormField::LoadMode,
        FormField::Target,
        FormField::Duration,
        FormField::RampUp,
        FormField::RampDown,
        FormField::ThinkTime,
    ]
    .into_iter()
    .filter(|f| is_field_visible(*f, load_mode))
    .collect()
}

/// Render existing headers back into the form so they can be edited, not lost.
fn format_headers(headers: &IndexMap<String, String>) -> String {
    headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parse one `Key: Value` per line into a header map.
///
/// A malformed line is an error: silently skipping it would send an
/// unauthenticated request while the dashboard shows the header on screen.
fn parse_headers(raw: &str) -> Result<IndexMap<String, String>, Vec<String>> {
    let mut headers = IndexMap::new();
    let mut errors = Vec::new();
    for line in raw.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let Some((name, value)) = line.split_once(':') else {
            errors.push(format!("header '{line}' must be 'Key: Value'"));
            continue;
        };
        let name = name.trim();
        if HeaderName::from_bytes(name.as_bytes()).is_err() {
            errors.push(format!("invalid header name '{name}'"));
            continue;
        }
        headers.insert(name.to_string(), value.trim().to_string());
    }
    if errors.is_empty() {
        Ok(headers)
    } else {
        Err(errors)
    }
}

/// Parse one numeric field, accumulating a reason instead of coercing to a default.
fn parse_field<T: std::str::FromStr>(
    label: &str,
    raw: &str,
    errors: &mut Vec<String>,
) -> Option<T> {
    match raw.parse::<T>() {
        Ok(value) => Some(value),
        Err(_) => {
            errors.push(format!("{label} must be a positive integer"));
            None
        }
    }
}

/// Traffic schedule quick presets for Setup view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulePreset {
    Baseline,
    Standard,
    Stress,
    Spike,
}

impl SchedulePreset {
    pub const fn all() -> [Self; 4] {
        [Self::Baseline, Self::Standard, Self::Stress, Self::Spike]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Baseline => "Baseline",
            Self::Standard => "Standard",
            Self::Stress => "Stress",
            Self::Spike => "Spike",
        }
    }

    /// `(rps, users, steady_secs, ramp_up_secs, ramp_down_secs)`.
    pub const fn values(self) -> (u32, u32, u64, u64, u64) {
        match self {
            Self::Baseline => (50, 10, 30, 5, 5),
            Self::Standard => (200, 50, 60, 10, 10),
            Self::Stress => (1000, 200, 120, 20, 15),
            Self::Spike => (2000, 300, 20, 2, 5),
        }
    }
}

/// Build a compact ASCII ramp profile preview for the current schedule.
pub fn ramp_profile_ascii(ramp_up: u64, steady: u64, ramp_down: u64, width: usize) -> String {
    let w = width.clamp(8, 36);
    let total = (ramp_up + steady + ramp_down).max(1) as f64;
    let up_cols = ((ramp_up as f64 / total) * w as f64).round() as usize;
    let down_cols = ((ramp_down as f64 / total) * w as f64).round() as usize;
    let steady_cols = w.saturating_sub(up_cols + down_cols).max(1);
    let mut s = String::with_capacity(w + 2);
    for _ in 0..up_cols {
        s.push('/');
    }
    for _ in 0..steady_cols {
        s.push('-');
    }
    for _ in 0..down_cols {
        s.push('\\');
    }
    s
}

/// Runner configuration form view with editable inputs.
pub struct RunnerView {
    pub inputs: Vec<(FormField, Input)>,
    pub load_mode: String,
    pub focused_field: usize,
    pub width: u16,
    pub height: u16,
    pub errors: std::collections::HashMap<FormField, String>,
    /// Launch config preserved verbatim for fields the form cannot edit.
    pub base_config: Config,
    pub timeout_secs: u64,
    pub max_concurrency: u32,
    pub pool_max_idle_per_host: u32,
    pub pool_idle_timeout_secs: u64,
    pub out_prefix: Option<String>,
    /// Per-field hit rects from the last render (TU-18 mouse focus).
    pub field_rects: Vec<(FormField, Rect)>,
    /// Clickable schedule preset hit rects from the last render.
    pub preset_rects: Vec<(SchedulePreset, Rect)>,
    /// Multiline editor for the Body field (tui-textarea, Phase 0
    /// spike). `inputs[3]` mirrors its text for `get_config`.
    pub body_text: TextArea<'static>,
}

/// Split preserving a trailing empty line (`"a\n"` → `["a", ""]`),
/// so trailing newlines survive the mirror round-trip.
fn text_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect()
}

impl RunnerView {
    pub fn new(initial: Config) -> Self {
        let load_mode = match initial.mode {
            Mode::Rps => "rps",
            Mode::Users => "users",
        };

        let initial_body = initial.body.clone().unwrap_or_default();
        let inputs = vec![
            (FormField::Url, Input::new(initial.url.clone())),
            (FormField::Method, Input::new(initial.method.clone())),
            (
                FormField::Headers,
                Input::new(format_headers(&initial.headers)),
            ),
            (FormField::Body, Input::new(initial_body.clone())),
            (FormField::LoadMode, Input::new(load_mode.to_string())),
            (
                FormField::Target,
                Input::new(if load_mode == "rps" {
                    initial.target_rps.to_string()
                } else {
                    initial.num_users.to_string()
                }),
            ),
            (
                FormField::Duration,
                Input::new(initial.steady_dur_secs.to_string()),
            ),
            (
                FormField::RampUp,
                Input::new(initial.ramp_up_secs.to_string()),
            ),
            (
                FormField::RampDown,
                Input::new(initial.ramp_down_secs.to_string()),
            ),
            (
                FormField::ThinkTime,
                Input::new(initial.think_time_ms.to_string()),
            ),
        ];

        Self {
            inputs,
            load_mode: load_mode.to_string(),
            focused_field: 0,
            width: 80,
            height: 24,
            errors: std::collections::HashMap::new(),
            timeout_secs: initial.timeout_secs,
            max_concurrency: initial.max_concurrency,
            pool_max_idle_per_host: initial.pool_max_idle_per_host,
            pool_idle_timeout_secs: initial.pool_idle_timeout_secs,
            out_prefix: initial.out_prefix.clone(),
            base_config: initial,
            field_rects: Vec::new(),
            preset_rects: Vec::new(),
            body_text: TextArea::new(text_lines(&initial_body)),
        }
    }

    /// Replace form inputs with values from `cfg` (used when reloading from History).
    pub fn apply_config(&mut self, cfg: Config) {
        let preserved_body = cfg.body.clone().unwrap_or_default();
        self.load_mode = match cfg.mode {
            Mode::Rps => "rps".to_string(),
            Mode::Users => "users".to_string(),
        };
        self.inputs[0].1 = Input::new(cfg.url.clone());
        self.inputs[1].1 = Input::new(cfg.method.clone());
        self.inputs[2].1 = Input::new(format_headers(&cfg.headers));
        self.inputs[3].1 = Input::new(preserved_body.clone());
        self.inputs[4].1 = Input::new(self.load_mode.clone());
        self.inputs[5].1 = Input::new(if self.load_mode == "rps" {
            cfg.target_rps.to_string()
        } else {
            cfg.num_users.to_string()
        });
        self.inputs[6].1 = Input::new(cfg.steady_dur_secs.to_string());
        self.inputs[7].1 = Input::new(cfg.ramp_up_secs.to_string());
        self.inputs[8].1 = Input::new(cfg.ramp_down_secs.to_string());
        self.inputs[9].1 = Input::new(cfg.think_time_ms.to_string());
        self.body_text = TextArea::new(text_lines(&preserved_body));
        self.timeout_secs = cfg.timeout_secs;
        self.max_concurrency = cfg.max_concurrency;
        self.pool_max_idle_per_host = cfg.pool_max_idle_per_host;
        self.pool_idle_timeout_secs = cfg.pool_idle_timeout_secs;
        self.out_prefix = cfg.out_prefix.clone();
        self.base_config = cfg;
        self.focused_field = 0;
        self.validate();
    }

    /// Apply a quick traffic schedule preset to Target/Duration/Ramp fields.
    pub fn apply_preset(&mut self, preset: SchedulePreset) {
        let (rps, users, steady, ramp_up, ramp_down) = preset.values();
        let target = if self.load_mode == "rps" { rps } else { users };
        self.inputs[5].1 = Input::new(target.to_string());
        self.inputs[6].1 = Input::new(steady.to_string());
        self.inputs[7].1 = Input::new(ramp_up.to_string());
        self.inputs[8].1 = Input::new(ramp_down.to_string());
        self.validate();
    }

    fn body_joined(&self) -> String {
        self.body_text.lines().join("\n")
    }

    fn sync_body_mirror(&mut self) {
        let joined = self.body_joined();
        self.inputs[3].1 = Input::new(joined);
    }

    fn resync_body_from_mirror_if_diverged(&mut self) {
        let mirror = self.inputs[3].1.value().to_string();
        if mirror != self.body_joined() {
            self.body_text = TextArea::new(text_lines(&mirror));
        }
    }

    fn edit_body(&mut self, key: crossterm::event::KeyEvent) {
        self.resync_body_from_mirror_if_diverged();
        self.body_text.input(key);
        self.sync_body_mirror();
        self.validate();
    }

    pub fn validate(&mut self) {
        self.errors.clear();
        let url = self.inputs[0].1.value();
        if url.is_empty() {
            self.errors
                .insert(FormField::Url, "URL cannot be empty".to_string());
        } else if !url.starts_with("http") {
            self.errors.insert(
                FormField::Url,
                "Must start with http:// or https://".to_string(),
            );
        }

        let target_str = self.inputs[5].1.value();
        if target_str.parse::<u32>().is_err() {
            self.errors
                .insert(FormField::Target, "Must be a positive integer".to_string());
        }

        let dur_str = self.inputs[6].1.value();
        if dur_str.parse::<u64>().is_err() {
            self.errors.insert(
                FormField::Duration,
                "Must be a positive integer".to_string(),
            );
        }
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
    }

    pub fn focus_next(&mut self) {
        let visible = visible_fields(&self.load_mode);
        if visible.is_empty() {
            return;
        }
        let current_idx = self.focused_field.min(visible.len() - 1);
        self.focused_field = (current_idx + 1) % visible.len();
    }

    pub fn focus_prev(&mut self) {
        let visible = visible_fields(&self.load_mode);
        if visible.is_empty() {
            return;
        }
        let current_idx = self.focused_field.min(visible.len() - 1);
        self.focused_field = if current_idx == 0 {
            visible.len() - 1
        } else {
            current_idx - 1
        };
    }

    pub fn toggle_load_mode(&mut self) {
        if self.load_mode == "rps" {
            self.load_mode = "users".to_string();
            self.inputs[4].1 = Input::new("users".to_string());
            self.inputs[5].0 = FormField::Target;
        } else {
            self.load_mode = "rps".to_string();
            self.inputs[4].1 = Input::new("rps".to_string());
            self.inputs[5].0 = FormField::Target;
        }
        let visible_len = visible_fields(&self.load_mode).len();
        if self.focused_field >= visible_len {
            self.focused_field = visible_len.saturating_sub(1);
        }
    }

    /// The field that currently owns input.
    pub fn focused_field_kind(&self) -> FormField {
        let visible = visible_fields(&self.load_mode);
        let index = self.focused_field.min(visible.len().saturating_sub(1));
        visible[index]
    }

    /// Space toggles the load mode only when the Load Mode field is focused.
    /// Gates the registry hint and the `ToggleMode` command so neither
    /// advertises a no-op or hijacks typing inside text inputs.
    pub fn space_toggles(&self) -> bool {
        self.focused_field_kind() == FormField::LoadMode
    }

    /// Handle a key event for the currently focused input field.
    /// Root Esc-quit is dispatched by `App` through the registry, so
    /// this always returns false (kept for the call-site contract).
    pub fn handle_input(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;

        let visible = visible_fields(&self.load_mode);
        if visible.is_empty() {
            return false;
        }
        if self.focused_field >= visible.len() {
            self.focused_field = 0;
        }

        // Field navigation keys (Left/Right pass through to move edit cursor inside inputs).
        match (key.modifiers, key.code) {
            (_, KeyCode::Tab) | (_, KeyCode::Down) => {
                self.focus_next();
                return false;
            }
            (_, KeyCode::BackTab) | (_, KeyCode::Up) => {
                self.focus_prev();
                return false;
            }
            (_, KeyCode::Enter) => {
                if visible[self.focused_field] == FormField::Body {
                    self.edit_body(key);
                } else if self.focused_field < visible.len() - 1 {
                    self.focus_next();
                }
                return false;
            }
            (_, KeyCode::Char(' ')) if visible[self.focused_field] == FormField::LoadMode => {
                self.toggle_load_mode();
                return false;
            }
            _ => {}
        }

        // The Body field edits through the multiline textarea; every
        // other field stays on tui-input (single-line, with Left/Right cursor movement).
        if visible[self.focused_field] == FormField::Body {
            self.edit_body(key);
            return false;
        }

        let global_idx = visible[self.focused_field] as usize;
        let event = crossterm::event::Event::Key(key);
        let input = &mut self.inputs[global_idx].1;
        input.handle_event(&event);
        self.validate();
        false
    }

    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        use crossterm::event::{MouseButton, MouseEventKind};
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        for (preset, rect) in &self.preset_rects {
            let inside = mouse.column >= rect.x
                && mouse.column < rect.x.saturating_add(rect.width)
                && mouse.row >= rect.y
                && mouse.row < rect.y.saturating_add(rect.height);
            if inside {
                let chosen = *preset;
                self.apply_preset(chosen);
                return;
            }
        }
        let visible = visible_fields(&self.load_mode);
        for (field, rect) in &self.field_rects {
            let inside = mouse.column >= rect.x
                && mouse.column < rect.x.saturating_add(rect.width)
                && mouse.row >= rect.y
                && mouse.row < rect.y.saturating_add(rect.height);
            if inside {
                if let Some(index) = visible.iter().position(|candidate| candidate == field) {
                    self.focused_field = index;
                }
                return;
            }
        }
    }

    /// Resolve the form into a `Config`, or report every bad field.
    ///
    /// No value is silently replaced with a default: a run must never execute
    /// against numbers the operator did not enter.
    pub fn get_config(&self) -> Result<Config, ConfigError> {
        let url = self.inputs[0].1.value().to_string();
        let method = self.inputs[1].1.value().to_string();
        let headers_raw = self.inputs[2].1.value();
        let body_raw = self.inputs[3].1.value().to_string();
        let body = (!body_raw.is_empty()).then_some(body_raw);
        let target_raw = self.inputs[5].1.value();
        let duration_raw = self.inputs[6].1.value();
        let ramp_up_raw = self.inputs[7].1.value();
        let ramp_down_raw = self.inputs[8].1.value();
        let think_time_raw = self.inputs[9].1.value();

        let mut errors: Vec<String> = self.errors.values().cloned().collect();
        let headers = match parse_headers(headers_raw) {
            Ok(headers) => headers,
            Err(mut reasons) => {
                errors.append(&mut reasons);
                IndexMap::new()
            }
        };
        let target = match parse_field("Target", target_raw, &mut errors) {
            Some(value) => value,
            None => return Err(ConfigError::Invalid(errors)),
        };
        let duration = match parse_field("Duration", duration_raw, &mut errors) {
            Some(value) => value,
            None => return Err(ConfigError::Invalid(errors)),
        };
        let ramp_up = match parse_field("Ramp Up", ramp_up_raw, &mut errors) {
            Some(value) => value,
            None => return Err(ConfigError::Invalid(errors)),
        };
        let ramp_down = match parse_field("Ramp Down", ramp_down_raw, &mut errors) {
            Some(value) => value,
            None => return Err(ConfigError::Invalid(errors)),
        };
        let think_time = match parse_field("Think Time", think_time_raw, &mut errors) {
            Some(value) => value,
            None => return Err(ConfigError::Invalid(errors)),
        };
        if !errors.is_empty() {
            return Err(ConfigError::Invalid(errors));
        }

        let mode = if self.load_mode == "users" {
            Mode::Users
        } else {
            Mode::Rps
        };
        let mut cfg = self.base_config.clone();
        cfg.url = url;
        cfg.method = if method.is_empty() {
            "GET".to_string()
        } else {
            method
        };
        cfg.body = body;
        cfg.headers = headers;
        if mode == Mode::Rps {
            cfg.target_rps = target;
        } else {
            cfg.num_users = target;
        }
        cfg.steady_dur_secs = duration;
        cfg.ramp_up_secs = ramp_up;
        cfg.ramp_down_secs = ramp_down;
        cfg.timeout_secs = self.timeout_secs;
        cfg.mode = mode;
        cfg.think_time_ms = think_time;
        cfg.out_prefix = self.out_prefix.clone();
        cfg.max_concurrency = self.max_concurrency;
        cfg.pool_max_idle_per_host = self.pool_max_idle_per_host;
        cfg.pool_idle_timeout_secs = self.pool_idle_timeout_secs;
        Ok(cfg)
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        use super::helpers::horizontal_chunks;

        if self.width < 70 || self.height < 16 {
            // Stale hit rects must not survive a render that drew no fields.
            self.field_rects.clear();
            self.preset_rects.clear();
            let block = Block::default()
                .title(" Setup ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(theme.border))
                .style(Style::default().bg(theme.bg));
            frame.render_widget(
                Paragraph::new("Terminal too small — resize to at least 70x16")
                    .style(Style::default().fg(theme.text))
                    .block(block),
                area,
            );
            return;
        }

        let visible = visible_fields(&self.load_mode);
        let main_chunks = vertical_chunks(
            area,
            vec![
                Constraint::Length(1), // Load model summary + clickable presets
                Constraint::Min(12),   // Two-column form panels
                Constraint::Length(3), // Info/Error box (always >= 1 inner row at 80x24)
            ],
        );

        // ── Top Bar: Load model (1-line plain English) + clickable presets ──
        let mode_label = if self.load_mode == "rps" {
            " OPEN-LOOP (RPS) "
        } else {
            " CLOSED-LOOP (VUs) "
        };
        let mode_desc = if self.load_mode == "rps" {
            "fixed rate"
        } else {
            "fixed users"
        };
        let mut bar_spans = vec![
            Span::styled(
                mode_label,
                Style::default()
                    .fg(theme.on_accent)
                    .bg(theme.secondary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(mode_desc, theme.subtle_style()),
            Span::raw("  "),
        ];
        self.preset_rects.clear();
        let mut px = main_chunks[0].x
            + mode_label.chars().count() as u16
            + 1
            + mode_desc.chars().count() as u16
            + 2;
        for preset in SchedulePreset::all() {
            let chip = format!("[{}]", preset.label());
            let cw = chip.chars().count() as u16;
            if px + cw <= main_chunks[0].x + main_chunks[0].width {
                self.preset_rects.push((
                    preset,
                    Rect {
                        x: px,
                        y: main_chunks[0].y,
                        width: cw,
                        height: 1,
                    },
                ));
                bar_spans.push(Span::styled(chip, theme.subtle_style()));
                bar_spans.push(Span::raw(" "));
            }
            px += cw + 1;
        }
        frame.render_widget(Paragraph::new(Line::from(bar_spans)), main_chunks[0]);

        let cols = horizontal_chunks(
            main_chunks[1],
            vec![Constraint::Percentage(50), Constraint::Percentage(50)],
        );

        let mut left_lines = vec![];
        let mut right_lines = vec![];
        self.field_rects.clear();
        let mut left_y: u16 = 0;

        for (i, field) in visible.iter().enumerate() {
            let global_idx = *field as usize;
            let is_focused = i == self.focused_field;
            let label = field.label();
            let input = &self.inputs[global_idx].1;
            let value = input.value();

            let indicator = if is_focused { "> " } else { "  " };
            let is_error = self.errors.contains_key(field);

            let label_style = if is_error {
                theme.error_style()
            } else if is_focused {
                theme.title_style()
            } else {
                Style::default().fg(theme.text).add_modifier(Modifier::BOLD)
            };

            let val_style = if is_focused {
                let mut s = theme.focused_field_style();
                if is_error {
                    s = theme.invalid_badge_style();
                }
                s
            } else {
                Style::default()
                    .fg(if is_error { theme.error } else { theme.text })
                    .bg(theme.surface)
            };

            // Clip single-line values to fit the column width with cursor visibility.
            let col_area = if i < 5 { cols[0] } else { cols[1] };
            let prefix_len = 2 + 10 + 2 + 1; // indicator + label + ": " + leading space
            let avail = col_area.width.saturating_sub(4).saturating_sub(prefix_len) as usize;
            let display_val = if value.is_empty() {
                "...".to_string()
            } else {
                let chars: Vec<char> = value.chars().collect();
                let cursor = input.visual_cursor().min(chars.len());
                let max_chars = avail.saturating_sub(1).max(1);
                let scroll = cursor.saturating_sub(max_chars);
                chars
                    .iter()
                    .skip(scroll)
                    .take(max_chars)
                    .collect::<String>()
            };

            let line = Line::from(vec![
                Span::styled(indicator, Style::default().fg(theme.primary)),
                Span::styled(format!("{:>10}: ", label), label_style),
                Span::styled(format!(" {} ", display_val), val_style),
            ]);

            // Hit rect: bordered panel (1) + horizontal padding (1) inset.
            let field_height = if i < 5 {
                match *field {
                    FormField::Body => 4,
                    FormField::Headers | FormField::LoadMode => 1,
                    _ => 2,
                }
            } else {
                2
            };
            let rect_y = if i < 5 {
                let y = col_area.y + 1 + left_y;
                left_y += field_height;
                y
            } else {
                col_area.y + 1 + 2 * (i % 5) as u16
            };
            self.field_rects.push((
                *field,
                Rect {
                    x: col_area.x + 2,
                    y: rect_y,
                    width: col_area.width.saturating_sub(4),
                    height: field_height,
                },
            ));

            if i < 5 {
                if *field == FormField::Body {
                    for _ in 0..field_height {
                        left_lines.push(Line::from(""));
                    }
                } else {
                    left_lines.push(line);
                    if field_height == 2 {
                        left_lines.push(Line::from(""));
                    }
                }
            } else {
                right_lines.push(line);
                right_lines.push(Line::from(""));
            }
        }

        // Dynamic ASCII ramp profile preview at the bottom of Traffic Schedule.
        let ramp_up: u64 = self.inputs[7].1.value().parse().unwrap_or(0);
        let steady: u64 = self.inputs[6].1.value().parse().unwrap_or(0);
        let ramp_down: u64 = self.inputs[8].1.value().parse().unwrap_or(0);
        let profile = ramp_profile_ascii(
            ramp_up,
            steady,
            ramp_down,
            cols[1].width.saturating_sub(14) as usize,
        );
        right_lines.push(Line::from(vec![
            Span::styled("Profile: ", theme.subtle_style()),
            Span::styled(profile, Style::default().fg(theme.secondary)),
        ]));
        right_lines.push(Line::from(Span::styled(
            format!(
                "Total: {}s ({}↑ {}═ {}↓)",
                ramp_up + steady + ramp_down,
                ramp_up,
                steady,
                ramp_down
            ),
            theme.subtle_style(),
        )));

        frame.render_widget(
            Paragraph::new(left_lines).block(
                Block::default()
                    .title(" REQUEST SPEC ")
                    .borders(Borders::ALL)
                    .border_style(theme.border_style())
                    .style(Style::default().bg(theme.surface))
                    .padding(ratatui::widgets::Padding::horizontal(1)),
            ),
            cols[0],
        );
        frame.render_widget(
            Paragraph::new(right_lines).block(
                Block::default()
                    .title(" TRAFFIC SCHEDULE ")
                    .borders(Borders::ALL)
                    .border_style(theme.border_style())
                    .style(Style::default().bg(theme.surface))
                    .padding(ratatui::widgets::Padding::horizontal(1)),
            ),
            cols[1],
        );

        // Place terminal cursor inside focused single-line field (except Body/LoadMode),
        // using the exact same horizontal scroll offset as `display_val`.
        if let Some((focused_kind, rect)) = self
            .field_rects
            .iter()
            .find(|(field, _)| *field == self.focused_field_kind())
            && !matches!(focused_kind, FormField::Body | FormField::LoadMode)
        {
            let input = &self.inputs[*focused_kind as usize].1;
            let prefix_len: u16 = 2 + 10 + 2 + 1;
            let avail = rect.width.saturating_sub(prefix_len) as usize;
            let max_chars = avail.saturating_sub(1).max(1);
            let char_len = input.value().chars().count();
            let cursor = input.visual_cursor().min(char_len);
            let scroll = cursor.saturating_sub(max_chars);
            let col = cursor.saturating_sub(scroll).min(max_chars) as u16;
            frame.set_cursor_position((rect.x + prefix_len + col, rect.y));
        }

        // Body textarea widget over its reserved rows.
        let body_rect = self
            .field_rects
            .iter()
            .find(|(field, _)| *field == FormField::Body)
            .map(|(_, rect)| *rect);
        if let Some(rect) = body_rect {
            let focused = self.focused_field_kind() == FormField::Body;
            let is_error = self.errors.contains_key(&FormField::Body);
            let title = if focused { " > Body " } else { " Body " };
            let border_style = if is_error {
                theme.error_style()
            } else if focused {
                theme.focused_border_style()
            } else {
                theme.border_style()
            };
            self.body_text.set_block(
                Block::default()
                    .title(title)
                    .borders(Borders::ALL)
                    .border_style(border_style)
                    .style(Style::default().bg(theme.bg).fg(theme.text)),
            );
            frame.render_widget(&self.body_text, rect);
            if focused {
                let (cursor_row, cursor_col) = self.body_text.cursor();
                let visible_rows = rect.height.saturating_sub(2);
                let row = (cursor_row as u16).min(visible_rows.saturating_sub(1));
                let col = (cursor_col as u16).min(rect.width.saturating_sub(3));
                frame.set_cursor_position((rect.x + 1 + col, rect.y + 1 + row));
            }
        }

        // ── Info / Error Box (>= 1 inner row guaranteed at 80x24) ──
        if self.focused_field < visible.len() {
            let field = visible[self.focused_field];
            let err = self.errors.get(&field);
            let (title, border_style, body_text) = if let Some(err_msg) = err {
                (
                    format!(" ERROR: {} ", field.label()),
                    theme.error_style(),
                    Line::from(vec![
                        Span::styled(err_msg.clone(), theme.error_style()),
                        Span::raw("  "),
                        Span::styled(field.example(), theme.subtle_style()),
                    ]),
                )
            } else {
                (
                    format!(" INFO: {} ", field.hint()),
                    theme.border_style(),
                    Line::from(vec![
                        Span::raw(field.detail()),
                        Span::raw("  "),
                        Span::styled(field.example(), theme.value_style()),
                    ]),
                )
            };

            let help_panel = Paragraph::new(body_text)
                .block(
                    Block::default()
                        .title(title)
                        .borders(Borders::ALL)
                        .border_style(border_style),
                )
                .style(theme.normal_field_style());

            frame.render_widget(help_panel, main_chunks[2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_typed_into_the_form_reach_the_config() {
        let mut view = RunnerView::new(Config::default());
        view.inputs[2].1 = Input::new("Authorization: Bearer abc\nX-Trace: 42".to_string());
        let cfg = view.get_config().expect("valid form");
        assert_eq!(
            cfg.headers.get("Authorization").map(String::as_str),
            Some("Bearer abc")
        );
        assert_eq!(cfg.headers.get("X-Trace").map(String::as_str), Some("42"));
    }

    #[test]
    fn config_file_headers_are_shown_in_the_form() {
        let mut initial = Config::default();
        initial
            .headers
            .insert("Authorization".into(), "Bearer abc".into());
        let view = RunnerView::new(initial);
        assert_eq!(view.inputs[2].1.value(), "Authorization: Bearer abc");
    }

    #[test]
    fn a_malformed_header_is_reported_instead_of_dropped() {
        let mut view = RunnerView::new(Config::default());
        view.inputs[2].1 = Input::new("Authorization".to_string());
        let errors = view
            .get_config()
            .expect_err("a header without ':' must fail");
        assert!(
            errors
                .messages()
                .iter()
                .any(|e| e.contains("Authorization")),
            "{errors:?}"
        );
    }

    #[test]
    fn body_field_edits_multiline_through_textarea() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut view = RunnerView::new(Config::default());
        view.inputs[0].1 = Input::new("http://127.0.0.1:9/x".to_string());
        // Visible index 3 is Body in RPS mode.
        view.focused_field = 3;
        let send = |view: &mut RunnerView, code: KeyCode| {
            view.handle_input(KeyEvent::new(code, KeyModifiers::NONE));
        };
        send(&mut view, KeyCode::Char('{'));
        send(&mut view, KeyCode::Char('"'));
        send(&mut view, KeyCode::Enter);
        send(&mut view, KeyCode::Char('}'));
        let cfg = view.get_config().expect("valid form");
        assert_eq!(cfg.body.as_deref(), Some("{\"\n}"));
        assert!(view.inputs[3].1.value().contains('\n'));
    }

    #[test]
    fn body_textarea_renders_later_lines_with_visible_cursor() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut view = RunnerView::new(Config::default());
        view.inputs[0].1 = Input::new("http://127.0.0.1:9/x".to_string());
        view.focused_field = 3; // Body in RPS visible order
        let send = |view: &mut RunnerView, code: KeyCode| {
            view.handle_input(KeyEvent::new(code, KeyModifiers::NONE));
        };
        for ch in "firstline".chars() {
            send(&mut view, KeyCode::Char(ch));
        }
        send(&mut view, KeyCode::Enter);
        for ch in "secondline".chars() {
            send(&mut view, KeyCode::Char(ch));
        }

        view.resize(80, 24);
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                view.render(frame, area, &theme);
            })
            .expect("test draw");
        let buffer = terminal.backend().buffer().clone();
        let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("firstline"), "body line 1 rendered");
        assert!(text.contains("secondline"), "body line 2 rendered");

        // Cursor cell: body box at panel inner (x=2), top border (1) +
        // rows above Body (5) + body border (1) => text origin (3, 8).
        // Cursor is at end of line 2 ("secondline", 10 chars) => cell (13, 9).
        let cell = &buffer[(13, 9)];
        assert!(
            cell.modifier.contains(Modifier::REVERSED)
                || cell.modifier.contains(Modifier::UNDERLINED),
            "cursor must be visible at the insertion point, got {:?}",
            cell.modifier
        );

        // Trailing newline survives the textarea/mirror round-trip.
        send(&mut view, KeyCode::Enter);
        assert_eq!(view.inputs[3].1.value(), "firstline\nsecondline\n");
        assert_eq!(view.body_text.lines().len(), 3);
        assert_eq!(view.body_text.lines()[2], "");
    }

    #[test]
    fn small_terminal_render_clears_field_rects() {
        let mut view = RunnerView::new(Config::default());
        view.field_rects.push((
            FormField::Url,
            Rect {
                x: 0,
                y: 0,
                width: 5,
                height: 1,
            },
        ));
        view.resize(60, 10);
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(60, 10);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                view.render(frame, area, &theme);
            })
            .expect("test draw");
        assert!(view.field_rects.is_empty(), "stale rects cleared");
    }

    #[test]
    fn an_invalid_number_is_reported_instead_of_coerced() {
        let mut view = RunnerView::new(Config::default());
        view.inputs[6].1 = Input::new("abc".to_string());
        let errors = view.get_config().expect_err("a bad duration must fail");
        assert!(
            errors.messages().iter().any(|e| e.contains("Duration")),
            "{errors:?}"
        );
    }

    #[test]
    fn get_config_preserves_full_base_config() {
        use crate::core::config::SandboxMode;
        let initial = Config {
            url: "https://example.com/api".to_string(),
            insecure: true,
            cacert: Some("/etc/ssl/custom.pem".to_string()),
            http2: true,
            max_rss_mb: 512,
            max_cpu_secs: 120,
            cpus: 4,
            sandbox: SandboxMode::Strict,
            timeout_secs: 19,
            max_concurrency: 77,
            pool_max_idle_per_host: 11,
            pool_idle_timeout_secs: 8,
            out_prefix: Some("run-out".to_string()),
            command: Some("echo hi".to_string()),
            ..Config::default()
        };
        let view = RunnerView::new(initial);
        let cfg = view.get_config().expect("valid config");
        assert!(cfg.insecure);
        assert_eq!(cfg.cacert.as_deref(), Some("/etc/ssl/custom.pem"));
        assert!(cfg.http2);
        assert_eq!(cfg.max_rss_mb, 512);
        assert_eq!(cfg.max_cpu_secs, 120);
        assert_eq!(cfg.cpus, 4);
        assert_eq!(cfg.sandbox, SandboxMode::Strict);
        assert_eq!(cfg.timeout_secs, 19);
        assert_eq!(cfg.max_concurrency, 77);
        assert_eq!(cfg.pool_max_idle_per_host, 11);
        assert_eq!(cfg.pool_idle_timeout_secs, 8);
        assert_eq!(cfg.out_prefix.as_deref(), Some("run-out"));
        assert_eq!(cfg.command.as_deref(), Some("echo hi"));
    }

    #[test]
    fn left_right_move_cursor_inside_input_and_space_only_toggles_on_load_mode() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut view = RunnerView::new(Config {
            url: "http://abc".to_string(),
            ..Config::default()
        });
        view.focused_field = 0; // URL
        let send = |view: &mut RunnerView, code: KeyCode| {
            view.handle_input(KeyEvent::new(code, KeyModifiers::NONE));
        };
        // Move left twice and insert 'X' before "bc".
        send(&mut view, KeyCode::Left);
        send(&mut view, KeyCode::Left);
        send(&mut view, KeyCode::Char('X'));
        assert_eq!(view.focused_field, 0, "Left must not jump columns");
        assert_eq!(view.inputs[0].1.value(), "http://aXbc");

        // Space in URL types a space instead of toggling load mode.
        let mode_before = view.load_mode.clone();
        send(&mut view, KeyCode::Char(' '));
        assert_eq!(view.load_mode, mode_before);
        assert!(view.inputs[0].1.value().contains(' '));

        // Space on LoadMode toggles mode and preserves focus on LoadMode.
        view.focused_field = 4; // LoadMode
        assert!(view.space_toggles());
        send(&mut view, KeyCode::Char(' '));
        assert_ne!(view.load_mode, mode_before);
        assert_eq!(view.focused_field, 4, "toggle must keep focus on LoadMode");
    }

    #[test]
    fn info_panel_has_visible_content_at_80x24() {
        let mut view = RunnerView::new(Config::default());
        view.resize(80, 18); // content area inside App at 80x24
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(80, 18);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                view.render(frame, area, &theme);
            })
            .expect("draw");
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(
            text.contains("INFO:"),
            "info panel title must render at 80x24: {text}"
        );
        assert!(
            text.contains("Specify the endpoint"),
            "info panel inner row must render at 80x24: {text}"
        );
    }

    #[test]
    fn presets_and_ramp_profile_work() {
        let mut view = RunnerView::new(Config::default());
        view.apply_preset(SchedulePreset::Spike);
        assert_eq!(view.inputs[5].1.value(), "2000");
        assert_eq!(view.inputs[6].1.value(), "20");
        let profile = ramp_profile_ascii(5, 20, 5, 18);
        assert!(profile.contains('/'));
        assert!(profile.contains('-'));
        assert!(profile.contains('\\'));
    }
}
