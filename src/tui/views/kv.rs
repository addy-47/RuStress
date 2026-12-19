//! Compact key/value row editor shared by the Setup Params and Vars tabs.
//!
//! Mirrors the structured header editor (`headers.rs`) without header-name
//! validation: query parameters and declarative template variables accept
//! arbitrary keys. Values are ordinary text; `{{key}}` substitution happens
//! once, in `RunnerView::get_config`.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use tui_input::backend::crossterm::EventHandler;
use tui_input::{Input, InputRequest};

use crate::tui::theme::Theme;

/// Which cell of a key/value row owns text input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KvCell {
    Key,
    Value,
}

/// One editable key/value row.
#[derive(Debug, Clone)]
pub struct KvRow {
    pub enabled: bool,
    pub key: Input,
    pub value: Input,
}

impl KvRow {
    fn new(key: &str, value: &str) -> Self {
        Self {
            enabled: true,
            key: Input::new(key.to_string()),
            value: Input::new(value.to_string()),
        }
    }
}

/// A clickable region recorded during render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KvHit {
    Row { index: usize, cell: KvCell },
    Toggle(usize),
    Add,
    Delete,
}

/// Whether a key was consumed by the editor or should keep travelling
/// (Tab/Shift+Tab still change the focused form field).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KvOutcome {
    Handled,
    FallThrough,
}

/// The key/value rows plus their editing state.
pub struct KeyValueEditor {
    pub rows: Vec<KvRow>,
    pub selected: usize,
    pub cell: KvCell,
    pub editing: bool,
    pub hits: Vec<(KvHit, Rect)>,
    pub scroll: usize,
    label: &'static str,
    empty_hint: &'static str,
}

impl KeyValueEditor {
    pub fn new(label: &'static str, empty_hint: &'static str) -> Self {
        Self {
            rows: Vec::new(),
            selected: 0,
            cell: KvCell::Key,
            editing: false,
            hits: Vec::new(),
            scroll: 0,
            label,
            empty_hint,
        }
    }

    /// Replace every row from `(key, value)` pairs.
    pub fn set_pairs(&mut self, pairs: &[(&str, &str)]) {
        self.rows = pairs
            .iter()
            .map(|(key, value)| KvRow::new(key, value))
            .collect();
        self.selected = 0;
        self.cell = KvCell::Key;
        self.editing = false;
        self.scroll = 0;
    }

    /// Enabled, non-empty rows as `(key, value)` pairs.
    pub fn pairs(&self) -> Vec<(String, String)> {
        self.rows
            .iter()
            .filter(|row| row.enabled)
            .filter_map(|row| {
                let key = row.key.value().trim();
                (!key.is_empty()).then(|| (key.to_string(), row.value.value().to_string()))
            })
            .collect()
    }

    /// Rows that carry a key (enabled or not), for the tab counter.
    pub fn effective_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.enabled && !row.key.value().trim().is_empty())
            .count()
    }

    /// Add an empty row and select it for editing.
    pub fn add_row(&mut self) {
        self.rows.push(KvRow::new("", ""));
        self.selected = self.rows.len() - 1;
        self.cell = KvCell::Key;
        self.editing = true;
    }

    /// Delete the selected row.
    pub fn delete_selected(&mut self) {
        if self.selected < self.rows.len() {
            self.rows.remove(self.selected);
            if self.selected >= self.rows.len() && !self.rows.is_empty() {
                self.selected = self.rows.len() - 1;
            }
            self.editing = false;
        }
    }

    /// Handle one key while this editor is focused.
    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> KvOutcome {
        use crossterm::event::KeyCode;

        if self.editing {
            match key.code {
                KeyCode::Enter => {
                    self.editing = false;
                    if self.cell == KvCell::Key {
                        self.cell = KvCell::Value;
                        self.editing = true;
                    } else if self.selected + 1 < self.rows.len() {
                        self.selected += 1;
                        self.cell = KvCell::Key;
                    }
                    return KvOutcome::Handled;
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.editing = false;
                    return KvOutcome::FallThrough;
                }
                KeyCode::Esc => {
                    self.editing = false;
                    return KvOutcome::Handled;
                }
                KeyCode::Up | KeyCode::Down => {
                    self.editing = false;
                }
                _ => {
                    if let Some(row) = self.rows.get_mut(self.selected) {
                        let input = match self.cell {
                            KvCell::Key => &mut row.key,
                            KvCell::Value => &mut row.value,
                        };
                        input.handle_event(&crossterm::event::Event::Key(key));
                    }
                    return KvOutcome::Handled;
                }
            }
        }

        match key.code {
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                KvOutcome::Handled
            }
            KeyCode::Down => {
                if self.selected + 1 < self.rows.len() {
                    self.selected += 1;
                }
                KvOutcome::Handled
            }
            KeyCode::Left => {
                self.cell = KvCell::Key;
                KvOutcome::Handled
            }
            KeyCode::Right => {
                self.cell = KvCell::Value;
                KvOutcome::Handled
            }
            KeyCode::Enter => {
                if self.rows.is_empty() {
                    self.add_row();
                } else {
                    self.selected = self.selected.min(self.rows.len() - 1);
                    self.editing = true;
                }
                KvOutcome::Handled
            }
            KeyCode::Char(' ') => {
                if let Some(row) = self.rows.get_mut(self.selected) {
                    row.enabled = !row.enabled;
                }
                KvOutcome::Handled
            }
            KeyCode::Char('a') | KeyCode::Char('+') => {
                self.add_row();
                KvOutcome::Handled
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                self.delete_selected();
                KvOutcome::Handled
            }
            KeyCode::Tab | KeyCode::BackTab => KvOutcome::FallThrough,
            _ => KvOutcome::Handled,
        }
    }

    /// Insert pasted text into the selected cell, creating a row when empty.
    /// A pasted `key = value` line on an empty row fills both cells. Line
    /// breaks fold to spaces; paste is never replayed as keys.
    pub fn insert_text(&mut self, text: &str) {
        if self.rows.is_empty() {
            self.rows.push(KvRow::new("", ""));
            self.selected = 0;
            self.cell = KvCell::Key;
        }
        self.selected = self.selected.min(self.rows.len() - 1);
        let empty = self
            .rows
            .get(self.selected)
            .is_some_and(|row| row.key.value().is_empty() && row.value.value().is_empty());
        if empty && let Some((key, value)) = text.split_once('=') {
            if let Some(row) = self.rows.get_mut(self.selected) {
                row.key = Input::new(key.trim().to_string());
                row.value = Input::new(value.trim().to_string());
            }
            return;
        }
        if let Some(row) = self.rows.get_mut(self.selected) {
            let input = match self.cell {
                KvCell::Key => &mut row.key,
                KvCell::Value => &mut row.value,
            };
            for ch in text.chars() {
                let ch = match ch {
                    '\n' | '\r' | '\t' => ' ',
                    other => other,
                };
                if !ch.is_control() {
                    input.handle(InputRequest::InsertChar(ch));
                }
            }
        }
    }

    /// Handle a mouse click against the last rendered hit rects.
    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> bool {
        use crossterm::event::{MouseButton, MouseEventKind};
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return false;
        }
        let hits = self.hits.clone();
        for (hit, rect) in hits {
            if !contains(rect, mouse.column, mouse.row) {
                continue;
            }
            match hit {
                KvHit::Row { index, cell } => {
                    self.selected = index;
                    self.cell = cell;
                    self.editing = true;
                }
                KvHit::Toggle(index) => {
                    if let Some(row) = self.rows.get_mut(index) {
                        row.enabled = !row.enabled;
                    }
                }
                KvHit::Add => self.add_row(),
                KvHit::Delete => self.delete_selected(),
            }
            return true;
        }
        false
    }

    /// Render the editor inside `area`; returns the used height.
    pub fn render(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        focused: bool,
    ) -> u16 {
        self.hits.clear();
        if area.height == 0 || area.width == 0 {
            return 0;
        }
        let surface = Style::default().bg(theme.surface).fg(theme.text);
        frame.render_widget(
            Block::default().style(Style::default().bg(theme.surface)),
            area,
        );
        let mut y = area.y;
        let bottom = area.y + area.height;

        // Action row: label plus add/delete chips.
        let mut title_spans = vec![
            Span::styled(
                if focused { "> " } else { "  " },
                Style::default().fg(theme.primary),
            ),
            Span::styled(
                format!("{} ", self.label),
                if focused {
                    theme.title_style()
                } else {
                    theme.subtle_style()
                },
            ),
        ];
        let mut x = area.x + 2 + self.label.chars().count() as u16 + 1;
        for (label, hit) in [("[+ Add]", KvHit::Add), ("[Del]", KvHit::Delete)] {
            let width = label.chars().count() as u16;
            if x + width < area.x + area.width {
                let style = Style::default().fg(theme.secondary).bg(theme.highlight);
                title_spans.push(Span::styled(label, style));
                title_spans.push(Span::raw(" "));
                self.hits.push((
                    hit,
                    Rect {
                        x,
                        y,
                        width,
                        height: 1,
                    },
                ));
                x += width + 1;
            }
        }
        frame.render_widget(
            Paragraph::new(Line::from(title_spans)).style(surface),
            Rect {
                x: area.x,
                y,
                width: area.width,
                height: 1,
            },
        );
        y += 1;

        // Keep the selected row in view.
        let row_space = bottom.saturating_sub(y) as usize;
        if row_space > 0 {
            if self.selected < self.scroll {
                self.scroll = self.selected;
            }
            if self.selected >= self.scroll + row_space {
                self.scroll = self.selected + 1 - row_space;
            }
        }

        if self.rows.is_empty() {
            if y < bottom {
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        format!("  {}", self.empty_hint),
                        theme.subtle_style(),
                    )))
                    .style(surface),
                    Rect {
                        x: area.x,
                        y,
                        width: area.width,
                        height: 1,
                    },
                );
            }
            return (y + 1 - area.y).min(area.height);
        }

        let mut row_y = y;
        for index in self.scroll..self.rows.len() {
            if row_y >= bottom {
                break;
            }
            let row = &self.rows[index];
            let is_selected = focused && index == self.selected;
            let row_bg = if is_selected {
                theme.highlight
            } else {
                theme.surface
            };
            let marker = if is_selected { ">" } else { " " };
            let checkbox = if row.enabled { "[x]" } else { "[ ]" };
            let checkbox_style = if row.enabled {
                Style::default().fg(theme.success).bg(row_bg)
            } else {
                Style::default().fg(theme.subtle).bg(row_bg)
            };
            let key_text = row.key.value().to_string();
            let value_text = row.value.value().to_string();
            let key_style = cell_style(
                theme,
                is_selected && self.cell == KvCell::Key,
                row.enabled,
                row_bg,
            );
            let value_style = cell_style(
                theme,
                is_selected && self.cell == KvCell::Value,
                row.enabled,
                row_bg,
            );
            let line = Line::from(vec![
                Span::styled(
                    format!("{marker} "),
                    Style::default().fg(theme.primary).bg(row_bg),
                ),
                Span::styled(checkbox, checkbox_style),
                Span::raw(" "),
                Span::styled(key_text.clone(), key_style),
                Span::styled(" = ", Style::default().fg(theme.subtle).bg(row_bg)),
                Span::styled(value_text, value_style),
            ]);
            frame.render_widget(
                Paragraph::new(line).style(Style::default().bg(row_bg)),
                Rect {
                    x: area.x,
                    y: row_y,
                    width: area.width,
                    height: 1,
                },
            );
            self.hits.push((
                KvHit::Toggle(index),
                Rect {
                    x: area.x + 2,
                    y: row_y,
                    width: 3,
                    height: 1,
                },
            ));
            let key_width = key_text.chars().count() as u16;
            let value_x = 6u16.saturating_add(key_width).saturating_add(3);
            self.hits.push((
                KvHit::Row {
                    index,
                    cell: KvCell::Key,
                },
                Rect {
                    x: area.x + 6,
                    y: row_y,
                    width: key_width.max(1),
                    height: 1,
                },
            ));
            self.hits.push((
                KvHit::Row {
                    index,
                    cell: KvCell::Value,
                },
                Rect {
                    x: area.x.saturating_add(value_x),
                    y: row_y,
                    width: area.width.saturating_sub(value_x),
                    height: 1,
                },
            ));
            if is_selected && self.editing {
                let input = match self.cell {
                    KvCell::Key => &row.key,
                    KvCell::Value => &row.value,
                };
                let prefix = match self.cell {
                    KvCell::Key => 6u16,
                    KvCell::Value => value_x,
                };
                if prefix < area.width {
                    let max_col = area.width.saturating_sub(prefix + 1);
                    let col = (input.visual_cursor() as u16).min(max_col);
                    frame.set_cursor_position((area.x + prefix + col, row_y));
                }
            }
            row_y += 1;
        }

        (row_y - area.y).min(area.height)
    }
}

fn cell_style(theme: &Theme, focused: bool, enabled: bool, row_bg: ratatui::style::Color) -> Style {
    if focused {
        theme.focused_field_style()
    } else if enabled {
        Style::default().fg(theme.text).bg(row_bg)
    } else {
        Style::default()
            .fg(theme.subtle)
            .bg(row_bg)
            .add_modifier(Modifier::DIM)
    }
}

fn contains(rect: Rect, column: u16, row: u16) -> bool {
    column >= rect.x
        && column < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn pairs_skip_disabled_and_empty_rows() {
        let mut editor = KeyValueEditor::new("Params", "none");
        editor.set_pairs(&[("a", "1"), ("b", "2")]);
        editor.rows[1].enabled = false;
        editor.add_row();
        assert_eq!(editor.pairs(), vec![("a".to_string(), "1".to_string())]);
        assert_eq!(editor.effective_count(), 1);
    }

    #[test]
    fn enter_edits_key_then_value_and_tab_falls_through() {
        let mut editor = KeyValueEditor::new("Vars", "none");
        editor.add_row();
        editor.editing = false;
        assert_eq!(editor.handle_key(key(KeyCode::Enter)), KvOutcome::Handled);
        assert!(editor.editing);
        editor.handle_key(key(KeyCode::Char('x')));
        assert_eq!(editor.rows[0].key.value(), "x");
        editor.handle_key(key(KeyCode::Enter));
        assert_eq!(editor.cell, KvCell::Value);
        assert!(editor.editing);
        assert_eq!(editor.handle_key(key(KeyCode::Tab)), KvOutcome::FallThrough);
        assert!(!editor.editing);
    }

    #[test]
    fn pasted_pair_fills_an_empty_row() {
        let mut editor = KeyValueEditor::new("Params", "none");
        editor.insert_text("page = 2");
        assert_eq!(editor.rows[0].key.value(), "page");
        assert_eq!(editor.rows[0].value.value(), "2");
    }
}
