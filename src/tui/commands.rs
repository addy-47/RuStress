//! Command registry (TU-14): every advertisable key action is defined
//! once here. Help text, status-bar hints, and the palette are generated
//! from this table; no view hand-writes key hints.

/// Stable command identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandId {
    Quit,
    StartRun,
    StopRun,
    SwitchToConfig,
    SwitchToDashboard,
    ToggleView,
    NextField,
    PrevField,
    ToggleMode,
    OpenHelp,
    OpenPalette,
    CycleTheme,
    OpenThemePicker,
}

/// Where a hint may be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintContext {
    Config,
    Dashboard,
    Dialog,
    Leader,
}

/// One registered command.
#[derive(Debug, Clone, Copy)]
pub struct CommandDef {
    pub id: CommandId,
    pub title: &'static str,
    pub group: &'static str,
    /// Display bind, e.g. `"Ctrl+R"`.
    pub keybind: &'static str,
    /// Chord key after the `Ctrl+B` leader, if any.
    pub leader_key: Option<char>,
    /// Contexts where the hint is truthful.
    pub contexts: &'static [HintContext],
}

const RUNNER: &[HintContext] = &[HintContext::Config];
const EVERYWHERE: &[HintContext] = &[
    HintContext::Config,
    HintContext::Dashboard,
    HintContext::Dialog,
];

/// The registry. Palette/theme commands join in Phase 3.
pub static COMMANDS: &[CommandDef] = &[
    CommandDef {
        id: CommandId::Quit,
        title: "Quit",
        group: "Session",
        keybind: "Esc/Ctrl+C/Ctrl+Q",
        leader_key: Some('q'),
        contexts: EVERYWHERE,
    },
    CommandDef {
        id: CommandId::StartRun,
        title: "Start or restart run",
        group: "Run",
        keybind: "Ctrl+R",
        leader_key: Some('r'),
        contexts: EVERYWHERE,
    },
    CommandDef {
        id: CommandId::StopRun,
        title: "Stop run",
        group: "Run",
        keybind: "Ctrl+S",
        leader_key: Some('s'),
        contexts: &[HintContext::Config, HintContext::Dashboard],
    },
    CommandDef {
        id: CommandId::SwitchToConfig,
        title: "Show config form",
        group: "View",
        keybind: "Shift+Left/Right",
        leader_key: Some('c'),
        contexts: EVERYWHERE,
    },
    CommandDef {
        id: CommandId::SwitchToDashboard,
        title: "Show dashboard",
        group: "View",
        keybind: "Shift+Left/Right",
        leader_key: Some('d'),
        contexts: EVERYWHERE,
    },
    CommandDef {
        id: CommandId::ToggleView,
        title: "Toggle view",
        group: "View",
        keybind: "Shift+Left/Right",
        leader_key: Some('v'),
        contexts: EVERYWHERE,
    },
    CommandDef {
        id: CommandId::NextField,
        title: "Next field",
        group: "Form",
        keybind: "Tab",
        leader_key: Some('n'),
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::PrevField,
        title: "Previous field",
        group: "Form",
        keybind: "Shift+Tab",
        leader_key: Some('b'),
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::ToggleMode,
        title: "Toggle load mode",
        group: "Form",
        keybind: "Space",
        leader_key: Some('m'),
        contexts: RUNNER,
    },
    CommandDef {
        id: CommandId::OpenHelp,
        title: "Help (all bindings)",
        group: "Session",
        keybind: "?",
        leader_key: Some('h'),
        contexts: &[HintContext::Dashboard],
    },
    CommandDef {
        id: CommandId::OpenPalette,
        title: "Command palette",
        group: "Session",
        keybind: "Ctrl+P",
        leader_key: Some('p'),
        contexts: &[HintContext::Config, HintContext::Dashboard],
    },
    CommandDef {
        id: CommandId::CycleTheme,
        title: "Cycle theme",
        group: "Appearance",
        keybind: "Ctrl+T",
        leader_key: None,
        contexts: &[HintContext::Config, HintContext::Dashboard],
    },
    CommandDef {
        id: CommandId::OpenThemePicker,
        title: "Theme picker",
        group: "Appearance",
        keybind: "Ctrl+B t",
        leader_key: Some('t'),
        contexts: &[HintContext::Dashboard],
    },
];

pub fn by_leader_key(key: char) -> Option<&'static CommandDef> {
    COMMANDS.iter().find(|def| def.leader_key == Some(key))
}

/// Registry-generated `(keybind, title)` hints for a context, in
/// registration order. `Ctrl+S` is only advertised while a run is
/// active, matching the handler (TU-5: advertise only working keys).
pub fn hints_for(context: HintContext, run_active: bool) -> Vec<(&'static str, &'static str)> {
    let mut seen: Vec<&'static str> = Vec::new();
    let mut hints = Vec::new();
    for def in COMMANDS.iter().filter(|def| {
        def.contexts.contains(&context)
            && (def.id != CommandId::StopRun || run_active || context == HintContext::Dialog)
    }) {
        if seen.contains(&def.keybind) {
            continue;
        }
        seen.push(def.keybind);
        hints.push((def.keybind, def.title));
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn stop_hint_only_when_run_active_outside_dialogs() {
        let idle = hints_for(HintContext::Dashboard, false);
        assert!(!idle.iter().any(|(_, title)| *title == "Stop run"));
        let active = hints_for(HintContext::Dashboard, true);
        assert!(active.iter().any(|(_, title)| *title == "Stop run"));
    }
}
