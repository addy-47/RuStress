//! View 3 `[3] History & Reports` (ADR-0009, TU-21/TU-23/TU-24).
//!
//! Lists saved run summaries from the bounded local [`HistoryStore`],
//! displays detailed telemetry in an inspect pane, and supports:
//! - `Up`/`Down` / mouse wheel: select entry
//! - `Click`/`Enter`: select and inspect run in place (stays in History)
//! - `/`: URL/method filter
//! - `c` / `[Compare]`: pin/compare two runs side-by-side
//! - `r` / `[Load]`: load entry configuration back into `[1] Setup`
//! - `e` / `[Export]`: export selected entry as JSON in the current directory
//! - `d`/`Delete` / `[Delete]`: open confirmation modal defaulting to `No`

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph, Wrap};

use super::helpers::{horizontal_chunks, render_surface_panel};
use crate::history::{HistoryEntry, HistoryStore};
use crate::tui::dialogs::dim_backdrop;
use crate::tui::theme::Theme;

/// Action returned by [`HistoryView::handle_key`] / [`HistoryView::handle_mouse`] to `App`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryAction {
    None,
    ReloadConfig(String),
    Notice(String),
}

/// Clickable chips and modal controls inside History.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryHit {
    Load,
    Export,
    Compare,
    Delete,
    ConfirmNo,
    ConfirmYes,
}

/// Confirmation state before deleting a History entry (defaults to `No`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryDeleteModal {
    pub id: String,
    pub label: String,
    pub confirm_yes: bool,
}

/// Interactive state for the History & Reports view.
pub struct HistoryView {
    pub store: Option<HistoryStore>,
    pub entries: Vec<HistoryEntry>,
    pub selected: usize,
    pub scroll: usize,
    pub row_rects: Vec<Rect>,
    pub hit_rects: Vec<(HistoryHit, Rect)>,
    pub notice: Option<String>,
    /// Case-insensitive URL/method filter query.
    pub filter: String,
    /// True while typing into the filter bar (`/`).
    pub filter_active: bool,
    /// Pinned run id for side-by-side comparison (`c` / `[Compare]`).
    pub compare_id: Option<String>,
    /// Active delete confirmation modal (defaults to `No`).
    pub pending_delete: Option<HistoryDeleteModal>,
    /// Last rendered delete modal rect (for click-outside cancellation).
    pub modal_area: Rect,
}

fn short_target_path(url: &str) -> &str {
    if let Some(after_scheme) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        && let Some(slash) = after_scheme.find('/')
    {
        return &after_scheme[slash..];
    }
    url
}

fn contains(rect: Rect, col: u16, row: u16) -> bool {
    col >= rect.x
        && col < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

/// Render a numeric series as a compact Unicode block sparkline.
fn mini_sparkline(values: &[u64], max_chars: usize) -> String {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if values.is_empty() || max_chars == 0 {
        return String::new();
    }
    let slice: Vec<u64> = if values.len() <= max_chars {
        values.to_vec()
    } else {
        let n = max_chars;
        (0..n)
            .map(|i| {
                let start = i * values.len() / n;
                let end = ((i + 1) * values.len() / n)
                    .max(start + 1)
                    .min(values.len());
                let sum: u128 = values[start..end].iter().map(|&v| u128::from(v)).sum();
                (sum / ((end - start) as u128)) as u64
            })
            .collect()
    };
    let max_val = slice.iter().copied().max().unwrap_or(1).max(1);
    slice
        .into_iter()
        .map(|v| {
            let idx = ((v as f64 / max_val as f64) * 7.0).round() as usize;
            BARS[idx.min(7)]
        })
        .collect()
}

fn ok_percent(entry: &HistoryEntry) -> f64 {
    if entry.requests > 0 {
        entry.success as f64 / entry.requests as f64 * 100.0
    } else {
        0.0
    }
}

fn format_delta_ms(base: f64, curr: f64) -> String {
    let diff = curr - base;
    if diff.abs() < 0.05 {
        "0.0ms".to_string()
    } else {
        format!("{diff:+.1}ms")
    }
}

impl HistoryView {
    pub fn new(store: Option<HistoryStore>) -> Self {
        let entries = store.as_ref().map(HistoryStore::list).unwrap_or_default();
        Self {
            store,
            entries,
            selected: 0,
            scroll: 0,
            row_rects: Vec::new(),
            hit_rects: Vec::new(),
            notice: None,
            filter: String::new(),
            filter_active: false,
            compare_id: None,
            pending_delete: None,
            modal_area: Rect::default(),
        }
    }

    /// True when the delete confirmation modal or filter editor owns focus.
    pub fn has_overlay(&self) -> bool {
        self.pending_delete.is_some() || self.filter_active
    }

    pub fn refresh(&mut self) {
        if let Some(store) = &self.store {
            self.entries = store.list();
            if let Some(cid) = &self.compare_id
                && !self.entries.iter().any(|e| &e.id == cid)
            {
                self.compare_id = None;
            }
            self.clamp_selection();
        }
    }

    /// Entries matching the active URL/method filter.
    pub fn filtered_entries(&self) -> Vec<&HistoryEntry> {
        let query = self.filter.trim().to_ascii_lowercase();
        if query.is_empty() {
            return self.entries.iter().collect();
        }
        self.entries
            .iter()
            .filter(|e| {
                e.method.to_ascii_lowercase().contains(&query)
                    || e.url.to_ascii_lowercase().contains(&query)
                    || e.id.to_ascii_lowercase().contains(&query)
            })
            .collect()
    }

    fn clamp_selection(&mut self) {
        let count = self.filtered_entries().len();
        if count == 0 {
            self.selected = 0;
            self.scroll = 0;
        } else if self.selected >= count {
            self.selected = count - 1;
        }
    }

    pub fn selected_entry(&self) -> Option<&HistoryEntry> {
        let filtered = self.filtered_entries();
        filtered.get(self.selected).copied()
    }

    pub fn select_next(&mut self) {
        let count = self.filtered_entries().len();
        if count > 0 {
            self.selected = (self.selected + 1).min(count - 1);
        }
    }

    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn request_delete_selected(&mut self) -> HistoryAction {
        let Some(entry) = self.selected_entry() else {
            return HistoryAction::None;
        };
        if self.store.is_none() {
            return HistoryAction::Notice("history store unavailable".to_string());
        }
        self.pending_delete = Some(HistoryDeleteModal {
            id: entry.id.clone(),
            label: format!("{} {}", entry.method, short_target_path(&entry.url)),
            confirm_yes: false,
        });
        HistoryAction::None
    }

    fn execute_delete(&mut self, id: &str) -> HistoryAction {
        let Some(store) = &self.store else {
            return HistoryAction::Notice("history store unavailable".to_string());
        };
        match store.delete(id) {
            Ok(()) => {
                self.refresh();
                let msg = format!("Deleted run {id}");
                self.notice = Some(msg.clone());
                HistoryAction::Notice(msg)
            }
            Err(err) => {
                let msg = format!("delete failed: {err}");
                self.notice = Some(msg.clone());
                HistoryAction::Notice(msg)
            }
        }
    }

    pub fn delete_selected(&mut self) -> HistoryAction {
        let Some(id) = self.selected_entry().map(|e| e.id.clone()) else {
            return HistoryAction::None;
        };
        self.execute_delete(&id)
    }

    pub fn export_selected(&mut self) -> HistoryAction {
        let Some(entry) = self.selected_entry().cloned() else {
            return HistoryAction::None;
        };
        let Some(store) = &self.store else {
            return HistoryAction::Notice("history store unavailable".to_string());
        };
        let valid_id = match crate::history::validate_id(&entry.id) {
            Ok(id) => id,
            Err(err) => {
                let msg = format!("export refused: {err}");
                self.notice = Some(msg.clone());
                return HistoryAction::Notice(msg);
            }
        };
        let filename = format!("rustress-{valid_id}-summary.json");
        let dest = std::path::PathBuf::from(&filename);
        match store.export_entry(&entry, &dest) {
            Ok(()) => {
                let msg = format!("Exported {filename}");
                self.notice = Some(msg.clone());
                HistoryAction::Notice(msg)
            }
            Err(err) => {
                let msg = format!("export failed: {err}");
                self.notice = Some(msg.clone());
                HistoryAction::Notice(msg)
            }
        }
    }

    pub fn toggle_compare(&mut self) -> HistoryAction {
        let Some(entry) = self.selected_entry() else {
            return HistoryAction::None;
        };
        let id = entry.id.clone();
        if self.compare_id.as_deref() == Some(id.as_str()) {
            self.compare_id = None;
            let msg = "Compare cleared".to_string();
            self.notice = Some(msg.clone());
            HistoryAction::Notice(msg)
        } else {
            self.compare_id = Some(id.clone());
            let msg = format!("Pinned {id} for compare (select another run)");
            self.notice = Some(msg.clone());
            HistoryAction::Notice(msg)
        }
    }

    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> HistoryAction {
        use crossterm::event::{KeyCode, KeyModifiers};

        if let Some(modal) = self.pending_delete.clone() {
            match key.code {
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.pending_delete = None;
                }
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.pending_delete = None;
                    return self.execute_delete(&modal.id);
                }
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::Char('h')
                | KeyCode::Char('l') => {
                    self.pending_delete = Some(HistoryDeleteModal {
                        confirm_yes: !modal.confirm_yes,
                        ..modal
                    });
                }
                KeyCode::Enter => {
                    self.pending_delete = None;
                    if modal.confirm_yes {
                        return self.execute_delete(&modal.id);
                    }
                }
                _ => {}
            }
            return HistoryAction::None;
        }

        if self.filter_active {
            match key.code {
                KeyCode::Esc => {
                    self.filter_active = false;
                    self.filter.clear();
                    self.clamp_selection();
                }
                KeyCode::Enter => {
                    self.filter_active = false;
                    self.clamp_selection();
                }
                KeyCode::Backspace => {
                    self.filter.pop();
                    self.selected = 0;
                    self.scroll = 0;
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.filter.push(ch);
                    self.selected = 0;
                    self.scroll = 0;
                }
                _ => {}
            }
            return HistoryAction::None;
        }

        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.select_next();
                HistoryAction::None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.select_prev();
                HistoryAction::None
            }
            KeyCode::Enter => HistoryAction::None,
            KeyCode::Char('/') => {
                self.filter_active = true;
                HistoryAction::None
            }
            KeyCode::Char('c') => self.toggle_compare(),
            KeyCode::Char('r') => {
                if let Some(entry) = self.selected_entry() {
                    HistoryAction::ReloadConfig(entry.id.clone())
                } else {
                    HistoryAction::None
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => self.request_delete_selected(),
            KeyCode::Char('e') => self.export_selected(),
            _ => HistoryAction::None,
        }
    }

    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> HistoryAction {
        use crossterm::event::{MouseButton, MouseEventKind};
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                if self.pending_delete.is_none() {
                    self.select_next();
                }
                HistoryAction::None
            }
            MouseEventKind::ScrollUp => {
                if self.pending_delete.is_none() {
                    self.select_prev();
                }
                HistoryAction::None
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(modal) = self.pending_delete.clone() {
                    for (hit, rect) in self.hit_rects.clone() {
                        if !contains(rect, mouse.column, mouse.row) {
                            continue;
                        }
                        match hit {
                            HistoryHit::ConfirmNo => {
                                self.pending_delete = None;
                                return HistoryAction::None;
                            }
                            HistoryHit::ConfirmYes => {
                                self.pending_delete = None;
                                return self.execute_delete(&modal.id);
                            }
                            _ => {}
                        }
                    }
                    if !contains(self.modal_area, mouse.column, mouse.row) {
                        self.pending_delete = None;
                    }
                    return HistoryAction::None;
                }

                for (hit, rect) in self.hit_rects.clone() {
                    if !contains(rect, mouse.column, mouse.row) {
                        continue;
                    }
                    return match hit {
                        HistoryHit::Load => {
                            if let Some(entry) = self.selected_entry() {
                                HistoryAction::ReloadConfig(entry.id.clone())
                            } else {
                                HistoryAction::None
                            }
                        }
                        HistoryHit::Export => self.export_selected(),
                        HistoryHit::Compare => self.toggle_compare(),
                        HistoryHit::Delete => self.request_delete_selected(),
                        HistoryHit::ConfirmNo | HistoryHit::ConfirmYes => HistoryAction::None,
                    };
                }

                let count = self.filtered_entries().len();
                for (row, rect) in self.row_rects.iter().enumerate() {
                    if contains(*rect, mouse.column, mouse.row) {
                        let idx = self.scroll + row;
                        if idx < count {
                            self.selected = idx;
                        }
                        return HistoryAction::None;
                    }
                }
                HistoryAction::None
            }
            _ => HistoryAction::None,
        }
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        self.row_rects.clear();
        self.hit_rects.clear();
        self.modal_area = Rect::default();

        let cols = horizontal_chunks(
            area,
            vec![Constraint::Percentage(44), Constraint::Percentage(56)],
        );
        let frame_area = frame.area();
        let spacious = frame_area.width >= 120 && frame_area.height >= 34;
        let panel_pad = if spacious {
            Padding::new(2, 2, 1, 1)
        } else {
            Padding::horizontal(1)
        };
        let surface_style = Style::default().bg(theme.surface).fg(theme.text);

        let filtered: Vec<HistoryEntry> = self.filtered_entries().into_iter().cloned().collect();
        let list_title = if self.filter.trim().is_empty() {
            format!(" SAVED RUNS ({}) ", filtered.len())
        } else {
            format!(" SAVED RUNS ({}/{}) ", filtered.len(), self.entries.len())
        };
        let list_inner = render_surface_panel(
            frame,
            cols[0],
            Span::styled(list_title, theme.title_style().bg(theme.bg)),
            Alignment::Left,
            theme.border_style(),
            panel_pad,
            theme,
        );

        let show_filter = self.filter_active || !self.filter.is_empty();
        let filter_h = u16::from(show_filter);
        let list_start_y = list_inner.y + filter_h;
        if show_filter && list_inner.height > 0 && list_inner.width > 0 {
            let cursor = if self.filter_active { "|" } else { "" };
            let filter_text = format!("Filter (/): {}{cursor}", self.filter);
            let fstyle = if self.filter_active {
                theme.focused_field_style()
            } else {
                Style::default().fg(theme.secondary).bg(theme.highlight)
            };
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    filter_text
                        .chars()
                        .take(list_inner.width as usize)
                        .collect::<String>(),
                    fstyle,
                )))
                .style(surface_style),
                Rect {
                    x: list_inner.x,
                    y: list_inner.y,
                    width: list_inner.width,
                    height: 1,
                },
            );
        }

        let header_h = 1u16;
        let visible = list_inner.height.saturating_sub(filter_h + header_h) as usize;
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if visible > 0 && self.selected >= self.scroll + visible {
            self.scroll = self.selected + 1 - visible;
        }

        let mut list_lines: Vec<Line> = Vec::new();
        list_lines.push(Line::from(Span::styled(
            "  ST   TARGET        LOAD       OK%   P50",
            theme.subtle_style(),
        )));

        if filtered.is_empty() {
            if self.entries.is_empty() {
                list_lines.push(Line::from(Span::styled(
                    "  No saved runs yet.",
                    theme.subtle_style(),
                )));
                list_lines.push(Line::from(Span::styled(
                    "  Run one in [2] Dashboard.",
                    theme.subtle_style(),
                )));
            } else {
                list_lines.push(Line::from(Span::styled(
                    "  No matching runs.",
                    theme.subtle_style(),
                )));
                list_lines.push(Line::from(Span::styled(
                    "  Press / to edit filter.",
                    theme.subtle_style(),
                )));
            }
        } else {
            for (row, entry) in filtered.iter().skip(self.scroll).take(visible).enumerate() {
                let is_selected = self.scroll + row == self.selected;
                let is_pinned = self.compare_id.as_deref() == Some(entry.id.as_str());
                let marker = if is_selected {
                    "> "
                } else if is_pinned {
                    "* "
                } else {
                    "  "
                };
                let validity = if entry.measurement_valid {
                    "OK "
                } else {
                    "INV"
                };
                let style = if is_selected {
                    theme.selected_row_style()
                } else {
                    surface_style
                };
                let path = short_target_path(&entry.url);
                let target_col: String = format!("{} {path}", entry.method)
                    .chars()
                    .take(12)
                    .collect();
                let load_col = format!(
                    "{} {}",
                    entry.target,
                    if entry.load_model == "users" {
                        "VU"
                    } else {
                        "rps"
                    }
                );
                let ok_pct = ok_percent(entry);
                let line_text = format!(
                    "{marker}{validity}  {target_col:<12}  {load_col:<9} {ok_pct:>4.0}%  {:>4.0}ms",
                    entry.p50_service_ms
                );
                let max_w = list_inner.width as usize;
                let clipped: String = line_text.chars().take(max_w).collect();
                let pad = max_w.saturating_sub(clipped.chars().count());
                list_lines.push(Line::from(Span::styled(
                    format!("{clipped}{}", " ".repeat(pad)),
                    style,
                )));
                self.row_rects.push(Rect {
                    x: list_inner.x,
                    y: list_start_y + header_h + row as u16,
                    width: list_inner.width,
                    height: 1,
                });
            }
        }
        frame.render_widget(
            Paragraph::new(list_lines).style(surface_style),
            Rect {
                x: list_inner.x,
                y: list_start_y,
                width: list_inner.width,
                height: list_inner.height.saturating_sub(filter_h),
            },
        );

        let detail_inner = render_surface_panel(
            frame,
            cols[1],
            Span::styled(" INSPECT REPORT ", theme.title_style().bg(theme.bg)),
            Alignment::Left,
            theme.border_style(),
            panel_pad,
            theme,
        );

        // Reserve 1 bottom line for always-visible clickable action chips.
        let detail_rows =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(detail_inner);
        let content_area = detail_rows[0];
        let chip_area = detail_rows[1];

        let selected = self.selected_entry().cloned();
        let has_selection = selected.is_some();
        let compare_entry = self
            .compare_id
            .as_deref()
            .and_then(|cid| self.entries.iter().find(|e| e.id == cid))
            .filter(|base| selected.as_ref().is_some_and(|sel| sel.id != base.id))
            .cloned();

        let detail_lines = if let Some(entry) = selected.as_ref() {
            if let Some(base) = compare_entry.as_ref() {
                let mut lines = vec![
                    Line::from(Span::styled(
                        "COMPARE (A pinned vs B selected)",
                        theme.title_style(),
                    )),
                    Line::from(vec![
                        Span::styled("A: ", theme.subtle_style()),
                        Span::raw(format!("{} {} ({})", base.method, base.url, base.id)),
                    ]),
                    Line::from(vec![
                        Span::styled("B: ", theme.subtle_style()),
                        Span::raw(format!("{} {} ({})", entry.method, entry.url, entry.id)),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        format!("{:<10} {:>12} {:>12} {:>12}", "METRIC", "A", "B", "DELTA"),
                        theme.subtle_style(),
                    )),
                    Line::from(format!(
                        "{:<10} {:>12} {:>12} {:>+12}",
                        "Requests",
                        base.requests,
                        entry.requests,
                        entry.requests as i128 - base.requests as i128
                    )),
                    Line::from(format!(
                        "{:<10} {:>11.1}% {:>11.1}% {:>+11.1}%",
                        "OK %",
                        ok_percent(base),
                        ok_percent(entry),
                        ok_percent(entry) - ok_percent(base)
                    )),
                    Line::from(format!(
                        "{:<10} {:>10.1}ms {:>10.1}ms {:>12}",
                        "P50",
                        base.p50_service_ms,
                        entry.p50_service_ms,
                        format_delta_ms(base.p50_service_ms, entry.p50_service_ms)
                    )),
                    Line::from(format!(
                        "{:<10} {:>10.1}ms {:>10.1}ms {:>12}",
                        "P90",
                        base.p90_service_ms,
                        entry.p90_service_ms,
                        format_delta_ms(base.p90_service_ms, entry.p90_service_ms)
                    )),
                    Line::from(format!(
                        "{:<10} {:>10.1}ms {:>10.1}ms {:>12}",
                        "P95",
                        base.p95_service_ms,
                        entry.p95_service_ms,
                        format_delta_ms(base.p95_service_ms, entry.p95_service_ms)
                    )),
                    Line::from(format!(
                        "{:<10} {:>10.1}ms {:>10.1}ms {:>12}",
                        "P99",
                        base.p99_service_ms,
                        entry.p99_service_ms,
                        format_delta_ms(base.p99_service_ms, entry.p99_service_ms)
                    )),
                    Line::from(format!(
                        "{:<10} {:>10.1}ms {:>10.1}ms {:>12}",
                        "Max",
                        base.max_service_ms,
                        entry.max_service_ms,
                        format_delta_ms(base.max_service_ms, entry.max_service_ms)
                    )),
                    Line::from(format!(
                        "{:<10} {:>10.2}ms {:>10.2}ms {:>12}",
                        "Queue",
                        base.avg_queue_wait_ms,
                        entry.avg_queue_wait_ms,
                        format_delta_ms(base.avg_queue_wait_ms, entry.avg_queue_wait_ms)
                    )),
                ];
                if let Some(notice) = &self.notice {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        notice.clone(),
                        theme.warning_style(),
                    )));
                }
                lines
            } else {
                let validity_span = if entry.measurement_valid {
                    Span::styled("MEASUREMENT VALID", theme.success_style())
                } else {
                    Span::styled("MEASUREMENT INVALID", theme.invalid_badge_style())
                };
                let ok_rate = ok_percent(entry);
                let mut lines = vec![
                    Line::from(vec![
                        Span::styled("Target:   ", theme.subtle_style()),
                        Span::styled(
                            format!("{} {}", entry.method, entry.url),
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled("Schedule: ", theme.subtle_style()),
                        Span::raw(if entry.load_model == "users" {
                            format!(
                                "Closed-loop {} VUs | {}s | think {}ms",
                                entry.target, entry.duration_secs, entry.think_time_ms
                            )
                        } else {
                            format!(
                                "Open-loop {} RPS | {}s ({}↑ {}═ {}↓)",
                                entry.target,
                                entry.duration_secs,
                                entry.ramp_up_secs,
                                entry.steady_dur_secs,
                                entry.ramp_down_secs
                            )
                        }),
                    ]),
                    Line::from(vec![
                        Span::styled("Summary:  ", theme.subtle_style()),
                        Span::raw(format!(
                            "{} req | {:.1}% ok | {} fail | {} B",
                            entry.requests, ok_rate, entry.fail, entry.bytes
                        )),
                    ]),
                    Line::from(vec![
                        Span::styled("Service:  ", theme.subtle_style()),
                        Span::raw(format!(
                            "p50 {:.0} | p90 {:.0} | p95 {:.0} | p99 {:.0} | max {:.0} ms",
                            entry.p50_service_ms,
                            entry.p90_service_ms,
                            entry.p95_service_ms,
                            entry.p99_service_ms,
                            entry.max_service_ms
                        )),
                    ]),
                    Line::from(vec![
                        Span::styled("Timing:   ", theme.subtle_style()),
                        Span::raw(format!(
                            "mean {:.1}ms | queue wait {:.2}ms",
                            entry.mean_service_ms, entry.avg_queue_wait_ms
                        )),
                    ]),
                ];

                // Single-run replay sparklines when bounded samples exist.
                let spark_w = (content_area.width as usize)
                    .saturating_sub(14)
                    .clamp(8, 40);
                if !entry.sparkline_rps.is_empty() {
                    lines.push(Line::from(vec![
                        Span::styled("RPS trend:", theme.subtle_style()),
                        Span::raw(" "),
                        Span::styled(
                            mini_sparkline(&entry.sparkline_rps, spark_w),
                            Style::default().fg(theme.sparkline),
                        ),
                    ]));
                }
                if !entry.sparkline_p99_ms.is_empty() {
                    lines.push(Line::from(vec![
                        Span::styled("P99 trend:", theme.subtle_style()),
                        Span::raw(" "),
                        Span::styled(
                            mini_sparkline(&entry.sparkline_p99_ms, spark_w),
                            Style::default().fg(theme.primary),
                        ),
                    ]));
                }

                // Cross-run endpoint trend across past runs matching this URL.
                let mut matching: Vec<&HistoryEntry> =
                    self.entries.iter().filter(|e| e.url == entry.url).collect();
                if matching.len() >= 2 {
                    matching.sort_by_key(|e| e.timestamp);
                    let p99_series: Vec<u64> = matching
                        .iter()
                        .map(|e| e.p99_service_ms.max(0.0).round() as u64)
                        .collect();
                    let ok_series: Vec<u64> = matching
                        .iter()
                        .map(|e| ok_percent(e).round() as u64)
                        .collect();
                    let trend_w = (content_area.width as usize)
                        .saturating_sub(24)
                        .clamp(6, 24);
                    lines.push(Line::from(vec![
                        Span::styled(format!("Trend({}): ", matching.len()), theme.subtle_style()),
                        Span::styled(
                            mini_sparkline(&p99_series, trend_w),
                            Style::default().fg(theme.primary),
                        ),
                        Span::styled(" p99  ", theme.subtle_style()),
                        Span::styled(
                            mini_sparkline(&ok_series, trend_w.min(12)),
                            Style::default().fg(theme.success),
                        ),
                        Span::styled(" ok%", theme.subtle_style()),
                    ]));
                }

                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "Service Time Distribution (ms):",
                    theme.subtle_style(),
                )));
                let max_ms = entry.max_service_ms.max(entry.p99_service_ms).max(1.0);
                let dist_bar_w = (content_area.width as usize)
                    .saturating_sub(20)
                    .clamp(8, 28);
                for (lbl, val, color) in [
                    ("P50", entry.p50_service_ms, theme.success),
                    ("P90", entry.p90_service_ms, theme.secondary),
                    ("P95", entry.p95_service_ms, theme.warning),
                    ("P99", entry.p99_service_ms, theme.primary),
                    ("Max", entry.max_service_ms, theme.error),
                ] {
                    let len = ((val / max_ms) * dist_bar_w as f64).round() as usize;
                    let bar = "█".repeat(len.min(dist_bar_w));
                    let empty = "░".repeat(dist_bar_w.saturating_sub(len.min(dist_bar_w)));
                    lines.push(Line::from(vec![
                        Span::styled(format!("  {lbl:<3} "), theme.subtle_style()),
                        Span::styled(format!("{val:>7.1}ms "), Style::default().fg(theme.text)),
                        Span::styled(bar, Style::default().fg(color)),
                        Span::styled(empty, Style::default().fg(theme.border)),
                    ]));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(vec![
                    Span::styled("Audit:    ", theme.subtle_style()),
                    validity_span,
                    Span::raw(format!("  (dropped_scheduled={})", entry.dropped_scheduled)),
                ]));
                if let Some(rss) = entry.rss_breach_mb {
                    lines.push(Line::from(Span::styled(
                        format!("          RSS watchdog breached at {rss} MiB"),
                        theme.error_style(),
                    )));
                }
                if !entry.status_codes.is_empty() {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        "Response Codes:",
                        theme.subtle_style(),
                    )));
                    let total = entry.requests.max(1);
                    let mut codes: Vec<_> = entry.status_codes.iter().collect();
                    codes.sort_by_key(|(c, _)| **c);
                    let max_bar = (content_area.width as usize).saturating_sub(24).min(24);
                    for (code, count) in codes.into_iter().take(6) {
                        let pct = (*count as f64 / total as f64) * 100.0;
                        let bar_len = ((pct / 100.0) * max_bar as f64).round() as usize;
                        let code_style = if *code >= 200 && *code < 300 {
                            Style::default().fg(theme.success)
                        } else if *code >= 400 {
                            Style::default().fg(theme.error)
                        } else {
                            Style::default().fg(theme.warning)
                        };
                        lines.push(Line::from(vec![
                            Span::styled(format!("  {code:>3} "), code_style),
                            Span::raw(format!("{count:>6} ({pct:>5.1}%) ")),
                            Span::styled(
                                "█".repeat(bar_len.min(max_bar)),
                                Style::default().fg(theme.secondary),
                            ),
                        ]));
                    }
                }
                if let Some(notice) = &self.notice {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        notice.clone(),
                        theme.warning_style(),
                    )));
                }
                lines
            }
        } else {
            vec![
                Line::from(Span::styled(
                    "Select a run to inspect.",
                    theme.subtle_style(),
                )),
                Line::from(Span::styled(
                    "Store: $XDG_DATA_HOME/rustress/runs/",
                    theme.subtle_style(),
                )),
            ]
        };

        frame.render_widget(
            Paragraph::new(detail_lines)
                .style(surface_style)
                .wrap(Wrap { trim: false }),
            content_area,
        );

        // Always-visible clickable action chips.
        let chips = [
            ("[Load]", HistoryHit::Load),
            ("[Export]", HistoryHit::Export),
            ("[Compare]", HistoryHit::Compare),
            ("[Delete]", HistoryHit::Delete),
        ];
        let mut chip_spans = Vec::new();
        let mut cx = chip_area.x;
        for (label, hit) in chips {
            let w = label.chars().count() as u16;
            if cx + w > chip_area.x + chip_area.width {
                break;
            }
            let style = if has_selection {
                if hit == HistoryHit::Delete {
                    Style::default()
                        .fg(theme.error)
                        .bg(theme.highlight)
                        .add_modifier(Modifier::BOLD)
                } else if hit == HistoryHit::Compare && self.compare_id.is_some() {
                    theme.tab_active_style()
                } else {
                    Style::default()
                        .fg(theme.secondary)
                        .bg(theme.highlight)
                        .add_modifier(Modifier::BOLD)
                }
            } else {
                Style::default().fg(theme.subtle).bg(theme.surface)
            };
            chip_spans.push(Span::styled(label, style));
            self.hit_rects.push((
                hit,
                Rect {
                    x: cx,
                    y: chip_area.y,
                    width: w,
                    height: 1,
                },
            ));
            cx += w;
            if cx < chip_area.x + chip_area.width {
                chip_spans.push(Span::raw(" "));
                cx += 1;
            }
        }
        frame.render_widget(
            Paragraph::new(Line::from(chip_spans)).style(surface_style),
            chip_area,
        );

        if let Some(modal) = self.pending_delete.clone() {
            self.render_delete_modal(frame, theme, &modal);
        }
    }

    fn render_delete_modal(
        &mut self,
        frame: &mut Frame<'_>,
        theme: &Theme,
        modal: &HistoryDeleteModal,
    ) {
        let frame_area = frame.area();
        let popup_w = 48u16.min(frame_area.width.saturating_sub(2));
        let popup_h = 6u16.min(frame_area.height.saturating_sub(2));
        let popup = Rect {
            x: frame_area.x + frame_area.width.saturating_sub(popup_w) / 2,
            y: frame_area.y + frame_area.height.saturating_sub(popup_h) / 2,
            width: popup_w,
            height: popup_h,
        };
        self.modal_area = popup;
        dim_backdrop(frame, frame_area, popup, theme);
        frame.render_widget(Clear, popup);

        let surface = Style::default().bg(theme.surface).fg(theme.text);
        let block = Block::default()
            .title(Span::styled(" Confirm delete ", theme.title_style()))
            .borders(Borders::ALL)
            .border_style(theme.focused_border_style())
            .padding(Padding::horizontal(1))
            .style(surface);
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        if inner.height < 2 || inner.width < 12 {
            return;
        }
        let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
        let prompt = format!("Delete run \"{}\"?", modal.label);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                prompt
                    .chars()
                    .take(inner.width as usize)
                    .collect::<String>(),
                surface,
            )))
            .alignment(Alignment::Center)
            .style(surface),
            rows[0],
        );
        let cols = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(rows[1]);
        let active = theme.tab_active_style();
        let inactive = Style::default().fg(theme.subtle).bg(theme.highlight);
        frame.render_widget(
            Paragraph::new(Span::styled(
                "[No]",
                if modal.confirm_yes { inactive } else { active },
            ))
            .alignment(Alignment::Center)
            .style(surface),
            cols[0],
        );
        frame.render_widget(
            Paragraph::new(Span::styled(
                "[Yes]",
                if modal.confirm_yes { active } else { inactive },
            ))
            .alignment(Alignment::Center)
            .style(surface),
            cols[1],
        );
        self.hit_rects.push((HistoryHit::ConfirmNo, cols[0]));
        self.hit_rects.push((HistoryHit::ConfirmYes, cols[1]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::Config;
    use crate::core::snapshot::StatsSnapshot;

    #[test]
    fn history_view_lists_deletes_and_reloads() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = HistoryStore::new(dir.path().join("runs"));
        let cfg = Config {
            url: "http://127.0.0.1:8080/ok".to_string(),
            target_rps: 250,
            steady_dur_secs: 5,
            ..Default::default()
        };
        let snap = StatsSnapshot {
            requests: 500,
            success: 500,
            ..StatsSnapshot::default()
        };
        let entry = HistoryEntry::from_run(&cfg, &snap);
        let id = entry.id.clone();
        store.save(&entry).expect("save");

        let mut view = HistoryView::new(Some(store));
        assert_eq!(view.entries.len(), 1);
        assert_eq!(
            view.handle_key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('r'),
                crossterm::event::KeyModifiers::NONE
            )),
            HistoryAction::ReloadConfig(id)
        );
        view.delete_selected();
        assert!(view.entries.is_empty());
    }

    #[test]
    fn empty_state_fits_the_left_panel_at_120x34() {
        let mut view = HistoryView::new(None);
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(120, 34);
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
            .map(|cell| cell.symbol())
            .collect();
        assert!(text.contains("No saved runs yet."), "{text}");
        assert!(
            text.contains("Run one in [2] Dashboard."),
            "the empty-state copy must fit, not clip mid-word: {text}"
        );
        for chip in ["[Load]", "[Export]", "[Compare]", "[Delete]"] {
            assert!(text.contains(chip), "missing chip {chip}: {text}");
        }
    }

    #[test]
    fn destructive_delete_requires_confirmation_and_esc_cancels() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let dir = tempfile::tempdir().expect("temp dir");
        let store = HistoryStore::new(dir.path().join("runs"));
        let cfg = Config {
            url: "http://127.0.0.1:8080/keep".to_string(),
            ..Default::default()
        };
        let snap = StatsSnapshot {
            requests: 10,
            success: 10,
            ..StatsSnapshot::default()
        };
        store
            .save(&HistoryEntry::from_run(&cfg, &snap))
            .expect("save");
        let mut view = HistoryView::new(Some(store));

        // Pressing `d` opens modal defaulting to No; entry stays untouched.
        view.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(
            view.pending_delete.as_ref().is_some_and(|m| !m.confirm_yes),
            "delete modal must default to No"
        );
        assert_eq!(view.entries.len(), 1);

        // Esc cancels without deleting.
        view.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(view.pending_delete.is_none());
        assert_eq!(view.entries.len(), 1);

        // `d` then `Enter` on default `No` also cancels.
        view.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        view.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(view.entries.len(), 1);

        // `d` then `y` confirms delete.
        view.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        view.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(view.entries.is_empty());
    }

    #[test]
    fn filter_compare_and_replay_sparklines_render() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let dir = tempfile::tempdir().expect("temp dir");
        let store = HistoryStore::new(dir.path().join("runs"));
        let cfg_a = Config {
            url: "http://127.0.0.1:8080/alpha".to_string(),
            method: "GET".to_string(),
            ..Default::default()
        };
        let cfg_b = Config {
            url: "http://127.0.0.1:8080/beta".to_string(),
            method: "POST".to_string(),
            ..Default::default()
        };
        let snap_a = StatsSnapshot {
            requests: 100,
            success: 99,
            p50_service_ms: 10.0,
            p99_service_ms: 40.0,
            ..StatsSnapshot::default()
        };
        let snap_b = StatsSnapshot {
            requests: 120,
            success: 120,
            p50_service_ms: 8.0,
            p99_service_ms: 25.0,
            ..StatsSnapshot::default()
        };
        let entry_a =
            HistoryEntry::from_run(&cfg_a, &snap_a).with_sparklines(&[10, 20, 30, 25], &[5, 12, 9]);
        let mut entry_b =
            HistoryEntry::from_run(&cfg_b, &snap_b).with_sparklines(&[15, 25, 35], &[4, 8, 6]);
        entry_b.timestamp = entry_a.timestamp + 1;
        entry_b.id = format!("{}-000000001", entry_b.timestamp);
        store.save(&entry_a).expect("save a");
        store.save(&entry_b).expect("save b");

        let mut view = HistoryView::new(Some(store));
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(120, 34);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");

        // Replay sparklines visible on selected entry.
        terminal
            .draw(|frame| view.render(frame, frame.area(), &theme))
            .expect("draw");
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("RPS trend:"), "{text}");
        assert!(text.contains("P99 trend:"), "{text}");

        // Compare two runs side-by-side.
        view.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        view.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        terminal
            .draw(|frame| view.render(frame, frame.area(), &theme))
            .expect("draw compare");
        let cmp_text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(
            cmp_text.contains("COMPARE (A pinned vs B selected)"),
            "{cmp_text}"
        );

        // Filter narrows to matching method/URL.
        view.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        for ch in "alpha".chars() {
            view.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        view.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(view.filtered_entries().len(), 1);
        assert!(view.filtered_entries()[0].url.contains("alpha"));
    }
}
