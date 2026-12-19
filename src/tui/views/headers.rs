//! Structured Headers key/value editor with a quick preset picker (L4-T2).
//!
//! Replaces the single-line Headers input with compact `[x] Key: Value` rows.
//! Header values are credentials: errors name the row and the rule, never a
//! value.

use indexmap::IndexMap;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use reqwest::header::{HeaderName, HeaderValue};
use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;

use crate::tui::theme::Theme;

/// Quick-picker presets: `(key, value prefix)`.
pub const HEADER_PRESETS: [(&str, &str); 5] = [
    ("Authorization", "Bearer "),
    ("Content-Type", "application/json"),
    ("Accept", "application/json"),
    ("X-API-Key", ""),
    ("Cookie", ""),
];

/// Which cell of a header row owns text input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderCell {
    Key,
    Value,
}

/// One editable header row.
#[derive(Debug, Clone)]
pub struct HeaderRow {
    pub enabled: bool,
    pub key: Input,
    pub value: Input,
}

impl HeaderRow {
    fn new(key: &str, value: &str) -> Self {
        Self {
            enabled: true,
            key: Input::new(key.to_string()),
            value: Input::new(value.to_string()),
        }
    }

    fn text(&self) -> String {
        format!("{}: {}", self.key.value(), self.value.value())
    }
}

/// A clickable region recorded during render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderHit {
    Row { index: usize, cell: HeaderCell },
    Toggle(usize),
    Add,
    Delete,
    Picker,
    Preset(usize),
}

/// Whether a key was consumed by the editor or should keep travelling
/// (Tab/Shift+Tab still change the focused form field).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderOutcome {
    Handled,
    FallThrough,
}

/// The header rows plus their editing state.
pub struct HeaderEditor {
    pub rows: Vec<HeaderRow>,
    pub selected: usize,
    pub cell: HeaderCell,
    pub editing: bool,
    /// Selected preset while the quick picker is open.
    pub picker: Option<usize>,
    pub hits: Vec<(HeaderHit, Rect)>,
    pub scroll: usize,
}

impl Default for HeaderEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl HeaderEditor {
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            selected: 0,
            cell: HeaderCell::Key,
            editing: false,
            picker: None,
            hits: Vec::new(),
            scroll: 0,
        }
    }

    /// Replace every row from a header map (config, history, cURL import).
    pub fn set_map(&mut self, headers: &IndexMap<String, String>) {
        self.rows = headers
            .iter()
            .map(|(name, value)| HeaderRow::new(name, value))
            .collect();
        self.selected = 0;
        self.cell = HeaderCell::Key;
        self.editing = false;
        self.picker = None;
        self.scroll = 0;
    }

    /// Replace every row from `Key: Value` lines (legacy mirror edits).
    pub fn set_text(&mut self, text: &str) -> Result<(), Vec<String>> {
        let mut rows = Vec::new();
        let mut errors = Vec::new();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let Some((name, value)) = line.split_once(':') else {
                errors.push("header must be 'Key: Value'".to_string());
                continue;
            };
            let name = name.trim();
            if HeaderName::from_bytes(name.as_bytes()).is_err() {
                errors.push("invalid header name".to_string());
                continue;
            }
            rows.push(HeaderRow::new(name, value.trim()));
        }
        self.rows = rows;
        self.selected = 0;
        self.cell = HeaderCell::Key;
        self.editing = false;
        self.picker = None;
        self.scroll = 0;
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// `Key: Value` lines for the compatibility mirror input.
    pub fn to_text(&self) -> String {
        self.rows
            .iter()
            .filter(|row| {
                row.enabled && !(row.key.value().is_empty() && row.value.value().is_empty())
            })
            .map(HeaderRow::text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Enabled, non-empty rows as a header map.
    pub fn to_map(&self) -> Result<IndexMap<String, String>, Vec<String>> {
        let mut map = IndexMap::new();
        let mut errors = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            if !row.enabled {
                continue;
            }
            let key = row.key.value().trim();
            let value = row.value.value().trim();
            if key.is_empty() {
                if !value.is_empty() {
                    errors.push(format!("header row {}: key is empty", index + 1));
                }
                continue;
            }
            if HeaderName::from_bytes(key.as_bytes()).is_err() {
                errors.push(format!("header row {}: invalid header name", index + 1));
                continue;
            }
            if HeaderValue::from_str(value).is_err() {
                errors.push(format!(
                    "header row {}: value has invalid characters",
                    index + 1
                ));
                continue;
            }
            map.insert(key.to_string(), value.to_string());
        }
        if errors.is_empty() {
            Ok(map)
        } else {
            Err(errors)
        }
    }

    /// Add an empty row and select it for editing.
    pub fn add_row(&mut self) {
        self.rows.push(HeaderRow::new("", ""));
        self.selected = self.rows.len() - 1;
        self.cell = HeaderCell::Key;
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

    fn apply_preset(&mut self, preset: usize) {
        let Some((key, value_prefix)) = HEADER_PRESETS.get(preset).copied() else {
            return;
        };
        let target = if self.rows.is_empty() {
            self.rows.push(HeaderRow::new("", ""));
            0
        } else {
            self.selected.min(self.rows.len() - 1)
        };
        self.rows[target].enabled = true;
        self.rows[target].key = Input::new(key.to_string());
        self.rows[target].value = Input::new(value_prefix.to_string());
        self.selected = target;
        self.cell = HeaderCell::Value;
        self.editing = true;
        self.picker = None;
    }

    /// Handle one key while the Headers field is focused.
    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> HeaderOutcome {
        use crossterm::event::KeyCode;

        if let Some(preset) = self.picker {
            match key.code {
                KeyCode::Up => {
                    self.picker = Some(preset.saturating_sub(1));
                    return HeaderOutcome::Handled;
                }
                KeyCode::Down => {
                    self.picker = Some((preset + 1).min(HEADER_PRESETS.len() - 1));
                    return HeaderOutcome::Handled;
                }
                KeyCode::Enter => {
                    self.apply_preset(preset);
                    return HeaderOutcome::Handled;
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.picker = None;
                    return HeaderOutcome::FallThrough;
                }
                KeyCode::Esc => {
                    self.picker = None;
                    return HeaderOutcome::Handled;
                }
                _ => {
                    self.picker = None;
                }
            }
        }

        if self.editing {
            match key.code {
                KeyCode::Enter => {
                    self.editing = false;
                    if self.cell == HeaderCell::Key {
                        self.cell = HeaderCell::Value;
                        self.editing = true;
                    } else if self.selected + 1 < self.rows.len() {
                        self.selected += 1;
                        self.cell = HeaderCell::Key;
                    }
                    return HeaderOutcome::Handled;
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.editing = false;
                    return HeaderOutcome::FallThrough;
                }
                KeyCode::Esc => {
                    self.editing = false;
                    return HeaderOutcome::Handled;
                }
                KeyCode::Up | KeyCode::Down => {
                    self.editing = false;
                }
                _ => {
                    if let Some(row) = self.rows.get_mut(self.selected) {
                        let input = match self.cell {
                            HeaderCell::Key => &mut row.key,
                            HeaderCell::Value => &mut row.value,
                        };
                        input.handle_event(&crossterm::event::Event::Key(key));
                    }
                    return HeaderOutcome::Handled;
                }
            }
        }

        match key.code {
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                HeaderOutcome::Handled
            }
            KeyCode::Down => {
                if self.selected + 1 < self.rows.len() {
                    self.selected += 1;
                }
                HeaderOutcome::Handled
            }
            KeyCode::Left => {
                self.cell = HeaderCell::Key;
                HeaderOutcome::Handled
            }
            KeyCode::Right => {
                self.cell = HeaderCell::Value;
                HeaderOutcome::Handled
            }
            KeyCode::Enter => {
                if self.rows.is_empty() {
                    self.add_row();
                } else {
                    self.selected = self.selected.min(self.rows.len() - 1);
                    self.editing = true;
                }
                HeaderOutcome::Handled
            }
            KeyCode::Char(' ') => {
                if let Some(row) = self.rows.get_mut(self.selected) {
                    row.enabled = !row.enabled;
                }
                HeaderOutcome::Handled
            }
            KeyCode::Char('a') | KeyCode::Char('+') => {
                self.add_row();
                HeaderOutcome::Handled
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                self.delete_selected();
                HeaderOutcome::Handled
            }
            KeyCode::Char('p') => {
                self.picker = Some(0);
                HeaderOutcome::Handled
            }
            KeyCode::Tab | KeyCode::BackTab => HeaderOutcome::FallThrough,
            _ => HeaderOutcome::Handled,
        }
    }

    /// Insert pasted text into the selected cell, creating a row when empty.
    /// A pasted `Key: Value` line on an empty row fills both cells. Line
    /// breaks fold to spaces; paste is never replayed as keys.
    pub fn insert_text(&mut self, text: &str) {
        if self.rows.is_empty() {
            self.rows.push(HeaderRow::new("", ""));
            self.selected = 0;
            self.cell = HeaderCell::Key;
        }
        self.selected = self.selected.min(self.rows.len() - 1);
        let empty = self
            .rows
            .get(self.selected)
            .is_some_and(|row| row.key.value().is_empty() && row.value.value().is_empty());
        if empty && let Some((key, value)) = text.split_once(':') {
            if let Some(row) = self.rows.get_mut(self.selected) {
                row.key = Input::new(key.trim().to_string());
                row.value = Input::new(value.trim().to_string());
            }
            return;
        }
        if let Some(row) = self.rows.get_mut(self.selected) {
            let input = match self.cell {
                HeaderCell::Key => &mut row.key,
                HeaderCell::Value => &mut row.value,
            };
            for ch in text.chars() {
                let ch = match ch {
                    '\n' | '\r' | '\t' => ' ',
                    other => other,
                };
                if !ch.is_control() {
                    input.handle(tui_input::InputRequest::InsertChar(ch));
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
                HeaderHit::Row { index, cell } => {
                    self.selected = index;
                    self.cell = cell;
                    self.editing = true;
                }
                HeaderHit::Toggle(index) => {
                    if let Some(row) = self.rows.get_mut(index) {
                        row.enabled = !row.enabled;
                    }
                }
                HeaderHit::Add => self.add_row(),
                HeaderHit::Delete => self.delete_selected(),
                HeaderHit::Picker => self.picker = Some(0),
                HeaderHit::Preset(index) => self.apply_preset(index),
            }
            return true;
        }
        false
    }

    /// Render the headers block inside `area`; returns the used height.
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

        // Title row with action chips.
        let mut title_spans = vec![
            Span::styled(
                if focused { "> " } else { "  " },
                Style::default().fg(theme.primary),
            ),
            Span::styled(
                "Headers ",
                if focused {
                    theme.title_style()
                } else {
                    theme.subtle_style()
                },
            ),
        ];
        let mut x = area.x + 2 + "Headers ".chars().count() as u16;
        for (label, hit) in [
            ("[+ Add]", HeaderHit::Add),
            ("[Del]", HeaderHit::Delete),
            ("[Preset]", HeaderHit::Picker),
        ] {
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
                        "  none - press a or click + Add",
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
                is_selected && self.cell == HeaderCell::Key,
                row.enabled,
                row_bg,
            );
            let value_style = cell_style(
                theme,
                is_selected && self.cell == HeaderCell::Value,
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
                Span::styled(": ", Style::default().fg(theme.subtle).bg(row_bg)),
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
                HeaderHit::Toggle(index),
                Rect {
                    x: area.x + 2,
                    y: row_y,
                    width: 3,
                    height: 1,
                },
            ));
            let key_width = key_text.chars().count() as u16;
            let value_x = 6u16.saturating_add(key_width).saturating_add(2);
            self.hits.push((
                HeaderHit::Row {
                    index,
                    cell: HeaderCell::Key,
                },
                Rect {
                    x: area.x + 6,
                    y: row_y,
                    width: key_width.max(1),
                    height: 1,
                },
            ));
            self.hits.push((
                HeaderHit::Row {
                    index,
                    cell: HeaderCell::Value,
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
                    HeaderCell::Key => &row.key,
                    HeaderCell::Value => &row.value,
                };
                let prefix = match self.cell {
                    HeaderCell::Key => 6u16,
                    HeaderCell::Value => value_x,
                };
                if prefix < area.width {
                    let max_col = area.width.saturating_sub(prefix + 1);
                    let col = (input.visual_cursor() as u16).min(max_col);
                    frame.set_cursor_position((area.x + prefix + col, row_y));
                }
            }
            row_y += 1;
        }

        // Quick picker popover over the lower rows.
        if let Some(selected) = self.picker {
            let popup_w = area.width.min(38);
            let popup_h = (HEADER_PRESETS.len() as u16 + 2).min(area.height);
            let popup = Rect {
                x: area.x,
                y: y.min(area.y + area.height.saturating_sub(popup_h)),
                width: popup_w,
                height: popup_h,
            };
            frame.render_widget(Clear, popup);
            let block = Block::default()
                .title(Span::styled(" Preset header ", theme.title_style()))
                .borders(Borders::ALL)
                .border_style(theme.focused_border_style())
                .style(Style::default().bg(theme.surface).fg(theme.text));
            let inner = block.inner(popup);
            frame.render_widget(block, popup);
            let mut lines = Vec::new();
            for (index, (key, prefix)) in HEADER_PRESETS.iter().enumerate() {
                let is_selected = index == selected;
                let style = if is_selected {
                    theme.selected_row_style()
                } else {
                    Style::default().fg(theme.text).bg(theme.surface)
                };
                let marker = if is_selected { "▶ " } else { "  " };
                let shown = if prefix.is_empty() {
                    (*key).to_string()
                } else {
                    format!("{key}: {prefix}")
                };
                lines.push(Line::from(Span::styled(format!("{marker}{shown}"), style)));
                if index < inner.height as usize {
                    self.hits.push((
                        HeaderHit::Preset(index),
                        Rect {
                            x: inner.x,
                            y: inner.y + index as u16,
                            width: inner.width,
                            height: 1,
                        },
                    ));
                }
            }
            frame.render_widget(Paragraph::new(lines), inner);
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
    fn to_map_skips_disabled_and_empty_rows() {
        let mut editor = HeaderEditor::new();
        editor.set_map(&IndexMap::new());
        editor.add_row();
        editor.rows[0].key = Input::new("X-One".into());
        editor.rows[0].value = Input::new("1".into());
        editor.add_row();
        editor.rows[1].key = Input::new("X-Off".into());
        editor.rows[1].value = Input::new("2".into());
        editor.rows[1].enabled = false;
        editor.add_row();
        let map = editor.to_map().expect("valid rows");
        assert_eq!(map.len(), 1);
        assert_eq!(map.get("X-One").map(String::as_str), Some("1"));
    }

    #[test]
    fn invalid_rows_report_the_rule_not_the_value() {
        let mut editor = HeaderEditor::new();
        editor.add_row();
        editor.rows[0].key = Input::new("Bad Name".into());
        editor.rows[0].value = Input::new("SECRET".into());
        let errors = editor.to_map().expect_err("invalid name");
        assert!(errors.iter().any(|e| e.contains("invalid header name")));
        assert!(!errors.join(" ").contains("SECRET"), "{errors:?}");
    }

    #[test]
    fn space_toggles_and_enter_edits() {
        let mut editor = HeaderEditor::new();
        editor.add_row();
        editor.editing = false;
        assert_eq!(
            editor.handle_key(key(KeyCode::Char(' '))),
            HeaderOutcome::Handled
        );
        assert!(!editor.rows[0].enabled);
        assert_eq!(
            editor.handle_key(key(KeyCode::Enter)),
            HeaderOutcome::Handled
        );
        assert!(editor.editing);
        assert_eq!(
            editor.handle_key(key(KeyCode::Char('X'))),
            HeaderOutcome::Handled
        );
        assert_eq!(editor.rows[0].key.value(), "X");
        assert_eq!(
            editor.handle_key(key(KeyCode::Enter)),
            HeaderOutcome::Handled
        );
        assert_eq!(editor.cell, HeaderCell::Value);
        assert_eq!(
            editor.handle_key(key(KeyCode::Tab)),
            HeaderOutcome::FallThrough
        );
        assert!(!editor.editing);
    }

    #[test]
    fn preset_picker_fills_the_selected_row() {
        let mut editor = HeaderEditor::new();
        editor.handle_key(key(KeyCode::Char('p')));
        assert_eq!(editor.picker, Some(0));
        editor.handle_key(key(KeyCode::Enter));
        assert_eq!(editor.rows.len(), 1);
        assert_eq!(editor.rows[0].key.value(), "Authorization");
        assert_eq!(editor.rows[0].value.value(), "Bearer ");
        assert!(editor.picker.is_none());
    }

    #[test]
    fn value_hit_rect_follows_the_key_width() {
        let mut editor = HeaderEditor::new();
        let mut map = IndexMap::new();
        map.insert("A".to_string(), "1".to_string());
        editor.set_map(&map);
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(80, 6);
        let mut terminal = ratatui::Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                editor.render(frame, area, &theme, true);
            })
            .expect("draw");
        let value_rect = editor
            .hits
            .iter()
            .find_map(|(hit, rect)| {
                matches!(
                    hit,
                    HeaderHit::Row {
                        cell: HeaderCell::Value,
                        ..
                    }
                )
                .then_some(*rect)
            })
            .expect("value rect");
        // x = area.x + marker/checkbox(6) + key width(1) + ": "(2).
        assert_eq!(value_rect.x, 9);

        // A key wider than the area must not panic or place a cursor.
        let mut narrow = HeaderEditor::new();
        let mut narrow_map = IndexMap::new();
        narrow_map.insert("Authorization".to_string(), "Bearer x".to_string());
        narrow.set_map(&narrow_map);
        narrow.editing = true;
        narrow.cell = HeaderCell::Value;
        let backend = ratatui::backend::TestBackend::new(8, 4);
        let mut terminal = ratatui::Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                narrow.render(frame, area, &theme, true);
            })
            .expect("narrow draw must not panic");
    }
}
