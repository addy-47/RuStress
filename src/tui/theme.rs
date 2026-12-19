use std::path::PathBuf;

use ratatui::style::{Color, Modifier, Style};

/// Named builtin theme (TU-19). Persisted by name in `tui.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeName {
    /// Logo ember/teal on the terminal background (DESIGN.md default).
    #[default]
    Rustress,
    /// Darkened ember/teal sibling for light terminal backgrounds.
    RustressLight,
    /// ANSI 0–15 semantic mapping following the user's own palette.
    Terminal,
    /// `NO_COLOR`: every field resets; emphasis is bold/reverse only.
    Mono,
}

impl ThemeName {
    /// Stable persisted/env name.
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeName::Rustress => "rustress",
            ThemeName::RustressLight => "rustress-light",
            ThemeName::Terminal => "terminal",
            ThemeName::Mono => "mono",
        }
    }

    /// Parse a name (case-insensitive; `dark`/`light` are legacy aliases).
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().trim_matches('"').trim_matches('\'');
        let normalized = value.replace('_', "-");
        if normalized.eq_ignore_ascii_case("rustress") || normalized.eq_ignore_ascii_case("dark") {
            Some(ThemeName::Rustress)
        } else if normalized.eq_ignore_ascii_case("rustress-light")
            || normalized.eq_ignore_ascii_case("light")
        {
            Some(ThemeName::RustressLight)
        } else if normalized.eq_ignore_ascii_case("terminal") {
            Some(ThemeName::Terminal)
        } else if normalized.eq_ignore_ascii_case("mono") {
            Some(ThemeName::Mono)
        } else {
            None
        }
    }

    /// Every builtin, in picker order.
    pub const fn builtins() -> [Self; 4] {
        [
            ThemeName::Rustress,
            ThemeName::RustressLight,
            ThemeName::Terminal,
            ThemeName::Mono,
        ]
    }
}

/// Which palette a [`Theme`] selection resolves to (legacy kind view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    /// `NO_COLOR` is set: every field is [`Color::Reset`].
    Mono,
    /// The `rustress` default palette.
    Dark,
    /// The `rustress-light` palette.
    Light,
    /// The ANSI `terminal` palette.
    Terminal,
}

impl ThemeKind {
    pub fn to_name(self) -> ThemeName {
        match self {
            ThemeKind::Mono => ThemeName::Mono,
            ThemeKind::Dark => ThemeName::Rustress,
            ThemeKind::Light => ThemeName::RustressLight,
            ThemeKind::Terminal => ThemeName::Terminal,
        }
    }

    pub fn from_name(name: ThemeName) -> Self {
        match name {
            ThemeName::Mono => ThemeKind::Mono,
            ThemeName::Rustress => ThemeKind::Dark,
            ThemeName::RustressLight => ThemeKind::Light,
            ThemeName::Terminal => ThemeKind::Terminal,
        }
    }
}

/// Stress-themed color palette. Tokens per DESIGN.md; the only place in
/// the crate that names raw colours (lint gate: zero literals outside).
pub struct Theme {
    pub name: ThemeName,
    pub primary: Color,   // Accent: ember orange (action/focus)
    pub secondary: Color, // Accent2: teal (live data)
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub text: Color,
    pub subtle: Color,
    pub border: Color,
    pub bg: Color,
    pub surface: Color, // Panel background
    pub highlight: Color,
    pub focused_border: Color,
    pub progress_bar: Color,
    pub sparkline: Color,
    /// Text colour on a `primary`/`secondary` filled background.
    pub on_accent: Color,
}

impl Theme {
    /// DESIGN.md `rustress`: opaque dark slate `#0E1116`, ember `#F05A28`, teal `#00CBBD`.
    pub fn rustress() -> Self {
        Self {
            name: ThemeName::Rustress,
            primary: Color::Rgb(240, 90, 40),
            secondary: Color::Rgb(0, 203, 189),
            success: Color::Rgb(0, 203, 189),
            warning: Color::Rgb(232, 163, 61),
            error: Color::Rgb(236, 90, 95),
            text: Color::Rgb(220, 225, 235),
            subtle: Color::Rgb(122, 134, 154),
            border: Color::Rgb(42, 53, 66),
            bg: Color::Rgb(14, 17, 22),
            surface: Color::Rgb(22, 27, 34),
            highlight: Color::Rgb(28, 35, 45),
            focused_border: Color::Rgb(240, 90, 40),
            progress_bar: Color::Rgb(0, 203, 189),
            sparkline: Color::Rgb(0, 203, 189),
            on_accent: Color::Rgb(14, 17, 22),
        }
    }

    /// DESIGN.md `rustress-light`: opaque light `#F6F8FA`, ember `#B23A12`, teal `#00695F`.
    pub fn rustress_light() -> Self {
        Self {
            name: ThemeName::RustressLight,
            primary: Color::Rgb(178, 58, 18),
            secondary: Color::Rgb(0, 105, 95),
            success: Color::Rgb(0, 105, 95),
            warning: Color::Rgb(138, 83, 0),
            error: Color::Rgb(185, 28, 44),
            text: Color::Rgb(23, 28, 36),
            subtle: Color::Rgb(84, 97, 116),
            border: Color::Rgb(203, 213, 225),
            bg: Color::Rgb(246, 248, 250),
            surface: Color::Rgb(255, 255, 255),
            highlight: Color::Rgb(234, 239, 245),
            focused_border: Color::Rgb(178, 58, 18),
            progress_bar: Color::Rgb(0, 105, 95),
            sparkline: Color::Rgb(0, 105, 95),
            on_accent: Color::Rgb(255, 255, 255),
        }
    }

    /// ANSI 0–15 semantic mapping that follows the user's palette.
    pub fn terminal_theme() -> Self {
        Self {
            name: ThemeName::Terminal,
            primary: Color::LightRed,
            secondary: Color::Cyan,
            success: Color::LightGreen,
            warning: Color::LightYellow,
            error: Color::LightRed,
            text: Color::Reset,
            subtle: Color::DarkGray,
            border: Color::DarkGray,
            bg: Color::Reset,
            surface: Color::Reset,
            highlight: Color::DarkGray,
            focused_border: Color::LightRed,
            progress_bar: Color::Cyan,
            sparkline: Color::Cyan,
            on_accent: Color::White,
        }
    }

    /// Colour-free palette for `NO_COLOR`: every field resets.
    pub fn monochrome() -> Self {
        Self {
            name: ThemeName::Mono,
            primary: Color::Reset,
            secondary: Color::Reset,
            success: Color::Reset,
            warning: Color::Reset,
            error: Color::Reset,
            text: Color::Reset,
            subtle: Color::Reset,
            border: Color::Reset,
            bg: Color::Reset,
            surface: Color::Reset,
            highlight: Color::Reset,
            focused_border: Color::Reset,
            progress_bar: Color::Reset,
            sparkline: Color::Reset,
            on_accent: Color::Reset,
        }
    }

    /// Legacy alias: the dark builtin is `rustress`.
    pub fn dark() -> Self {
        Self::rustress()
    }

    /// Legacy alias: the light builtin is `rustress-light`.
    pub fn light() -> Self {
        Self::rustress_light()
    }

    pub fn from_name(name: ThemeName) -> Self {
        match name {
            ThemeName::Rustress => Self::rustress(),
            ThemeName::RustressLight => Self::rustress_light(),
            ThemeName::Terminal => Self::terminal_theme(),
            ThemeName::Mono => Self::monochrome(),
        }
    }

    pub fn from_kind(kind: ThemeKind) -> Self {
        Self::from_name(kind.to_name())
    }

    /// Resolve a theme name by TU-19 precedence (pure seam):
    /// `NO_COLOR` (non-empty) > picker-persisted > `RUSTRESS_THEME` >
    /// config `theme.name` > `COLORFGBG` sibling > default `rustress`.
    /// Unknown values at any tier fall through to the next.
    pub fn resolve_name(
        no_color: Option<&str>,
        persisted: Option<&str>,
        env_theme: Option<&str>,
        config_name: Option<&str>,
        colorfgbg: Option<&str>,
    ) -> ThemeName {
        if no_color.is_some_and(|value| !value.is_empty()) {
            return ThemeName::Mono;
        }
        for value in [persisted, env_theme, config_name] {
            if let Some(name) = value.and_then(ThemeName::parse) {
                return name;
            }
        }
        match colorfgbg.and_then(parse_colorfgbg_bg) {
            Some(ThemeKind::Dark) => ThemeName::Rustress,
            Some(ThemeKind::Light) => ThemeName::RustressLight,
            _ => ThemeName::Rustress,
        }
    }

    /// Resolve from the process environment and `tui.toml` on disk.
    /// Picker and config are distinct keys (TU-19): the picker tier
    /// reads `persisted_theme`, the config tier reads `theme.name`.
    pub fn detect_name() -> ThemeName {
        Self::resolve_name(
            std::env::var("NO_COLOR").ok().as_deref(),
            load_persisted_theme().as_deref(),
            std::env::var("RUSTRESS_THEME").ok().as_deref(),
            load_config_theme().as_deref(),
            std::env::var("COLORFGBG").ok().as_deref(),
        )
    }

    pub fn detect() -> Self {
        Self::from_name(Self::detect_name())
    }

    /// Legacy kind resolution (no persisted/config tiers).
    ///
    /// Precedence: `NO_COLOR` > `RUSTRESS_THEME` > `COLORFGBG` > dark.
    /// `COLORTERM` never decides: it describes depth, not luminance.
    pub fn select_kind(
        no_color: Option<&str>,
        rustress_theme: Option<&str>,
        colorfgbg: Option<&str>,
        _colorterm: Option<&str>,
    ) -> ThemeKind {
        let name = Self::resolve_name(no_color, None, rustress_theme, None, colorfgbg);
        ThemeKind::from_name(name)
    }

    /// Resolve the theme kind from the process environment.
    pub fn detect_kind() -> ThemeKind {
        ThemeKind::from_name(Self::detect_name())
    }

    /// True when the detected palette is the dark one (monochrome/terminal
    /// are not dark-kind; `terminal` follows the user's palette).
    pub fn detect_dark_mode() -> bool {
        Self::detect_kind() == ThemeKind::Dark
    }

    /// The `(r, g, b)` triplet of an RGB colour, else `None` (e.g. `Reset`).
    pub fn rgb_triplet(color: Color) -> Option<(u8, u8, u8)> {
        match color {
            Color::Rgb(r, g, b) => Some((r, g, b)),
            _ => None,
        }
    }

    /// Text and style for a run-status badge.
    pub fn status_badge(&self, status: &str) -> (String, Style) {
        match status {
            "IDLE" => (
                " ○ IDLE ".to_string(),
                Style::default()
                    .fg(self.subtle)
                    .add_modifier(Modifier::BOLD),
            ),
            "RUNNING" => (
                " ● RUNNING ".to_string(),
                Style::default()
                    .fg(self.success)
                    .add_modifier(Modifier::BOLD),
            ),
            "DRAINING" => (
                " ◐ DRAINING ".to_string(),
                Style::default()
                    .fg(self.warning)
                    .add_modifier(Modifier::BOLD),
            ),
            "FINISHED" => (
                " ■ FINISHED ".to_string(),
                Style::default()
                    .fg(self.subtle)
                    .add_modifier(Modifier::BOLD),
            ),
            "FAILED" => {
                let mut style = Style::default().fg(self.error).add_modifier(Modifier::BOLD);
                if self.name == ThemeName::Mono {
                    style = style.add_modifier(Modifier::REVERSED);
                }
                (" ✕ FAILED ".to_string(), style)
            }
            _ => (format!(" {status} "), Style::default().fg(self.subtle)),
        }
    }

    // --- Style factories ---

    pub fn panel_style(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    pub fn title_style(&self) -> Style {
        Style::default()
            .fg(self.primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn value_style(&self) -> Style {
        Style::default()
            .fg(self.primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn error_style(&self) -> Style {
        Style::default().fg(self.error).add_modifier(Modifier::BOLD)
    }

    pub fn warning_style(&self) -> Style {
        Style::default().fg(self.warning)
    }

    pub fn subtle_style(&self) -> Style {
        Style::default().fg(self.subtle)
    }

    pub fn success_style(&self) -> Style {
        Style::default()
            .fg(self.success)
            .add_modifier(Modifier::BOLD)
    }

    pub fn tab_active_style(&self) -> Style {
        let mut style = Style::default()
            .fg(self.on_accent)
            .bg(self.primary)
            .add_modifier(Modifier::BOLD);
        if self.name == ThemeName::Mono {
            style = style.add_modifier(Modifier::REVERSED);
        }
        style
    }

    pub fn tab_inactive_style(&self) -> Style {
        Style::default().fg(self.subtle).bg(self.surface)
    }

    pub fn focused_field_style(&self) -> Style {
        let mut style = Style::default()
            .fg(self.on_accent)
            .bg(self.primary)
            .add_modifier(Modifier::BOLD);
        if self.name == ThemeName::Mono {
            style = style.add_modifier(Modifier::REVERSED);
        }
        style
    }

    pub fn selected_row_style(&self) -> Style {
        let mut style = Style::default()
            .fg(self.on_accent)
            .bg(self.primary)
            .add_modifier(Modifier::BOLD);
        if self.name == ThemeName::Mono {
            style = style.add_modifier(Modifier::REVERSED);
        }
        style
    }

    pub fn invalid_badge_style(&self) -> Style {
        let mut style = Style::default()
            .fg(self.on_accent)
            .bg(self.error)
            .add_modifier(Modifier::BOLD);
        if self.name == ThemeName::Mono {
            style = style.add_modifier(Modifier::REVERSED);
        }
        style
    }

    pub fn normal_field_style(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    pub fn focused_border_style(&self) -> Style {
        Style::default()
            .fg(self.focused_border)
            .add_modifier(Modifier::BOLD)
    }

    pub fn border_style(&self) -> Style {
        Style::default().fg(self.border)
    }

    pub fn key_hint(&self, key: &str, desc: &str) -> String {
        format!("[{}] {}", key, desc)
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::detect()
    }
}

/// `COLORFGBG` (`fg;bg`): last field 0–6 dark, 7 light; else fall through.
fn parse_colorfgbg_bg(value: &str) -> Option<ThemeKind> {
    let bg: i32 = value.rsplit(';').next()?.trim().parse().ok()?;
    match bg {
        0..=6 => Some(ThemeKind::Dark),
        7 => Some(ThemeKind::Light),
        _ => None,
    }
}

/// XDG config path for `rustress/tui.toml`; no `dirs` dependency (TU-19).
pub fn tui_config_path_from(xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(xdg) = xdg.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(xdg).join("rustress").join("tui.toml"));
    }
    home.filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".config/rustress/tui.toml"))
}

#[cfg(test)]
thread_local! {
    /// Test-only config-dir override (per-thread, so parallel tests
    /// never touch the real user config or race on env mutation).
    static TEST_CONFIG_DIR: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Test-only: override the config directory for this thread.
#[cfg(test)]
pub fn set_test_config_dir(path: Option<PathBuf>) {
    TEST_CONFIG_DIR.with(|cell| *cell.borrow_mut() = path);
}

/// The live `tui.toml` path from the process environment.
/// `RUSTRESS_TUI_CONFIG_DIR` overrides the config directory (the file
/// is `<dir>/tui.toml`).
pub fn tui_config_path() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_CONFIG_DIR.with(|cell| cell.borrow().clone()) {
        return Some(dir.join("tui.toml"));
    }
    if let Ok(dir) = std::env::var("RUSTRESS_TUI_CONFIG_DIR")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir).join("tui.toml"));
    }
    tui_config_path_from(
        std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
    )
}

fn parse_key(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(key) {
            let value = rest.trim().strip_prefix('=')?.trim();
            let name = ThemeName::parse(value)?;
            return Some(name.as_str().to_string());
        }
    }
    None
}

/// Extract the config tier `theme.name` from `tui.toml` text.
pub fn parse_theme_toml(text: &str) -> Option<String> {
    parse_key(text, "theme.name")
}

/// Extract the picker tier `persisted_theme` from `tui.toml` text.
pub fn parse_persisted_theme_toml(text: &str) -> Option<String> {
    parse_key(text, "persisted_theme")
}

/// Render the `persisted_theme` line for a picker choice.
pub fn format_theme_toml(name: ThemeName) -> String {
    format!("persisted_theme = \"{}\"\n", name.as_str())
}

fn load_key(key: &str) -> Option<String> {
    let path = tui_config_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    parse_key(&text, key)
}

/// Read the manual config tier (`theme.name`), if a readable file names one.
pub fn load_config_theme() -> Option<String> {
    load_key("theme.name")
}

/// Read the picker-persisted theme name, if a readable file names one.
pub fn load_persisted_theme() -> Option<String> {
    load_key("persisted_theme")
}

/// Persist a picker choice under the `persisted_theme` key, preserving
/// any other keys (including a manual `theme.name`) already in the file.
pub fn persist_theme(name: ThemeName) -> std::io::Result<()> {
    let path = tui_config_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no config home"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = existing
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            match trimmed.strip_prefix("persisted_theme") {
                Some(rest) => !rest.is_empty() && !rest.starts_with([' ', '\t', '=']),
                None => true,
            }
        })
        .map(str::to_string)
        .collect();
    lines.push(format!("persisted_theme = \"{}\"", name.as_str()));
    std::fs::write(path, format!("{}\n", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::{Theme, ThemeKind, ThemeName, parse_colorfgbg_bg};

    #[test]
    fn colorfgbg_dark_indices_select_dark() {
        assert_eq!(parse_colorfgbg_bg("15;0"), Some(ThemeKind::Dark));
        assert_eq!(parse_colorfgbg_bg("7;6"), Some(ThemeKind::Dark));
    }

    #[test]
    fn colorfgbg_light_index_selects_light() {
        assert_eq!(parse_colorfgbg_bg("15;7"), Some(ThemeKind::Light));
        assert_eq!(parse_colorfgbg_bg("0;07"), Some(ThemeKind::Light));
    }

    #[test]
    fn malformed_colorfgbg_falls_through() {
        assert_eq!(parse_colorfgbg_bg(""), None);
        assert_eq!(parse_colorfgbg_bg("garbage"), None);
        assert_eq!(parse_colorfgbg_bg("15;"), None);
        assert_eq!(parse_colorfgbg_bg("15;8"), None);
        assert_eq!(parse_colorfgbg_bg("15;-1"), None);
        assert_eq!(
            Theme::select_kind(None, None, Some("garbage"), None),
            ThemeKind::Dark
        );
    }

    #[test]
    fn rustress_theme_override_wins_over_colorfgbg() {
        assert_eq!(
            Theme::select_kind(None, Some("light"), Some("15;0"), None),
            ThemeKind::Light
        );
        assert_eq!(
            Theme::select_kind(None, Some("dark"), Some("15;7"), None),
            ThemeKind::Dark
        );
        assert_eq!(
            Theme::select_kind(None, Some("terminal"), Some("15;7"), None),
            ThemeKind::Terminal
        );
        assert_eq!(
            Theme::select_kind(None, Some("rustress"), Some("15;7"), None),
            ThemeKind::Dark
        );
    }

    #[test]
    fn invalid_rustress_theme_is_ignored() {
        assert_eq!(
            Theme::select_kind(None, Some("banana"), Some("15;7"), None),
            ThemeKind::Light
        );
        assert_eq!(
            Theme::select_kind(None, Some(""), None, None),
            ThemeKind::Dark
        );
    }

    #[test]
    fn no_color_wins_over_override_and_detection() {
        assert_eq!(
            Theme::select_kind(Some("1"), Some("dark"), Some("15;7"), None),
            ThemeKind::Mono
        );
        assert_eq!(
            Theme::select_kind(Some(""), Some("light"), None, None),
            ThemeKind::Light
        );
    }

    #[test]
    fn colorterm_truecolor_does_not_force_dark() {
        assert_eq!(
            Theme::select_kind(None, None, Some("15;7"), Some("truecolor")),
            ThemeKind::Light
        );
    }

    #[test]
    fn resolve_name_follows_tu19_precedence() {
        // Persisted beats env, config, and COLORFGBG.
        assert_eq!(
            Theme::resolve_name(
                None,
                Some("terminal"),
                Some("mono"),
                Some("rustress"),
                Some("15;7")
            ),
            ThemeName::Terminal
        );
        // Env beats config and COLORFGBG.
        assert_eq!(
            Theme::resolve_name(
                None,
                None,
                Some("rustress-light"),
                Some("terminal"),
                Some("15;0")
            ),
            ThemeName::RustressLight
        );
        // Config beats COLORFGBG.
        assert_eq!(
            Theme::resolve_name(None, None, None, Some("mono"), Some("15;0")),
            ThemeName::Mono
        );
        // COLORFGBG sibling, then default.
        assert_eq!(
            Theme::resolve_name(None, None, None, None, Some("15;7")),
            ThemeName::RustressLight
        );
        assert_eq!(
            Theme::resolve_name(None, None, None, None, None),
            ThemeName::Rustress
        );
        // Unknown persisted falls through; NO_COLOR beats all.
        assert_eq!(
            Theme::resolve_name(None, Some("banana"), Some("terminal"), None, None),
            ThemeName::Terminal
        );
        assert_eq!(
            Theme::resolve_name(Some("1"), Some("rustress"), Some("terminal"), None, None),
            ThemeName::Mono
        );
    }

    #[test]
    fn monochrome_resets_every_field() {
        let theme = Theme::monochrome();
        let fields = [
            theme.primary,
            theme.secondary,
            theme.success,
            theme.warning,
            theme.error,
            theme.text,
            theme.subtle,
            theme.border,
            theme.bg,
            theme.surface,
            theme.highlight,
            theme.focused_border,
            theme.progress_bar,
            theme.sparkline,
            theme.on_accent,
        ];
        assert!(
            fields
                .iter()
                .all(|field| *field == ratatui::style::Color::Reset),
            "monochrome must reset every field: {fields:?}"
        );
    }

    #[test]
    fn rustress_tokens_match_design_md() {
        let theme = Theme::rustress();
        assert_eq!(Theme::rgb_triplet(theme.bg), Some((14, 17, 22)));
        assert_eq!(Theme::rgb_triplet(theme.surface), Some((22, 27, 34)));
        assert_eq!(Theme::rgb_triplet(theme.highlight), Some((28, 35, 45)));
        assert_eq!(Theme::rgb_triplet(theme.border), Some((42, 53, 66)));
        assert_eq!(Theme::rgb_triplet(theme.text), Some((220, 225, 235)));
        assert_eq!(Theme::rgb_triplet(theme.subtle), Some((122, 134, 154)));
        assert_eq!(Theme::rgb_triplet(theme.primary), Some((240, 90, 40)));
        assert_eq!(Theme::rgb_triplet(theme.secondary), Some((0, 203, 189)));
        assert_eq!(Theme::rgb_triplet(theme.warning), Some((232, 163, 61)));
        assert_eq!(Theme::rgb_triplet(theme.error), Some((236, 90, 95)));
        assert_eq!(Theme::rgb_triplet(theme.on_accent), Some((14, 17, 22)));
    }

    #[test]
    fn light_palette_keeps_a_dark_border_on_a_light_bg() {
        let theme = Theme::rustress_light();
        assert_eq!(Theme::rgb_triplet(theme.bg), Some((246, 248, 250)));
        assert_eq!(Theme::rgb_triplet(theme.surface), Some((255, 255, 255)));
        assert_eq!(Theme::rgb_triplet(theme.highlight), Some((234, 239, 245)));
        assert_eq!(Theme::rgb_triplet(theme.border), Some((203, 213, 225)));
        assert_eq!(Theme::rgb_triplet(theme.text), Some((23, 28, 36)));
        assert_eq!(Theme::rgb_triplet(theme.subtle), Some((84, 97, 116)));
        assert_eq!(Theme::rgb_triplet(theme.primary), Some((178, 58, 18)));
        assert_eq!(Theme::rgb_triplet(theme.secondary), Some((0, 105, 95)));
        assert_eq!(Theme::rgb_triplet(theme.warning), Some((138, 83, 0)));
        assert_eq!(Theme::rgb_triplet(theme.error), Some((185, 28, 44)));
        assert_eq!(Theme::rgb_triplet(theme.on_accent), Some((255, 255, 255)));
    }

    fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
        fn channel(v: u8) -> f64 {
            let s = f64::from(v) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(rgb.0) + 0.7152 * channel(rgb.1) + 0.0722 * channel(rgb.2)
    }

    fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn wcag_aa_contrast_for_rustress_and_light() {
        for (name, theme) in [
            ("rustress", Theme::rustress()),
            ("rustress-light", Theme::rustress_light()),
        ] {
            let bg = Theme::rgb_triplet(theme.bg).expect("opaque bg");
            let surface = Theme::rgb_triplet(theme.surface).expect("opaque surface");
            let highlight = Theme::rgb_triplet(theme.highlight).expect("opaque highlight");
            let on_accent = Theme::rgb_triplet(theme.on_accent).expect("opaque on_accent");

            for (fg_name, fg_color, check_highlight) in [
                ("text", theme.text, true),
                ("subtle", theme.subtle, name == "rustress-light"),
                ("primary", theme.primary, true),
                ("secondary", theme.secondary, true),
                ("warning", theme.warning, true),
                ("error", theme.error, true),
            ] {
                let fg = Theme::rgb_triplet(fg_color).expect("rgb fg");
                let r_bg = contrast_ratio(fg, bg);
                assert!(
                    r_bg >= 4.5,
                    "{name}: {fg_name} on bg contrast {r_bg:.2} < 4.5"
                );
                let r_surf = contrast_ratio(fg, surface);
                assert!(
                    r_surf >= 4.5,
                    "{name}: {fg_name} on surface contrast {r_surf:.2} < 4.5"
                );
                if check_highlight {
                    let r_hl = contrast_ratio(fg, highlight);
                    assert!(
                        r_hl >= 4.5,
                        "{name}: {fg_name} on highlight contrast {r_hl:.2} < 4.5"
                    );
                }
            }

            for (chip_name, chip_color) in [
                ("primary", theme.primary),
                ("secondary", theme.secondary),
                ("warning", theme.warning),
                ("error", theme.error),
            ] {
                let chip = Theme::rgb_triplet(chip_color).expect("rgb chip");
                let r = contrast_ratio(on_accent, chip);
                assert!(
                    r >= 4.5,
                    "{name}: on_accent on {chip_name} contrast {r:.2} < 4.5"
                );
            }
        }
    }

    #[test]
    fn mono_theme_uses_reversed_for_emphasis_and_failed_uses_error() {
        let mono = Theme::monochrome();
        assert!(
            mono.tab_active_style()
                .add_modifier
                .contains(ratatui::style::Modifier::REVERSED)
        );
        assert!(
            mono.focused_field_style()
                .add_modifier
                .contains(ratatui::style::Modifier::REVERSED)
        );
        assert!(
            mono.selected_row_style()
                .add_modifier
                .contains(ratatui::style::Modifier::REVERSED)
        );
        assert!(
            mono.invalid_badge_style()
                .add_modifier
                .contains(ratatui::style::Modifier::REVERSED)
        );

        let dark = Theme::rustress();
        let (idle_txt, idle_style) = dark.status_badge("IDLE");
        assert!(idle_txt.contains("IDLE"));
        assert_eq!(idle_style.fg, Some(dark.subtle));
        let (fail_txt, fail_style) = dark.status_badge("FAILED");
        assert!(fail_txt.contains("FAILED"));
        assert_eq!(fail_style.fg, Some(dark.error));
    }

    #[test]
    fn terminal_theme_uses_only_ansi_colours() {
        let theme = Theme::terminal_theme();
        assert_eq!(Theme::rgb_triplet(theme.primary), None);
        assert_eq!(theme.secondary, ratatui::style::Color::Cyan);
        assert_eq!(theme.bg, ratatui::style::Color::Reset);
    }

    #[test]
    fn picker_and_config_keys_are_distinct_tiers() {
        use super::{parse_persisted_theme_toml, parse_theme_toml};
        // A file carrying both keys: each tier reads only its own key.
        let text = "theme.name = \"mono\"\npersisted_theme = \"terminal\"\n";
        assert_eq!(parse_theme_toml(text).as_deref(), Some("mono"));
        assert_eq!(
            parse_persisted_theme_toml(text).as_deref(),
            Some("terminal")
        );
        // Env beats config tier: theme.name=mono with env=terminal → terminal.
        assert_eq!(
            Theme::resolve_name(None, None, Some("terminal"), Some("mono"), None),
            ThemeName::Terminal
        );
        // Picker beats env; config alone applies when higher tiers absent.
        assert_eq!(
            Theme::resolve_name(None, Some("rustress"), Some("terminal"), Some("mono"), None),
            ThemeName::Rustress
        );
        assert_eq!(
            Theme::resolve_name(None, None, None, Some("mono"), None),
            ThemeName::Mono
        );
    }

    #[test]
    fn theme_toml_round_trips_and_paths_follow_xdg() {
        use super::{
            format_theme_toml, parse_persisted_theme_toml, parse_theme_toml, tui_config_path_from,
        };
        let text = format_theme_toml(ThemeName::RustressLight);
        assert_eq!(
            parse_persisted_theme_toml(&text).as_deref(),
            Some("rustress-light")
        );
        assert_eq!(
            parse_theme_toml(&text),
            None,
            "picker key is not config tier"
        );
        assert_eq!(parse_theme_toml("other = 1\n"), None);
        assert_eq!(parse_theme_toml("theme.name = \"banana\"\n"), None);
        assert_eq!(
            tui_config_path_from(Some("/xdg"), Some("/home/u"))
                .unwrap()
                .to_string_lossy(),
            "/xdg/rustress/tui.toml"
        );
        assert_eq!(
            tui_config_path_from(None, Some("/home/u"))
                .unwrap()
                .to_string_lossy(),
            "/home/u/.config/rustress/tui.toml"
        );
        assert_eq!(tui_config_path_from(Some(""), None), None);
    }
}
