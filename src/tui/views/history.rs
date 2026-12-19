//! View 3 `[3] History & Reports` (ADR-0009, TU-21/TU-23/TU-24).
//!
//! Lists saved run summaries from the bounded local [`HistoryStore`],
//! displays detailed telemetry in an inspect pane, and supports:
//! - `Up`/`Down` / mouse wheel: select entry
//! - `Click`/`Enter`: select and inspect run in place (stays in History)
//! - `r`: load entry configuration back into `[1] Setup`
//! - `d`/`Delete`: delete selected entry from the store
//! - `e`: export selected entry as JSON in the current directory

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use super::helpers::horizontal_chunks;
use crate::history::{HistoryEntry, HistoryStore};
use crate::tui::theme::Theme;

/// Action returned by [`HistoryView::handle_key`] to `App`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryAction {
    None,
    ReloadConfig(String),
    Notice(String),
}

/// Interactive state for the History & Reports view.
pub struct HistoryView {
    pub store: Option<HistoryStore>,
    pub entries: Vec<HistoryEntry>,
    pub selected: usize,
    pub scroll: usize,
    pub row_rects: Vec<Rect>,
    pub notice: Option<String>,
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

impl HistoryView {
    pub fn new(store: Option<HistoryStore>) -> Self {
        let entries = store.as_ref().map(HistoryStore::list).unwrap_or_default();
        Self {
            store,
            entries,
            selected: 0,
            scroll: 0,
            row_rects: Vec::new(),
            notice: None,
        }
    }

    pub fn refresh(&mut self) {
        if let Some(store) = &self.store {
            self.entries = store.list();
            if self.entries.is_empty() {
                self.selected = 0;
                self.scroll = 0;
            } else if self.selected >= self.entries.len() {
                self.selected = self.entries.len() - 1;
            }
        }
    }

    pub fn selected_entry(&self) -> Option<&HistoryEntry> {
        self.entries.get(self.selected)
    }

    pub fn select_next(&mut self) {
        if !self.entries.is_empty() {
            self.selected = (self.selected + 1).min(self.entries.len() - 1);
        }
    }

    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn delete_selected(&mut self) -> HistoryAction {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return HistoryAction::None;
        };
        let Some(store) = &self.store else {
            return HistoryAction::Notice("history store unavailable".to_string());
        };
        match store.delete(&entry.id) {
            Ok(()) => {
                self.refresh();
                let msg = format!("Deleted run {}", entry.id);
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

    pub fn export_selected(&mut self) -> HistoryAction {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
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

    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> HistoryAction {
        use crossterm::event::KeyCode;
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
            KeyCode::Char('r') => {
                if let Some(entry) = self.selected_entry() {
                    HistoryAction::ReloadConfig(entry.id.clone())
                } else {
                    HistoryAction::None
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => self.delete_selected(),
            KeyCode::Char('e') => self.export_selected(),
            _ => HistoryAction::None,
        }
    }

    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        use crossterm::event::{MouseButton, MouseEventKind};
        match mouse.kind {
            MouseEventKind::ScrollDown => self.select_next(),
            MouseEventKind::ScrollUp => self.select_prev(),
            MouseEventKind::Down(MouseButton::Left) => {
                for (row, rect) in self.row_rects.iter().enumerate() {
                    let inside = mouse.column >= rect.x
                        && mouse.column < rect.x.saturating_add(rect.width)
                        && mouse.row >= rect.y
                        && mouse.row < rect.y.saturating_add(rect.height);
                    if inside {
                        let idx = self.scroll + row;
                        if idx < self.entries.len() {
                            self.selected = idx;
                        }
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        let cols = horizontal_chunks(
            area,
            vec![Constraint::Percentage(44), Constraint::Percentage(56)],
        );

        let surface_style = Style::default().bg(theme.surface).fg(theme.text);
        let list_title = format!(" SAVED RUNS ({}) ", self.entries.len());
        let list_block = Block::default()
            .title(Span::styled(list_title, theme.title_style()))
            .borders(Borders::ALL)
            .border_style(theme.border_style())
            .style(surface_style);
        let list_inner = list_block.inner(cols[0]);
        let visible = list_inner.height.saturating_sub(1) as usize;
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if visible > 0 && self.selected >= self.scroll + visible {
            self.scroll = self.selected + 1 - visible;
        }

        self.row_rects.clear();
        let mut list_lines: Vec<Line> = Vec::new();
        list_lines.push(Line::from(Span::styled(
            "  ST   TARGET        LOAD       OK%   P50",
            theme.subtle_style(),
        )));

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
            for (row, entry) in self
                .entries
                .iter()
                .skip(self.scroll)
                .take(visible)
                .enumerate()
            {
                let is_selected = self.scroll + row == self.selected;
                let marker = if is_selected { "> " } else { "  " };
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
                let ok_pct = if entry.requests > 0 {
                    entry.success as f64 / entry.requests as f64 * 100.0
                } else {
                    0.0
                };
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
                    y: list_inner.y + 1 + row as u16,
                    width: list_inner.width,
                    height: 1,
                });
            }
        }
        frame.render_widget(
            Paragraph::new(list_lines)
                .style(surface_style)
                .block(list_block),
            cols[0],
        );

        let detail_block = Block::default()
            .title(Span::styled(" INSPECT REPORT ", theme.title_style()))
            .borders(Borders::ALL)
            .border_style(theme.border_style())
            .style(surface_style);
        let detail_inner = detail_block.inner(cols[1]);

        let detail_lines = if let Some(entry) = self.selected_entry() {
            let validity_span = if entry.measurement_valid {
                Span::styled("MEASUREMENT VALID", theme.success_style())
            } else {
                Span::styled("MEASUREMENT INVALID", theme.invalid_badge_style())
            };
            let ok_rate = if entry.requests > 0 {
                entry.success as f64 / entry.requests as f64 * 100.0
            } else {
                0.0
            };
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
                Line::from(""),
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
                Line::from(""),
                Line::from(Span::styled(
                    "Service Time Distribution (ms):",
                    theme.subtle_style(),
                )),
            ];
            let max_ms = entry.max_service_ms.max(entry.p99_service_ms).max(1.0);
            let dist_bar_w = (detail_inner.width as usize)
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
                let max_bar = (detail_inner.width as usize).saturating_sub(24).min(24);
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
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "[Click/Enter] Inspect  [r] Load  [e] Export  [d] Delete",
                theme.subtle_style(),
            )));
            lines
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
                .block(detail_block)
                .wrap(Wrap { trim: false }),
            cols[1],
        );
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
    }
}
