//! Command registry (TU-14): every advertisable key action is defined
//! once here. Execution dispatch, help text, status-bar hints, leader
//! line, and the palette are all generated from this table; no view
//! hand-writes key hints. A hint is shown only where the command is
//! effective in the current context (TU-5).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Stable command identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandId {
    Quit,
    StartRun,
    StopRun,
    SwitchToConfig,
    SwitchToDashboard,
    SwitchToHistory,
    NextView,
    PrevView,
    NextField,
    PrevField,
    ToggleMode,
    OpenHelp,
    OpenPalette,
    CycleTheme,
    OpenThemePicker,
    ImportCurl,
    ImportBruno,
    ToggleCollections,
    ToggleSchedule,
}

/// Which top-level view a hint/dispatch applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintContext {
    Config,
    Dashboard,
    History,
}

/// Which dialog is open, for context-aware hints and dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Help,
    Palette,
    ThemePicker,
}

/// Effective-context facts shared by hint generation and dispatch.
#[derive(Debug, Clone, Copy)]
pub struct KeyCtx {
    pub view: HintContext,
    pub dialog: Option<DialogKind>,
    pub run_active: bool,
    /// Space toggles the load mode only outside Headers/Body fields.
    pub space_toggles: bool,
    pub no_color: bool,
    /// A text field owns printable input (runner form or dialog).
    pub text_field_focused: bool,
    /// An inline prompt or row edit in a view is open; Esc cancels it first.
    pub inline_edit_open: bool,
}

/// One registered command.
#[derive(Debug, Clone, Copy)]
pub struct CommandDef {
    pub id: CommandId,
    pub title: &'static str,
    /// Short label for the generated leader line.
    pub short: &'static str,
    pub group: &'static str,
    /// Display bind, e.g. `"Ctrl+R"`.
    pub keybind: &'static str,
    /// Chord key after the `Ctrl+B` leader, if any.
    pub leader_key: Option<char>,
    /// Views where the hint is truthful (never dialogs: a dialog traps
    /// keys, so view commands are not advertised there).
    pub contexts: &'static [HintContext],
}

const RUNNER: &[HintContext] = &[HintContext::Config];
const ALL_VIEWS: &[HintContext] = &[
    HintContext::Config,
    HintContext::Dashboard,
    HintContext::History,
];
const NON_TEXT_VIEWS: &[HintContext] = &[HintContext::Dashboard, HintContext::History];

/// The registry. Single source for dispatch, hints, leader line, palette, and Quick Guide.
pub static COMMANDS: &[CommandDef] = &[
    CommandDef {
        id: CommandId::Quit,
        title: "Quit",
        short: "quit",
        group: "Session",
        keybind: "Esc/Ctrl+C/Ctrl+Q",
        leader_key: Some('q'),
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::StartRun,
        title: "Start or restart run",
        short: "run",
        group: "Run",
        keybind: "Ctrl+R",
        leader_key: Some('r'),
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::StopRun,
        title: "Stop run",
        short: "stop",
        group: "Run",
        keybind: "Ctrl+S",
        leader_key: Some('s'),
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::SwitchToConfig,
        title: "Setup",
        short: "setup",
        group: "View",
        keybind: "Ctrl+B 1",
        leader_key: Some('1'),
        contexts: NON_TEXT_VIEWS,
    },
    CommandDef {
        id: CommandId::SwitchToDashboard,
        title: "Dashboard",
        short: "dash",
        group: "View",
        keybind: "Ctrl+B 2",
        leader_key: Some('2'),
        contexts: &[HintContext::Config, HintContext::History],
    },
    CommandDef {
        id: CommandId::SwitchToHistory,
        title: "History",
        short: "history",
        group: "View",
        keybind: "Ctrl+B 3",
        leader_key: Some('3'),
        contexts: &[HintContext::Config, HintContext::Dashboard],
    },
    CommandDef {
        id: CommandId::NextView,
        title: "Next view",
        short: "next view",
        group: "View",
        keybind: "Shift+Right",
        leader_key: Some('v'),
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::PrevView,
        title: "Prev view",
        short: "prev view",
        group: "View",
        keybind: "Shift+Left",
        leader_key: None,
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::NextField,
        title: "Next field",
        short: "next",
        group: "Form",
        keybind: "Tab",
        leader_key: Some('n'),
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::PrevField,
        title: "Previous field",
        short: "prev",
        group: "Form",
        keybind: "Shift+Tab",
        leader_key: Some('b'),
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::ToggleMode,
        title: "Toggle load mode",
        short: "mode",
        group: "Form",
        keybind: "Space",
        leader_key: Some('m'),
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::OpenHelp,
        title: "Quick Guide (help)",
        short: "help",
        group: "Session",
        keybind: "F1/?",
        leader_key: Some('h'),
        contexts: NON_TEXT_VIEWS,
    },
    CommandDef {
        id: CommandId::OpenPalette,
        title: "Command palette",
        short: "palette",
        group: "Session",
        keybind: "Ctrl+P",
        leader_key: Some('p'),
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::CycleTheme,
        title: "Cycle theme",
        short: "theme",
        group: "Appearance",
        keybind: "Ctrl+T",
        leader_key: None,
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::OpenThemePicker,
        title: "Theme picker",
        short: "picker",
        group: "Appearance",
        keybind: "Ctrl+B t",
        leader_key: Some('t'),
        contexts: NON_TEXT_VIEWS,
    },
    CommandDef {
        id: CommandId::ImportCurl,
        title: "Import cURL",
        short: "curl",
        group: "Request",
        keybind: "Paste",
        leader_key: None,
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::ImportBruno,
        title: "Import Bruno Collection",
        short: "bruno",
        group: "Request",
        keybind: "Ctrl+B i",
        leader_key: Some('i'),
        contexts: ALL_VIEWS,
    },
    CommandDef {
        id: CommandId::ToggleCollections,
        title: "Toggle Collections sidebar",
        short: "collections",
        group: "Layout",
        keybind: "Click [Collections]",
        leader_key: None,
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::ToggleSchedule,
        title: "Toggle Load Profile drawer",
        short: "profile",
        group: "Layout",
        keybind: "Click [Profile]",
        leader_key: None,
        contexts: RUNNER,
    },
];

pub fn by_leader_key(key: char) -> Option<&'static CommandDef> {
    COMMANDS.iter().find(|def| def.leader_key == Some(key))
}

/// Registry-generated hints for the current effective context.
/// Dialogs advertise only dialog-effective keys (plus Ctrl+C, which
/// truly quits through the trap per TU-2). View-switch hints name the
/// *other* view. Stop/contextual binds appear only when effective.
pub fn hints_for(ctx: &KeyCtx) -> Vec<(&'static str, &'static str)> {
    if let Some(kind) = ctx.dialog {
        let mut hints: Vec<(&str, &str)> =
            vec![("Esc", "Close"), ("Ctrl+C", "Quit"), ("Up/Down", "Select")];
        match kind {
            DialogKind::Help => {}
            DialogKind::Palette => hints.push(("Enter", "Run command")),
            DialogKind::ThemePicker => hints.push(("Enter", "Apply theme")),
        }
        return hints;
    }

    let mut seen: Vec<&'static str> = Vec::new();
    let mut hints = Vec::new();
    for def in COMMANDS.iter() {
        if !def.contexts.contains(&ctx.view) {
            continue;
        }
        let effective = match def.id {
            CommandId::StopRun => ctx.run_active,
            CommandId::ToggleMode => ctx.space_toggles,
            CommandId::CycleTheme | CommandId::OpenThemePicker => !ctx.no_color,
            CommandId::SwitchToConfig => ctx.view != HintContext::Config,
            CommandId::SwitchToDashboard => ctx.view != HintContext::Dashboard,
            CommandId::SwitchToHistory => ctx.view != HintContext::History,
            CommandId::NextView | CommandId::PrevView => true,
            _ => true,
        };
        if !effective || seen.contains(&def.keybind) {
            continue;
        }
        seen.push(def.keybind);
        hints.push((def.keybind, def.title));
    }
    hints
}

/// Leader-line text generated from the registry: `<chord> <short>` for
/// every leader-bindable command, in registration order.
pub fn leader_hint_line() -> String {
    let parts: Vec<String> = COMMANDS
        .iter()
        .filter_map(|def| def.leader_key.map(|ch| format!("{ch} {}", def.short)))
        .collect();
    format!(" {} · Esc cancel ", parts.join(" · "))
}

/// What a keypress dispatches to (single source for execution).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    Command(CommandId),
    /// Arm the `Ctrl+B` leader (state lives in `App`).
    ArmLeader,
    /// Recognised bind, ineffective here: consume without effect so it
    /// never types into a field.
    Consume,
}

/// Map a key event to a command using the registry binds and the
/// current effective context. The dialog trap and leader-chord layers
/// run before this in `App`; Ctrl+C/Ctrl+Q are checked by the caller
/// ahead of every layer (TU-2), and also resolve here to `Quit`.
pub fn dispatch_key(key: KeyEvent, ctx: &KeyCtx) -> Option<Dispatch> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let in_dialog = ctx.dialog.is_some();

    if ctrl && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('q')) {
        return Some(Dispatch::Command(CommandId::Quit));
    }
    if ctrl && key.code == KeyCode::Char('p') {
        return if in_dialog {
            Some(Dispatch::Consume)
        } else {
            Some(Dispatch::Command(CommandId::OpenPalette))
        };
    }
    if ctrl && key.code == KeyCode::Char('t') {
        return if in_dialog || ctx.no_color {
            Some(Dispatch::Consume)
        } else {
            Some(Dispatch::Command(CommandId::CycleTheme))
        };
    }
    if ctrl && key.code == KeyCode::Char('r') {
        return if in_dialog {
            Some(Dispatch::Consume)
        } else {
            Some(Dispatch::Command(CommandId::StartRun))
        };
    }
    if ctrl && key.code == KeyCode::Char('s') {
        return if !in_dialog && ctx.run_active {
            Some(Dispatch::Command(CommandId::StopRun))
        } else {
            Some(Dispatch::Consume)
        };
    }
    if ctrl && key.code == KeyCode::Char('b') {
        return if !in_dialog && !ctx.text_field_focused {
            Some(Dispatch::ArmLeader)
        } else {
            Some(Dispatch::Consume)
        };
    }
    if !in_dialog && key.modifiers == KeyModifiers::SHIFT {
        if key.code == KeyCode::Right {
            return Some(Dispatch::Command(CommandId::NextView));
        }
        if key.code == KeyCode::Left {
            return Some(Dispatch::Command(CommandId::PrevView));
        }
    }
    if !in_dialog
        && matches!(key.code, KeyCode::Tab | KeyCode::BackTab)
        && ctx.view == HintContext::Dashboard
    {
        return Some(Dispatch::Command(CommandId::SwitchToConfig));
    }
    if !in_dialog && key.code == KeyCode::Esc && !ctx.inline_edit_open {
        return Some(Dispatch::Command(CommandId::Quit));
    }
    if !in_dialog && key.code == KeyCode::F(1) {
        return Some(Dispatch::Command(CommandId::OpenHelp));
    }
    if !in_dialog
        && !ctrl
        && key.code == KeyCode::Char('?')
        && !ctx.text_field_focused
        && !ctx.inline_edit_open
    {
        return Some(Dispatch::Command(CommandId::OpenHelp));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn ctx(view: HintContext) -> KeyCtx {
        KeyCtx {
            view,
            dialog: None,
            run_active: false,
            space_toggles: true,
            no_color: false,
            text_field_focused: view == HintContext::Config,
            inline_edit_open: false,
        }
    }

    fn ctrl(ch: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    #[test]
    fn registry_covers_tu6_keys() {
        let binds: Vec<&str> = COMMANDS.iter().map(|def| def.keybind).collect();
        for required in ["Ctrl+R", "Ctrl+S", "Esc/Ctrl+C/Ctrl+Q"] {
            assert!(binds.contains(&required), "missing TU-6 bind {required}");
        }
        assert_eq!(
            COMMANDS
                .iter()
                .find(|def| def.id == CommandId::Quit)
                .and_then(|def| def.leader_key),
            Some('q')
        );
        assert_eq!(
            by_leader_key('r').map(|def| def.id),
            Some(CommandId::StartRun)
        );
    }

    #[test]
    fn leader_keys_are_unique() {
        let mut seen = Vec::new();
        for def in COMMANDS.iter().filter_map(|def| def.leader_key) {
            assert!(!seen.contains(&def), "duplicate leader key {def}");
            seen.push(def);
        }
    }

    #[test]
    fn dialog_hints_advertise_only_effective_keys() {
        let mut dialog_ctx = ctx(HintContext::Dashboard);
        dialog_ctx.dialog = Some(DialogKind::Palette);
        let hints = hints_for(&dialog_ctx);
        let titles: Vec<&str> = hints.iter().map(|(_, title)| *title).collect();
        assert!(titles.contains(&"Quit"), "Ctrl+C truly quits: {titles:?}");
        assert!(titles.contains(&"Close"));
        assert!(
            !titles.contains(&"Start or restart run"),
            "trapped: {titles:?}"
        );
        assert!(!titles.contains(&"Stop run"), "trapped: {titles:?}");
        assert!(!titles.contains(&"Show config form"), "trapped: {titles:?}");

        dialog_ctx.dialog = Some(DialogKind::Help);
        let hints = hints_for(&dialog_ctx);
        assert!(
            !hints.iter().any(|(key, _)| *key == "Enter"),
            "help is browse-only, no Enter hint: {hints:?}"
        );
    }

    #[test]
    fn view_switch_hint_labels_the_other_view() {
        let in_config = hints_for(&ctx(HintContext::Config));
        assert!(in_config.iter().any(|(_, t)| *t == "Dashboard"));
        assert!(!in_config.iter().any(|(_, t)| *t == "Setup"));
        let in_dash = hints_for(&ctx(HintContext::Dashboard));
        assert!(in_dash.iter().any(|(_, t)| *t == "Setup"));
        assert!(!in_dash.iter().any(|(_, t)| *t == "Dashboard"));
        let in_hist = hints_for(&ctx(HintContext::History));
        assert!(in_hist.iter().any(|(_, t)| *t == "Setup"));
        assert!(in_hist.iter().any(|(_, t)| *t == "Dashboard"));
    }

    #[test]
    fn shift_left_and_shift_right_dispatch_distinct_directions() {
        let shift_left = KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT);
        let shift_right = KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT);
        for view in [
            HintContext::Config,
            HintContext::Dashboard,
            HintContext::History,
        ] {
            assert_eq!(
                dispatch_key(shift_left, &ctx(view)),
                Some(Dispatch::Command(CommandId::PrevView))
            );
            assert_eq!(
                dispatch_key(shift_right, &ctx(view)),
                Some(Dispatch::Command(CommandId::NextView))
            );
        }
    }

    #[test]
    fn command_keybinds_are_distinct() {
        let mut seen = Vec::new();
        for def in COMMANDS {
            assert!(
                !seen.contains(&def.keybind),
                "duplicate keybind display string `{}` on {:?}",
                def.keybind,
                def.id
            );
            seen.push(def.keybind);
        }
    }

    #[test]
    fn f1_opens_quick_guide_even_in_config() {
        let f1 = KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE);
        assert_eq!(
            dispatch_key(f1, &ctx(HintContext::Config)),
            Some(Dispatch::Command(CommandId::OpenHelp))
        );
        assert_eq!(
            dispatch_key(f1, &ctx(HintContext::Dashboard)),
            Some(Dispatch::Command(CommandId::OpenHelp))
        );
        assert_eq!(
            dispatch_key(f1, &ctx(HintContext::History)),
            Some(Dispatch::Command(CommandId::OpenHelp))
        );
    }

    #[test]
    fn stop_and_space_hints_only_when_effective() {
        let mut idle = ctx(HintContext::Dashboard);
        assert!(!hints_for(&idle).iter().any(|(_, t)| *t == "Stop run"));
        idle.run_active = true;
        assert!(hints_for(&idle).iter().any(|(_, t)| *t == "Stop run"));

        let mut config = ctx(HintContext::Config);
        config.space_toggles = false;
        assert!(
            !hints_for(&config)
                .iter()
                .any(|(_, t)| *t == "Toggle load mode")
        );
    }

    #[test]
    fn dispatch_routes_global_keys_through_registry() {
        let dash = ctx(HintContext::Dashboard);
        assert_eq!(
            dispatch_key(ctrl('c'), &dash),
            Some(Dispatch::Command(CommandId::Quit))
        );
        assert_eq!(
            dispatch_key(ctrl('r'), &dash),
            Some(Dispatch::Command(CommandId::StartRun))
        );
        assert_eq!(
            dispatch_key(ctrl('p'), &dash),
            Some(Dispatch::Command(CommandId::OpenPalette))
        );
        assert_eq!(
            dispatch_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), &dash),
            Some(Dispatch::Command(CommandId::Quit))
        );
        // Inactive stop is consumed, never typed into a field.
        assert_eq!(dispatch_key(ctrl('s'), &dash), Some(Dispatch::Consume));
        // Dialog trap: palette/cycle binds are consumed, not fired.
        let mut dialog_ctx = dash;
        dialog_ctx.dialog = Some(DialogKind::Help);
        assert_eq!(
            dispatch_key(ctrl('p'), &dialog_ctx),
            Some(Dispatch::Consume)
        );
        assert_eq!(
            dispatch_key(ctrl('t'), &dialog_ctx),
            Some(Dispatch::Consume)
        );
        // Leader arms only outside text fields.
        assert_eq!(
            dispatch_key(ctrl('b'), &ctx(HintContext::Config)),
            Some(Dispatch::Consume)
        );
        assert_eq!(dispatch_key(ctrl('b'), &dash), Some(Dispatch::ArmLeader));
    }

    #[test]
    fn esc_cancels_inline_edits_before_quitting() {
        let mut config = ctx(HintContext::Config);
        config.inline_edit_open = true;
        assert_eq!(
            dispatch_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), &config),
            None,
            "Esc must fall through so the view can cancel its inline edit"
        );
        config.inline_edit_open = false;
        assert_eq!(
            dispatch_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), &config),
            Some(Dispatch::Command(CommandId::Quit))
        );
    }

    #[test]
    fn leader_line_is_generated_from_registry() {
        let line = leader_hint_line();
        assert!(line.contains("q quit"), "{line}");
        assert!(line.contains("r run"), "{line}");
        assert!(line.contains("Esc cancel"), "{line}");
    }

    #[test]
    fn question_mark_opens_help_on_non_text_setup_controls_only() {
        let qmark = KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT);
        // Non-text Setup control (e.g. Method pill, LoadMode radio, Collections).
        let mut setup_non_text = ctx(HintContext::Config);
        setup_non_text.text_field_focused = false;
        setup_non_text.inline_edit_open = false;
        assert_eq!(
            dispatch_key(qmark, &setup_non_text),
            Some(Dispatch::Command(CommandId::OpenHelp))
        );
        // Text input inside Setup keeps `?` literal.
        let mut setup_text = ctx(HintContext::Config);
        setup_text.text_field_focused = true;
        assert_eq!(dispatch_key(qmark, &setup_text), None);
        // Inline edit / modal suppresses `?`.
        let mut setup_inline = ctx(HintContext::Config);
        setup_inline.text_field_focused = false;
        setup_inline.inline_edit_open = true;
        assert_eq!(dispatch_key(qmark, &setup_inline), None);
        // Dashboard and History open Quick Guide on `?`.
        assert_eq!(
            dispatch_key(qmark, &ctx(HintContext::Dashboard)),
            Some(Dispatch::Command(CommandId::OpenHelp))
        );
        assert_eq!(
            dispatch_key(qmark, &ctx(HintContext::History)),
            Some(Dispatch::Command(CommandId::OpenHelp))
        );
    }
}
