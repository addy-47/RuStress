//! Collapsible Collections & Folders sidebar (L4-T4), backed by
//! [`crate::collections::CollectionStore`].
//!
//! The tree groups saved requests by their `folder` field. Folder rows
//! expand/collapse; request rows load into Setup. Header and cookie values
//! are credentials and are never shown or logged: rows show the method and
//! the saved name only, and credential warnings name no value.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;

use super::helpers::render_surface_panel;
use crate::collections::{Collection, CollectionStore, url_has_embedded_credentials};
use crate::tui::dialogs::{centered_rect, dim_backdrop};
use crate::tui::theme::Theme;

/// ATAC-inspired choice / confirm modals (MIT, adapted from
/// `atac/src/tui/ui/popups/{creating_element,deleting_collection,deleting_request}.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionModal {
    /// Choice modal behind `[New]`: 0 = New Folder, 1 = New Request.
    NewChoice { selected: usize },
    /// Confirmation modal defaulting to `confirm_yes = false` (`No`).
    ConfirmDelete {
        target_name: String,
        is_folder: bool,
        member_count: usize,
        confirm_yes: bool,
    },
}

/// Inline naming prompt kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    SaveName,
    SaveFolder,
    NewFolder,
    Rename,
    ImportBruno,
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
    ModalNewFolder,
    ModalNewRequest,
    ModalConfirmNo,
    ModalConfirmYes,
}

/// Sidebar action ids for the chip row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollAction {
    Save,
    NewFolder,
    Delete,
    Rename,
    Load,
    ImportBruno,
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
    /// Active choice/confirmation modal (blocks immediate delete / ambiguous New).
    pub modal: Option<CollectionModal>,
    /// Last rendered modal rect (for click-outside dismissal).
    pub modal_area: Rect,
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
            modal: None,
            modal_area: Rect::default(),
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

    /// True when an inline prompt or modal owns focus inside Collections.
    pub fn has_overlay(&self) -> bool {
        self.prompt.is_some() || self.modal.is_some()
    }

    fn open_new_choice(&mut self) {
        self.modal = Some(CollectionModal::NewChoice { selected: 0 });
    }

    fn request_delete_selected(&mut self) {
        if self.store.is_none() {
            self.notice = Some(("collections store unavailable".to_string(), true));
            return;
        }
        match self.selected_row() {
            Some(CollRow::Request { entry }) => {
                if let Some(collection) = self.entries.get(entry) {
                    self.modal = Some(CollectionModal::ConfirmDelete {
                        target_name: collection.id.clone(),
                        is_folder: false,
                        member_count: 1,
                        confirm_yes: false,
                    });
                }
            }
            Some(CollRow::Folder { name, count, .. }) => {
                if name == "Unfiled" {
                    self.notice = Some((
                        "Unfiled is synthetic; delete its requests individually".to_string(),
                        true,
                    ));
                    return;
                }
                self.modal = Some(CollectionModal::ConfirmDelete {
                    target_name: name,
                    is_folder: true,
                    member_count: count,
                    confirm_yes: false,
                });
            }
            None => {}
        }
    }

    fn execute_delete(&mut self, target_name: &str, is_folder: bool) {
        let Some(store) = self.store.clone() else {
            self.notice = Some(("collections store unavailable".to_string(), true));
            return;
        };
        if !is_folder {
            match store.delete(target_name) {
                Ok(()) => {
                    self.notice = Some((format!("Deleted {target_name}"), false));
                }
                Err(_) => {
                    self.notice = Some(("delete failed".to_string(), true));
                }
            }
            self.refresh();
        } else {
            let members: Vec<String> = self
                .entries
                .iter()
                .filter(|entry| entry.folder.as_deref() == Some(target_name))
                .map(|entry| entry.id.clone())
                .collect();
            let mut removed = 0;
            for id in &members {
                if store.delete(id).is_ok() {
                    removed += 1;
                }
            }
            self.known_folders.retain(|folder| folder != target_name);
            self.expanded.remove(target_name);
            self.notice = Some((format!("Deleted folder {target_name} ({removed})"), false));
            self.refresh();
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
            PromptKind::ImportBruno => {
                self.prompt = None;
                if !text.is_empty() {
                    self.import_bruno(&text);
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

    /// Open the Bruno directory import prompt.
    pub fn open_import_prompt(&mut self) {
        self.open_prompt(PromptKind::ImportBruno, "", None, false);
    }

    /// Import a Bruno collection directory into the global store and refresh.
    fn import_bruno(&mut self, raw_path: &str) {
        let Some(store) = self.store.clone() else {
            self.notice = Some(("collections store unavailable".to_string(), true));
            return;
        };
        let path = expand_home(raw_path);
        match crate::collections::import_bruno_dir(&path, &store) {
            Ok(report) => {
                let mut message = format!(
                    "Imported {} requests ({} skipped)",
                    report.imported, report.skipped
                );
                if let Some(warning) = report.warnings.first() {
                    message.push_str(" - ");
                    message.push_str(warning);
                }
                let warning = report.skipped > 0 || !report.warnings.is_empty();
                self.notice = Some((message, warning));
                self.refresh();
            }
            Err(_) => {
                self.notice = Some(("Bruno import failed".to_string(), true));
            }
        }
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

        if let Some(modal) = self.modal.clone() {
            match modal {
                CollectionModal::NewChoice { selected } => match key.code {
                    KeyCode::Esc => self.modal = None,
                    KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Tab
                    | KeyCode::Char('h')
                    | KeyCode::Char('l') => {
                        self.modal = Some(CollectionModal::NewChoice {
                            selected: usize::from(selected == 0),
                        });
                    }
                    KeyCode::Enter => {
                        self.modal = None;
                        if selected == 0 {
                            self.open_prompt(PromptKind::NewFolder, "", None, true);
                        } else {
                            self.open_prompt(PromptKind::SaveName, "", None, false);
                        }
                    }
                    _ => {}
                },
                CollectionModal::ConfirmDelete {
                    target_name,
                    is_folder,
                    member_count,
                    confirm_yes,
                } => match key.code {
                    KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                        self.modal = None;
                    }
                    KeyCode::Char('y') | KeyCode::Char('Y') => {
                        self.modal = None;
                        self.execute_delete(&target_name, is_folder);
                    }
                    KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::Tab
                    | KeyCode::Char('h')
                    | KeyCode::Char('l') => {
                        self.modal = Some(CollectionModal::ConfirmDelete {
                            target_name,
                            is_folder,
                            member_count,
                            confirm_yes: !confirm_yes,
                        });
                    }
                    KeyCode::Enter => {
                        self.modal = None;
                        if confirm_yes {
                            self.execute_delete(&target_name, is_folder);
                        }
                    }
                    _ => {}
                },
            }
            return CollectionsOutcome::None;
        }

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
            KeyCode::Char('n') => self.open_new_choice(),
            KeyCode::Char('d') | KeyCode::Delete => self.request_delete_selected(),
            KeyCode::Char('r') => self.open_rename_prompt(),
            KeyCode::Char('i') => self.open_import_prompt(),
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
        if let Some(modal) = self.modal.clone() {
            for (hit, rect) in hits {
                if !contains(rect, mouse.column, mouse.row) {
                    continue;
                }
                match (modal.clone(), hit) {
                    (CollectionModal::NewChoice { .. }, CollHit::ModalNewFolder) => {
                        self.modal = None;
                        self.open_prompt(PromptKind::NewFolder, "", None, true);
                        return CollectionsOutcome::None;
                    }
                    (CollectionModal::NewChoice { .. }, CollHit::ModalNewRequest) => {
                        self.modal = None;
                        self.open_prompt(PromptKind::SaveName, "", None, false);
                        return CollectionsOutcome::None;
                    }
                    (CollectionModal::ConfirmDelete { .. }, CollHit::ModalConfirmNo) => {
                        self.modal = None;
                        return CollectionsOutcome::None;
                    }
                    (
                        CollectionModal::ConfirmDelete {
                            target_name,
                            is_folder,
                            ..
                        },
                        CollHit::ModalConfirmYes,
                    ) => {
                        self.modal = None;
                        self.execute_delete(&target_name, is_folder);
                        return CollectionsOutcome::None;
                    }
                    _ => {}
                }
            }
            if !contains(self.modal_area, mouse.column, mouse.row) {
                self.modal = None;
            }
            return CollectionsOutcome::None;
        }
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
                    CollAction::NewFolder => self.open_new_choice(),
                    CollAction::Delete => self.request_delete_selected(),
                    CollAction::Rename => self.open_rename_prompt(),
                    CollAction::Load => return self.load_selected(),
                    CollAction::ImportBruno => self.open_import_prompt(),
                },
                CollHit::PromptCommit => return self.commit_prompt(),
                CollHit::PromptCancel => self.prompt = None,
                CollHit::ModalNewFolder
                | CollHit::ModalNewRequest
                | CollHit::ModalConfirmNo
                | CollHit::ModalConfirmYes => {}
            }
            return CollectionsOutcome::None;
        }
        CollectionsOutcome::None
    }

    /// Render the sidebar inside `area`.
    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme, focused: bool) {
        self.hits.clear();
        self.area = area;
        self.modal_area = Rect::default();
        let surface = Style::default().bg(theme.surface).fg(theme.text);
        let title = if focused {
            "▶ COLLECTIONS "
        } else {
            " COLLECTIONS "
        };
        let frame_area = frame.area();
        let spacious = frame_area.width >= 120 && frame_area.height >= 34;
        let pad = if spacious {
            Padding::new(1, 1, 1, 1)
        } else {
            Padding::horizontal(1)
        };
        let inner = render_surface_panel(
            frame,
            area,
            Span::styled(title, theme.title_style().bg(theme.bg)),
            Alignment::Left,
            if focused {
                theme.focused_border_style()
            } else {
                theme.border_style()
            },
            pad,
            theme,
        );
        if inner.height == 0 || inner.width == 0 {
            return;
        }

        let prompt_h = u16::from(self.prompt.is_some());
        let path_hint_h = u16::from(self.selected_request().is_some());
        let notice_h = u16::from(self.notice.is_some());
        let action_h = 1;
        let list_h = inner
            .height
            .saturating_sub(prompt_h + path_hint_h + notice_h + action_h);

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
        if let Some(req) = self.selected_request() {
            let path = redacted_url_path(&req.url);
            let hint = if path.is_empty() {
                "path: /".to_string()
            } else {
                format!("path: {path}")
            };
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    clip(&hint, inner.width as usize),
                    theme.subtle_style(),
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
                PromptKind::ImportBruno => "Bruno dir: ",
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

        // Action chips. Import sits second so it stays visible in the
        // narrow sidebar; its label shortens when the frame is not spacious.
        let import_chip = if spacious { "[Import]" } else { "[Imp]" };
        let chips = [
            ("[Save]", CollAction::Save),
            (import_chip, CollAction::ImportBruno),
            ("[+ New]", CollAction::NewFolder),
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

        if let Some(modal) = self.modal.clone() {
            self.render_modal(frame, theme, &modal);
        }
    }

    fn render_modal(&mut self, frame: &mut Frame<'_>, theme: &Theme, modal: &CollectionModal) {
        let frame_area = frame.area();
        let popup_w = match modal {
            CollectionModal::NewChoice { .. } => 38u16.min(frame_area.width.saturating_sub(2)),
            CollectionModal::ConfirmDelete { .. } => 48u16.min(frame_area.width.saturating_sub(2)),
        };
        let popup_h = match modal {
            CollectionModal::NewChoice { .. } => 5u16.min(frame_area.height.saturating_sub(2)),
            CollectionModal::ConfirmDelete { .. } => 6u16.min(frame_area.height.saturating_sub(2)),
        };
        let popup = centered_rect(frame_area, 60, 30);
        let popup = Rect {
            x: frame_area.x + frame_area.width.saturating_sub(popup_w) / 2,
            y: frame_area.y + frame_area.height.saturating_sub(popup_h) / 2,
            width: popup_w.max(popup.width.min(popup_w)),
            height: popup_h.max(popup.height.min(popup_h)),
        };
        self.modal_area = popup;
        dim_backdrop(frame, frame_area, popup, theme);
        frame.render_widget(Clear, popup);

        let surface = Style::default().bg(theme.surface).fg(theme.text);
        let (title, prompt_line, left_lbl, right_lbl, left_sel, left_hit, right_hit) = match modal {
            CollectionModal::NewChoice { selected } => (
                " Create new ",
                "Choose what to create:".to_string(),
                "[New Folder]",
                "[New Request]",
                *selected == 0,
                CollHit::ModalNewFolder,
                CollHit::ModalNewRequest,
            ),
            CollectionModal::ConfirmDelete {
                target_name,
                is_folder,
                member_count,
                confirm_yes,
            } => {
                let text = if *is_folder {
                    let noun = if *member_count == 1 {
                        "request"
                    } else {
                        "requests"
                    };
                    format!("Delete folder \"{target_name}\" ({member_count} {noun})?")
                } else {
                    format!("Delete request \"{target_name}\"?")
                };
                (
                    " Confirm delete ",
                    text,
                    "[No]",
                    "[Yes]",
                    !*confirm_yes,
                    CollHit::ModalConfirmNo,
                    CollHit::ModalConfirmYes,
                )
            }
        };

        let block = Block::default()
            .title(Span::styled(title, theme.title_style()))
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
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                clip(&prompt_line, inner.width as usize),
                surface,
            )))
            .alignment(Alignment::Center)
            .style(surface),
            rows[0],
        );
        let cols = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(rows[1]);
        let active_style = theme.tab_active_style();
        let inactive_style = Style::default().fg(theme.subtle).bg(theme.highlight);
        frame.render_widget(
            Paragraph::new(Span::styled(
                left_lbl,
                if left_sel {
                    active_style
                } else {
                    inactive_style
                },
            ))
            .alignment(Alignment::Center)
            .style(surface),
            cols[0],
        );
        frame.render_widget(
            Paragraph::new(Span::styled(
                right_lbl,
                if left_sel {
                    inactive_style
                } else {
                    active_style
                },
            ))
            .alignment(Alignment::Center)
            .style(surface),
            cols[1],
        );
        self.hits.push((left_hit, cols[0]));
        self.hits.push((right_hit, cols[1]));
    }
}

/// Extract a redacted path hint (never exposes scheme, host, userinfo, or query).
fn redacted_url_path(url: &str) -> String {
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let after_slash = without_scheme
        .find('/')
        .map(|idx| &without_scheme[idx..])
        .unwrap_or("");
    after_slash
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_string()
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

/// Expand a leading `~` or `~/` from `HOME`; other paths pass through.
fn expand_home(raw: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    expand_home_with(raw, home.as_deref())
}

fn expand_home_with(raw: &str, home: Option<&Path>) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(trimmed));
    }
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Some(home) = home
    {
        return home.join(rest);
    }
    PathBuf::from(trimmed)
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
    fn import_prompt_saves_a_bruno_directory_and_refreshes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("bruno");
        std::fs::create_dir_all(root.join("team")).expect("mkdir");
        std::fs::write(
            root.join("opencollection.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: auth\n",
        )
        .expect("marker");
        std::fs::write(
            root.join("team/health.yml"),
            "info:\n  name: health\nhttp:\n  method: GET\n  url: '{{local_url}}/health'\n",
        )
        .expect("request");
        let store = CollectionStore::new(dir.path().join("store"));
        let mut pane = CollectionsPane::new(Some(store));

        pane.handle_key(key(KeyCode::Char('i')));
        assert!(
            matches!(
                pane.prompt.as_ref().map(|prompt| prompt.kind),
                Some(PromptKind::ImportBruno)
            ),
            "i opens the Bruno import prompt"
        );
        for ch in root.to_string_lossy().chars() {
            pane.handle_key(key(KeyCode::Char(ch)));
        }
        pane.handle_key(key(KeyCode::Enter));

        assert!(pane.prompt.is_none(), "Enter closes the prompt");
        assert_eq!(pane.entries.len(), 1, "the list refreshes after import");
        assert_eq!(pane.entries[0].folder.as_deref(), Some("team"));
        let (message, warning) = pane.notice.clone().expect("notice");
        assert!(!warning, "{message}");
        assert_eq!(message, "Imported 1 requests (0 skipped)");
    }

    #[test]
    fn import_prompt_reports_a_bad_directory_without_panicking() {
        let (_dir, store) = temp_store();
        let mut pane = CollectionsPane::new(Some(store));
        pane.handle_key(key(KeyCode::Char('i')));
        for ch in "/definitely/not/a/bruno/collection".chars() {
            pane.handle_key(key(KeyCode::Char(ch)));
        }
        pane.handle_key(key(KeyCode::Enter));
        let (message, warning) = pane.notice.clone().expect("notice");
        assert!(warning);
        assert_eq!(message, "Bruno import failed");
    }

    #[test]
    fn home_expansion_only_touches_a_leading_tilde() {
        let home = Path::new("/home/u");
        assert_eq!(
            expand_home_with("~/bruno", Some(home)),
            PathBuf::from("/home/u/bruno")
        );
        assert_eq!(expand_home_with("~", Some(home)), PathBuf::from("/home/u"));
        assert_eq!(
            expand_home_with("/tmp/~/x", Some(home)),
            PathBuf::from("/tmp/~/x")
        );
        assert_eq!(
            expand_home_with("~/x", None),
            PathBuf::from("~/x"),
            "no HOME means the path is unchanged"
        );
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

    #[test]
    fn destructive_delete_requires_confirmation_and_esc_cancels() {
        let (_dir, store) = temp_store();
        let mut req1 = Collection::new("login");
        req1.folder = Some("auth".into());
        req1.url = "http://user:pass@127.0.0.1:9/v1/login".into();
        let mut req2 = Collection::new("logout");
        req2.folder = Some("auth".into());
        store.save(&req1).expect("save 1");
        store.save(&req2).expect("save 2");

        let mut pane = CollectionsPane::new(Some(store));
        pane.refresh();
        // Row 0 is folder "auth" with 2 requests.
        pane.handle_key(key(KeyCode::Char('d')));
        assert_eq!(
            pane.modal,
            Some(CollectionModal::ConfirmDelete {
                target_name: "auth".to_string(),
                is_folder: true,
                member_count: 2,
                confirm_yes: false,
            })
        );
        // Esc cancels leaving disk untouched.
        pane.handle_key(key(KeyCode::Esc));
        assert!(pane.modal.is_none());
        assert_eq!(pane.entries.len(), 2);

        // `d` then `Enter` on default `No` leaves disk untouched.
        pane.handle_key(key(KeyCode::Char('d')));
        pane.handle_key(key(KeyCode::Enter));
        assert_eq!(pane.entries.len(), 2);

        // `d` then `y` deletes the folder and its requests.
        pane.handle_key(key(KeyCode::Char('d')));
        pane.handle_key(key(KeyCode::Char('y')));
        assert!(pane.entries.is_empty());

        // Redacted URL path hint never exposes embedded credentials.
        assert_eq!(
            redacted_url_path("http://user:pass@127.0.0.1:9/v1/login?token=secret"),
            "/v1/login"
        );
    }
}
