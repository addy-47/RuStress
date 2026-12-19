//! Collapsible Collections & Folders sidebar (L4-T4), backed by
//! [`crate::collections::CollectionStore`].
//!
//! The tree groups saved requests by their `folder` field. Folder rows
//! expand/collapse; request rows load into Setup. Header and cookie values
//! are credentials and are never shown or logged: rows show the method and
//! the saved name only, and credential warnings name no value.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;

use crate::collections::{Collection, CollectionStore, url_has_embedded_credentials};
use crate::tui::theme::Theme;

/// Inline naming prompt kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    SaveName,
    SaveFolder,
    NewFolder,
    Rename,
}

/// One inline prompt row.
#[derive(Debug)]
pub struct CollectionPrompt {
    pub kind: PromptKind,
    pub input: Input,
    /// Save: the name staged before asking for a folder. Rename: the target
    /// (request id or folder name) captured when the prompt opened.
    pub staged: Option<String>,
    pub is_folder: bool,
}

/// Clickable regions recorded during render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollHit {
    Row(usize),
    Action(CollAction),
    PromptCommit,
    PromptCancel,
}

/// Sidebar action ids for the chip row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollAction {
    Save,
    NewFolder,
    Delete,
    Rename,
    Load,
}

/// What a sidebar key asks the owning view to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionsOutcome {
    None,
    /// Load this saved request into the Setup form.
    Load(Box<Collection>),
    /// Build a collection from the current form and save it under `id`.
    SaveRequest {
        id: String,
        folder: Option<String>,
    },
}

/// One visible tree row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollRow {
    Folder {
        name: String,
        count: usize,
        expanded: bool,
    },
    Request {
        entry: usize,
    },
}

/// Sidebar state.
pub struct CollectionsPane {
    pub store: Option<CollectionStore>,
    pub entries: Vec<Collection>,
    /// User toggle; `None` follows the responsive width default.
    pub open_override: Option<bool>,
    pub expanded: std::collections::HashMap<String, bool>,
    pub known_folders: Vec<String>,
    pub selected: usize,
    pub scroll: usize,
    pub prompt: Option<CollectionPrompt>,
    /// `(message, is_warning)` on the sidebar status line.
    pub notice: Option<(String, bool)>,
    pub rows: Vec<CollRow>,
    pub hits: Vec<(CollHit, Rect)>,
    /// Last rendered panel rect (mouse focus routing).
    pub area: Rect,
    loaded: bool,
}

impl Default for CollectionsPane {
    fn default() -> Self {
        Self::new(crate::collections::default_dir().map(CollectionStore::new))
    }
}

impl CollectionsPane {
    pub fn new(store: Option<CollectionStore>) -> Self {
        Self {
            store,
            entries: Vec::new(),
            open_override: None,
            expanded: std::collections::HashMap::new(),
            known_folders: Vec::new(),
            selected: 0,
            scroll: 0,
            prompt: None,
            notice: None,
            rows: Vec::new(),
            hits: Vec::new(),
            area: Rect::default(),
            loaded: false,
        }
    }

    /// Responsive default: open at >= 130 columns, collapsed below.
    pub fn open_effective(&self, width: u16) -> bool {
        self.open_override.unwrap_or(width >= 130)
    }

    /// Flip the panel and remember the choice for this session.
    pub fn toggle_open(&mut self, width: u16) {
        self.open_override = Some(!self.open_effective(width));
        if self.open_effective(width) {
            self.refresh();
        }
    }

    /// Re-read the store. Bounded: the store caps entries and bytes.
    pub fn refresh(&mut self) {
        self.entries = self
            .store
            .as_ref()
            .map(CollectionStore::list)
            .unwrap_or_default();
        self.loaded = true;
        self.rebuild_rows();
        self.clamp_selection();
    }

    /// Load once, when the panel first becomes visible.
    pub fn refresh_if_needed(&mut self) {
        if !self.loaded {
            self.refresh();
        }
    }

    fn folder_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.known_folders.clone();
        for entry in &self.entries {
            if let Some(folder) = &entry.folder
                && !names.contains(folder)
            {
                names.push(folder.clone());
            }
        }
        names.sort();
        names
    }

    fn rebuild_rows(&mut self) {
        let folders = self.folder_names();
        let mut rows = Vec::new();
        for folder in folders {
            let members: Vec<usize> = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.folder.as_deref() == Some(folder.as_str()))
                .map(|(index, _)| index)
                .collect();
            let expanded = *self.expanded.get(&folder).unwrap_or(&true);
            rows.push(CollRow::Folder {
                name: folder,
                count: members.len(),
                expanded,
            });
            if expanded {
                for index in members {
                    rows.push(CollRow::Request { entry: index });
                }
            }
        }
        let unfiled: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.folder.is_none())
            .map(|(index, _)| index)
            .collect();
        if !unfiled.is_empty() {
            let expanded = *self.expanded.get("Unfiled").unwrap_or(&true);
            rows.push(CollRow::Folder {
                name: "Unfiled".to_string(),
                count: unfiled.len(),
                expanded,
            });
            if expanded {
                for index in unfiled {
                    rows.push(CollRow::Request { entry: index });
                }
            }
        }
        self.rows = rows;
    }

    fn clamp_selection(&mut self) {
        if self.rows.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.rows.len() {
            self.selected = self.rows.len() - 1;
        }
    }

    fn selected_row(&self) -> Option<CollRow> {
        self.rows.get(self.selected).cloned()
    }

    fn selected_request(&self) -> Option<Collection> {
        match self.selected_row() {
            Some(CollRow::Request { entry }) => self.entries.get(entry).cloned(),
            _ => None,
        }
    }

    fn selected_folder(&self) -> Option<String> {
        match self.selected_row() {
            Some(CollRow::Folder { name, .. }) => Some(name),
            _ => None,
        }
    }

    fn warn_embedded_credentials(&mut self) {
        if let Some(request) = self.selected_request()
            && url_has_embedded_credentials(&request.url)
        {
            self.notice = Some((
                "Saved URL embeds credentials - they stay on disk".to_string(),
                true,
            ));
        }
    }

    fn toggle_folder(&mut self, name: &str) {
        let current = *self.expanded.get(name).unwrap_or(&true);
        self.expanded.insert(name.to_string(), !current);
        self.rebuild_rows();
        self.clamp_selection();
    }

    fn set_folder(&mut self, name: &str, expanded: bool) {
        self.expanded.insert(name.to_string(), expanded);
        self.rebuild_rows();
        self.clamp_selection();
    }

    fn open_prompt(
        &mut self,
        kind: PromptKind,
        prefill: &str,
        staged: Option<String>,
        is_folder: bool,
    ) {
        self.prompt = Some(CollectionPrompt {
            kind,
            input: Input::new(prefill.to_string()),
            staged,
            is_folder,
        });
    }

    fn delete_selected(&mut self) {
        let Some(store) = self.store.clone() else {
            self.notice = Some(("collections store unavailable".to_string(), true));
            return;
        };
        match self.selected_row() {
            Some(CollRow::Request { entry }) => {
                if let Some(collection) = self.entries.get(entry) {
                    let id = collection.id.clone();
                    match store.delete(&id) {
                        Ok(()) => {
                            self.notice = Some((format!("Deleted {id}"), false));
                        }
                        Err(_) => {
                            self.notice = Some(("delete failed".to_string(), true));
                        }
                    }
                    self.refresh();
                }
            }
            Some(CollRow::Folder { name, .. }) => {
                if name == "Unfiled" {
                    self.notice = Some((
                        "Unfiled is synthetic; delete its requests individually".to_string(),
                        true,
                    ));
                    return;
                }
                let members: Vec<String> = self
                    .entries
                    .iter()
                    .filter(|entry| entry.folder.as_deref() == Some(name.as_str()))
                    .map(|entry| entry.id.clone())
                    .collect();
                let mut removed = 0;
                for id in &members {
                    if store.delete(id).is_ok() {
                        removed += 1;
                    }
                }
                self.known_folders.retain(|folder| folder != &name);
                self.expanded.remove(&name);
                self.notice = Some((format!("Deleted folder {name} ({removed})"), false));
                self.refresh();
            }
            None => {}
        }
    }

    fn commit_prompt(&mut self) -> CollectionsOutcome {
        let Some(prompt) = self.prompt.as_mut() else {
            return CollectionsOutcome::None;
        };
        let text = prompt.input.value().trim().to_string();
        match prompt.kind {
            PromptKind::SaveName => {
                if text.is_empty() {
                    self.prompt = None;
                    return CollectionsOutcome::None;
                }
                self.open_prompt(PromptKind::SaveFolder, "", Some(text), true);
                CollectionsOutcome::None
            }
            PromptKind::SaveFolder => {
                let name = prompt.staged.clone().unwrap_or_default();
                let folder = (!text.is_empty()).then_some(text);
                self.prompt = None;
                CollectionsOutcome::SaveRequest {
                    id: sanitize_id(&name),
                    folder,
                }
            }
            PromptKind::NewFolder => {
                if !text.is_empty() {
                    if !self.known_folders.contains(&text) {
                        self.known_folders.push(text.clone());
                    }
                    self.expanded.insert(text.clone(), true);
                    self.notice = Some((format!("Folder {text} ready"), false));
                    self.rebuild_rows();
                }
                self.prompt = None;
                CollectionsOutcome::None
            }
            PromptKind::Rename => {
                let target = prompt.staged.clone().unwrap_or_default();
                let is_folder = prompt.is_folder;
                self.prompt = None;
                if text.is_empty() || text == target {
                    return CollectionsOutcome::None;
                }
                if is_folder {
                    self.rename_folder(&target, &text);
                } else {
                    self.rename_request(&target, &text);
                }
                CollectionsOutcome::None
            }
        }
    }

    fn rename_folder(&mut self, old: &str, new: &str) {
        if old == "Unfiled" {
            self.notice = Some((
                "Unfiled is synthetic; assign a folder when saving".to_string(),
                true,
            ));
            return;
        }
        let Some(store) = self.store.clone() else {
            return;
        };
        let mut renamed = 0;
        for entry in self.entries.clone() {
            if entry.folder.as_deref() == Some(old) {
                let mut updated = entry;
                updated.folder = Some(new.to_string());
                if store.save(&updated).is_ok() {
                    renamed += 1;
                }
            }
        }
        if let Some(flag) = self.expanded.remove(old) {
            self.expanded.insert(new.to_string(), flag);
        }
        self.known_folders.retain(|folder| folder != old);
        if !self.known_folders.iter().any(|folder| folder == new) {
            self.known_folders.push(new.to_string());
        }
        self.notice = Some((format!("Renamed folder to {new} ({renamed})"), false));
        self.refresh();
    }

    fn rename_request(&mut self, old: &str, new: &str) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let new_id = sanitize_id(new);
        if new_id == old {
            return;
        }
        if let Some(mut entry) = self.entries.iter().find(|entry| entry.id == old).cloned() {
            entry.id = new_id.clone();
            match store.save(&entry) {
                Ok(_) => {
                    if store.delete(old).is_err() {
                        self.notice = Some(("rename: old entry not removed".to_string(), true));
                    } else {
                        self.notice = Some((format!("Renamed to {new_id}"), false));
                    }
                }
                Err(_) => self.notice = Some(("rename failed".to_string(), true)),
            }
        }
        self.refresh();
    }

    /// Save a collection built by the owner view.
    pub fn save(&mut self, collection: Collection) {
        let Some(store) = self.store.clone() else {
            self.notice = Some(("collections store unavailable".to_string(), true));
            return;
        };
        let id = collection.id.clone();
        let has_credentials = url_has_embedded_credentials(&collection.url);
        match store.save(&collection) {
            Ok(_) => {
                self.notice = Some((
                    if has_credentials {
                        format!("Saved {id} (URL embeds credentials)")
                    } else {
                        format!("Saved {id}")
                    },
                    has_credentials,
                ));
            }
            Err(_) => self.notice = Some(("save failed".to_string(), true)),
        }
        self.refresh();
    }

    /// Load the selected request, warning first when its URL embeds
    /// credentials. Shared by keyboard and mouse so both paths behave alike.
    fn load_selected(&mut self) -> CollectionsOutcome {
        match self.selected_request() {
            Some(request) => {
                if url_has_embedded_credentials(&request.url) {
                    self.notice = Some((
                        "Loaded request with embedded URL credentials".to_string(),
                        true,
                    ));
                }
                CollectionsOutcome::Load(Box::new(request))
            }
            None => CollectionsOutcome::None,
        }
    }

    /// Open the rename prompt for the selected folder or request.
    fn open_rename_prompt(&mut self) {
        match self.selected_row() {
            Some(CollRow::Folder { name, .. }) => {
                if name == "Unfiled" {
                    self.notice = Some((
                        "Unfiled is synthetic; rename is unavailable".to_string(),
                        true,
                    ));
                    return;
                }
                self.open_prompt(PromptKind::Rename, &name, Some(name.clone()), true);
            }
            Some(CollRow::Request { entry }) => {
                if let Some(request) = self.entries.get(entry) {
                    let id = request.id.clone();
                    self.open_prompt(PromptKind::Rename, &id, Some(id.clone()), false);
                }
            }
            None => {}
        }
    }

    /// Handle one key while the sidebar owns focus.
    pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> CollectionsOutcome {
        use crossterm::event::KeyCode;

        if self.prompt.is_some() {
            match key.code {
                KeyCode::Enter => return self.commit_prompt(),
                KeyCode::Tab => {
                    let is_save_folder = self
                        .prompt
                        .as_ref()
                        .is_some_and(|prompt| prompt.kind == PromptKind::SaveFolder);
                    if is_save_folder {
                        return self.commit_prompt();
                    }
                    return CollectionsOutcome::None;
                }
                KeyCode::Esc => {
                    self.prompt = None;
                    return CollectionsOutcome::None;
                }
                _ => {
                    if let Some(prompt) = self.prompt.as_mut() {
                        prompt
                            .input
                            .handle_event(&crossterm::event::Event::Key(key));
                    }
                    return CollectionsOutcome::None;
                }
            }
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                self.warn_embedded_credentials();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected + 1 < self.rows.len() {
                    self.selected += 1;
                }
                self.warn_embedded_credentials();
            }
            KeyCode::Char(' ') | KeyCode::Enter => match self.selected_row() {
                Some(CollRow::Folder { name, .. }) => self.toggle_folder(&name),
                Some(CollRow::Request { .. }) => return self.load_selected(),
                None => {}
            },
            KeyCode::Left | KeyCode::Char('h') => {
                if let Some(name) = self.selected_folder() {
                    self.set_folder(&name, false);
                }
            }
            KeyCode::Right | KeyCode::Char('l') => match self.selected_row() {
                Some(CollRow::Folder { name, .. }) => self.set_folder(&name, true),
                Some(CollRow::Request { .. }) => return self.load_selected(),
                None => {}
            },
            KeyCode::Char('s') => self.open_prompt(PromptKind::SaveName, "", None, false),
            KeyCode::Char('n') => self.open_prompt(PromptKind::NewFolder, "", None, true),
            KeyCode::Char('d') | KeyCode::Delete => self.delete_selected(),
            KeyCode::Char('r') => self.open_rename_prompt(),
            _ => {}
        }
        CollectionsOutcome::None
    }

    /// Mouse click against the last rendered hit rects.
    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> CollectionsOutcome {
        use crossterm::event::{MouseButton, MouseEventKind};
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return CollectionsOutcome::None;
        }
        let hits = self.hits.clone();
        for (hit, rect) in hits {
            if !contains(rect, mouse.column, mouse.row) {
                continue;
            }
            match hit {
                CollHit::Row(index) => {
                    self.selected = index;
                    match self.rows.get(index).cloned() {
                        Some(CollRow::Folder { name, .. }) => self.toggle_folder(&name),
                        Some(CollRow::Request { .. }) => return self.load_selected(),
                        None => {}
                    }
                }
                CollHit::Action(action) => match action {
                    CollAction::Save => self.open_prompt(PromptKind::SaveName, "", None, false),
                    CollAction::NewFolder => {
                        self.open_prompt(PromptKind::NewFolder, "", None, true)
                    }
                    CollAction::Delete => self.delete_selected(),
                    CollAction::Rename => self.open_rename_prompt(),
                    CollAction::Load => return self.load_selected(),
                },
                CollHit::PromptCommit => return self.commit_prompt(),
                CollHit::PromptCancel => self.prompt = None,
            }
            return CollectionsOutcome::None;
        }
        CollectionsOutcome::None
    }

    /// Render the sidebar inside `area`.
    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme, focused: bool) {
        self.hits.clear();
        self.area = area;
        let surface = Style::default().bg(theme.surface).fg(theme.text);
        let title = if focused {
            "▶ COLLECTIONS "
        } else {
            " COLLECTIONS "
        };
        let block = Block::default()
            .title(Span::styled(title, theme.title_style()))
            .borders(Borders::ALL)
            .border_style(if focused {
                theme.focused_border_style()
            } else {
                theme.border_style()
            })
            .style(surface);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height == 0 || inner.width == 0 {
            return;
        }
        frame.render_widget(
            Block::default().style(Style::default().bg(theme.surface)),
            inner,
        );

        let prompt_h = u16::from(self.prompt.is_some());
        let notice_h = u16::from(self.notice.is_some());
        let action_h = 1;
        let list_h = inner.height.saturating_sub(prompt_h + notice_h + action_h);

        // Keep selection visible.
        let list_h_usize = list_h as usize;
        if list_h_usize > 0 {
            if self.selected < self.scroll {
                self.scroll = self.selected;
            }
            if self.selected >= self.scroll + list_h_usize {
                self.scroll = self.selected + 1 - list_h_usize;
            }
        }

        let mut lines: Vec<Line> = Vec::new();
        if self.entries.is_empty() && self.known_folders.is_empty() {
            lines.push(Line::from(Span::styled(
                "  no saved requests",
                theme.subtle_style(),
            )));
            lines.push(Line::from(Span::styled(
                "  s saves Setup",
                theme.subtle_style(),
            )));
        }
        if list_h > 0 {
            for (row_index, row) in self
                .rows
                .iter()
                .enumerate()
                .skip(self.scroll)
                .take(list_h_usize)
            {
                let is_selected = focused && row_index == self.selected;
                let style = if is_selected {
                    theme.selected_row_style()
                } else {
                    surface
                };
                let line = match row {
                    CollRow::Folder {
                        name,
                        count,
                        expanded,
                    } => {
                        let marker = if *expanded { "▾" } else { "▸" };
                        let text = format!(" {marker} {name} ({count})");
                        let clipped = clip(&text, inner.width as usize);
                        Line::from(Span::styled(
                            clipped,
                            if is_selected {
                                style
                            } else {
                                Style::default()
                                    .fg(theme.secondary)
                                    .add_modifier(Modifier::BOLD)
                            },
                        ))
                    }
                    CollRow::Request { entry } => {
                        let method = self
                            .entries
                            .get(*entry)
                            .map(|entry| entry.method.as_str())
                            .unwrap_or("GET");
                        let name = self
                            .entries
                            .get(*entry)
                            .map(|entry| entry.id.as_str())
                            .unwrap_or("?");
                        let badge = format!("{method:<6}");
                        let used = badge.chars().count() + name.chars().count() + 3;
                        let pad = (inner.width as usize).saturating_sub(used);
                        Line::from(vec![
                            Span::styled("  ", style),
                            Span::styled(
                                badge,
                                if is_selected {
                                    style
                                } else {
                                    Style::default().fg(theme.primary)
                                },
                            ),
                            Span::styled(name.to_string(), style),
                            Span::styled(" ".repeat(pad), style),
                        ])
                    }
                };
                self.hits.push((
                    CollHit::Row(row_index),
                    Rect {
                        x: inner.x,
                        y: inner.y + lines.len() as u16,
                        width: inner.width,
                        height: 1,
                    },
                ));
                lines.push(line);
            }
        }
        frame.render_widget(
            Paragraph::new(lines).style(surface),
            Rect {
                x: inner.x,
                y: inner.y,
                width: inner.width,
                height: list_h,
            },
        );

        let mut y = inner.y + list_h;
        if let Some((message, warning)) = &self.notice {
            let style = if *warning {
                theme.warning_style()
            } else {
                theme.subtle_style()
            };
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    clip(&format!(" {message}"), inner.width as usize),
                    style,
                )))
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
        if let Some(prompt) = &self.prompt {
            let label = match prompt.kind {
                PromptKind::SaveName => "Save as: ",
                PromptKind::SaveFolder => "Folder: ",
                PromptKind::NewFolder => "New folder: ",
                PromptKind::Rename => "Rename: ",
            };
            let shown = prompt.input.value();
            let cursor = prompt.input.visual_cursor();
            let avail = (inner.width as usize).saturating_sub(label.len() + 4);
            let start = cursor.saturating_sub(avail);
            let text: String = shown.chars().skip(start).take(avail).collect();
            let used = label.len() + text.chars().count();
            let pad = (inner.width as usize).saturating_sub(used + 3);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(label, theme.title_style()),
                    Span::styled(text, theme.focused_field_style()),
                    Span::raw(" ".repeat(pad)),
                    Span::styled(
                        "[x]",
                        Style::default()
                            .fg(theme.error)
                            .bg(theme.surface)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]))
                .style(surface),
                Rect {
                    x: inner.x,
                    y,
                    width: inner.width,
                    height: 1,
                },
            );
            let commit = Rect {
                x: inner.x,
                y,
                width: inner.width.saturating_sub(3),
                height: 1,
            };
            self.hits.push((CollHit::PromptCommit, commit));
            self.hits.push((
                CollHit::PromptCancel,
                Rect {
                    x: inner.x + inner.width.saturating_sub(3),
                    y,
                    width: 3,
                    height: 1,
                },
            ));
            y += 1;
        }

        // Action chips.
        let chips = [
            ("[Save]", CollAction::Save),
            ("[New]", CollAction::NewFolder),
            ("[Del]", CollAction::Delete),
            ("[Ren]", CollAction::Rename),
            ("[Load]", CollAction::Load),
        ];
        let mut spans = Vec::new();
        let mut x = inner.x;
        for (label, action) in chips {
            let width = label.chars().count() as u16;
            if x + width > inner.x + inner.width {
                break;
            }
            spans.push(Span::styled(
                label,
                Style::default().fg(theme.secondary).bg(theme.highlight),
            ));
            self.hits.push((
                CollHit::Action(action),
                Rect {
                    x,
                    y,
                    width,
                    height: 1,
                },
            ));
            x += width + 1;
            if x < inner.x + inner.width {
                spans.push(Span::raw(" "));
                x += 1;
            }
        }
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(surface),
            Rect {
                x: inner.x,
                y,
                width: inner.width,
                height: 1,
            },
        );
    }
}

/// Keep a saved name id-safe: `[A-Za-z0-9_-]`, non-empty, bounded.
pub fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.starts_with('-') || out.starts_with('_') {
        out.remove(0);
    }
    while out.ends_with('-') || out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("request");
    }
    out.truncate(64);
    out
}

fn clip(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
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

    fn temp_store() -> (tempfile::TempDir, CollectionStore) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CollectionStore::new(dir.path().join("collections"));
        (dir, store)
    }

    #[test]
    fn responsive_default_opens_only_at_wide_widths() {
        let pane = CollectionsPane::new(None);
        assert!(!pane.open_effective(80));
        assert!(!pane.open_effective(129));
        assert!(pane.open_effective(130));
        assert!(pane.open_effective(200));
    }

    #[test]
    fn tree_groups_by_folder_and_toggles() {
        let (_dir, store) = temp_store();
        let mut one = Collection::new("orders");
        one.folder = Some("work".into());
        store.save(&one).expect("save");
        let mut two = Collection::new("health");
        two.folder = Some("work".into());
        store.save(&two).expect("save");
        let mut pane = CollectionsPane::new(Some(store));
        pane.refresh();
        assert_eq!(pane.rows.len(), 3, "folder + two requests");
        assert_eq!(
            pane.handle_key(key(KeyCode::Char(' '))),
            CollectionsOutcome::None
        );
        assert_eq!(pane.rows.len(), 1, "folder collapsed");
        assert_eq!(
            pane.handle_key(key(KeyCode::Char(' '))),
            CollectionsOutcome::None
        );
        assert_eq!(pane.rows.len(), 3, "folder expanded");
    }

    #[test]
    fn enter_on_request_returns_it_for_loading() {
        let (_dir, store) = temp_store();
        let mut saved = Collection::new("orders");
        saved.url = "http://127.0.0.1:9/v1/orders".into();
        saved.folder = Some("work".into());
        store.save(&saved).expect("save");
        let mut pane = CollectionsPane::new(Some(store));
        pane.refresh();
        pane.handle_key(key(KeyCode::Down));
        match pane.handle_key(key(KeyCode::Enter)) {
            CollectionsOutcome::Load(loaded) => assert_eq!(loaded.id, "orders"),
            other => panic!("expected Load, got {other:?}"),
        }
    }

    #[test]
    fn save_prompt_stages_name_then_folder() {
        let (_dir, store) = temp_store();
        let mut pane = CollectionsPane::new(Some(store));
        pane.handle_key(key(KeyCode::Char('s')));
        for ch in "my-req".chars() {
            pane.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            pane.handle_key(key(KeyCode::Enter)),
            CollectionsOutcome::None
        );
        for ch in "team".chars() {
            pane.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            pane.handle_key(key(KeyCode::Enter)),
            CollectionsOutcome::SaveRequest {
                id: "my-req".to_string(),
                folder: Some("team".to_string())
            }
        );
        assert!(pane.prompt.is_none());
    }

    #[test]
    fn embedded_credentials_warn_without_echoing_the_url() {
        let (_dir, store) = temp_store();
        let mut saved = Collection::new("secret");
        saved.url = "http://user:pass@127.0.0.1:9/x".into();
        store.save(&saved).expect("save");
        let mut pane = CollectionsPane::new(Some(store));
        pane.refresh();
        pane.handle_key(key(KeyCode::Down));
        let (message, warning) = pane.notice.clone().expect("warning");
        assert!(warning);
        assert!(!message.contains("user"), "{message}");
        assert!(!message.contains("pass"), "{message}");
    }

    #[test]
    fn sanitize_id_keeps_only_safe_characters() {
        assert_eq!(sanitize_id("my req/../x"), "my-req-x");
        assert_eq!(sanitize_id("???"), "request");
        assert_eq!(sanitize_id("--a--"), "a");
    }

    #[test]
    fn unfiled_folder_refuses_delete_and_rename() {
        let (_dir, store) = temp_store();
        let mut saved = Collection::new("loose");
        saved.folder = None;
        store.save(&saved).expect("save");
        let mut pane = CollectionsPane::new(Some(store));
        pane.refresh();
        assert!(
            matches!(pane.rows.first(), Some(CollRow::Folder { name, .. }) if name == "Unfiled")
        );
        pane.handle_key(key(KeyCode::Char('d')));
        let (message, warning) = pane.notice.clone().expect("notice");
        assert!(warning);
        assert!(message.contains("synthetic"), "{message}");
        assert_eq!(pane.entries.len(), 1, "nothing was deleted");

        pane.handle_key(key(KeyCode::Char('r')));
        let (message, warning) = pane.notice.clone().expect("notice");
        assert!(warning);
        assert!(message.contains("synthetic"), "{message}");
        assert!(pane.prompt.is_none(), "rename prompt is refused");
    }

    #[test]
    fn mouse_load_warns_on_embedded_credentials_without_echoing_them() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let (_dir, store) = temp_store();
        let mut saved = Collection::new("secret");
        saved.url = "http://user:pass@127.0.0.1:9/x".into();
        store.save(&saved).expect("save");
        let mut pane = CollectionsPane::new(Some(store));
        pane.refresh();
        // Row 0 is the Unfiled folder, row 1 the request.
        pane.hits = vec![(
            CollHit::Row(1),
            Rect {
                x: 0,
                y: 0,
                width: 20,
                height: 1,
            },
        )];
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 1,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        assert!(matches!(
            pane.handle_mouse(click),
            CollectionsOutcome::Load(_)
        ));
        let (message, warning) = pane.notice.clone().expect("warning");
        assert!(warning);
        assert!(
            !message.contains("user") && !message.contains("pass"),
            "{message}"
        );
    }
}
