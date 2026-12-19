use indexmap::IndexMap;
use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use reqwest::header::HeaderName;
use tui_input::backend::crossterm::EventHandler;
use tui_input::{Input, InputRequest};
use tui_textarea::TextArea;

use super::helpers::{horizontal_chunks, render_surface_panel, vertical_chunks};
use crate::collections::Collection;
use crate::core::config::{Config, Mode, Stage};
use crate::core::error::ConfigError;
use crate::tui::curl_import::{is_curl_command, parse_curl, summarize};
use crate::tui::theme::Theme;
use crate::tui::views::collections::{CollectionsOutcome, CollectionsPane};
use crate::tui::views::headers::{HeaderEditor, HeaderOutcome};
use crate::tui::views::kv::{KeyValueEditor, KvOutcome};

/// HTTP methods offered in the inline pill selector.
pub const HTTP_METHODS: [&str; 5] = ["GET", "POST", "PUT", "DELETE", "PATCH"];

/// Sub-tab of the Request editor inside Setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestTab {
    Params,
    Headers,
    Body,
    Vars,
}

impl RequestTab {
    /// The tab a method selects by default: bodies for methods that carry
    /// one, query parameters for everything else.
    pub fn for_method(method: &str) -> Self {
        match method.trim().to_ascii_uppercase().as_str() {
            "POST" | "PUT" | "PATCH" => Self::Body,
            _ => Self::Params,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Params => "Params",
            Self::Headers => "Headers",
            Self::Body => "Body",
            Self::Vars => "Vars",
        }
    }
}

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
            FormField::Duration => "Duration (s)",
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
            FormField::Duration => "Duration of the steady phase in seconds",
            FormField::RampUp => "Linear ramp-up duration before steady state (RPS and VUs)",
            FormField::RampDown => "Linear cool-down duration after steady state (RPS and VUs)",
            FormField::ThinkTime => "Pause between requests per virtual user (Closed-Loop only)",
        }
    }
}

/// Honest visibility: both Open-Loop (RPS) and Closed-Loop (VUs) support
/// RampUp and RampDown (`runner/engine.rs` `user_spawn_interval` and
/// `runner/ramp.rs` `current_users`). ThinkTime applies to Closed-Loop only.
fn is_field_visible(field: FormField, load_mode: &str) -> bool {
    if load_mode == "users" {
        true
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

/// Fields that live in the right Traffic Schedule drawer.
fn is_schedule_field(field: FormField) -> bool {
    matches!(
        field,
        FormField::Target
            | FormField::Duration
            | FormField::RampUp
            | FormField::RampDown
            | FormField::ThinkTime
    )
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

/// Which Setup pane owns focus (L4 focus ring).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Collections,
    Spec,
    Schedule,
}

/// Clickable Setup toolbar chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarHit {
    Collections,
    Schedule,
    Run,
}

/// Which cell of a stage row owns text input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageCell {
    Duration,
    Target,
}

/// One editable multi-stage row (`--stage <dur>:<target>`).
#[derive(Debug, Clone)]
pub struct StageRow {
    pub duration: Input,
    pub target: Input,
}

impl StageRow {
    fn new(duration: &str, target: &str) -> Self {
        Self {
            duration: Input::new(duration.to_string()),
            target: Input::new(target.to_string()),
        }
    }

    fn input_mut(&mut self, cell: StageCell) -> &mut Input {
        match cell {
            StageCell::Duration => &mut self.duration,
            StageCell::Target => &mut self.target,
        }
    }
}

/// A clickable stage-editor region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageHit {
    Row { index: usize, cell: StageCell },
    Add,
    Clear,
}

/// Interactive multi-stage profile editor (L4-T5).
pub struct StageEditor {
    pub rows: Vec<StageRow>,
    pub selected: usize,
    pub cell: StageCell,
    pub editing: bool,
    pub hits: Vec<(StageHit, Rect)>,
    pub scroll: usize,
}

impl StageEditor {
    pub fn new(stages: &[Stage]) -> Self {
        let mut editor = Self {
            rows: Vec::new(),
            selected: 0,
            cell: StageCell::Duration,
            editing: false,
            hits: Vec::new(),
            scroll: 0,
        };
        editor.set_stages(stages);
        editor
    }

    pub fn set_stages(&mut self, stages: &[Stage]) {
        self.rows = stages
            .iter()
            .map(|stage| StageRow::new(&stage.duration_secs.to_string(), &stage.target.to_string()))
            .collect();
        self.selected = 0;
        self.cell = StageCell::Duration;
        self.editing = false;
        self.scroll = 0;
    }

    pub fn is_active(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Push a new row (10 s at 100 rps) and select it for editing.
    pub fn add_row(&mut self, duration: u64, target: u32) {
        self.rows
            .push(StageRow::new(&duration.to_string(), &target.to_string()));
        self.selected = self.rows.len() - 1;
        self.cell = StageCell::Duration;
        self.editing = true;
    }

    pub fn delete_selected(&mut self) {
        if self.selected < self.rows.len() {
            self.rows.remove(self.selected);
            if self.selected >= self.rows.len() && !self.rows.is_empty() {
                self.selected = self.rows.len() - 1;
            }
            self.editing = false;
        }
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.selected = 0;
        self.editing = false;
        self.scroll = 0;
    }

    /// The edited profile as `Config.stages`. Errors name the row and rule.
    pub fn to_stages(&self) -> Result<Vec<Stage>, String> {
        let mut stages = Vec::with_capacity(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            let duration_secs =
                row.duration.value().trim().parse::<u64>().map_err(|_| {
                    format!("stage {} duration must be a positive integer", index + 1)
                })?;
            let target =
                row.target.value().trim().parse::<u32>().map_err(|_| {
                    format!("stage {} target must be a positive integer", index + 1)
                })?;
            stages.push(Stage {
                duration_secs,
                target,
            });
        }
        Ok(stages)
    }

    /// Handle one key while the stage editor is focused. Tab/Shift+Tab are
    /// the caller's (pane navigation).
    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        if self.editing {
            match key.code {
                KeyCode::Up | KeyCode::Down | KeyCode::Enter => {
                    self.editing = false;
                }
                KeyCode::Left => {
                    self.cell = StageCell::Duration;
                    return;
                }
                KeyCode::Right => {
                    self.cell = StageCell::Target;
                    return;
                }
                KeyCode::Esc => {
                    self.editing = false;
                    return;
                }
                _ => {
                    if let Some(row) = self.rows.get_mut(self.selected) {
                        row.input_mut(self.cell)
                            .handle_event(&crossterm::event::Event::Key(key));
                    }
                    return;
                }
            }
        }

        match key.code {
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
            }
            KeyCode::Down => {
                if self.selected + 1 < self.rows.len() {
                    self.selected += 1;
                }
            }
            KeyCode::Left => self.cell = StageCell::Duration,
            KeyCode::Right => self.cell = StageCell::Target,
            KeyCode::Enter => {
                if self.rows.is_empty() {
                    self.add_row(10, 100);
                } else {
                    self.editing = true;
                }
            }
            KeyCode::Char('a') => self.add_row(10, 100),
            KeyCode::Char('d') | KeyCode::Delete => self.delete_selected(),
            KeyCode::Char('c') => self.clear(),
            _ => {}
        }
    }

    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> bool {
        use crossterm::event::{MouseButton, MouseEventKind};
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return false;
        }
        let hits = self.hits.clone();
        for (hit, rect) in hits {
            if !rect_contains(rect, mouse.column, mouse.row) {
                continue;
            }
            match hit {
                StageHit::Row { index, cell } => {
                    self.selected = index;
                    self.cell = cell;
                    self.editing = true;
                }
                StageHit::Add => self.add_row(10, 100),
                StageHit::Clear => self.clear(),
            }
            return true;
        }
        false
    }
}

/// Build a multi-row Unicode line-curve profile for the current schedule.
/// Returns `rows` strings of equal display width `cols` (top row first).
/// Both Open-Loop (RPS) and Closed-Loop (VUs) honor ramp-up and ramp-down.
pub fn schedule_chart_rows(
    _load_mode: &str,
    ramp_up: u64,
    steady: u64,
    ramp_down: u64,
    rows: usize,
    cols: usize,
) -> Vec<String> {
    let w = cols.max(6);
    let total_u64 = ramp_up
        .saturating_add(steady)
        .saturating_add(ramp_down)
        .max(1);
    let total = total_u64 as f64;
    let ramp_up_end = ramp_up as f64;
    let steady_end = ramp_up.saturating_add(steady) as f64;
    let heights: Vec<f64> = (0..w)
        .map(|i| {
            let t = ((i as f64 + 0.5) / w as f64) * total;
            if ramp_up > 0 && t < ramp_up_end {
                (t / ramp_up_end).clamp(0.05, 1.0)
            } else if t < steady_end {
                1.0
            } else if ramp_down > 0 {
                let rem = total - t;
                (rem / ramp_down as f64).clamp(0.05, 1.0)
            } else {
                1.0
            }
        })
        .collect();
    block_rows(&heights, rows)
}

/// Profile chart for a multi-stage ramp: linear target changes per stage.
pub fn stage_chart_rows(stages: &[Stage], rows: usize, cols: usize) -> Vec<String> {
    let w = cols.max(6);
    let total: u64 = stages
        .iter()
        .map(|stage| stage.duration_secs)
        .fold(0, u64::saturating_add)
        .max(1);
    let max_target = stages
        .iter()
        .map(|stage| stage.target)
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let heights: Vec<f64> = (0..w)
        .map(|i| {
            let t = ((i as f64 + 0.5) / w as f64) * total as f64;
            let mut elapsed = 0.0;
            let mut previous = 0.0;
            for stage in stages {
                let end = elapsed + stage.duration_secs as f64;
                if t <= end || stage.duration_secs == 0 {
                    let span = (stage.duration_secs as f64).max(1.0);
                    let fraction = ((t - elapsed) / span).clamp(0.0, 1.0);
                    let value = previous + (stage.target as f64 - previous) * fraction;
                    return (value / max_target).clamp(0.02, 1.0);
                }
                elapsed = end;
                previous = stage.target as f64;
            }
            (previous / max_target).clamp(0.02, 1.0)
        })
        .collect();
    block_rows(&heights, rows)
}

/// Render normalized heights (`0.0..=1.0`) as a thin Unicode line curve.
///
/// Only the curve is painted: `─` on a flat stretch, `╱` rising, `╲`
/// falling, and `│` connects rows between adjacent columns. Everything
/// below the curve stays blank, so a constant profile reads as one crisp
/// top line instead of a hatched wall.
fn block_rows(heights: &[f64], rows: usize) -> Vec<String> {
    let h = rows.max(1);
    let positions: Vec<usize> = heights
        .iter()
        .map(|&val| {
            let scaled = val.clamp(0.0, 1.0) * h as f64;
            (scaled.ceil() as usize).saturating_sub(1)
        })
        .collect();
    let mut out = Vec::with_capacity(h);
    for row_idx in 0..h {
        let level = h - 1 - row_idx;
        let mut line = String::with_capacity(positions.len());
        for (i, &pos) in positions.iter().enumerate() {
            let prev = if i == 0 { pos } else { positions[i - 1] };
            let next = positions.get(i + 1).copied().unwrap_or(pos);
            let ch = if level == pos {
                if next > pos || (next == pos && prev < pos) {
                    '╱'
                } else if next < pos || prev > pos {
                    '╲'
                } else {
                    '─'
                }
            } else if (level > pos && level < prev) || (level < pos && level > prev) {
                '│'
            } else {
                ' '
            };
            line.push(ch);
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
        let total = ramp_up.saturating_add(steady).saturating_add(ramp_down);
        format!("OK: {total}s closed-loop run, {target} VUs")
    } else {
        let total = ramp_up.saturating_add(steady).saturating_add(ramp_down);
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
            errors.push("header must be 'Key: Value'".to_string());
            continue;
        };
        let name = name.trim();
        if HeaderName::from_bytes(name.as_bytes()).is_err() {
            errors.push("invalid header name".to_string());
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
    /// Structured header rows (L4-T2); `inputs[2]` stays a text mirror.
    pub headers: HeaderEditor,
    /// Active Request sub-tab (Params/Headers/Body/Vars).
    pub request_tab: RequestTab,
    /// Last method seen, so a method switch can re-track the default tab.
    last_method: String,
    /// Query-parameter rows (appended to the URL in `get_config`).
    pub params: KeyValueEditor,
    /// Declarative `{{key}}` variables (no JS scripting, per PRODUCT §6).
    pub vars: KeyValueEditor,
    /// Request tab hit rects from the last render.
    pub tab_rects: Vec<(RequestTab, Rect)>,
    /// Collections & folders sidebar (L4-T4).
    pub collections: CollectionsPane,
    /// Multi-stage profile editor (L4-T5).
    pub stages: StageEditor,
    /// Sidebar owns focus.
    pub collections_focused: bool,
    /// Stage rows own focus.
    pub stages_focused: bool,
    /// Right drawer toggle; `None` keeps it open (the historical layout).
    pub schedule_open_override: Option<bool>,
    /// One-line cURL prompt opened from the command palette.
    pub curl_prompt: Option<Input>,
    /// Toolbar chip rects from the last render.
    pub toolbar_rects: Vec<(ToolbarHit, Rect)>,
    /// LOAD MODEL radio row rects from the last render.
    pub radio_rects: Vec<(&'static str, Rect)>,
    /// cURL prompt cancel rect from the last render.
    pub curl_cancel_rect: Rect,
    /// A transient status line produced inside the view, drained by `App`.
    pub toast: Option<String>,
    /// Set when the operator clicks `[▶ Run]`, drained by `App`.
    pub run_requested: bool,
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
        let initial_headers = initial.headers.clone();
        let initial_stages = initial.stages.clone();
        let initial_method = initial.method.clone();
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
            headers: {
                let mut headers = HeaderEditor::new();
                headers.set_map(&initial_headers);
                headers
            },
            request_tab: RequestTab::for_method(&initial_method),
            last_method: initial_method,
            params: KeyValueEditor::new("Params", "none - press a or click + Add"),
            vars: KeyValueEditor::new("Vars", "none - press a or click + Add"),
            tab_rects: Vec::new(),
            collections: CollectionsPane::default(),
            stages: StageEditor::new(&initial_stages),
            collections_focused: false,
            stages_focused: false,
            schedule_open_override: None,
            curl_prompt: None,
            toolbar_rects: Vec::new(),
            radio_rects: Vec::new(),
            curl_cancel_rect: Rect::default(),
            toast: None,
            run_requested: false,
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
        self.headers.set_map(&cfg.headers);
        self.inputs[2].1 = Input::new(self.headers.to_text());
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
        self.stages.set_stages(&cfg.stages);
        self.timeout_secs = cfg.timeout_secs;
        self.max_concurrency = cfg.max_concurrency;
        self.pool_max_idle_per_host = cfg.pool_max_idle_per_host;
        self.pool_idle_timeout_secs = cfg.pool_idle_timeout_secs;
        self.out_prefix = cfg.out_prefix.clone();
        self.base_config = cfg;
        self.focused_field = 0;
        self.collections_focused = false;
        self.stages_focused = false;
        self.curl_prompt = None;
        self.reset_request_tabs();
        self.validate();
    }

    /// Load a saved collection into Setup, restoring request and load fields.
    pub fn apply_collection(&mut self, saved: &Collection) {
        self.inputs[0].1 = Input::new(saved.url.clone());
        self.inputs[1].1 = Input::new(saved.method.clone());
        self.headers.set_map(&saved.headers);
        self.inputs[2].1 = Input::new(self.headers.to_text());
        let body = saved.body.clone().unwrap_or_default();
        self.inputs[3].1 = Input::new(body.clone());
        self.body_text = TextArea::new(text_lines(&body));
        if let Some(mode) = saved.mode {
            self.load_mode = match mode {
                Mode::Rps => "rps".to_string(),
                Mode::Users => "users".to_string(),
            };
            self.inputs[4].1 = Input::new(self.load_mode.clone());
        }
        if let Some(value) = saved
            .target_rps
            .filter(|_| self.load_mode == "rps")
            .or(saved.num_users.filter(|_| self.load_mode == "users"))
        {
            self.inputs[5].1 = Input::new(value.to_string());
        }
        if let Some(value) = saved.steady_dur_secs {
            self.inputs[6].1 = Input::new(value.to_string());
        }
        if let Some(value) = saved.ramp_up_secs {
            self.inputs[7].1 = Input::new(value.to_string());
        }
        if let Some(value) = saved.ramp_down_secs {
            self.inputs[8].1 = Input::new(value.to_string());
        }
        if let Some(value) = saved.think_time_ms {
            self.inputs[9].1 = Input::new(value.to_string());
        }
        self.stages.set_stages(&saved.stages);
        self.stages_focused = false;
        self.collections_focused = false;
        self.reset_request_tabs();
        self.validate();
    }

    /// Build a collection from the current form for the sidebar's Save.
    fn collection_from_form(
        &self,
        id: &str,
        folder: Option<String>,
    ) -> (Collection, Option<String>) {
        let mut saved = Collection::new(id);
        saved.url = self.inputs[0].1.value().to_string();
        saved.method = self.inputs[1].1.value().to_string();
        let (headers, header_error) = match self.headers.to_map() {
            Ok(headers) => (headers, None),
            Err(errors) => (IndexMap::new(), Some(errors.join("; "))),
        };
        saved.headers = headers;
        let body = self.inputs[3].1.value().to_string();
        saved.body = (!body.is_empty()).then_some(body);
        saved.folder = folder;
        saved.mode = Some(if self.load_mode == "users" {
            Mode::Users
        } else {
            Mode::Rps
        });
        if self.load_mode == "users" {
            saved.num_users = self.inputs[5].1.value().parse().ok();
        } else {
            saved.target_rps = self.inputs[5].1.value().parse().ok();
        }
        saved.steady_dur_secs = self.inputs[6].1.value().parse().ok();
        saved.ramp_up_secs = self.inputs[7].1.value().parse().ok();
        saved.ramp_down_secs = self.inputs[8].1.value().parse().ok();
        saved.think_time_ms = self.inputs[9].1.value().parse().ok();
        if let Ok(stages) = self.stages.to_stages() {
            saved.stages = stages;
        }
        (saved, header_error)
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

    /// Reset the Request tabs after loading a different request.
    fn reset_request_tabs(&mut self) {
        self.last_method = self.inputs[1].1.value().to_string();
        self.request_tab = RequestTab::for_method(&self.last_method);
        self.params.set_pairs(&[]);
        self.vars.set_pairs(&[]);
    }

    /// Re-track the default tab when the method changed, and keep the tab and
    /// the focused field consistent. A method switch always clears a manual
    /// pick; focusing the Body field always shows the Body tab.
    pub fn sync_request_state(&mut self) {
        let method = self.inputs[1].1.value().to_string();
        if method != self.last_method {
            self.last_method = method.clone();
            self.request_tab = RequestTab::for_method(&method);
        }
        // An open row edit owns its tab, whatever the method says.
        if self.headers.editing {
            self.request_tab = RequestTab::Headers;
        } else if self.params.editing {
            self.request_tab = RequestTab::Params;
        } else if self.vars.editing {
            self.request_tab = RequestTab::Vars;
        }
        if self.focused_field_kind() == FormField::Body {
            self.request_tab = RequestTab::Body;
        }
    }

    /// True when the tab strip (not its content) owns keyboard focus.
    pub fn tab_strip_focused(&self) -> bool {
        !self.collections_focused
            && !self.stages_focused
            && self.focused_field_kind() == FormField::Headers
            && !self.headers.editing
            && !self.params.editing
            && !self.vars.editing
    }

    /// Move the active tab by one, wrapping. Does not move form focus, so the
    /// strip can cycle all four tabs before Enter dives into one.
    pub fn cycle_request_tab(&mut self, forward: bool) {
        let tabs = [
            RequestTab::Params,
            RequestTab::Headers,
            RequestTab::Body,
            RequestTab::Vars,
        ];
        let index = tabs
            .iter()
            .position(|tab| *tab == self.request_tab)
            .unwrap_or(0);
        let next = if forward {
            (index + 1) % tabs.len()
        } else {
            (index + tabs.len() - 1) % tabs.len()
        };
        self.request_tab = tabs[next];
    }

    /// Enter the active tab's editor from the strip.
    pub fn activate_request_tab(&mut self) {
        match self.request_tab {
            RequestTab::Body => {
                let visible = visible_fields(&self.load_mode);
                if let Some(index) = visible.iter().position(|f| *f == FormField::Body) {
                    self.focused_field = index;
                }
            }
            RequestTab::Headers => {
                if self.headers.rows.is_empty() {
                    self.headers.add_row();
                } else {
                    self.headers.editing = true;
                }
            }
            RequestTab::Params => {
                if self.params.rows.is_empty() {
                    self.params.add_row();
                } else {
                    self.params.editing = true;
                }
            }
            RequestTab::Vars => {
                if self.vars.rows.is_empty() {
                    self.vars.add_row();
                } else {
                    self.vars.editing = true;
                }
            }
        }
    }

    /// Select a tab from a mouse click and put focus in its content.
    pub fn select_request_tab(&mut self, tab: RequestTab) {
        self.request_tab = tab;
        let visible = visible_fields(&self.load_mode);
        let target = if tab == RequestTab::Body {
            FormField::Body
        } else {
            FormField::Headers
        };
        if let Some(index) = visible.iter().position(|field| *field == target) {
            self.focused_field = index;
        }
        self.collections_focused = false;
        self.stages_focused = false;
    }

    /// Replace the method directly (tests, programmatic presets).
    pub fn set_method(&mut self, method: &str) {
        self.inputs[1].1 = Input::new(method.to_string());
        self.sync_request_state();
    }

    fn header_count(&self) -> usize {
        self.headers
            .rows
            .iter()
            .filter(|row| row.enabled && !row.key.value().trim().is_empty())
            .count()
    }

    /// Responsive sidebar visibility (user override wins over width).
    pub fn collections_open_effective(&self) -> bool {
        self.collections.open_effective(self.width)
    }

    /// Toggle the left sidebar and return to Setup focus.
    pub fn toggle_collections(&mut self) {
        self.collections.toggle_open(self.width);
        if self.collections_open_effective() {
            // At narrow widths the sidebar and the schedule drawer cannot
            // both fit without crushing the Request Spec: fold the drawer.
            if self.width < 110 {
                self.schedule_open_override = Some(false);
            }
        } else {
            self.collections_focused = false;
        }
    }

    /// Right schedule drawer visibility. Narrow terminals default to the
    /// one-line summary bar so the Request Spec keeps full width at 80x24;
    /// an explicit toggle still wins.
    pub fn schedule_open(&self) -> bool {
        self.schedule_open_override.unwrap_or(self.width >= 100)
    }

    /// Toggle the right drawer; hidden schedule fields lose focus.
    pub fn toggle_schedule(&mut self) {
        let open = self.schedule_open();
        self.schedule_open_override = Some(!open);
        if open {
            self.stages_focused = false;
            if is_schedule_field(self.focused_field_kind()) {
                let visible = visible_fields(&self.load_mode);
                if let Some(index) = visible
                    .iter()
                    .position(|field| *field == FormField::LoadMode)
                {
                    self.focused_field = index;
                }
            }
        }
    }

    /// A multi-stage profile is edited when the stage list has rows.
    pub fn stages_active(&self) -> bool {
        self.stages.is_active()
    }

    /// Fields reachable with Tab in the current layout, in visual order.
    pub fn navigable_fields(&self) -> Vec<FormField> {
        let mut fields = visible_fields(&self.load_mode);
        if !self.schedule_open() {
            fields.retain(|field| !is_schedule_field(*field));
        }
        if self.stages_active() {
            fields.retain(|field| {
                !matches!(
                    field,
                    FormField::Target
                        | FormField::Duration
                        | FormField::RampUp
                        | FormField::RampDown
                )
            });
        }
        fields
    }

    /// Which pane currently owns focus, for border accents and markers.
    pub fn active_pane(&self) -> FocusPane {
        if self.collections_focused && self.collections_open_effective() {
            FocusPane::Collections
        } else if self.stages_focused || is_schedule_field(self.focused_field_kind()) {
            FocusPane::Schedule
        } else {
            FocusPane::Spec
        }
    }

    fn sync_headers_mirror(&mut self) {
        self.inputs[2].1 = Input::new(self.headers.to_text());
    }

    /// Open the palette's cURL prompt.
    pub fn open_curl_prompt(&mut self) {
        self.curl_prompt = Some(Input::new(String::new()));
        self.collections_focused = false;
        self.stages_focused = false;
    }

    /// Open the Bruno import prompt, revealing the Collections sidebar first.
    pub fn open_bruno_import_prompt(&mut self) {
        if !self.collections_open_effective() {
            self.collections.open_override = Some(true);
            self.collections.refresh();
            // At narrow widths the sidebar and the schedule drawer cannot
            // both fit without crushing the Request Spec: fold the drawer.
            if self.width < 110 {
                self.schedule_open_override = Some(false);
            }
        }
        self.collections_focused = true;
        self.curl_prompt = None;
        self.stages_focused = false;
        self.collections.modal = None;
        self.collections.open_import_prompt();
    }

    /// True while an inline prompt or row edit owns Esc.
    pub fn inline_edit_open(&self) -> bool {
        self.collections.has_overlay()
            || self.headers.editing
            || self.headers.picker.is_some()
            || self.params.editing
            || self.vars.editing
            || self.stages.editing
    }

    /// True while a text input owns printable keys (so `?` stays literal inside
    /// URL/Body/header inputs, but opens Quick Guide on non-text Setup controls).
    pub fn text_field_focused(&self) -> bool {
        if self.curl_prompt.is_some() {
            return true;
        }
        if self.collections_focused {
            return self.collections.prompt.is_some();
        }
        if self.stages_focused {
            return self.stages.editing;
        }
        match self.focused_field_kind() {
            FormField::Method | FormField::LoadMode => false,
            FormField::Headers => match self.request_tab {
                RequestTab::Headers => self.headers.editing,
                RequestTab::Params => self.params.editing,
                RequestTab::Vars => self.vars.editing,
                RequestTab::Body => true,
            },
            FormField::Url
            | FormField::Body
            | FormField::Target
            | FormField::Duration
            | FormField::RampUp
            | FormField::RampDown
            | FormField::ThinkTime => true,
        }
    }

    /// Drain a `[▶ Run]` button click request for `App`.
    pub fn take_run_request(&mut self) -> bool {
        std::mem::take(&mut self.run_requested)
    }

    /// Drain a status message produced inside the view.
    pub fn take_toast(&mut self) -> Option<String> {
        self.toast.take()
    }

    /// Parse and apply a cURL command. Returns the toast text; on failure the
    /// reason names a rule or flag, never a value.
    fn import_curl(&mut self, text: &str) -> Result<String, String> {
        let request = parse_curl(text)?;
        self.inputs[0].1 = Input::new(request.url.clone());
        self.inputs[1].1 = Input::new(request.method.clone());
        self.headers.set_map(&request.headers);
        self.sync_headers_mirror();
        let body = request.body.clone().unwrap_or_default();
        self.inputs[3].1 = Input::new(body.clone());
        self.body_text = TextArea::new(text_lines(&body));
        // cURL semantics: an absent flag means the option is off.
        self.base_config.insecure = request.insecure;
        self.base_config.http2 = request.http2;
        self.validate();
        Ok(summarize(&request))
    }

    fn apply_collections_outcome(&mut self, outcome: CollectionsOutcome) {
        match outcome {
            CollectionsOutcome::None => {}
            CollectionsOutcome::Load(saved) => self.apply_collection(&saved),
            CollectionsOutcome::SaveRequest { id, folder } => {
                let (saved, header_error) = self.collection_from_form(&id, folder);
                if let Some(error) = header_error {
                    self.collections.notice = Some((error, true));
                } else {
                    self.collections.save(saved);
                }
            }
        }
    }

    fn handle_curl_prompt(&mut self, key: crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        match key.code {
            KeyCode::Enter => {
                let text = self
                    .curl_prompt
                    .as_ref()
                    .map(|input| input.value().to_string())
                    .unwrap_or_default();
                if text.trim().is_empty() {
                    self.curl_prompt = None;
                    return;
                }
                match self.import_curl(&text) {
                    Ok(summary) => {
                        self.curl_prompt = None;
                        self.toast = Some(summary);
                    }
                    Err(reason) => self.toast = Some(reason),
                }
            }
            _ => {
                if let Some(input) = self.curl_prompt.as_mut() {
                    input.handle_event(&crossterm::event::Event::Key(key));
                }
            }
        }
    }

    fn handle_stage_key(&mut self, key: crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        match key.code {
            KeyCode::Tab => {
                self.stages.editing = false;
                self.focus_next();
            }
            KeyCode::BackTab => {
                self.stages.editing = false;
                self.focus_prev();
            }
            _ => self.stages.handle_key(key),
        }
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

    fn paste_into_body(&mut self, text: &str) {
        self.resync_body_from_mirror_if_diverged();
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        self.body_text.insert_str(normalized);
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

        if let Err(errors) = self.headers.to_map() {
            self.errors.insert(FormField::Headers, errors.join("; "));
        }

        if self.stages_active() {
            match self.stages.to_stages() {
                Ok(stages) => {
                    if !stages.is_empty() && self.load_mode == "users" {
                        self.errors.insert(
                            FormField::Target,
                            "Stages are RPS-only; switch to RPS or clear them".to_string(),
                        );
                    }
                }
                Err(reason) => {
                    self.errors.insert(FormField::Target, reason);
                }
            }
        }
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
        // A pane that collapsed with the terminal can no longer hold focus.
        if !self.collections_open_effective() {
            self.collections_focused = false;
        }
        if !self.schedule_open() || !self.stages_active() {
            self.stages_focused = false;
        }
    }

    /// Index of the last field Tab can reach, in the full visible list.
    fn last_navigable_index(&self) -> usize {
        let visible = visible_fields(&self.load_mode);
        let navigable = self.navigable_fields();
        visible
            .iter()
            .rposition(|field| navigable.contains(field))
            .unwrap_or(0)
    }

    pub fn focus_next(&mut self) {
        if self.collections_focused {
            self.collections_focused = false;
            self.focused_field = 0;
            return;
        }
        if self.stages_focused {
            self.stages_focused = false;
            if self.collections_open_effective() {
                self.collections_focused = true;
            } else {
                self.focused_field = 0;
            }
            return;
        }
        let visible = visible_fields(&self.load_mode);
        if visible.is_empty() {
            if self.stages_active() {
                self.stages_focused = true;
            } else if self.collections_open_effective() {
                self.collections_focused = true;
            }
            return;
        }
        let navigable = self.navigable_fields();
        if navigable.is_empty() {
            if self.stages_active() {
                self.stages_focused = true;
            } else if self.collections_open_effective() {
                self.collections_focused = true;
            }
            return;
        }
        if self.focused_field >= visible.len() {
            self.focused_field = 0;
        }
        if let Some(index) = (self.focused_field + 1..visible.len())
            .find(|index| navigable.contains(&visible[*index]))
        {
            self.focused_field = index;
            return;
        }
        if self.stages_active() {
            self.stages_focused = true;
            return;
        }
        if self.collections_open_effective() {
            self.collections_focused = true;
            return;
        }
        if let Some(index) =
            (0..=self.focused_field).find(|index| navigable.contains(&visible[*index]))
        {
            self.focused_field = index;
        }
    }

    pub fn focus_prev(&mut self) {
        if self.collections_focused {
            self.collections_focused = false;
            if self.stages_active() {
                self.stages_focused = true;
            } else {
                self.focused_field = self.last_navigable_index();
            }
            return;
        }
        if self.stages_focused {
            self.stages_focused = false;
            self.focused_field = self.last_navigable_index();
            return;
        }
        let visible = visible_fields(&self.load_mode);
        if visible.is_empty() {
            if self.collections_open_effective() {
                self.collections_focused = true;
            }
            return;
        }
        let navigable = self.navigable_fields();
        if navigable.is_empty() {
            if self.collections_open_effective() {
                self.collections_focused = true;
            }
            return;
        }
        if self.focused_field >= visible.len() {
            self.focused_field = visible.len() - 1;
        }
        if let Some(index) = (0..self.focused_field)
            .rev()
            .find(|index| navigable.contains(&visible[*index]))
        {
            self.focused_field = index;
            return;
        }
        if self.collections_open_effective() {
            self.collections_focused = true;
            return;
        }
        if self.stages_active() {
            self.stages_focused = true;
            return;
        }
        if let Some(index) = (0..visible.len())
            .rev()
            .find(|index| navigable.contains(&visible[*index]))
        {
            self.focused_field = index;
        }
    }

    pub fn toggle_load_mode(&mut self) {
        let next = if self.load_mode == "rps" {
            "users"
        } else {
            "rps"
        };
        self.set_load_mode(next);
    }

    /// Set the load model directly (radio click, toggle).
    pub fn set_load_mode(&mut self, mode: &str) {
        self.load_mode = mode.to_string();
        self.inputs[4].1 = Input::new(self.load_mode.clone());
        let visible_len = visible_fields(&self.load_mode).len();
        if self.focused_field >= visible_len {
            self.focused_field = visible_len.saturating_sub(1);
        }
    }

    /// The field that currently owns input. Indexes the full visible list so
    /// direct index assignments stay stable when panes collapse; Tab is what
    /// skips fields the layout hides.
    pub fn focused_field_kind(&self) -> FormField {
        let fields = visible_fields(&self.load_mode);
        if fields.is_empty() {
            return FormField::Url;
        }
        let index = self.focused_field.min(fields.len() - 1);
        fields[index]
    }

    /// Space toggles the load mode only when the Load Mode field is focused.
    pub fn space_toggles(&self) -> bool {
        !self.collections_focused
            && !self.stages_focused
            && self.focused_field_kind() == FormField::LoadMode
    }

    /// Handle a key event for the currently focused input field.
    pub fn handle_input(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};

        if self.curl_prompt.is_some() {
            self.handle_curl_prompt(key);
            return false;
        }

        if self.collections_focused {
            if self.collections.prompt.is_none()
                && matches!(key.code, KeyCode::Tab | KeyCode::BackTab)
            {
                if key.code == KeyCode::Tab {
                    self.focus_next();
                } else {
                    self.focus_prev();
                }
                return false;
            }
            let outcome = self.collections.handle_key(key);
            self.apply_collections_outcome(outcome);
            return false;
        }

        if self.stages_focused {
            self.handle_stage_key(key);
            return false;
        }

        self.sync_request_state();

        // The Request tab strip owns the keyboard until an editor is entered:
        // Left/Right/Tab cycle, Enter/Down dive in, Up leaves the field.
        if self.tab_strip_focused() {
            let printable = matches!(key.code, KeyCode::Char(_))
                && !key.modifiers.contains(KeyModifiers::CONTROL);
            match key.code {
                KeyCode::Left => {
                    self.cycle_request_tab(false);
                    return false;
                }
                KeyCode::Right | KeyCode::Tab => {
                    self.cycle_request_tab(true);
                    return false;
                }
                KeyCode::BackTab => {
                    self.cycle_request_tab(false);
                    return false;
                }
                KeyCode::Enter | KeyCode::Down => {
                    self.activate_request_tab();
                    return false;
                }
                KeyCode::Up => {
                    self.focus_prev();
                    return false;
                }
                _ if printable => {
                    // Typing jumps straight into the active tab's editor.
                    self.activate_request_tab();
                    self.sync_request_state();
                }
                _ => return false,
            }
        }

        if self.focused_field_kind() == FormField::Headers {
            match self.request_tab {
                RequestTab::Headers => match self.headers.handle_key(key) {
                    HeaderOutcome::Handled => {
                        self.sync_headers_mirror();
                        self.validate();
                        return false;
                    }
                    HeaderOutcome::FallThrough => {
                        self.sync_headers_mirror();
                    }
                },
                RequestTab::Params => match self.params.handle_key(key) {
                    KvOutcome::Handled => return false,
                    KvOutcome::FallThrough => {}
                },
                RequestTab::Vars => match self.vars.handle_key(key) {
                    KvOutcome::Handled => return false,
                    KvOutcome::FallThrough => {}
                },
                RequestTab::Body => {}
            }
        }

        let fields = visible_fields(&self.load_mode);
        if fields.is_empty() {
            if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
                if key.code == KeyCode::Tab {
                    self.focus_next();
                } else {
                    self.focus_prev();
                }
            }
            return false;
        }
        if self.focused_field >= fields.len() {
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
                if fields[self.focused_field] == FormField::Body {
                    self.edit_body(key);
                } else if self.focused_field < fields.len() - 1 {
                    self.focus_next();
                }
                return false;
            }
            (_, KeyCode::Char(' ')) if fields[self.focused_field] == FormField::LoadMode => {
                self.toggle_load_mode();
                return false;
            }
            _ => {}
        }

        if fields[self.focused_field] == FormField::Body {
            self.edit_body(key);
            return false;
        }

        let global_idx = fields[self.focused_field] as usize;
        let event = crossterm::event::Event::Key(key);
        let input = &mut self.inputs[global_idx].1;
        input.handle_event(&event);
        self.validate();
        false
    }

    /// Insert pasted text into the focused field as data, never as keys.
    ///
    /// A pasted cURL command (outside Body) imports directly. Returns a
    /// status line for the toast, if any.
    ///
    /// Replaying a paste as key events would make every newline an Enter
    /// (jump to the next field) and every tab a Tab. Line breaks in a
    /// single-line field fold to spaces, and focus never moves.
    pub fn handle_paste(&mut self, text: &str) -> Option<String> {
        if let Some(input) = self.curl_prompt.as_mut() {
            for ch in text.chars() {
                let ch = match ch {
                    '\n' | '\r' | '\t' => ' ',
                    other => other,
                };
                if !ch.is_control() {
                    input.handle(InputRequest::InsertChar(ch));
                }
            }
            return None;
        }

        let fields = visible_fields(&self.load_mode);
        if !self.collections_focused
            && !self.stages_focused
            && !fields.is_empty()
            && fields[self.focused_field.min(fields.len() - 1)] == FormField::Body
        {
            self.paste_into_body(text);
            return None;
        }

        if is_curl_command(text) {
            return Some(match self.import_curl(text) {
                Ok(summary) => summary,
                Err(reason) => reason,
            });
        }

        if self.collections_focused || self.stages_focused || fields.is_empty() {
            return None;
        }

        let field = fields[self.focused_field.min(fields.len() - 1)];
        if field == FormField::Headers {
            self.sync_request_state();
            match self.request_tab {
                RequestTab::Headers => {
                    self.headers.insert_text(text);
                    self.sync_headers_mirror();
                }
                RequestTab::Params => self.params.insert_text(text),
                RequestTab::Vars => self.vars.insert_text(text),
                RequestTab::Body => self.paste_into_body(text),
            }
            self.validate();
            return None;
        }
        let global_idx = field as usize;
        for ch in text.chars() {
            let ch = match ch {
                '\n' | '\r' | '\t' => ' ',
                other => other,
            };
            if ch.is_control() {
                continue;
            }
            self.inputs[global_idx]
                .1
                .handle(InputRequest::InsertChar(ch));
        }
        self.validate();
        None
    }

    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        use crossterm::event::{MouseButton, MouseEventKind};
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }

        // The cURL prompt's [x] cancel chip.
        if self.curl_prompt.is_some()
            && rect_contains(self.curl_cancel_rect, mouse.column, mouse.row)
        {
            self.curl_prompt = None;
            return;
        }

        // Toolbar chips toggle the sidebar and the schedule drawer.
        for (hit, rect) in self.toolbar_rects.clone() {
            if rect_contains(rect, mouse.column, mouse.row) {
                match hit {
                    ToolbarHit::Collections => self.toggle_collections(),
                    ToolbarHit::Schedule => self.toggle_schedule(),
                    ToolbarHit::Run => self.run_requested = true,
                }
                return;
            }
        }

        // LOAD MODEL radios toggle the mode immediately.
        for (mode, rect) in self.radio_rects.clone() {
            if rect_contains(rect, mouse.column, mouse.row) {
                self.set_load_mode(mode);
                self.collections_focused = false;
                self.stages_focused = false;
                return;
            }
        }

        // Collections sidebar rows, chips, and prompt.
        if self.collections_open_effective() {
            let outcome = self.collections.handle_mouse(mouse);
            if !matches!(outcome, CollectionsOutcome::None) {
                self.collections_focused = true;
                self.apply_collections_outcome(outcome);
                return;
            }
            if rect_contains(self.collections.area, mouse.column, mouse.row) {
                self.collections_focused = true;
                return;
            }
        }

        // Request sub-tabs.
        for (tab, rect) in self.tab_rects.clone() {
            if rect_contains(rect, mouse.column, mouse.row) {
                self.select_request_tab(tab);
                return;
            }
        }

        // Rows, checkbox, and chips of the active Request editor.
        let editor_hit = match self.request_tab {
            RequestTab::Headers => self.headers.handle_mouse(mouse),
            RequestTab::Params => self.params.handle_mouse(mouse),
            RequestTab::Vars => self.vars.handle_mouse(mouse),
            RequestTab::Body => false,
        };
        if editor_hit {
            self.collections_focused = false;
            self.stages_focused = false;
            self.sync_headers_mirror();
            self.validate();
            return;
        }

        // Stage rows and add/clear chips.
        if self.stages.handle_mouse(mouse) {
            self.stages_focused = true;
            self.collections_focused = false;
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
                self.collections_focused = false;
                self.stages_focused = false;
                self.sync_request_state();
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
        let fields = visible_fields(&self.load_mode);
        for (field, rect) in &self.field_rects {
            let inside = mouse.column >= rect.x
                && mouse.column < rect.x.saturating_add(rect.width)
                && mouse.row >= rect.y
                && mouse.row < rect.y.saturating_add(rect.height);
            if inside {
                if let Some(index) = fields.iter().position(|candidate| candidate == field) {
                    self.focused_field = index;
                    self.collections_focused = false;
                    self.stages_focused = false;
                }
                return;
            }
        }
    }

    /// Resolve the form into a `Config`, or report every bad field.
    pub fn get_config(&self) -> Result<Config, ConfigError> {
        // Query parameters append to the URL; variables then substitute in
        // URL, headers, and body. Unknown `{{ helper() }}` tokens stay intact.
        let vars = self.vars.pairs();
        let url = substitute_vars(
            &append_query(self.inputs[0].1.value(), &self.params.pairs()),
            &vars,
        );
        let method = self.inputs[1].1.value().to_string();
        let headers_raw = self.inputs[2].1.value();
        let body_raw = substitute_vars(self.inputs[3].1.value(), &vars);
        let body = (!body_raw.is_empty()).then_some(body_raw);
        let target_raw = self.inputs[5].1.value();
        let duration_raw = self.inputs[6].1.value();
        let ramp_up_raw = self.inputs[7].1.value();
        let ramp_down_raw = self.inputs[8].1.value();
        let think_time_raw = self.inputs[9].1.value();

        let mut errors: Vec<String> = self.errors.values().cloned().collect();
        // The structured rows are authoritative; a directly edited mirror
        // input (tests, legacy callers) still parses as text.
        let headers = if headers_raw != self.headers.to_text() {
            match parse_headers(headers_raw) {
                Ok(headers) => headers,
                Err(mut reasons) => {
                    errors.append(&mut reasons);
                    IndexMap::new()
                }
            }
        } else {
            match self.headers.to_map() {
                Ok(headers) => headers,
                Err(mut reasons) => {
                    errors.append(&mut reasons);
                    IndexMap::new()
                }
            }
        };
        let headers: IndexMap<String, String> = headers
            .into_iter()
            .map(|(name, value)| {
                (
                    substitute_vars(&name, &vars),
                    substitute_vars(&value, &vars),
                )
            })
            .collect();
        let stages = if self.stages_active() {
            match self.stages.to_stages() {
                Ok(stages) => stages,
                Err(reason) => {
                    errors.push(reason);
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        if !stages.is_empty() && self.load_mode == "users" {
            errors.push("stages are supported only in open-loop (RPS) mode".to_string());
        }
        // With a multi-stage profile the simple ramp fields are hidden, so
        // their text can never block a start: unparsable text falls back to
        // the launch values instead of reporting an invisible error.
        let multi_stage = self.stages_active();
        let target_fallback = if self.load_mode == "users" {
            self.base_config.num_users
        } else {
            self.base_config.target_rps
        };
        let target = if multi_stage {
            target_raw.parse().unwrap_or(target_fallback)
        } else {
            match parse_field("Target", target_raw, &mut errors) {
                Some(value) => value,
                None => return Err(ConfigError::Invalid(errors)),
            }
        };
        let duration = if multi_stage {
            duration_raw
                .parse()
                .unwrap_or(self.base_config.steady_dur_secs)
        } else {
            match parse_field("Duration", duration_raw, &mut errors) {
                Some(value) => value,
                None => return Err(ConfigError::Invalid(errors)),
            }
        };
        let ramp_up = if multi_stage {
            ramp_up_raw.parse().unwrap_or(self.base_config.ramp_up_secs)
        } else {
            match parse_field("Ramp Up", ramp_up_raw, &mut errors) {
                Some(value) => value,
                None => return Err(ConfigError::Invalid(errors)),
            }
        };
        let ramp_down = if multi_stage {
            ramp_down_raw
                .parse()
                .unwrap_or(self.base_config.ramp_down_secs)
        } else {
            match parse_field("Ramp Down", ramp_down_raw, &mut errors) {
                Some(value) => value,
                None => return Err(ConfigError::Invalid(errors)),
            }
        };
        let think_time = if multi_stage {
            think_time_raw
                .parse()
                .unwrap_or(self.base_config.think_time_ms)
        } else {
            match parse_field("Think Time", think_time_raw, &mut errors) {
                Some(value) => value,
                None => return Err(ConfigError::Invalid(errors)),
            }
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
        cfg.stages = stages;
        Ok(cfg)
    }

    /// Body tab: full-height textarea plus multi-line empty-state tips.
    fn render_body_editor(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        focused: bool,
    ) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        self.body_text
            .set_block(Block::default().style(Style::default().bg(theme.highlight).fg(theme.text)));
        frame.render_widget(&self.body_text, area);
        let empty = self.body_text.lines().len() == 1 && self.body_text.lines()[0].is_empty();
        if empty && area.width > 4 {
            let method = self.inputs[1].1.value().to_ascii_uppercase();
            let tips: Vec<&str> = if matches!(method.as_str(), "GET" | "HEAD" | "DELETE") {
                vec!["Note: GET requests normally omit a body — use Params tab for query strings."]
            } else {
                vec![
                    "POST/PUT/PATCH JSON body (or @path/to/file.json)",
                    "Examples:",
                    r#"  {"id": "{{ uuid() }}", "n": {{ random_int(1, 100) }}}"#,
                    r#"  {"env": "{{ random_choice(\"prod\", \"staging\") }}"}"#,
                ]
            };
            for (offset, tip) in tips.iter().take(area.height as usize).enumerate() {
                let shown: String = tip.chars().take(area.width as usize).collect();
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        shown,
                        Style::default().fg(theme.subtle).bg(theme.highlight),
                    )))
                    .style(Style::default().bg(theme.highlight)),
                    Rect {
                        x: area.x,
                        y: area.y + offset as u16,
                        width: area.width,
                        height: 1,
                    },
                );
            }
        }
        if focused {
            let (cursor_row, cursor_col) = self.body_text.cursor();
            let row = (cursor_row as u16).min(area.height.saturating_sub(1));
            let col_off = (cursor_col as u16).min(area.width.saturating_sub(1));
            frame.set_cursor_position((area.x + col_off, area.y + row));
        }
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
            self.toolbar_rects.clear();
            self.radio_rects.clear();
            self.tab_rects.clear();
            self.headers.hits.clear();
            self.params.hits.clear();
            self.vars.hits.clear();
            self.collections.hits.clear();
            self.stages.hits.clear();
            self.curl_cancel_rect = Rect::default();
            let inner = render_surface_panel(
                frame,
                area,
                Span::styled(" Setup ", theme.title_style().bg(theme.bg)),
                ratatui::layout::Alignment::Left,
                Style::default().fg(theme.border),
                ratatui::widgets::Padding::horizontal(1),
                theme,
            );
            frame.render_widget(
                Paragraph::new("Terminal too small - resize to at least 70x16")
                    .style(Style::default().fg(theme.text).bg(theme.surface)),
                inner,
            );
            return;
        }

        self.width = area.width;
        self.height = area.height;
        let spacious = area.height >= 22;
        let info_h = if spacious { 4 } else { 3 };
        let prompt_h = u16::from(self.curl_prompt.is_some());
        let rows = vertical_chunks(
            area,
            vec![
                Constraint::Length(1),
                Constraint::Length(prompt_h),
                // Breathing room between the toolbar chips and the pane titles.
                Constraint::Length(1),
                Constraint::Min(10),
                Constraint::Length(info_h),
            ],
        );
        self.render_toolbar(frame, rows[0], theme);
        if self.curl_prompt.is_some() {
            self.render_curl_prompt(frame, rows[1], theme);
        }
        let main_area = rows[3];

        self.field_rects.clear();
        self.preset_rects.clear();
        self.method_rects.clear();
        self.radio_rects.clear();
        self.tab_rects.clear();
        self.headers.hits.clear();
        self.params.hits.clear();
        self.vars.hits.clear();
        self.stages.hits.clear();
        self.sync_request_state();

        let coll_open = self.collections_open_effective();
        if coll_open {
            self.collections.refresh_if_needed();
        }
        let sched_open = self.schedule_open();
        let coll_w = if area.width >= 130 { 26 } else { 22 };
        let sched_w = if area.width >= 170 {
            52
        } else if area.width >= 120 {
            46
        } else {
            40
        };
        let mut constraints = Vec::new();
        if coll_open {
            constraints.push(Constraint::Length(coll_w));
        }
        constraints.push(Constraint::Min(30));
        if sched_open {
            constraints.push(Constraint::Length(sched_w));
        }
        let cols = horizontal_chunks(main_area, constraints);
        let mut col = 0;
        if coll_open {
            self.collections
                .render(frame, cols[col], theme, self.collections_focused);
            col += 1;
        }
        let mid = cols[col];
        col += 1;
        let sched_area = if sched_open {
            let rect = cols[col];
            Some(rect)
        } else {
            None
        };

        let panel_pad = if spacious {
            ratatui::widgets::Padding::new(2, 2, 1, 1)
        } else {
            ratatui::widgets::Padding::horizontal(1)
        };
        let field_gap: u16 = if spacious { 1 } else { 0 };

        let active = self.active_pane();
        let spec_focused = active == FocusPane::Spec;
        let surface_style = Style::default().bg(theme.surface).fg(theme.text);
        let focused_kind = self.focused_field_kind();

        // ── Request (full mid height; Load Model sits in top inline Run strip) ──
        let req_inner = render_surface_panel(
            frame,
            mid,
            Span::styled(
                if spec_focused {
                    "▶ REQUEST "
                } else {
                    " REQUEST "
                },
                theme.title_style().bg(theme.bg),
            ),
            ratatui::layout::Alignment::Left,
            if spec_focused {
                theme.focused_border_style()
            } else {
                theme.border_style()
            },
            panel_pad,
            theme,
        );
        if req_inner.height > 0 && req_inner.width > 0 {
            let mut cur_y = req_inner.y;

            // Top inline Run strip: RPS/VUs radios + Target + Duration (s) + [▶ Run]
            let lm_focused = !self.collections_focused
                && !self.stages_focused
                && focused_kind == FormField::LoadMode;
            let is_rps = self.load_mode == "rps";
            let rps_label = if is_rps { "(*) RPS" } else { "( ) RPS" };
            let vu_label = if is_rps { "( ) VUs" } else { "(*) VUs" };
            let run_label = "[▶ Run]";
            let target_lbl = if is_rps { "RPS:" } else { "VUs:" };

            let strip_rect = Rect {
                x: req_inner.x,
                y: cur_y,
                width: req_inner.width,
                height: 1,
            };
            let mut sx = strip_rect.x;
            let max_x = strip_rect.x + strip_rect.width;
            let mut strip_spans: Vec<Span> = Vec::new();
            let marker = if lm_focused { "> " } else { "  " };
            strip_spans.push(Span::styled(marker, Style::default().fg(theme.primary)));
            sx = sx.saturating_add(2);

            let radio_style = |selected: bool| {
                if selected {
                    Style::default()
                        .fg(theme.secondary)
                        .bg(theme.surface)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.subtle).bg(theme.surface)
                }
            };
            let rps_w = rps_label.chars().count() as u16;
            if sx + rps_w <= max_x {
                strip_spans.push(Span::styled(rps_label, radio_style(is_rps)));
                self.radio_rects.push((
                    "rps",
                    Rect {
                        x: sx,
                        y: cur_y,
                        width: rps_w,
                        height: 1,
                    },
                ));
                sx += rps_w;
                if sx < max_x {
                    strip_spans.push(Span::raw(" "));
                    sx += 1;
                }
            }
            let vu_w = vu_label.chars().count() as u16;
            if sx + vu_w <= max_x {
                strip_spans.push(Span::styled(vu_label, radio_style(!is_rps)));
                self.radio_rects.push((
                    "users",
                    Rect {
                        x: sx,
                        y: cur_y,
                        width: vu_w,
                        height: 1,
                    },
                ));
                sx += vu_w;
                if sx < max_x {
                    strip_spans.push(Span::raw(" "));
                    sx += 1;
                }
            }
            self.field_rects.push((
                FormField::LoadMode,
                Rect {
                    x: strip_rect.x,
                    y: cur_y,
                    width: sx.saturating_sub(strip_rect.x),
                    height: 1,
                },
            ));

            let run_w = run_label.chars().count() as u16;
            let run_x = max_x.saturating_sub(run_w);

            let target_full = format!(" {target_lbl} {} ", self.inputs[5].1.value());
            let dur_full = format!(" Duration (s): {} ", self.inputs[6].1.value());
            let target_full_w = target_full.chars().count() as u16;
            let dur_full_w = dur_full.chars().count() as u16;
            // Narrow panes fall back to compact labels instead of dropping the
            // Duration control off the strip.
            let compact = sx
                .saturating_add(target_full_w)
                .saturating_add(1)
                .saturating_add(dur_full_w)
                > run_x;
            let target_txt = if compact {
                format!("{target_lbl}{} ", self.inputs[5].1.value())
            } else {
                target_full
            };
            let dur_txt = if compact {
                format!("Dur {}s ", self.inputs[6].1.value())
            } else {
                dur_full
            };

            let target_w = target_txt.chars().count() as u16;
            if sx + target_w <= run_x {
                let target_style = if focused_kind == FormField::Target {
                    theme.focused_field_style()
                } else {
                    Style::default().fg(theme.text).bg(theme.highlight)
                };
                strip_spans.push(Span::styled(target_txt, target_style));
                self.field_rects.push((
                    FormField::Target,
                    Rect {
                        x: sx,
                        y: cur_y,
                        width: target_w,
                        height: 1,
                    },
                ));
                sx += target_w;
                if sx < run_x {
                    strip_spans.push(Span::raw(" "));
                    sx += 1;
                }
            }
            let dur_w = dur_txt.chars().count() as u16;
            if sx + dur_w <= run_x {
                let dur_style = if focused_kind == FormField::Duration {
                    theme.focused_field_style()
                } else {
                    Style::default().fg(theme.text).bg(theme.highlight)
                };
                strip_spans.push(Span::styled(dur_txt, dur_style));
                self.field_rects.push((
                    FormField::Duration,
                    Rect {
                        x: sx,
                        y: cur_y,
                        width: dur_w,
                        height: 1,
                    },
                ));
                sx += dur_w;
            }
            let gap = run_x.saturating_sub(sx);
            if gap > 0 {
                strip_spans.push(Span::raw(" ".repeat(gap as usize)));
            }
            if run_w <= strip_rect.width {
                strip_spans.push(Span::styled(run_label, theme.tab_active_style()));
                self.toolbar_rects.push((
                    ToolbarHit::Run,
                    Rect {
                        x: run_x,
                        y: cur_y,
                        width: run_w,
                        height: 1,
                    },
                ));
            }
            frame.render_widget(
                Paragraph::new(Line::from(strip_spans)).style(surface_style),
                strip_rect,
            );
            cur_y += 1 + field_gap;

            // URL row (full inner width)
            let url_focused = focused_kind == FormField::Url && !self.collections_focused;
            let url_err = self.errors.contains_key(&FormField::Url);
            let url_prefix = 11usize;
            let url_field_w = (req_inner.width as usize).saturating_sub(url_prefix);
            let (url_txt, url_cursor, url_scroll) = self.clipped_value(FormField::Url, url_field_w);
            let url_pad_w = url_field_w.saturating_sub(2).max(1);
            let url_empty = self.inputs[0].1.value().is_empty();
            let url_shown: String = if url_empty {
                "https://api.example.com/..."
                    .chars()
                    .take(url_pad_w)
                    .collect()
            } else {
                url_txt
            };
            let url_val_style = if url_focused {
                if url_err {
                    theme.invalid_badge_style()
                } else {
                    theme.focused_field_style()
                }
            } else if url_empty {
                Style::default().fg(theme.subtle).bg(theme.surface)
            } else if url_err {
                theme.error_style()
            } else {
                Style::default().fg(theme.text).bg(theme.surface)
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
                    Span::styled(format!(" {url_shown:<url_pad_w$} "), url_val_style),
                ]))
                .style(surface_style),
                url_rect,
            );
            self.field_rects.push((FormField::Url, url_rect));
            if url_focused {
                let col_off = url_cursor.saturating_sub(url_scroll) as u16;
                let max_col = url_rect.width.saturating_sub(13);
                frame.set_cursor_position((url_rect.x + 12 + col_off.min(max_col), url_rect.y));
            }
            cur_y += 1 + field_gap;

            // Method pill selector row
            let method_focused = focused_kind == FormField::Method && !self.collections_focused;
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

            // Request sub-tab strip: [Params] [Headers (N)] [Body] [Vars (N)]
            let strip_focused = self.tab_strip_focused();
            let mut tab_spans = vec![Span::styled(
                if strip_focused { "> " } else { "  " },
                Style::default().fg(theme.primary),
            )];
            let mut tx = req_inner.x + 2;
            let tabs = [
                (RequestTab::Params, "[Params]".to_string()),
                (
                    RequestTab::Headers,
                    format!("[Headers ({})]", self.header_count()),
                ),
                (RequestTab::Body, "[Body]".to_string()),
                (
                    RequestTab::Vars,
                    format!("[Vars ({})]", self.vars.effective_count()),
                ),
            ];
            for (index, (tab, label)) in tabs.into_iter().enumerate() {
                if index > 0 && tx < req_inner.x + req_inner.width {
                    tab_spans.push(Span::raw(" "));
                    tx += 1;
                }
                let width = label.chars().count() as u16;
                if tx + width > req_inner.x + req_inner.width {
                    break;
                }
                let style = if tab == self.request_tab {
                    theme.tab_active_style()
                } else {
                    theme.tab_inactive_style()
                };
                tab_spans.push(Span::styled(label, style));
                self.tab_rects.push((
                    tab,
                    Rect {
                        x: tx,
                        y: cur_y,
                        width,
                        height: 1,
                    },
                ));
                tx += width;
            }
            frame.render_widget(
                Paragraph::new(Line::from(tab_spans)).style(surface_style),
                Rect {
                    x: req_inner.x,
                    y: cur_y,
                    width: req_inner.width,
                    height: 1,
                },
            );
            cur_y += 1 + field_gap;

            // The active tab owns the whole remaining height: no stacked,
            // half-height Headers + Body split.
            let content = Rect {
                x: req_inner.x,
                y: cur_y,
                width: req_inner.width,
                height: (req_inner.y + req_inner.height).saturating_sub(cur_y),
            };
            let editor_focused = focused_kind == FormField::Headers
                && !self.collections_focused
                && !self.stages_focused;
            match self.request_tab {
                RequestTab::Headers => {
                    self.headers.render(frame, content, theme, editor_focused);
                    self.field_rects.push((FormField::Headers, content));
                }
                RequestTab::Params => {
                    self.params.render(frame, content, theme, editor_focused);
                    self.field_rects.push((FormField::Headers, content));
                }
                RequestTab::Vars => {
                    self.vars.render(frame, content, theme, editor_focused);
                    self.field_rects.push((FormField::Headers, content));
                }
                RequestTab::Body => {
                    let body_focused = focused_kind == FormField::Body
                        && !self.collections_focused
                        && !self.stages_focused;
                    self.render_body_editor(frame, content, theme, body_focused);
                    self.field_rects.push((FormField::Body, content));
                }
            }
        }

        // ── Right drawer: Traffic Schedule ──
        if let Some(rect) = sched_area {
            self.render_schedule(frame, rect, theme, spacious, panel_pad);
        }

        // ── Bottom full-width INFO / VALIDATION bar ──
        let (focus_label, focus_hint) = if self.collections_focused {
            (
                "Collections",
                "Space fold · Enter load · s save · n new · d delete · r rename",
            )
        } else if self.stages_focused {
            (
                "Stages",
                "Up/Down row · Left/Right cell · Enter edit · a add · d delete · c clear",
            )
        } else if focused_kind == FormField::Headers {
            (
                "Headers",
                "Up/Down row · Space toggle · Enter edit · a add · d del · p preset",
            )
        } else {
            (focused_kind.label(&self.load_mode), focused_kind.hint())
        };
        let err = if self.collections_focused || self.stages_focused {
            None
        } else {
            self.errors.get(&focused_kind)
        };
        let target_val: u32 = self.inputs[5].1.value().parse().unwrap_or(0);
        let steady: u64 = self.inputs[6].1.value().parse().unwrap_or(0);
        let ramp_up: u64 = self.inputs[7].1.value().parse().unwrap_or(0);
        let ramp_down: u64 = self.inputs[8].1.value().parse().unwrap_or(0);
        // Borders (2) plus the block's horizontal padding (2 + 2).
        let info_width = area.width.saturating_sub(6) as usize;

        let (title, border_style, status_lines) = if let Some(err_msg) = err {
            let mut lines = vec![Line::from(Span::styled(
                clip_words(err_msg, info_width),
                theme.error_style(),
            ))];
            if spacious {
                lines.push(Line::from(Span::styled(
                    clip_words(focus_hint, info_width),
                    theme.subtle_style(),
                )));
            }
            (
                format!(" ERROR: {focus_label} "),
                theme.error_style(),
                lines,
            )
        } else if !self.errors.is_empty() {
            let first = self.errors.values().next().cloned().unwrap_or_default();
            let mut lines = vec![Line::from(Span::styled(
                clip_words(&first, info_width),
                theme.error_style(),
            ))];
            if spacious {
                lines.push(Line::from(Span::styled(
                    clip_words(focus_hint, info_width),
                    theme.subtle_style(),
                )));
            }
            (" VALIDATION ERROR ".to_string(), theme.error_style(), lines)
        } else {
            let est =
                estimate_requests_text(&self.load_mode, target_val, ramp_up, steady, ramp_down);
            let lines = if spacious {
                vec![
                    Line::from(Span::styled(
                        clip_words(&est, info_width),
                        Style::default().fg(theme.success),
                    )),
                    Line::from(Span::styled(
                        clip_words(focus_hint, info_width),
                        theme.subtle_style(),
                    )),
                ]
            } else {
                let est_len = est.chars().count();
                let hint_room = info_width.saturating_sub(est_len + 5);
                vec![Line::from(vec![
                    Span::styled(est, Style::default().fg(theme.success)),
                    Span::raw("  |  "),
                    Span::styled(clip_words(focus_hint, hint_room), theme.subtle_style()),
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
        let info_inner = render_surface_panel(
            frame,
            rows[4],
            Span::styled(title, info_title_style.bg(theme.bg)),
            ratatui::layout::Alignment::Left,
            border_style,
            ratatui::widgets::Padding::new(2, 2, 0, 0),
            theme,
        );
        frame.render_widget(
            Paragraph::new(status_lines).style(surface_style),
            info_inner,
        );
    }

    /// One-row Setup toolbar: [Collections] toggle, schedule summary, and
    /// the [Schedule] drawer toggle at the right edge.
    fn render_toolbar(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        self.toolbar_rects.clear();
        let surface = Style::default().bg(theme.bg).fg(theme.text);
        let mut spans: Vec<Span> = Vec::new();

        let coll_open = self.collections_open_effective();
        let coll_label = "[Collections]";
        let coll_w = coll_label.chars().count() as u16;
        spans.push(Span::styled(
            coll_label,
            if coll_open {
                theme.tab_active_style()
            } else {
                theme.tab_inactive_style()
            },
        ));
        self.toolbar_rects.push((
            ToolbarHit::Collections,
            Rect {
                x: area.x,
                y: area.y,
                width: coll_w,
                height: 1,
            },
        ));
        spans.push(Span::raw(" "));

        let sched_open = self.schedule_open();
        // Open: the arrow points right (the drawer collapses to the right).
        // Collapsed: the summary bar offers the edit affordance.
        let sched_label = if sched_open {
            "[Profile ▸]"
        } else {
            "[Edit Profile ▸]"
        };
        let sched_w = sched_label.chars().count() as u16;
        let right_x = area.x + area.width.saturating_sub(sched_w);
        if !sched_open {
            let used_so_far: usize = spans.iter().map(|span| span.content.chars().count()).sum();
            let room = (right_x as usize).saturating_sub(area.x as usize + used_so_far + 1);
            let summary = self.schedule_summary();
            let shown: String = summary.chars().take(room).collect();
            spans.push(Span::styled(shown, theme.subtle_style()));
        }
        let used: usize = spans.iter().map(|span| span.content.chars().count()).sum();
        let pad = (area.width as usize).saturating_sub(used + sched_w as usize);
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(
            sched_label,
            if sched_open {
                theme.tab_active_style()
            } else {
                theme.tab_inactive_style()
            },
        ));
        self.toolbar_rects.push((
            ToolbarHit::Schedule,
            Rect {
                x: right_x,
                y: area.y,
                width: sched_w,
                height: 1,
            },
        ));
        frame.render_widget(Paragraph::new(Line::from(spans)).style(surface), area);
    }

    /// One-line schedule summary shown while the drawer is collapsed.
    fn schedule_summary(&self) -> String {
        if self.stages_active() {
            let count = self.stages.rows.len();
            let noun = if count == 1 { "stage" } else { "stages" };
            return format!("Multi-stage: {count} {noun}");
        }
        if self.load_mode == "users" {
            format!(
                "VUs: {} · {}s · ↑{} ↓{} · think {}ms",
                self.inputs[5].1.value(),
                self.inputs[6].1.value(),
                self.inputs[7].1.value(),
                self.inputs[8].1.value(),
                self.inputs[9].1.value()
            )
        } else {
            format!(
                "RPS: {} · {}s/{}s/{}s",
                self.inputs[5].1.value(),
                self.inputs[7].1.value(),
                self.inputs[6].1.value(),
                self.inputs[8].1.value()
            )
        }
    }

    /// The palette-opened cURL prompt row.
    fn render_curl_prompt(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        self.curl_cancel_rect = Rect::default();
        let surface = Style::default().bg(theme.highlight).fg(theme.text);
        let input = self
            .curl_prompt
            .as_ref()
            .map(|input| input.value().to_string())
            .unwrap_or_default();
        let prefix = " paste a command, Enter imports ";
        let avail = (area.width as usize).saturating_sub(6 + prefix.len() + 5);
        let shown: String = input.chars().take(avail).collect();
        let cancel = "[x]";
        let mut spans = vec![
            Span::styled(
                " cURL ",
                Style::default()
                    .fg(theme.on_accent)
                    .bg(theme.secondary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(prefix, theme.subtle_style()),
            Span::styled(format!(" {shown} "), theme.focused_field_style()),
        ];
        let used: usize = spans.iter().map(|span| span.content.chars().count()).sum();
        let pad = (area.width as usize).saturating_sub(used + cancel.len());
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(
            cancel,
            Style::default()
                .fg(theme.error)
                .bg(theme.highlight)
                .add_modifier(Modifier::BOLD),
        ));
        self.curl_cancel_rect = Rect {
            x: area.x + area.width.saturating_sub(3),
            y: area.y,
            width: 3,
            height: 1,
        };
        frame.render_widget(Paragraph::new(Line::from(spans)).style(surface), area);
        let cursor = self
            .curl_prompt
            .as_ref()
            .map(|input| input.visual_cursor())
            .unwrap_or(0)
            .min(avail);
        let x = area.x + 6 + prefix.len() as u16 + 1 + cursor as u16;
        frame.set_cursor_position((x.min(area.x + area.width.saturating_sub(4)), area.y));
    }

    /// Right Traffic Schedule drawer: presets or the stage editor, fields,
    /// and the ASCII traffic profile.
    fn render_schedule(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        spacious: bool,
        panel_pad: ratatui::widgets::Padding,
    ) {
        let focused = self.active_pane() == FocusPane::Schedule;
        let inner = render_surface_panel(
            frame,
            area,
            Span::styled(
                if focused {
                    "▶ LOAD PROFILE "
                } else {
                    " LOAD PROFILE "
                },
                theme.title_style().bg(theme.bg),
            ),
            ratatui::layout::Alignment::Left,
            if focused {
                theme.focused_border_style()
            } else {
                theme.border_style()
            },
            panel_pad,
            theme,
        );
        if inner.height == 0 || inner.width == 0 {
            return;
        }

        let surface = Style::default().bg(theme.surface).fg(theme.text);
        let is_rps = self.load_mode == "rps";
        let stages_active = self.stages_active();
        let mut y = inner.y;
        let bottom = inner.y + inner.height;

        // Control row: stage add/clear plus quick presets in simple mode.
        let mut control_spans = Vec::new();
        let mut x = inner.x;
        for (label, hit) in [("[+ Stage]", StageHit::Add), ("[Clear]", StageHit::Clear)] {
            let width = label.chars().count() as u16;
            if x + width > inner.x + inner.width {
                break;
            }
            control_spans.push(Span::styled(
                label,
                Style::default().fg(theme.secondary).bg(theme.highlight),
            ));
            self.stages.hits.push((
                hit,
                Rect {
                    x,
                    y,
                    width,
                    height: 1,
                },
            ));
            x += width;
            if x < inner.x + inner.width {
                control_spans.push(Span::raw(" "));
                x += 1;
            }
        }
        if !stages_active {
            let presets: &[SchedulePreset] = if is_rps {
                &SchedulePreset::rps_presets()
            } else {
                &SchedulePreset::vu_presets()
            };
            for &preset in presets {
                let chip = format!("[{}]", preset.label());
                let cw = chip.chars().count() as u16;
                if x + cw > inner.x + inner.width {
                    break;
                }
                control_spans.push(Span::styled(
                    chip,
                    Style::default().fg(theme.secondary).bg(theme.highlight),
                ));
                self.preset_rects.push((
                    preset,
                    Rect {
                        x,
                        y,
                        width: cw,
                        height: 1,
                    },
                ));
                x += cw;
                if x < inner.x + inner.width {
                    control_spans.push(Span::raw(" "));
                    x += 1;
                }
            }
        }
        frame.render_widget(
            Paragraph::new(Line::from(control_spans)).style(surface),
            Rect {
                x: inner.x,
                y,
                width: inner.width,
                height: 1,
            },
        );
        y += 2;

        if stages_active {
            // Banner replaces the simple-ramp fields (hidden-field honesty).
            if y < bottom {
                let count = self.stages.rows.len();
                let full = format!(" Multi-stage profile active ({count} stages) ");
                let mut banner = if inner.width as usize >= full.chars().count() {
                    full
                } else {
                    format!(" Multi-stage: {count} stages ")
                };
                if !is_rps && banner.chars().count() + 11 <= inner.width as usize {
                    banner = format!("{} - RPS only ", banner.trim_end());
                }
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        banner,
                        Style::default()
                            .fg(theme.on_accent)
                            .bg(theme.warning)
                            .add_modifier(Modifier::BOLD),
                    ))
                    .style(surface),
                    Rect {
                        x: inner.x,
                        y,
                        width: inner.width,
                        height: 1,
                    },
                );
                y += 1;
            }

            // Stage rows (scroll to keep the selected row visible).
            let row_capacity = bottom.saturating_sub(y).saturating_sub(3).max(1) as usize;
            if self.stages.selected < self.stages.scroll {
                self.stages.scroll = self.stages.selected;
            }
            if self.stages.selected >= self.stages.scroll + row_capacity {
                self.stages.scroll = self.stages.selected + 1 - row_capacity;
            }
            let displayed: Vec<(String, String)> = self
                .stages
                .rows
                .iter()
                .map(|row| {
                    (
                        row.duration.value().to_string(),
                        row.target.value().to_string(),
                    )
                })
                .collect();
            for (index, (duration, target)) in displayed
                .iter()
                .enumerate()
                .skip(self.stages.scroll)
                .take(row_capacity)
            {
                if y >= bottom {
                    break;
                }
                let selected = index == self.stages.selected;
                let row_bg = if selected {
                    theme.highlight
                } else {
                    theme.surface
                };
                let marker = if selected && focused {
                    ">"
                } else if selected {
                    "*"
                } else {
                    " "
                };
                let dur_style = if selected && self.stages.cell == StageCell::Duration {
                    theme.focused_field_style()
                } else {
                    Style::default().fg(theme.text).bg(row_bg)
                };
                let tgt_style = if selected && self.stages.cell == StageCell::Target {
                    theme.focused_field_style()
                } else {
                    Style::default().fg(theme.text).bg(row_bg)
                };
                let line = Line::from(vec![
                    Span::styled(
                        format!("{marker} {}: ", index + 1),
                        Style::default().fg(theme.primary).bg(row_bg),
                    ),
                    Span::styled(format!("[{duration:>4}]"), dur_style),
                    Span::styled("s @ ", Style::default().fg(theme.subtle).bg(row_bg)),
                    Span::styled(format!("[{target:>5}]"), tgt_style),
                    Span::styled(" rps", Style::default().fg(theme.subtle).bg(row_bg)),
                ]);
                frame.render_widget(
                    Paragraph::new(line).style(Style::default().bg(row_bg)),
                    Rect {
                        x: inner.x,
                        y,
                        width: inner.width,
                        height: 1,
                    },
                );
                self.stages.hits.push((
                    StageHit::Row {
                        index,
                        cell: StageCell::Duration,
                    },
                    Rect {
                        x: inner.x + 5,
                        y,
                        width: 6,
                        height: 1,
                    },
                ));
                self.stages.hits.push((
                    StageHit::Row {
                        index,
                        cell: StageCell::Target,
                    },
                    Rect {
                        x: inner.x + 15,
                        y,
                        width: 7,
                        height: 1,
                    },
                ));
                if selected && self.stages.editing {
                    let (input, cell_x) = match self.stages.cell {
                        StageCell::Duration => (
                            self.stages.rows.get(index).map(|row| &row.duration),
                            inner.x + 6,
                        ),
                        StageCell::Target => (
                            self.stages.rows.get(index).map(|row| &row.target),
                            inner.x + 16,
                        ),
                    };
                    if let Some(input) = input {
                        let col_off = (input.visual_cursor() as u16).min(4);
                        frame.set_cursor_position((cell_x + col_off, y));
                    }
                }
                y += 1;
            }

            // Multi-stage profile curve, anchored to the panel bottom.
            let remaining = bottom.saturating_sub(y);
            if remaining >= 3 && inner.width >= 16 {
                let chart_h = (remaining as usize).saturating_sub(1).max(2);
                let chart_top = bottom.saturating_sub(chart_h as u16 + 1);
                let parsed = self.stages.to_stages().unwrap_or_default();
                let y_w = 7usize;
                let plot_w = (inner.width as usize).saturating_sub(y_w + 1).max(6);
                let rows = stage_chart_rows(&parsed, chart_h, plot_w);
                let max_target = parsed.iter().map(|stage| stage.target).max().unwrap_or(0);
                let total: u64 = parsed.iter().map(|stage| stage.duration_secs).sum();
                let mut chart_lines = Vec::with_capacity(chart_h + 1);
                for (index, row_text) in rows.into_iter().enumerate() {
                    let label = if index == 0 {
                        format!("{max_target:>4} rps ")
                    } else if index + 1 == chart_h {
                        format!("{:>4} rps ", 0)
                    } else {
                        " ".repeat(y_w + 1)
                    };
                    chart_lines.push(Line::from(vec![
                        Span::styled(label, theme.subtle_style()),
                        Span::styled(row_text, Style::default().fg(theme.secondary)),
                    ]));
                }
                chart_lines.push(Line::from(Span::styled(
                    format!("        {total}s total - {max_target} rps peak"),
                    theme.subtle_style(),
                )));
                frame.render_widget(
                    Paragraph::new(chart_lines).style(surface),
                    Rect {
                        x: inner.x,
                        y: chart_top,
                        width: inner.width,
                        height: (chart_h + 1) as u16,
                    },
                );
            }
        } else {
            // Simple ramp fields (honest per load mode).
            let fields: Vec<FormField> = visible_fields(&self.load_mode)
                .into_iter()
                .filter(|field| is_schedule_field(*field))
                .collect();
            for field in fields {
                if y >= bottom {
                    break;
                }
                let is_focused = field == self.focused_field_kind() && !self.collections_focused;
                let is_err = self.errors.contains_key(&field);
                let label = field.label(&self.load_mode);
                let num_field_w = (inner.width as usize).saturating_sub(19).clamp(8, 22);
                let (val_txt, val_cursor, val_scroll) = self.clipped_value(field, num_field_w);
                let num_pad_w = num_field_w.saturating_sub(2).max(1);
                let f_rect = Rect {
                    x: inner.x,
                    y,
                    width: inner.width,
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
                    Style::default().fg(theme.text).bg(theme.surface)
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
                    .style(surface),
                    f_rect,
                );
                self.field_rects.push((field, f_rect));
                if is_focused {
                    let col_off = val_cursor.saturating_sub(val_scroll) as u16;
                    let max_col = f_rect.width.saturating_sub(21);
                    frame.set_cursor_position((f_rect.x + 20 + col_off.min(max_col), f_rect.y));
                }
                y += 1;
                // A one-line description directly under every numeric field.
                if y < bottom {
                    frame.render_widget(
                        Paragraph::new(Span::styled(
                            field_description(field, &self.load_mode),
                            theme.subtle_style(),
                        ))
                        .style(surface),
                        Rect {
                            x: inner.x + 2,
                            y,
                            width: inner.width.saturating_sub(2),
                            height: 1,
                        },
                    );
                    y += 1;
                }
                // Breathing room only on genuinely tall drawers: the chart
                // is anchored to the bottom and must stay visible at 120x34.
                if spacious && inner.height >= 30 && y < bottom {
                    y += 1;
                }
            }

            // Planned load profile, anchored to the panel bottom: the curve
            // takes every row the fields did not use (label above, axis below).
            let remaining = bottom.saturating_sub(y);
            if remaining >= 4 && inner.width >= 16 {
                let chart_h = (remaining as usize).saturating_sub(2).max(2);
                let chart_top = bottom.saturating_sub(chart_h as u16 + 2);
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        "Planned Load (over time)",
                        theme.subtle_style(),
                    ))
                    .style(surface),
                    Rect {
                        x: inner.x,
                        y: chart_top,
                        width: inner.width,
                        height: 1,
                    },
                );
                let target_val: u32 = self.inputs[5].1.value().parse().unwrap_or(0);
                let steady: u64 = self.inputs[6].1.value().parse().unwrap_or(0);
                let ramp_up: u64 = self.inputs[7].1.value().parse().unwrap_or(0);
                let ramp_down: u64 = self.inputs[8].1.value().parse().unwrap_or(0);
                let y_w = 7usize;
                let plot_w = (inner.width as usize).saturating_sub(y_w + 1).max(6);
                let chart_rows = schedule_chart_rows(
                    &self.load_mode,
                    ramp_up,
                    steady,
                    ramp_down,
                    chart_h,
                    plot_w,
                );
                let unit = if is_rps { "rps" } else { "VU" };
                let mut chart_lines = Vec::with_capacity(chart_h + 1);
                for (index, row_text) in chart_rows.into_iter().enumerate() {
                    let y_lbl = if index == 0 {
                        format!("{target_val:>4}{unit:<3} ")
                    } else if index + 1 == chart_h {
                        format!("{:>4}{unit:<3} ", 0)
                    } else {
                        " ".repeat(y_w + 1)
                    };
                    chart_lines.push(Line::from(vec![
                        Span::styled(y_lbl, theme.subtle_style()),
                        Span::styled(row_text, Style::default().fg(theme.secondary)),
                    ]));
                }
                let total = ramp_up.saturating_add(steady).saturating_add(ramp_down);
                let x_axis = {
                    let full =
                        format!("        0s → {ramp_up}s↑ {steady}s═ {ramp_down}s↓ → {total}s");
                    if full.chars().count() <= inner.width as usize {
                        full
                    } else {
                        format!("        {ramp_up}s↑ {steady}s═ {ramp_down}s↓")
                    }
                };
                chart_lines.push(Line::from(Span::styled(x_axis, theme.subtle_style())));
                frame.render_widget(
                    Paragraph::new(chart_lines).style(surface),
                    Rect {
                        x: inner.x,
                        y: chart_top + 1,
                        width: inner.width,
                        height: (chart_h + 1) as u16,
                    },
                );
            }
        }
    }
}

/// One-line description under a LOAD PROFILE numeric field.
fn field_description(field: FormField, load_mode: &str) -> &'static str {
    match field {
        FormField::Target => {
            if load_mode == "users" {
                "Concurrent looping users"
            } else {
                "Requests/sec sent on schedule"
            }
        }
        FormField::Duration => "Hold time at target load",
        FormField::RampUp => "Linear climb from 0 to target",
        FormField::RampDown => "Linear cool-down back to 0",
        FormField::ThinkTime => "Pause between requests per VU",
        _ => "",
    }
}

/// Append enabled query parameters to `url`, choosing `?` or `&` and
/// preserving any template tokens in keys/values verbatim.
fn append_query(url: &str, pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return url.to_string();
    }
    let mut out = url.trim_end_matches(['?', '&']).to_string();
    let mut separator = if out.contains('?') { '&' } else { '?' };
    for (key, value) in pairs {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        out.push(separator);
        out.push_str(key);
        out.push('=');
        out.push_str(value);
        separator = '&';
    }
    out
}

/// Replace `{{key}}` (whitespace inside the braces allowed) for known
/// declarative variables. Unknown tokens - built-in helpers such as
/// `{{ uuid() }}`, `random_int`, `random_choice` - are left byte-for-byte
/// untouched. One pass: a value is never re-expanded.
fn substitute_vars(text: &str, vars: &[(String, String)]) -> String {
    if vars.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = after[..end].trim();
        match vars.iter().find(|(key, _)| key == inner) {
            Some((_, value)) => out.push_str(value),
            None => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Cut `text` at a word boundary, marking the cut with an ellipsis.
/// Returns the text unchanged when it already fits.
fn clip_words(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    for word in text.split_whitespace() {
        let extra = if out.is_empty() {
            word.chars().count()
        } else {
            1 + word.chars().count()
        };
        if out.chars().count() + extra + 1 > width {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.push('…');
    out
}

fn rect_contains(rect: Rect, column: u16, row: u16) -> bool {
    column >= rect.x
        && column < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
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
        view.inputs[2].1 = Input::new("Authorization Bearer SECRET".to_string());
        let errors = view
            .get_config()
            .expect_err("a header without ':' must fail");
        let joined = errors.messages().join(" ");
        assert!(joined.contains("Key: Value"), "{joined}");
        assert!(
            !joined.contains("Authorization") && !joined.contains("SECRET"),
            "the error must not echo the header text: {joined}"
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
    fn users_mode_exposes_ramps_and_schedule_chart_reflects_them() {
        let rps_fields = visible_fields("rps");
        assert!(rps_fields.contains(&FormField::RampUp));
        assert!(rps_fields.contains(&FormField::RampDown));
        assert!(!rps_fields.contains(&FormField::ThinkTime));

        let vu_fields = visible_fields("users");
        assert!(vu_fields.contains(&FormField::RampUp));
        assert!(vu_fields.contains(&FormField::RampDown));
        assert!(vu_fields.contains(&FormField::ThinkTime));

        // Users-mode chart reflects ramp-up/down curve identically to RPS mode.
        let vu_chart = schedule_chart_rows("users", 10, 20, 10, 4, 24);
        let rps_chart = schedule_chart_rows("rps", 10, 20, 10, 4, 24);
        assert_eq!(vu_chart, rps_chart);
        // Flat curve would put '█' in column 0 of row 0; ramped curve starts low.
        assert_ne!(
            vu_chart[0].chars().next(),
            Some('█'),
            "ramped users curve must not be flat: {vu_chart:?}"
        );
    }

    #[test]
    fn load_profile_keeps_the_planned_curve_at_120x34_in_both_modes() {
        for mode in ["rps", "users"] {
            let mut view = RunnerView::new(Config::default());
            view.collections = CollectionsPane::new(None);
            view.set_load_mode(mode);
            view.resize(120, 34);
            let text = render_text(&mut view, 120, 34);
            assert!(text.contains("LOAD PROFILE"), "{mode}: {text}");
            assert!(
                text.contains("Planned Load (over time)"),
                "{mode}: the curve must stay visible, anchored at the bottom:\n{text}"
            );
            assert!(
                text.contains("Requests/sec sent on schedule")
                    || text.contains("Concurrent looping users"),
                "{mode}: the target field must carry its description:\n{text}"
            );
        }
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
        assert!(
            rows.iter()
                .any(|r| r.chars().any(|c| matches!(c, '─' | '╱' | '╲' | '│'))),
            "the schedule chart must draw a line curve: {rows:?}"
        );
    }

    fn render_text(view: &mut RunnerView, width: u16, height: u16) -> String {
        view.resize(width, height);
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                view.render(frame, area, &theme);
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..height {
            for x in 0..width {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn left_click(column: u16, row: u16) -> crossterm::event::MouseEvent {
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::NONE,
        }
    }

    #[test]
    fn curl_paste_fills_request_fields_and_keeps_credentials_out_of_the_toast() {
        let mut view = RunnerView::new(Config::default());
        let toast = view
            .handle_paste(
                "curl -X POST 'http://127.0.0.1:9/v1/orders' \
                 -H 'Authorization: Bearer SECRET' -H 'X-Trace: 42' -d '{\"a\":1}'",
            )
            .expect("import toast");
        assert!(
            toast.starts_with("Imported cURL: POST /v1/orders"),
            "{toast}"
        );
        assert!(!toast.contains("SECRET"), "{toast}");
        let cfg = view.get_config().expect("valid form");
        assert_eq!(cfg.method, "POST");
        assert_eq!(cfg.url, "http://127.0.0.1:9/v1/orders");
        assert_eq!(
            cfg.headers.get("Authorization").map(String::as_str),
            Some("Bearer SECRET")
        );
        assert_eq!(cfg.body.as_deref(), Some("{\"a\":1}"));
        assert_eq!(
            view.inputs[2].1.value(),
            "Authorization: Bearer SECRET\nX-Trace: 42"
        );
    }

    #[test]
    fn structured_header_rows_reach_the_config_and_skip_disabled_entries() {
        let mut view = RunnerView::new(Config::default());
        view.headers.add_row();
        view.headers.rows[0].key = Input::new("X-On".into());
        view.headers.rows[0].value = Input::new("1".into());
        view.headers.add_row();
        view.headers.rows[1].key = Input::new("X-Off".into());
        view.headers.rows[1].value = Input::new("2".into());
        view.headers.rows[1].enabled = false;
        let mirror = view.headers.to_text();
        view.inputs[2].1 = Input::new(mirror);
        let cfg = view.get_config().expect("valid");
        assert_eq!(cfg.headers.len(), 1);
        assert_eq!(cfg.headers.get("X-On").map(String::as_str), Some("1"));
    }

    #[test]
    fn clicking_a_load_model_radio_switches_mode_immediately() {
        let mut view = RunnerView::new(Config::default());
        let _ = render_text(&mut view, 80, 24);
        let rect = view
            .radio_rects
            .iter()
            .find(|(mode, _)| *mode == "users")
            .map(|(_, rect)| *rect)
            .expect("users radio rect");
        view.handle_mouse(left_click(rect.x + 1, rect.y));
        assert_eq!(view.load_mode, "users");
        assert_eq!(view.inputs[4].1.value(), "users");
    }

    #[test]
    fn loading_a_collection_restores_request_and_schedule() {
        let mut view = RunnerView::new(Config::default());
        let mut saved = Collection::new("orders");
        saved.url = "http://127.0.0.1:9/v1/orders".into();
        saved.method = "POST".into();
        saved
            .headers
            .insert("Authorization".into(), "Bearer SECRET".into());
        saved.body = Some("{\"a\":1}".into());
        saved.folder = Some("work".into());
        saved.mode = Some(Mode::Rps);
        saved.target_rps = Some(321);
        saved.steady_dur_secs = Some(7);
        saved.ramp_up_secs = Some(2);
        saved.ramp_down_secs = Some(3);
        saved.stages = vec![
            Stage {
                duration_secs: 5,
                target: 100,
            },
            Stage {
                duration_secs: 5,
                target: 200,
            },
        ];
        view.apply_collection(&saved);
        assert_eq!(view.inputs[0].1.value(), "http://127.0.0.1:9/v1/orders");
        assert_eq!(view.inputs[5].1.value(), "321");
        assert_eq!(view.inputs[6].1.value(), "7");
        assert!(view.stages_active());
        let cfg = view.get_config().expect("valid");
        assert_eq!(cfg.target_rps, 321);
        assert_eq!(cfg.stages.len(), 2);
        assert_eq!(cfg.stages[1].target, 200);
        assert_eq!(
            cfg.headers.get("Authorization").map(String::as_str),
            Some("Bearer SECRET")
        );
        assert_eq!(cfg.body.as_deref(), Some("{\"a\":1}"));
    }

    #[test]
    fn multi_stage_editor_exports_stages_and_hides_simple_ramp_fields() {
        let mut view = RunnerView::new(Config::default());
        view.inputs[0].1 = Input::new("http://127.0.0.1:9/x".into());
        view.stages.add_row(10, 100);
        view.stages.add_row(5, 200);
        view.stages.editing = false;
        view.stages.rows[1].target = Input::new("250".into());
        assert!(view.stages_active());
        let fields = view.navigable_fields();
        assert!(!fields.contains(&FormField::RampUp));
        assert!(!fields.contains(&FormField::Duration));
        let cfg = view.get_config().expect("valid");
        assert_eq!(
            cfg.stages,
            vec![
                Stage {
                    duration_secs: 10,
                    target: 100
                },
                Stage {
                    duration_secs: 5,
                    target: 250
                }
            ]
        );
        view.stages.clear();
        let cfg = view.get_config().expect("valid");
        assert!(cfg.stages.is_empty(), "clearing returns to the simple ramp");
    }

    #[test]
    fn load_model_descriptions_never_clip_mid_word() {
        for (width, height) in [(80, 24), (120, 34), (200, 50)] {
            let mut view = RunnerView::new(Config::default());
            view.collections = CollectionsPane::new(None);
            view.set_method("POST");
            view.select_request_tab(RequestTab::Body);
            let text = render_text(&mut view, width, height);
            assert!(
                text.contains("(*) RPS") && text.contains("( ) VUs"),
                "{width}x{height}: inline load model radios clipped:\n{text}"
            );
            assert!(
                text.contains("Duration (s):") && text.contains("[▶ Run]"),
                "{width}x{height}: inline Duration (s) or [▶ Run] clipped:\n{text}"
            );
            assert!(
                text.contains("@path/to/file.json"),
                "{width}x{height}: Body placeholder clipped mid-word:\n{text}"
            );
        }
    }

    #[test]
    fn schedule_toggle_updates_summary_and_navigation() {
        let mut view = RunnerView::new(Config {
            url: "http://127.0.0.1:9/x".into(),
            target_rps: 80,
            ramp_up_secs: 2,
            steady_dur_secs: 4,
            ramp_down_secs: 1,
            ..Config::default()
        });
        // Narrow terminals default to the summary bar so Setup keeps its width.
        assert!(!view.schedule_open());
        assert_eq!(view.schedule_summary(), "RPS: 80 · 2s/4s/1s");
        assert!(!view.navigable_fields().contains(&FormField::Target));
        view.resize(120, 34);
        assert!(view.schedule_open(), "wide terminals default to the drawer");
        view.toggle_schedule();
        assert!(!view.schedule_open());
        assert!(!view.navigable_fields().contains(&FormField::Target));
        view.stages.add_row(10, 100);
        view.stages.editing = false;
        assert_eq!(view.schedule_summary(), "Multi-stage: 1 stage");
    }

    #[test]
    fn tab_cycles_collections_fields_and_stages_without_trapping() {
        let mut view = RunnerView::new(Config {
            url: "http://127.0.0.1:9/x".into(),
            ..Config::default()
        });
        view.resize(130, 34);
        view.collections = CollectionsPane::new(None);
        assert!(
            view.collections_open_effective(),
            "130 cols opens the sidebar"
        );
        let last = view.navigable_fields().len() - 1;
        view.focused_field = last;
        view.focus_next();
        assert!(
            view.collections_focused,
            "Tab past the last field enters the sidebar"
        );
        view.focus_next();
        assert!(!view.collections_focused);
        assert_eq!(
            view.focused_field, 0,
            "Tab from the sidebar returns to the form"
        );
        view.focus_prev();
        assert!(
            view.collections_focused,
            "Shift+Tab wraps back to the sidebar"
        );
    }

    #[test]
    fn curl_prompt_imports_a_typed_command() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut view = RunnerView::new(Config::default());
        view.open_curl_prompt();
        for ch in "curl http://127.0.0.1:9/x -H 'X-A: 1'".chars() {
            view.handle_input(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        view.handle_input(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(view.curl_prompt.is_none(), "Enter submits the prompt");
        assert_eq!(view.inputs[0].1.value(), "http://127.0.0.1:9/x");
        let toast = view.take_toast().expect("toast");
        assert!(toast.starts_with("Imported cURL: GET /x"), "{toast}");
    }

    #[test]
    fn clip_words_never_cuts_mid_word() {
        assert_eq!(
            clip_words("Base URL for the target server (http:// or https://)", 36),
            "Base URL for the target server…"
        );
        assert_eq!(clip_words("short", 10), "short");
        assert_eq!(clip_words("one two three", 6), "one…");
    }

    #[test]
    fn flat_rate_chart_is_one_crisp_line_with_no_hatched_fill() {
        let rows = schedule_chart_rows("rps", 0, 30, 0, 6, 20);
        assert!(
            rows[0].chars().all(|c| c == '─'),
            "a constant profile is a flat top line: {}",
            rows[0]
        );
        for row in &rows[1..] {
            assert!(
                row.chars().all(|c| c == ' '),
                "nothing is painted below the line (no ░ wall): {row}"
            );
        }
        assert!(
            rows.iter().all(|r| !r.contains('░')),
            "the hatched fill must be gone: {rows:?}"
        );
    }

    #[test]
    fn narrow_setup_collapses_the_drawer_and_shows_the_summary() {
        let mut view = RunnerView::new(Config::default());
        view.collections = CollectionsPane::new(None);
        let text = render_text(&mut view, 80, 24);
        assert!(text.contains("[Edit Profile ▸]"), "{text}");
        assert!(text.contains("RPS: 100 · 0s/30s/0s"), "{text}");
        assert!(
            !text.contains("LOAD PROFILE"),
            "drawer must be collapsed at 80 cols:\n{text}"
        );
        view.resize(120, 34);
        let text = render_text(&mut view, 120, 34);
        assert!(text.contains("[Profile ▸]"), "{text}");
        assert!(text.contains("LOAD PROFILE"), "{text}");
    }

    #[test]
    fn empty_url_shows_a_placeholder_and_the_info_hint_is_word_clipped() {
        let mut view = RunnerView::new(Config::default());
        view.collections = CollectionsPane::new(None);
        // 80x19 is the Setup content area inside an 80x24 App frame.
        let text = render_text(&mut view, 80, 19);
        assert!(text.contains("https://api.example.com/..."), "{text}");
        assert!(
            text.contains("Base URL for the target server…"),
            "the hint must be word-clipped with an ellipsis:\n{text}"
        );
        assert!(!text.contains("(http"), "mid-word hint clip:\n{text}");
    }

    #[test]
    fn paste_into_headers_edits_structured_rows_not_the_mirror() {
        let mut view = RunnerView::new(Config::default());
        view.focused_field = 2; // Headers
        view.headers.editing = true;
        let toast = view.handle_paste("X-Trace: 42");
        assert!(toast.is_none());
        assert_eq!(view.headers.rows.len(), 1);
        assert_eq!(view.headers.rows[0].key.value(), "X-Trace");
        assert_eq!(view.headers.rows[0].value.value(), "42");
        assert_eq!(view.inputs[2].1.value(), "X-Trace: 42");
    }

    #[test]
    fn focus_prev_selects_the_last_navigable_field() {
        let mut view = RunnerView::new(Config {
            url: "http://127.0.0.1:9/x".into(),
            ..Config::default()
        });
        view.collections = CollectionsPane::new(None);
        view.collections_focused = true;
        view.focus_prev();
        // The schedule is collapsed at 80 cols: the last reachable field is
        // LoadMode (4), never a hidden Target/Duration index.
        assert_eq!(view.focused_field, 4);
        assert_eq!(view.focused_field_kind(), FormField::LoadMode);
    }

    #[test]
    fn resize_drops_focus_from_collapsed_panes() {
        let mut view = RunnerView::new(Config::default());
        view.resize(130, 40);
        view.collections_focused = true;
        view.stages_focused = true;
        view.resize(80, 24);
        assert!(
            !view.collections_focused,
            "sidebar collapsed with the width"
        );
        assert!(!view.stages_focused, "no stage rows: stage focus clears");
    }

    #[test]
    fn hidden_ramp_errors_do_not_block_a_multi_stage_start() {
        let mut view = RunnerView::new(Config {
            url: "http://127.0.0.1:9/x".into(),
            ..Config::default()
        });
        view.stages.add_row(10, 100);
        view.stages.editing = false;
        view.inputs[6].1 = Input::new("not-a-number".into());
        view.inputs[7].1 = Input::new("x".into());
        let cfg = view
            .get_config()
            .expect("hidden invalid ramp values must not block");
        assert_eq!(cfg.stages.len(), 1);
    }

    #[test]
    fn curl_import_reflects_insecure_and_http2_both_ways() {
        let mut view = RunnerView::new(Config {
            insecure: true,
            http2: true,
            ..Config::default()
        });
        view.handle_paste("curl http://127.0.0.1:9/x");
        assert!(!view.base_config.insecure, "absent -k resets to false");
        assert!(!view.base_config.http2, "absent --http2 resets to false");
        view.handle_paste("curl -k --http2 http://127.0.0.1:9/x");
        assert!(view.base_config.insecure);
        assert!(view.base_config.http2);
    }

    #[test]
    fn request_tab_tracks_method_until_manual_override() {
        let mut view = RunnerView::new(Config::default());
        view.sync_request_state();
        assert_eq!(
            view.request_tab,
            RequestTab::Params,
            "GET defaults to Params"
        );
        view.set_method("POST");
        assert_eq!(view.request_tab, RequestTab::Body, "POST defaults to Body");
        view.cycle_request_tab(true);
        assert_eq!(view.request_tab, RequestTab::Vars);
        view.set_method("PUT");
        assert_eq!(
            view.request_tab,
            RequestTab::Body,
            "a method switch re-tracks and clears the manual pick"
        );
    }

    #[test]
    fn params_append_to_url_and_vars_substitute_known_tokens_only() {
        let mut view = RunnerView::new(Config {
            url: "http://127.0.0.1:9/api?x=1".into(),
            method: "POST".into(),
            body: Some(r#"{"env":"{{term}}","id":"{{ uuid() }}"}"#.into()),
            ..Config::default()
        });
        view.headers.add_row();
        view.headers.rows[0].key = Input::new("Authorization".into());
        view.headers.rows[0].value = Input::new("Bearer {{term}}".into());
        view.inputs[2].1 = Input::new(view.headers.to_text());
        view.params.set_pairs(&[("page", "2"), ("q", "{{term}}")]);
        view.vars.set_pairs(&[("term", "rust")]);

        let cfg = view.get_config().expect("valid form");
        assert_eq!(cfg.url, "http://127.0.0.1:9/api?x=1&page=2&q=rust");
        assert_eq!(
            cfg.headers.get("Authorization").map(String::as_str),
            Some("Bearer rust")
        );
        assert_eq!(
            cfg.body.as_deref(),
            Some(r#"{"env":"rust","id":"{{ uuid() }}"}"#),
            "built-in template helpers stay untouched"
        );
    }

    #[test]
    fn body_tab_tips_render_but_never_reach_the_config() {
        let mut view = RunnerView::new(Config::default());
        view.collections = CollectionsPane::new(None);
        view.select_request_tab(RequestTab::Body);
        let text = render_text(&mut view, 100, 30);
        assert!(
            text.contains("Note: GET requests normally omit a body"),
            "{text}"
        );
        assert!(view.get_config().expect("valid form").body.is_none());
    }

    #[test]
    fn clicking_a_request_tab_selects_it() {
        let mut view = RunnerView::new(Config::default());
        view.collections = CollectionsPane::new(None);
        let _ = render_text(&mut view, 100, 30);
        let rect = view
            .tab_rects
            .iter()
            .find(|(tab, _)| *tab == RequestTab::Vars)
            .map(|(_, rect)| *rect)
            .expect("vars tab rect");
        view.handle_mouse(left_click(rect.x + 1, rect.y));
        assert_eq!(view.request_tab, RequestTab::Vars);
        assert_eq!(view.focused_field_kind(), FormField::Headers);
    }
}
