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

use super::helpers::{horizontal_chunks, vertical_chunks};
use crate::core::config::{Config, Mode};
use crate::core::error::ConfigError;
use crate::tui::theme::Theme;

/// HTTP methods offered in the inline pill selector.
pub const HTTP_METHODS: [&str; 5] = ["GET", "POST", "PUT", "DELETE", "PATCH"];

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
    fn label(&self, load_mode: &str) -> &'static str {
        match self {
            FormField::Url => "URL",
            FormField::Method => "Method",
            FormField::Headers => "Headers",
            FormField::Body => "Body",
            FormField::LoadMode => "Load Model",
            FormField::Target => {
                if load_mode == "users" {
                    "Virtual Users"
                } else {
                    "Target RPS"
                }
            }
            FormField::Duration => {
                if load_mode == "users" {
                    "Duration (s)"
                } else {
                    "Steady (s)"
                }
            }
            FormField::RampUp => "Ramp Up (s)",
            FormField::RampDown => "Ramp Down (s)",
            FormField::ThinkTime => "Think Time (ms)",
        }
    }

    fn hint(&self) -> &'static str {
        match self {
            FormField::Url => "Base URL for the target server (http:// or https://)",
            FormField::Method => "Click a pill or type the HTTP method",
            FormField::Headers => "Custom headers as Key: Value",
            FormField::Body => "Payload for POST/PUT/PATCH, or @path/to/file.json",
            FormField::LoadMode => "Press Space to switch between Open-Loop and Closed-Loop",
            FormField::Target => "Target arrival rate (RPS) or concurrent virtual users (VUs)",
            FormField::Duration => "Steady-state duration in seconds",
            FormField::RampUp => "Linear ramp-up duration before steady state (Open-Loop only)",
            FormField::RampDown => "Linear cool-down duration after steady state (Open-Loop only)",
            FormField::ThinkTime => "Pause between requests per virtual user (Closed-Loop only)",
        }
    }
}

/// Honest visibility: Open-Loop (RPS) ramps; Closed-Loop (VUs) has think time
/// and does NOT ramp VUs today, so non-effective knobs are hidden.
fn is_field_visible(field: FormField, load_mode: &str) -> bool {
    if load_mode == "users" {
        !matches!(field, FormField::RampUp | FormField::RampDown)
    } else {
        field != FormField::ThinkTime
    }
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

/// Traffic schedule quick presets for Setup view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulePreset {
    Baseline,
    Standard,
    Stress,
    Spike,
    VuSmoke,
    VuLoad,
    VuStress,
}

impl SchedulePreset {
    pub const fn rps_presets() -> [Self; 4] {
        [Self::Baseline, Self::Standard, Self::Stress, Self::Spike]
    }

    pub const fn vu_presets() -> [Self; 3] {
        [Self::VuSmoke, Self::VuLoad, Self::VuStress]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Baseline => "Baseline: 50",
            Self::Standard => "Standard: 250",
            Self::Stress => "Stress: 1k",
            Self::Spike => "Spike",
            Self::VuSmoke => "Smoke: 10",
            Self::VuLoad => "Load: 50",
            Self::VuStress => "Stress: 200",
        }
    }

    /// `(target, steady_secs, ramp_up_secs, ramp_down_secs, think_time_ms)`.
    pub const fn values(self) -> (u32, u64, u64, u64, u64) {
        match self {
            Self::Baseline => (50, 30, 5, 5, 0),
            Self::Standard => (250, 60, 10, 5, 0),
            Self::Stress => (1000, 120, 20, 15, 0),
            Self::Spike => (2000, 20, 2, 5, 0),
            Self::VuSmoke => (10, 30, 0, 0, 100),
            Self::VuLoad => (50, 60, 0, 0, 50),
            Self::VuStress => (200, 120, 0, 0, 0),
        }
    }
}

/// Build a multi-row Unicode block profile chart for the current schedule.
/// Returns `rows` strings of equal display width `cols` (top row first).
pub fn schedule_chart_rows(
    load_mode: &str,
    ramp_up: u64,
    steady: u64,
    ramp_down: u64,
    rows: usize,
    cols: usize,
) -> Vec<String> {
    let h = rows.max(1);
    let w = cols.max(6);
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

    let heights: Vec<f64> = (0..w)
        .map(|i| {
            if load_mode == "users" {
                1.0
            } else {
                let total = (ramp_up + steady + ramp_down).max(1) as f64;
                let t = ((i as f64 + 0.5) / w as f64) * total;
                if ramp_up > 0 && t < ramp_up as f64 {
                    (t / ramp_up as f64).clamp(0.05, 1.0)
                } else if t < (ramp_up + steady) as f64 {
                    1.0
                } else if ramp_down > 0 {
                    let rem = total - t;
                    (rem / ramp_down as f64).clamp(0.05, 1.0)
                } else {
                    1.0
                }
            }
        })
        .collect();

    let mut out = Vec::with_capacity(h);
    for row_idx in 0..h {
        let level_from_bottom = (h - 1 - row_idx) as f64;
        let mut line = String::with_capacity(w * 3);
        for &val in &heights {
            let scaled = val * h as f64;
            let frac = (scaled - level_from_bottom).clamp(0.0, 1.0);
            if frac <= 0.0 {
                line.push(' ');
            } else if frac >= 1.0 {
                line.push('█');
            } else {
                let idx = ((frac * 8.0).round() as usize).clamp(1, 8) - 1;
                line.push(BLOCKS[idx]);
            }
        }
        out.push(line);
    }
    out
}

/// Format an estimated request count with comma separators.
fn estimate_requests_text(
    load_mode: &str,
    target: u32,
    ramp_up: u64,
    steady: u64,
    ramp_down: u64,
) -> String {
    if load_mode == "users" {
        format!("OK: {steady}s closed-loop run, {target} VUs")
    } else {
        let total = ramp_up + steady + ramp_down;
        let est = ((ramp_up as f64 * 0.5 + steady as f64 + ramp_down as f64 * 0.5) * target as f64)
            .round() as u64;
        let s = est.to_string();
        let mut formatted = String::with_capacity(s.len() + s.len() / 3);
        for (i, ch) in s.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                formatted.push(',');
            }
            formatted.push(ch);
        }
        let est_str: String = formatted.chars().rev().collect();
        format!("OK: {total}s run, ~{est_str} est. requests")
    }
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
    /// Clickable HTTP method pill rects from the last render.
    pub method_rects: Vec<(&'static str, Rect)>,
    /// Multiline editor for the Body field (`inputs[3]` mirrors its text).
    pub body_text: TextArea<'static>,
}

/// Split preserving a trailing empty line (`"a\n"` -> `["a", ""]`).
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
            method_rects: Vec::new(),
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

    /// Apply a quick traffic schedule preset to Target/Duration/Ramp/Think fields.
    pub fn apply_preset(&mut self, preset: SchedulePreset) {
        let (target, steady, ramp_up, ramp_down, think_ms) = preset.values();
        self.inputs[5].1 = Input::new(target.to_string());
        self.inputs[6].1 = Input::new(steady.to_string());
        if self.load_mode == "users" {
            self.inputs[9].1 = Input::new(think_ms.to_string());
        } else {
            self.inputs[7].1 = Input::new(ramp_up.to_string());
            self.inputs[8].1 = Input::new(ramp_down.to_string());
        }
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
        } else {
            self.load_mode = "rps".to_string();
            self.inputs[4].1 = Input::new("rps".to_string());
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
    pub fn space_toggles(&self) -> bool {
        self.focused_field_kind() == FormField::LoadMode
    }

    /// Handle a key event for the currently focused input field.
    pub fn handle_input(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;

        let visible = visible_fields(&self.load_mode);
        if visible.is_empty() {
            return false;
        }
        if self.focused_field >= visible.len() {
            self.focused_field = 0;
        }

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
        for (method, rect) in &self.method_rects {
            let inside = mouse.column >= rect.x
                && mouse.column < rect.x.saturating_add(rect.width)
                && mouse.row >= rect.y
                && mouse.row < rect.y.saturating_add(rect.height);
            if inside {
                self.inputs[1].1 = Input::new((*method).to_string());
                self.focused_field = 1;
                return;
            }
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

    fn clipped_value(&self, field: FormField, avail: usize) -> (String, usize, usize) {
        let input = &self.inputs[field as usize].1;
        let value = input.value();
        let max_chars = avail.saturating_sub(2).max(1);
        if value.is_empty() {
            return ("...".to_string(), 0, 0);
        }
        let chars: Vec<char> = value.chars().collect();
        let cursor = input.visual_cursor().min(chars.len());
        let scroll = cursor.saturating_sub(max_chars);
        let text: String = chars.iter().skip(scroll).take(max_chars).collect();
        (text, cursor, scroll)
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        if area.width < 70 || area.height < 16 {
            self.field_rects.clear();
            self.preset_rects.clear();
            self.method_rects.clear();
            let block = Block::default()
                .title(" Setup ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(theme.border))
                .style(Style::default().bg(theme.surface));
            frame.render_widget(
                Paragraph::new("Terminal too small — resize to at least 70x16")
                    .style(Style::default().fg(theme.text).bg(theme.surface))
                    .block(block),
                area,
            );
            return;
        }

        let spacious = area.height >= 22;
        let info_h = if spacious { 4 } else { 3 };
        let panel_pad = if spacious {
            ratatui::widgets::Padding::new(2, 2, 1, 1)
        } else {
            ratatui::widgets::Padding::horizontal(1)
        };
        let field_gap: u16 = if spacious { 1 } else { 0 };
        let main_chunks =
            vertical_chunks(area, vec![Constraint::Min(12), Constraint::Length(info_h)]);
        let cols = horizontal_chunks(
            main_chunks[0],
            vec![Constraint::Percentage(52), Constraint::Percentage(48)],
        );

        let surface_style = Style::default().bg(theme.surface).fg(theme.text);
        let visible = visible_fields(&self.load_mode);
        let focused_kind = self.focused_field_kind();
        self.field_rects.clear();
        self.preset_rects.clear();
        self.method_rects.clear();

        // ── Left Column: REQUEST SPEC + LOAD MODEL ──
        let lm_h = if spacious { 7 } else { 5 };
        let left_rows =
            vertical_chunks(cols[0], vec![Constraint::Min(8), Constraint::Length(lm_h)]);

        let req_block = Block::default()
            .title(Span::styled(" REQUEST SPEC ", theme.title_style()))
            .borders(Borders::ALL)
            .border_style(theme.border_style())
            .style(surface_style)
            .padding(panel_pad);
        let req_inner = req_block.inner(left_rows[0]);
        frame.render_widget(req_block, left_rows[0]);

        // Rows above Body: URL (1) + gap + Method (1) + gap + Headers (1) + gap.
        let rows_above_body = 3 + 3 * field_gap;
        let body_h = req_inner.height.saturating_sub(rows_above_body).max(2);
        let mut cur_y = req_inner.y;

        // URL row (full inner width)
        let url_focused = focused_kind == FormField::Url;
        let url_err = self.errors.contains_key(&FormField::Url);
        let url_prefix = 11usize;
        let url_field_w = (req_inner.width as usize).saturating_sub(url_prefix);
        let (url_txt, url_cursor, url_scroll) = self.clipped_value(FormField::Url, url_field_w);
        let url_pad_w = url_field_w.saturating_sub(2).max(1);
        let url_val_style = if url_focused {
            if url_err {
                theme.invalid_badge_style()
            } else {
                theme.focused_field_style()
            }
        } else if url_err {
            theme.error_style()
        } else {
            Style::default().fg(theme.text).bg(theme.highlight)
        };
        let url_rect = Rect {
            x: req_inner.x,
            y: cur_y,
            width: req_inner.width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    if url_focused { "> " } else { "  " },
                    Style::default().fg(theme.primary),
                ),
                Span::styled(
                    "URL:     ",
                    if url_focused {
                        theme.title_style()
                    } else {
                        theme.subtle_style()
                    },
                ),
                Span::styled(format!(" {url_txt:<url_pad_w$} "), url_val_style),
            ]))
            .style(surface_style),
            url_rect,
        );
        self.field_rects.push((FormField::Url, url_rect));
        if url_focused {
            let col = url_cursor.saturating_sub(url_scroll) as u16;
            let max_col = url_rect.width.saturating_sub(13);
            frame.set_cursor_position((url_rect.x + 12 + col.min(max_col), url_rect.y));
        }
        cur_y += 1 + field_gap;

        // Method pill selector row
        let method_focused = focused_kind == FormField::Method;
        let active_method = self.inputs[1].1.value();
        let method_rect = Rect {
            x: req_inner.x,
            y: cur_y,
            width: req_inner.width,
            height: 1,
        };
        let mut method_spans = vec![
            Span::styled(
                if method_focused { "> " } else { "  " },
                Style::default().fg(theme.primary),
            ),
            Span::styled(
                "Method:  ",
                if method_focused {
                    theme.title_style()
                } else {
                    theme.subtle_style()
                },
            ),
        ];
        let mut mx = req_inner.x + 11;
        for m in HTTP_METHODS {
            let selected = active_method.eq_ignore_ascii_case(m);
            let pill = format!(" {m} ");
            let pw = pill.chars().count() as u16;
            if mx + pw <= req_inner.x + req_inner.width {
                let pstyle = if selected {
                    theme.tab_active_style()
                } else {
                    Style::default().fg(theme.subtle).bg(theme.highlight)
                };
                self.method_rects.push((
                    m,
                    Rect {
                        x: mx,
                        y: cur_y,
                        width: pw,
                        height: 1,
                    },
                ));
                method_spans.push(Span::styled(pill, pstyle));
                method_spans.push(Span::raw(" "));
            }
            mx += pw + 1;
        }
        frame.render_widget(
            Paragraph::new(Line::from(method_spans)).style(surface_style),
            method_rect,
        );
        self.field_rects.push((FormField::Method, method_rect));
        cur_y += 1 + field_gap;

        // Headers row (full inner width)
        let hdr_focused = focused_kind == FormField::Headers;
        let hdr_field_w = (req_inner.width as usize).saturating_sub(11);
        let (hdr_txt, hdr_cursor, hdr_scroll) = self.clipped_value(FormField::Headers, hdr_field_w);
        let hdr_pad_w = hdr_field_w.saturating_sub(2).max(1);
        let hdr_rect = Rect {
            x: req_inner.x,
            y: cur_y,
            width: req_inner.width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    if hdr_focused { "> " } else { "  " },
                    Style::default().fg(theme.primary),
                ),
                Span::styled(
                    "Headers: ",
                    if hdr_focused {
                        theme.title_style()
                    } else {
                        theme.subtle_style()
                    },
                ),
                Span::styled(
                    format!(" {hdr_txt:<hdr_pad_w$} "),
                    if hdr_focused {
                        theme.focused_field_style()
                    } else {
                        Style::default().fg(theme.text).bg(theme.highlight)
                    },
                ),
            ]))
            .style(surface_style),
            hdr_rect,
        );
        self.field_rects.push((FormField::Headers, hdr_rect));
        if hdr_focused {
            let col = hdr_cursor.saturating_sub(hdr_scroll) as u16;
            let max_col = hdr_rect.width.saturating_sub(13);
            frame.set_cursor_position((hdr_rect.x + 12 + col.min(max_col), hdr_rect.y));
        }
        cur_y += 1 + field_gap;

        // Body textarea (NO double-nested bordered box — clean surface strip!)
        let body_focused = focused_kind == FormField::Body;
        let body_label_rect = Rect {
            x: req_inner.x,
            y: cur_y,
            width: req_inner.width,
            height: body_h.min(req_inner.y + req_inner.height - cur_y),
        };
        if body_label_rect.height > 0 {
            let label_area = Rect {
                x: body_label_rect.x,
                y: body_label_rect.y,
                width: 11.min(body_label_rect.width),
                height: 1,
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        if body_focused { "> " } else { "  " },
                        Style::default().fg(theme.primary),
                    ),
                    Span::styled(
                        "Body:    ",
                        if body_focused {
                            theme.title_style()
                        } else {
                            theme.subtle_style()
                        },
                    ),
                ]))
                .style(surface_style),
                label_area,
            );
            let editor_rect = Rect {
                x: body_label_rect.x + 11.min(body_label_rect.width),
                y: body_label_rect.y,
                width: body_label_rect.width.saturating_sub(11),
                height: body_label_rect.height,
            };
            self.body_text.set_block(
                Block::default().style(Style::default().bg(theme.highlight).fg(theme.text)),
            );
            frame.render_widget(&self.body_text, editor_rect);
            if body_focused {
                let (cursor_row, cursor_col) = self.body_text.cursor();
                let row = (cursor_row as u16).min(editor_rect.height.saturating_sub(1));
                let col = (cursor_col as u16).min(editor_rect.width.saturating_sub(1));
                frame.set_cursor_position((editor_rect.x + col, editor_rect.y + row));
            }
            self.field_rects.push((FormField::Body, body_label_rect));
        }

        // LOAD MODEL panel
        let lm_focused = focused_kind == FormField::LoadMode;
        let lm_block = Block::default()
            .title(Span::styled(" LOAD MODEL ", theme.title_style()))
            .borders(Borders::ALL)
            .border_style(if lm_focused {
                theme.focused_border_style()
            } else {
                theme.border_style()
            })
            .style(surface_style)
            .padding(panel_pad);
        let lm_inner = lm_block.inner(left_rows[1]);
        frame.render_widget(lm_block, left_rows[1]);

        let is_rps = self.load_mode == "rps";
        let rps_radio = if is_rps { "(*)" } else { "( )" };
        let vu_radio = if is_rps { "( )" } else { "(*)" };
        let lm_lines = vec![
            Line::from(vec![
                Span::styled(
                    format!("{rps_radio} RPS (Open-Loop)  "),
                    if is_rps {
                        Style::default()
                            .fg(theme.secondary)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        theme.subtle_style()
                    },
                ),
                Span::styled("Fixed rate, ignores latency.", theme.subtle_style()),
            ]),
            Line::from(vec![
                Span::styled(
                    format!("{vu_radio} VUs (Closed-Loop) "),
                    if !is_rps {
                        Style::default()
                            .fg(theme.secondary)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        theme.subtle_style()
                    },
                ),
                Span::styled("Fixed users with think time.", theme.subtle_style()),
            ]),
            Line::from(Span::styled(
                if lm_focused {
                    "Press Space to toggle mode"
                } else {
                    "Focus this box and press Space to toggle"
                },
                theme.subtle_style(),
            )),
        ];
        frame.render_widget(Paragraph::new(lm_lines).style(surface_style), lm_inner);
        self.field_rects.push((FormField::LoadMode, lm_inner));

        // ── Right Column: TRAFFIC SCHEDULE ──
        let sched_block = Block::default()
            .title(Span::styled(" TRAFFIC SCHEDULE ", theme.title_style()))
            .borders(Borders::ALL)
            .border_style(theme.border_style())
            .style(surface_style)
            .padding(panel_pad);
        let sched_inner = sched_block.inner(cols[1]);
        frame.render_widget(sched_block, cols[1]);

        let mut sy = sched_inner.y;
        // Presets row
        let presets: &[SchedulePreset] = if is_rps {
            &SchedulePreset::rps_presets()
        } else {
            &SchedulePreset::vu_presets()
        };
        let mut p_spans = Vec::new();
        let mut px = sched_inner.x;
        for &preset in presets {
            let chip = format!("[{}]", preset.label());
            let cw = chip.chars().count() as u16;
            if px + cw <= sched_inner.x + sched_inner.width {
                self.preset_rects.push((
                    preset,
                    Rect {
                        x: px,
                        y: sy,
                        width: cw,
                        height: 1,
                    },
                ));
                p_spans.push(Span::styled(
                    chip,
                    Style::default().fg(theme.secondary).bg(theme.highlight),
                ));
                p_spans.push(Span::raw(" "));
            }
            px += cw + 1;
        }
        frame.render_widget(
            Paragraph::new(Line::from(p_spans)).style(surface_style),
            Rect {
                x: sched_inner.x,
                y: sy,
                width: sched_inner.width,
                height: 1,
            },
        );
        sy += 2;

        // Right-column schedule fields (honest per load mode!)
        let right_fields: Vec<FormField> = visible
            .iter()
            .copied()
            .filter(|f| {
                matches!(
                    f,
                    FormField::Target
                        | FormField::Duration
                        | FormField::RampUp
                        | FormField::RampDown
                        | FormField::ThinkTime
                )
            })
            .collect();

        for field in right_fields {
            if sy >= sched_inner.y + sched_inner.height {
                break;
            }
            let is_focused = field == focused_kind;
            let is_err = self.errors.contains_key(&field);
            let label = field.label(&self.load_mode);
            let num_field_w = (sched_inner.width as usize).saturating_sub(19).clamp(8, 22);
            let (val_txt, val_cursor, val_scroll) = self.clipped_value(field, num_field_w);
            let num_pad_w = num_field_w.saturating_sub(2).max(1);
            let f_rect = Rect {
                x: sched_inner.x,
                y: sy,
                width: sched_inner.width,
                height: 1,
            };
            let vstyle = if is_focused {
                if is_err {
                    theme.invalid_badge_style()
                } else {
                    theme.focused_field_style()
                }
            } else if is_err {
                theme.error_style()
            } else {
                Style::default().fg(theme.text).bg(theme.highlight)
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        if is_focused { "> " } else { "  " },
                        Style::default().fg(theme.primary),
                    ),
                    Span::styled(
                        format!("{label:<15}: "),
                        if is_focused {
                            theme.title_style()
                        } else {
                            theme.subtle_style()
                        },
                    ),
                    Span::styled(format!(" {val_txt:<num_pad_w$} "), vstyle),
                ]))
                .style(surface_style),
                f_rect,
            );
            self.field_rects.push((field, f_rect));
            if is_focused {
                let col = val_cursor.saturating_sub(val_scroll) as u16;
                let max_col = f_rect.width.saturating_sub(21);
                frame.set_cursor_position((f_rect.x + 20 + col.min(max_col), f_rect.y));
            }
            sy += 1 + u16::from(spacious && sched_inner.height >= 16);
        }

        // Responsive multi-row Unicode block ramp/concurrency chart preview
        let chart_avail = (sched_inner.y + sched_inner.height).saturating_sub(sy + 2);
        if chart_avail >= 2 && sched_inner.width >= 16 {
            sy += 1;
            let chart_h = chart_avail.max(2) as usize;
            let target_val: u32 = self.inputs[5].1.value().parse().unwrap_or(0);
            let steady: u64 = self.inputs[6].1.value().parse().unwrap_or(0);
            let ramp_up: u64 = self.inputs[7].1.value().parse().unwrap_or(0);
            let ramp_down: u64 = self.inputs[8].1.value().parse().unwrap_or(0);
            let y_w = 7usize;
            let plot_w = (sched_inner.width as usize).saturating_sub(y_w + 1).max(6);
            let chart_rows =
                schedule_chart_rows(&self.load_mode, ramp_up, steady, ramp_down, chart_h, plot_w);
            let unit = if is_rps { "rps" } else { "VU" };
            let mut chart_lines = Vec::with_capacity(chart_h + 1);
            for (i, row_str) in chart_rows.into_iter().enumerate() {
                let y_lbl = if i == 0 {
                    format!("{target_val:>4}{unit:<3} ")
                } else if i + 1 == chart_h {
                    format!("{:>4}{unit:<3} ", 0)
                } else {
                    " ".repeat(y_w + 1)
                };
                chart_lines.push(Line::from(vec![
                    Span::styled(y_lbl, theme.subtle_style()),
                    Span::styled(row_str, Style::default().fg(theme.secondary)),
                ]));
            }
            let x_axis = if is_rps {
                format!("        {ramp_up}s Ramp | {steady}s Steady | {ramp_down}s Cool")
            } else {
                format!("        Flat {target_val} VUs for {steady}s")
            };
            chart_lines.push(Line::from(Span::styled(x_axis, theme.subtle_style())));
            frame.render_widget(
                Paragraph::new(chart_lines).style(surface_style),
                Rect {
                    x: sched_inner.x,
                    y: sy,
                    width: sched_inner.width,
                    height: (chart_h + 1) as u16,
                },
            );
        }

        // ── Bottom full-width INFO / VALIDATION bar ──
        let err = self.errors.get(&focused_kind);
        let target_val: u32 = self.inputs[5].1.value().parse().unwrap_or(0);
        let steady: u64 = self.inputs[6].1.value().parse().unwrap_or(0);
        let ramp_up: u64 = self.inputs[7].1.value().parse().unwrap_or(0);
        let ramp_down: u64 = self.inputs[8].1.value().parse().unwrap_or(0);

        let (title, border_style, status_lines) = if let Some(err_msg) = err {
            let mut lines = vec![Line::from(Span::styled(
                err_msg.clone(),
                theme.error_style(),
            ))];
            if spacious {
                lines.push(Line::from(Span::styled(
                    focused_kind.hint(),
                    theme.subtle_style(),
                )));
            }
            (
                format!(" ERROR: {} ", focused_kind.label(&self.load_mode)),
                theme.error_style(),
                lines,
            )
        } else if !self.errors.is_empty() {
            let first = self.errors.values().next().cloned().unwrap_or_default();
            let mut lines = vec![Line::from(Span::styled(first, theme.error_style()))];
            if spacious {
                lines.push(Line::from(Span::styled(
                    focused_kind.hint(),
                    theme.subtle_style(),
                )));
            }
            (" VALIDATION ERROR ".to_string(), theme.error_style(), lines)
        } else {
            let est =
                estimate_requests_text(&self.load_mode, target_val, ramp_up, steady, ramp_down);
            let lines = if spacious {
                vec![
                    Line::from(Span::styled(est, Style::default().fg(theme.success))),
                    Line::from(Span::styled(focused_kind.hint(), theme.subtle_style())),
                ]
            } else {
                vec![Line::from(vec![
                    Span::styled(est, Style::default().fg(theme.success)),
                    Span::raw("  |  "),
                    Span::styled(focused_kind.hint(), theme.subtle_style()),
                ])]
            };
            (
                " INFO / VALIDATION ".to_string(),
                theme.border_style(),
                lines,
            )
        };

        let info_title_style = if err.is_some() || !self.errors.is_empty() {
            theme.error_style()
        } else {
            theme.title_style()
        };
        let info_block = Block::default()
            .title(Span::styled(title, info_title_style))
            .borders(Borders::ALL)
            .border_style(border_style)
            .padding(ratatui::widgets::Padding::new(2, 2, 0, 0))
            .style(surface_style);
        frame.render_widget(
            Paragraph::new(status_lines)
                .style(surface_style)
                .block(info_block),
            main_chunks[1],
        );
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
        view.focused_field = 0;
        let send = |view: &mut RunnerView, code: KeyCode| {
            view.handle_input(KeyEvent::new(code, KeyModifiers::NONE));
        };
        send(&mut view, KeyCode::Left);
        send(&mut view, KeyCode::Left);
        send(&mut view, KeyCode::Char('X'));
        assert_eq!(view.focused_field, 0, "Left must not jump columns");
        assert_eq!(view.inputs[0].1.value(), "http://aXbc");

        let mode_before = view.load_mode.clone();
        send(&mut view, KeyCode::Char(' '));
        assert_eq!(view.load_mode, mode_before);
        assert!(view.inputs[0].1.value().contains(' '));

        view.focused_field = 4;
        assert!(view.space_toggles());
        send(&mut view, KeyCode::Char(' '));
        assert_ne!(view.load_mode, mode_before);
        assert_eq!(view.focused_field, 4, "toggle must keep focus on LoadMode");
    }

    #[test]
    fn closed_loop_hides_ramps_and_open_loop_hides_think_time() {
        let rps_fields = visible_fields("rps");
        assert!(rps_fields.contains(&FormField::RampUp));
        assert!(rps_fields.contains(&FormField::RampDown));
        assert!(!rps_fields.contains(&FormField::ThinkTime));

        let vu_fields = visible_fields("users");
        assert!(!vu_fields.contains(&FormField::RampUp));
        assert!(!vu_fields.contains(&FormField::RampDown));
        assert!(vu_fields.contains(&FormField::ThinkTime));
    }

    #[test]
    fn info_panel_has_visible_content_at_80x24() {
        let mut view = RunnerView::new(Config::default());
        view.resize(80, 18);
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
        assert!(text.contains("INFO / VALIDATION"), "{text}");
        assert!(text.contains("OK:"), "{text}");
    }

    #[test]
    fn presets_and_schedule_chart_work() {
        let mut view = RunnerView::new(Config::default());
        view.apply_preset(SchedulePreset::Spike);
        assert_eq!(view.inputs[5].1.value(), "2000");
        assert_eq!(view.inputs[6].1.value(), "20");

        let rows = schedule_chart_rows("rps", 10, 60, 10, 4, 20);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().any(|r| r.contains('█')));
    }
}
