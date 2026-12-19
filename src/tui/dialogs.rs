//! Dialog stack (TU-16): focus-trapped overlays over the current view.
//! Rendering uses the ratatui `Clear` + centered-rect pattern. Dialogs
//! never block the loop (TU-4); all state changes are O(rows).

use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use super::commands::{COMMANDS, CommandId, DialogKind};
use super::fuzzy::fuzzy_score;
use super::theme::{Theme, ThemeName};

/// One selectable row in a list dialog.
#[derive(Debug, Clone)]
pub struct DialogEntry {
    pub label: String,
    pub hint: String,
    pub command: Option<CommandId>,
    pub theme: Option<ThemeName>,
}

impl DialogEntry {
    fn new(label: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hint: hint.into(),
            command: None,
            theme: None,
        }
    }

    fn for_command(id: CommandId) -> Self {
        let def = COMMANDS.iter().find(|def| def.id == id);
        match def {
            Some(def) => Self {
                label: format!("{} — {}", def.group, def.title),
                hint: def.keybind.to_string(),
                command: Some(id),
                theme: None,
            },
            None => Self::new("Unknown", ""),
        }
    }
}

/// What a dialog key/mouse action asks `App` to do.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogOutcome {
    None,
    Close,
    RunCommand(CommandId),
    PickTheme(ThemeName),
}

/// A single open dialog: filter text plus selectable entries.
#[derive(Debug)]
pub struct DialogState {
    pub title: String,
    entries: Vec<DialogEntry>,
    query: String,
    selected: usize,
    scroll: usize,
    /// Last rendered rects for mouse hit-testing (set during render).
    pub area: Rect,
    pub row_rects: Vec<Rect>,
    /// True for the command palette dialog.
    pub is_palette: bool,
    /// True for the theme picker dialog (live preview applies).
    pub is_theme_picker: bool,
    /// True for the help dialog (browse-only: never executes).
    pub is_help: bool,
    /// Quick Guide expandable Advanced playbook (collapsed by default).
    pub show_advanced: bool,
    /// Hit rect for the `[▸ Advanced: Templates & Scripts]` toggle in Quick Guide.
    pub advanced_toggle_rect: Rect,
}

impl DialogState {
    pub fn new(title: impl Into<String>, entries: Vec<DialogEntry>) -> Self {
        Self {
            title: title.into(),
            entries,
            query: String::new(),
            selected: 0,
            scroll: 0,
            area: Rect::default(),
            row_rects: Vec::new(),
            is_palette: false,
            is_theme_picker: false,
            is_help: false,
            show_advanced: false,
            advanced_toggle_rect: Rect::default(),
        }
    }

    pub fn kind(&self) -> DialogKind {
        if self.is_theme_picker {
            DialogKind::ThemePicker
        } else if self.is_palette {
            DialogKind::Palette
        } else {
            DialogKind::Help
        }
    }

    fn registry_entries() -> Vec<DialogEntry> {
        COMMANDS
            .iter()
            .map(|def| DialogEntry {
                label: format!("{} — {}", def.group, def.title),
                hint: def.keybind.to_string(),
                command: Some(def.id),
                theme: None,
            })
            .collect()
    }

    /// Structured Quick Guide modal (TU-17 / TU-22 / ADR-0009).
    /// Renders as a 3-column reference card (no Filter bar, no highlight bar).
    pub fn help() -> Self {
        let mut dialog = Self::new("Quick Guide — Esc closes", Self::registry_entries());
        dialog.is_help = true;
        dialog
    }

    /// Fuzzy command palette over the registry (TU-17).
    pub fn palette() -> Self {
        let mut dialog = Self::new("Command palette", Self::registry_entries());
        dialog.is_palette = true;
        dialog
    }

    /// Theme picker over the builtins (TU-19); selection starts on the
    /// active theme so preview movement is relative to it.
    pub fn theme_picker(current: ThemeName) -> Self {
        let entries = ThemeName::builtins()
            .into_iter()
            .map(|name| DialogEntry {
                label: name.as_str().to_string(),
                hint: if name == current {
                    "active".to_string()
                } else {
                    String::new()
                },
                command: None,
                theme: Some(name),
            })
            .collect();
        let mut dialog = Self::new("Theme — Enter applies, Esc reverts", entries);
        dialog.is_theme_picker = true;
        dialog.selected = ThemeName::builtins()
            .iter()
            .position(|name| *name == current)
            .unwrap_or(0);
        dialog
    }

    /// Candidate theme for live preview while the picker is open.
    pub fn preview_theme(&self) -> Option<ThemeName> {
        if self.is_theme_picker {
            self.selected_entry().and_then(|entry| entry.theme)
        } else {
            None
        }
    }

    pub fn from_entries(title: impl Into<String>, entries: Vec<DialogEntry>) -> Self {
        Self::new(title, entries)
    }

    pub fn entry_for_command(id: CommandId) -> DialogEntry {
        DialogEntry::for_command(id)
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let query = self.query.trim();
        let mut scored: Vec<(u16, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                fuzzy_score(query, &format!("{} {}", entry.label, entry.hint))
                    .map(|score| (score, index))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, index)| index).collect()
    }

    pub fn selected_entry(&self) -> Option<&DialogEntry> {
        let filtered = self.filtered_indices();
        filtered
            .get(self.selected)
            .map(|index| &self.entries[*index])
    }

    fn clamp_selection(&mut self) {
        let len = self.filtered_indices().len();
        if len == 0 {
            self.selected = 0;
        } else if self.selected >= len {
            self.selected = len - 1;
        }
    }

    fn activate_selected(&self) -> DialogOutcome {
        // Help is browse-only; the theme picker applies via Enter in
        // `handle_key`, never via a mouse click (preview-select only).
        if self.is_help {
            return DialogOutcome::None;
        }
        match self.selected_entry() {
            Some(entry) if entry.command.is_some() => {
                DialogOutcome::RunCommand(entry.command.unwrap_or(CommandId::Quit))
            }
            Some(entry) if entry.theme.is_some() => {
                DialogOutcome::PickTheme(entry.theme.unwrap_or(ThemeName::Rustress))
            }
            _ => DialogOutcome::None,
        }
    }

    /// Handle a key inside the dialog. Esc/back closes; Up/Down move;
    /// printable characters edit the filter; Enter activates the row.
    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> DialogOutcome {
        match key.code {
            KeyCode::Esc => DialogOutcome::Close,
            KeyCode::Up => {
                if self.is_help {
                    self.scroll = self.scroll.saturating_sub(1);
                } else {
                    self.selected = self.selected.saturating_sub(1);
                }
                DialogOutcome::None
            }
            KeyCode::Down => {
                if self.is_help {
                    self.scroll += 1;
                } else {
                    let len = self.filtered_indices().len();
                    if len > 0 {
                        self.selected = (self.selected + 1).min(len - 1);
                    }
                }
                DialogOutcome::None
            }
            KeyCode::Enter => {
                if self.is_help {
                    self.show_advanced = !self.show_advanced;
                    DialogOutcome::None
                } else {
                    self.activate_selected()
                }
            }
            KeyCode::Char(' ') if self.is_help => {
                self.show_advanced = !self.show_advanced;
                DialogOutcome::None
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.selected = 0;
                self.scroll = 0;
                DialogOutcome::None
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL) =>
            {
                self.query.push(ch);
                self.selected = 0;
                self.scroll = 0;
                DialogOutcome::None
            }
            _ => DialogOutcome::None,
        }
    }

    /// Mouse: wheel moves the selection; click a row selects and
    /// activates it; click outside the dialog closes it (TU-16/18).
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> DialogOutcome {
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                let len = self.filtered_indices().len();
                if len > 0 {
                    self.selected = (self.selected + 1).min(len - 1);
                }
                DialogOutcome::None
            }
            MouseEventKind::ScrollUp => {
                self.selected = self.selected.saturating_sub(1);
                DialogOutcome::None
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if !contains(self.area, mouse.column, mouse.row) {
                    return DialogOutcome::Close;
                }
                if self.is_help && contains(self.advanced_toggle_rect, mouse.column, mouse.row) {
                    self.show_advanced = !self.show_advanced;
                    return DialogOutcome::None;
                }
                for (row, rect) in self.row_rects.iter().enumerate() {
                    if contains(*rect, mouse.column, mouse.row) {
                        self.selected = self.scroll + row;
                        self.clamp_selection();
                        // Help rows only select. Picker rows only
                        // preview-select (App syncs the preview on a
                        // None outcome); Enter persists. Palette rows
                        // execute, matching keyboard Enter.
                        if self.is_help || self.is_theme_picker {
                            return DialogOutcome::None;
                        }
                        return self.activate_selected();
                    }
                }
                DialogOutcome::None
            }
            _ => DialogOutcome::None,
        }
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        if self.is_help {
            self.render_quick_guide(frame, area, theme);
            return;
        }
        self.clamp_selection();
        let popup = centered_rect(area, 70, 60);
        self.area = popup;
        dim_backdrop(frame, area, popup, theme);
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Block::default().style(Style::default().bg(theme.surface)),
            popup,
        );

        let chunks = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(popup);
        let list_area = chunks[1];

        let block = Block::default()
            .title(format!(" {} ", self.title))
            .borders(Borders::ALL)
            .border_style(theme.focused_border_style())
            .style(Style::default().bg(theme.surface).fg(theme.text));
        let inner = block.inner(list_area);

        let visible = inner.height as usize;
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if visible > 0 && self.selected >= self.scroll + visible {
            self.scroll = self.selected + 1 - visible;
        }

        let filtered = self.filtered_indices();
        let mut lines: Vec<Line> = Vec::new();
        self.row_rects.clear();
        for (row, index) in filtered.iter().skip(self.scroll).take(visible).enumerate() {
            let entry = &self.entries[*index];
            let is_selected = self.scroll + row == self.selected;
            let marker = if is_selected { "▶ " } else { "  " };
            let style = if is_selected {
                theme.selected_row_style()
            } else {
                Style::default().fg(theme.text)
            };
            let hint_style = if is_selected {
                style
            } else {
                theme.subtle_style()
            };
            let hint_text = if entry.hint.is_empty() {
                String::new()
            } else {
                format!("  [{}]", entry.hint)
            };
            let label_text = format!("{marker}{}", entry.label);
            let used = label_text.chars().count() + hint_text.chars().count();
            let pad = (inner.width as usize).saturating_sub(used);
            lines.push(Line::from(vec![
                Span::styled(label_text, style),
                Span::styled(hint_text, hint_style),
                Span::styled(" ".repeat(pad), style),
            ]));
            self.row_rects.push(Rect {
                x: inner.x,
                y: inner.y + row as u16,
                width: inner.width,
                height: 1,
            });
        }
        if filtered.is_empty() {
            lines.push(Line::from(Span::styled(
                "  (no matches)",
                theme.subtle_style(),
            )));
        }

        frame.render_widget(
            Paragraph::new(format!("Filter: {}|", self.query))
                .style(theme.normal_field_style())
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(theme.border_style())
                        .title(" filter "),
                ),
            chunks[0],
        );
        frame.render_widget(Paragraph::new(lines).block(block), list_area);
        // Concise footer that fits within the popup width at 80x24.
        let footer = match self.kind() {
            DialogKind::Help => "Up/Down scroll · Esc close · Ctrl+C quit",
            DialogKind::Palette => "Up/Down select · Enter run · Esc close",
            DialogKind::ThemePicker => "Up/Down preview · Enter apply · Esc revert",
        };
        frame.render_widget(
            Paragraph::new(footer).style(theme.subtle_style().bg(theme.surface)),
            chunks[2],
        );
    }

    fn render_quick_guide(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        let popup_w = if area.width >= 104 {
            (area.width.saturating_sub(6)).min(112)
        } else {
            area.width.saturating_sub(4).max(30)
        };
        let popup_h = if area.height >= 26 {
            20u16.min(area.height.saturating_sub(6))
        } else {
            area.height.saturating_sub(6).max(12)
        };
        let popup = Rect {
            x: area.x + area.width.saturating_sub(popup_w) / 2,
            y: area.y + area.height.saturating_sub(popup_h) / 2,
            width: popup_w,
            height: popup_h,
        };
        self.area = popup;
        self.row_rects.clear();
        self.advanced_toggle_rect = Rect::default();
        dim_backdrop(frame, area, popup, theme);
        frame.render_widget(Clear, popup);

        let outer = Block::default()
            .title(Span::styled(" Quick Guide ", theme.title_style()))
            .borders(Borders::ALL)
            .border_style(theme.focused_border_style())
            .style(Style::default().bg(theme.surface).fg(theme.text));
        let inner = outer.inner(popup);
        frame.render_widget(outer, popup);

        let rows = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);

        let quick_start = vec![
            Line::from(Span::styled("QUICK START", theme.title_style())),
            Line::from(""),
            Line::from(vec![
                Span::styled("1. Target  ", Style::default().fg(theme.secondary)),
                Span::raw("Set URL, method,"),
            ]),
            Line::from("   headers, or body in Setup."),
            Line::from(""),
            Line::from(vec![
                Span::styled("2. Model   ", Style::default().fg(theme.secondary)),
                Span::raw("Pick Open-Loop"),
            ]),
            Line::from("   (RPS) or Closed-Loop (VUs)."),
            Line::from(""),
            Line::from(vec![
                Span::styled("3. Run     ", Style::default().fg(theme.secondary)),
                Span::raw("Pick a preset or"),
            ]),
            Line::from("   schedule, press Ctrl+R."),
        ];

        let concepts = vec![
            Line::from(Span::styled("CORE CONCEPTS", theme.title_style())),
            Line::from(""),
            Line::from(Span::styled(
                "Coordinated Omission",
                Style::default().fg(theme.secondary),
            )),
            Line::from("  Open-loop schedules at a"),
            Line::from("  fixed rate even if slow."),
            Line::from(Span::styled(
                "Service Time vs Latency",
                Style::default().fg(theme.secondary),
            )),
            Line::from("  service = target response."),
            Line::from("  latency = queue + service."),
            Line::from(Span::styled(
                "Measurement Validity",
                Style::default().fg(theme.secondary),
            )),
            Line::from("  Shedding or RSS breach"),
            Line::from("  marks the run INVALID."),
            Line::from(Span::styled(
                "Think Time",
                Style::default().fg(theme.secondary),
            )),
            Line::from("  Pause per VU (Closed-Loop)."),
        ];

        let mut bindings = vec![
            Line::from(Span::styled("KEYBINDINGS", theme.title_style())),
            Line::from(""),
        ];
        for (key, desc) in [
            ("Ctrl+B", "Leader chord"),
            ("Ctrl+B 1/2/3", "Switch views"),
            ("Shift+<-/->", "Prev/Next view"),
            ("Tab / S-Tab", "Navigate fields"),
            ("Space", "Toggle mode"),
            ("Ctrl+R", "Start / Restart"),
            ("Ctrl+S", "Stop run"),
            ("Ctrl+P", "Command palette"),
            ("Ctrl+T", "Cycle theme"),
            ("? / F1", "Quick Guide"),
            ("Esc", "Close / Quit"),
            ("Ctrl+C / Ctrl+Q", "Quit"),
        ] {
            bindings.push(Line::from(vec![
                Span::styled(format!("{key:<14}"), Style::default().fg(theme.primary)),
                Span::raw(desc),
            ]));
        }

        let card_style = Style::default().bg(theme.surface).fg(theme.text);
        let advanced_lines = vec![
            Line::from(vec![
                Span::styled(
                    "{{ uuid() }}                ",
                    Style::default().fg(theme.primary),
                ),
                Span::raw("Random UUID v4 per request"),
            ]),
            Line::from(vec![
                Span::styled(
                    "{{ random_int(1, 100) }}    ",
                    Style::default().fg(theme.primary),
                ),
                Span::raw("Random integer in inclusive range"),
            ]),
            Line::from(vec![
                Span::styled(
                    "{{ random_choice(\"a\",\"b\") }}",
                    Style::default().fg(theme.primary),
                ),
                Span::raw("Pick one literal value per request"),
            ]),
            Line::from(vec![
                Span::styled(
                    "@path/to/file.json          ",
                    Style::default().fg(theme.primary),
                ),
                Span::raw("Load request body from file"),
            ]),
            Line::from(vec![
                Span::styled(
                    "cURL paste                  ",
                    Style::default().fg(theme.primary),
                ),
                Span::raw("Paste `curl ...` in Setup (outside Body)"),
            ]),
            Line::from(vec![
                Span::styled(
                    "--stage <dur>:<target>      ",
                    Style::default().fg(theme.primary),
                ),
                Span::raw("Multi-stage RPS ramp profile"),
            ]),
            Line::from(vec![
                Span::styled(
                    "--command <shell>           ",
                    Style::default().fg(theme.primary),
                ),
                Span::raw("Run a target shell command under load"),
            ]),
        ];

        if self.show_advanced {
            let mut adv = vec![
                Line::from(Span::styled(
                    "ADVANCED: TEMPLATES & SCRIPTS",
                    theme.title_style(),
                )),
                Line::from(""),
            ];
            adv.extend(advanced_lines);
            let visible = rows[0].height as usize;
            let max_scroll = adv.len().saturating_sub(visible);
            self.scroll = self.scroll.min(max_scroll);
            let shown: Vec<Line> = adv.into_iter().skip(self.scroll).collect();
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border_style())
                .padding(ratatui::widgets::Padding::horizontal(1))
                .style(card_style);
            frame.render_widget(
                Paragraph::new(shown).style(card_style).block(block),
                rows[0],
            );
        } else if rows[0].width >= 90 {
            self.scroll = 0;
            let cols = Layout::horizontal([
                Constraint::Percentage(32),
                Constraint::Percentage(35),
                Constraint::Percentage(33),
            ])
            .split(rows[0]);
            for (rect, lines) in [
                (cols[0], quick_start),
                (cols[1], concepts),
                (cols[2], bindings),
            ] {
                let block = Block::default()
                    .borders(Borders::ALL)
                    .border_style(theme.border_style())
                    .padding(ratatui::widgets::Padding::horizontal(1))
                    .style(card_style);
                frame.render_widget(Paragraph::new(lines).style(card_style).block(block), rect);
            }
        } else {
            let mut combined = Vec::new();
            combined.extend(quick_start);
            combined.push(Line::from(""));
            combined.extend(concepts);
            combined.push(Line::from(""));
            combined.extend(bindings);
            // At 80x24 the guide is taller than the popup: keep every hint
            // reachable with Up/Down instead of clipping the keybindings off
            // the bottom.
            let visible = rows[0].height as usize;
            let max_scroll = combined.len().saturating_sub(visible);
            self.scroll = self.scroll.min(max_scroll);
            let shown: Vec<Line> = combined.into_iter().skip(self.scroll).collect();
            frame.render_widget(Paragraph::new(shown).style(card_style), rows[0]);
        }

        let adv_label = if self.show_advanced {
            "[▾ Advanced: Templates & Scripts]"
        } else {
            "[▸ Advanced: Templates & Scripts]"
        };
        self.advanced_toggle_rect = rows[1];
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                adv_label,
                Style::default()
                    .fg(theme.secondary)
                    .bg(theme.surface)
                    .add_modifier(Modifier::BOLD),
            )))
            .alignment(ratatui::layout::Alignment::Center)
            .style(Style::default().bg(theme.surface)),
            rows[1],
        );

        let footer = if rows[0].width >= 90 {
            "Enter/Space/Click toggles Advanced · Esc closes · Ctrl+C quits"
        } else {
            "Up/Down scroll · Enter Advanced · Esc close · Ctrl+C quits"
        };
        frame.render_widget(
            Paragraph::new(footer)
                .alignment(ratatui::layout::Alignment::Center)
                .style(theme.subtle_style().bg(theme.surface)),
            rows[2],
        );
    }
}

/// Stack of open dialogs; only the top dialog receives input (TU-16).
#[derive(Debug, Default)]
pub struct DialogStack {
    stack: Vec<DialogState>,
}

impl DialogStack {
    pub fn new() -> Self {
        Self { stack: Vec::new() }
    }

    pub fn push(&mut self, dialog: DialogState) {
        self.stack.push(dialog);
    }

    pub fn pop(&mut self) -> Option<DialogState> {
        self.stack.pop()
    }

    pub fn top(&mut self) -> Option<&mut DialogState> {
        self.stack.last_mut()
    }

    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }

    pub fn top_ref(&self) -> Option<&DialogState> {
        self.stack.last()
    }

    pub fn top_is_palette(&self) -> bool {
        self.stack.last().is_some_and(|top| top.is_palette)
    }

    pub fn top_is_theme_picker(&self) -> bool {
        self.stack.last().is_some_and(|top| top.is_theme_picker)
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        if let Some(top) = self.stack.last_mut() {
            top.render(frame, area, theme);
        }
    }
}

fn contains(rect: Rect, column: u16, row: u16) -> bool {
    column >= rect.x
        && column < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

/// Dim every rendered cell in `area` outside `exclude` using `Modifier::DIM`
/// plus a ~50% RGB blend toward `theme.bg` on truecolor themes (TU-16).
pub fn dim_backdrop(frame: &mut Frame<'_>, area: Rect, exclude: Rect, theme: &Theme) {
    let buf = frame.buffer_mut();
    let clamped = area.intersection(*buf.area());
    for y in clamped.y..clamped.y.saturating_add(clamped.height) {
        for x in clamped.x..clamped.x.saturating_add(clamped.width) {
            if contains(exclude, x, y) {
                continue;
            }
            if let Some(cell) = buf.cell_mut((x, y)) {
                let fg = theme.dim_toward_bg(cell.fg);
                let bg = theme.dim_toward_bg(cell.bg);
                cell.set_fg(fg);
                cell.set_bg(bg);
                cell.modifier.insert(Modifier::DIM);
            }
        }
    }
}

/// Centered rect at the given percent of `area` (Clear + popup pattern).
pub fn centered_rect(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let vertical = Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints([Constraint::Percentage(percent_y)])
        .split(area)[0];
    let horizontal = Layout::default()
        .direction(ratatui::layout::Direction::Horizontal)
        .constraints([Constraint::Percentage(percent_x)])
        .split(vertical)[0];
    Rect {
        x: area.x + area.width.saturating_sub(horizontal.width) / 2,
        y: area.y + area.height.saturating_sub(vertical.height) / 2,
        width: horizontal.width,
        height: vertical.height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn help_dialog_lists_every_registered_command() {
        let dialog = DialogState::help();
        for def in COMMANDS {
            let entry = dialog
                .entries
                .iter()
                .find(|entry| entry.label.contains(def.title));
            assert!(entry.is_some(), "help missing {}", def.title);
        }
    }

    #[test]
    fn quick_guide_renders_three_columns_without_filter_bar() {
        let mut dialog = DialogState::help();
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(120, 32);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                dialog.render(frame, area, &theme);
            })
            .expect("draw");
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("QUICK START"));
        assert!(text.contains("CORE CONCEPTS"));
        assert!(text.contains("KEYBINDINGS"));
        assert!(!text.contains("Filter:"));
    }

    #[test]
    fn dialog_row_rects_lie_inside_list_border_at_80x24() {
        let mut dialog = DialogState::palette();
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                dialog.render(frame, area, &theme);
            })
            .expect("draw");
        assert!(!dialog.row_rects.is_empty());
        // First row must be below the top border of the list box (y = dialog.y + 3 + 1).
        assert_eq!(dialog.row_rects[0].y, dialog.area.y + 4);
        // Must stay inside left/right borders.
        assert_eq!(dialog.row_rects[0].x, dialog.area.x + 1);
    }

    #[test]
    fn filter_narrows_entries_and_esc_closes() {
        let mut dialog = DialogState::help();
        for ch in "quit".chars() {
            assert_eq!(
                dialog.handle_key(key(KeyCode::Char(ch))),
                DialogOutcome::None
            );
        }
        let selected = dialog.selected_entry().expect("quit row selected");
        assert!(selected.label.contains("Quit"), "{}", selected.label);
        assert_eq!(dialog.handle_key(key(KeyCode::Esc)), DialogOutcome::Close);
    }

    #[test]
    fn help_enter_executes_nothing() {
        let mut dialog = DialogState::help();
        for ch in "quit".chars() {
            dialog.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            dialog.handle_key(key(KeyCode::Enter)),
            DialogOutcome::None,
            "help is browse-only"
        );
    }

    #[test]
    fn palette_enter_executes_selected_command() {
        let mut dialog = DialogState::palette();
        for ch in "quit".chars() {
            dialog.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            dialog.handle_key(key(KeyCode::Enter)),
            DialogOutcome::RunCommand(CommandId::Quit)
        );
    }

    #[test]
    fn picker_row_click_selects_without_persisting() {
        let mut dialog = DialogState::theme_picker(ThemeName::Rustress);
        dialog.area = Rect {
            x: 10,
            y: 5,
            width: 40,
            height: 10,
        };
        dialog.row_rects = vec![Rect {
            x: 11,
            y: 8,
            width: 38,
            height: 1,
        }];
        dialog.scroll = 1;
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 15,
            row: 8,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(
            dialog.handle_mouse(click),
            DialogOutcome::None,
            "picker click is preview-select only, not PickTheme"
        );
        assert_eq!(dialog.selected, 1, "click moved selection to row 0+scroll");
        assert_eq!(dialog.preview_theme(), Some(ThemeName::RustressLight));
        // Enter is the persist path.
        assert_eq!(
            dialog.handle_key(key(KeyCode::Enter)),
            DialogOutcome::PickTheme(ThemeName::RustressLight)
        );
    }

    #[test]
    fn stack_push_pop_and_top_only() {
        let mut stack = DialogStack::new();
        assert!(!stack.is_open());
        stack.push(DialogState::help());
        stack.push(DialogState::help());
        assert_eq!(stack.depth(), 2);
        assert!(stack.top().is_some());
        assert!(stack.pop().is_some());
        assert_eq!(stack.depth(), 1);
    }

    #[test]
    fn click_outside_closes_and_wheel_moves_selection() {
        let mut dialog = DialogState::help();
        dialog.area = Rect {
            x: 10,
            y: 5,
            width: 40,
            height: 10,
        };
        let outside = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(dialog.handle_mouse(outside), DialogOutcome::Close);
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 20,
            row: 10,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(dialog.handle_mouse(wheel), DialogOutcome::None);
        assert_eq!(dialog.selected, 1);
    }

    #[test]
    fn dialog_dims_backdrop_and_help_includes_advanced_section() {
        let mut dialog = DialogState::help();
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                frame.render_widget(
                    Paragraph::new("BG").style(Style::default().fg(theme.text).bg(theme.surface)),
                    area,
                );
                dialog.render(frame, area, &theme);
            })
            .expect("draw");
        let buf = terminal.backend().buffer();
        let corner = buf.cell((0, 0)).expect("corner cell");
        assert!(
            corner.modifier.contains(Modifier::DIM),
            "cells outside dialog.area must carry Modifier::DIM"
        );
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(
            text.contains("[▸ Advanced: Templates & Scripts]"),
            "Quick Guide must show collapsed Advanced toggle: {text}"
        );
        assert!(
            !text.contains("{{ uuid() }}"),
            "Advanced playbook must be collapsed by default"
        );

        // Enter toggles Advanced open.
        assert_eq!(dialog.handle_key(key(KeyCode::Enter)), DialogOutcome::None);
        assert!(dialog.show_advanced);
        terminal
            .draw(|frame| {
                let area = frame.area();
                dialog.render(frame, area, &theme);
            })
            .expect("draw expanded");
        let expanded: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(expanded.contains("{{ uuid() }}"), "{expanded}");
        assert!(expanded.contains("random_int(1, 100)"), "{expanded}");
        assert!(expanded.contains("random_choice"), "{expanded}");
        assert!(expanded.contains("@path/to/file.json"), "{expanded}");
        assert!(expanded.contains("--stage"), "{expanded}");
        assert!(expanded.contains("--command"), "{expanded}");
    }
}
