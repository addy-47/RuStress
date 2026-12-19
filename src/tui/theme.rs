use std::path::PathBuf;

use ratatui::style::{Color, Modifier, Style};

/// Named builtin theme (TU-19). Persisted by name in `tui.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeName {
    /// Logo ember/teal on the terminal background (docs/tui/SPEC.md theme tokens).
    #[default]
    Rustress,
    /// Darkened ember/teal sibling for light terminal backgrounds.
    RustressLight,
    /// One Dark inspired opaque dark palette.
    OneDark,
    /// Monokai inspired opaque dark palette.
    Monokai,
    /// Everforest Dark inspired opaque dark palette.
    Everforest,
    /// Tokyo Night inspired opaque dark palette.
    TokyoNight,
    /// Nord inspired opaque dark palette.
    Nord,
    /// Dracula inspired opaque dark palette.
    Dracula,
    /// Catppuccin Mocha inspired opaque dark palette.
    Catppuccin,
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
            ThemeName::OneDark => "one-dark",
            ThemeName::Monokai => "monokai",
            ThemeName::Everforest => "everforest",
            ThemeName::TokyoNight => "tokyo-night",
            ThemeName::Nord => "nord",
            ThemeName::Dracula => "dracula",
            ThemeName::Catppuccin => "catppuccin",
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
        } else if normalized.eq_ignore_ascii_case("one-dark")
            || normalized.eq_ignore_ascii_case("onedark")
        {
            Some(ThemeName::OneDark)
        } else if normalized.eq_ignore_ascii_case("monokai") {
            Some(ThemeName::Monokai)
        } else if normalized.eq_ignore_ascii_case("everforest") {
            Some(ThemeName::Everforest)
        } else if normalized.eq_ignore_ascii_case("tokyo-night")
            || normalized.eq_ignore_ascii_case("tokyonight")
        {
            Some(ThemeName::TokyoNight)
        } else if normalized.eq_ignore_ascii_case("nord") {
            Some(ThemeName::Nord)
        } else if normalized.eq_ignore_ascii_case("dracula") {
            Some(ThemeName::Dracula)
        } else if normalized.eq_ignore_ascii_case("catppuccin")
            || normalized.eq_ignore_ascii_case("catppuccin-mocha")
        {
            Some(ThemeName::Catppuccin)
        } else if normalized.eq_ignore_ascii_case("terminal") {
            Some(ThemeName::Terminal)
        } else if normalized.eq_ignore_ascii_case("mono") {
            Some(ThemeName::Mono)
        } else {
            None
        }
    }

    /// Every builtin, in picker order.
    pub const fn builtins() -> [Self; 11] {
        [
            ThemeName::Rustress,
            ThemeName::RustressLight,
            ThemeName::OneDark,
            ThemeName::Monokai,
            ThemeName::Everforest,
            ThemeName::TokyoNight,
            ThemeName::Nord,
            ThemeName::Dracula,
            ThemeName::Catppuccin,
            ThemeName::Terminal,
            ThemeName::Mono,
        ]
    }

    /// Alias for [`Self::builtins`].
    pub const fn all() -> [Self; 11] {
        Self::builtins()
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
            ThemeName::RustressLight => ThemeKind::Light,
            ThemeName::Terminal => ThemeKind::Terminal,
            ThemeName::Rustress
            | ThemeName::OneDark
            | ThemeName::Monokai
            | ThemeName::Everforest
            | ThemeName::TokyoNight
            | ThemeName::Nord
            | ThemeName::Dracula
            | ThemeName::Catppuccin => ThemeKind::Dark,
        }
    }
}

/// Stress-themed color palette. Tokens per docs/tui/SPEC.md theme tokens; the only place in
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
    /// `rustress`: warm charcoal gray `#1C1C1B`, ember `#F8723E`, cyan `#00CBBD`.
    pub fn rustress() -> Self {
        Self {
            name: ThemeName::Rustress,
            primary: Color::Rgb(248, 114, 62),
            secondary: Color::Rgb(0, 203, 189),
            success: Color::Rgb(0, 203, 189),
            warning: Color::Rgb(232, 163, 61),
            error: Color::Rgb(245, 116, 120),
            text: Color::Rgb(235, 233, 228),
            subtle: Color::Rgb(154, 152, 146),
            border: Color::Rgb(66, 66, 62),
            bg: Color::Rgb(28, 28, 27),
            surface: Color::Rgb(38, 38, 36),
            highlight: Color::Rgb(48, 48, 46),
            focused_border: Color::Rgb(248, 114, 62),
            progress_bar: Color::Rgb(0, 203, 189),
            sparkline: Color::Rgb(0, 203, 189),
            on_accent: Color::Rgb(28, 28, 27),
        }
    }

    /// `rustress-light`: warm cream `#F5F2EB`, ember `#A6340E`, teal `#005F56`.
    pub fn rustress_light() -> Self {
        Self {
            name: ThemeName::RustressLight,
            primary: Color::Rgb(166, 52, 14),
            secondary: Color::Rgb(0, 95, 86),
            success: Color::Rgb(0, 95, 86),
            warning: Color::Rgb(122, 72, 0),
            error: Color::Rgb(168, 24, 38),
            text: Color::Rgb(31, 30, 28),
            subtle: Color::Rgb(84, 80, 72),
            border: Color::Rgb(196, 188, 174),
            bg: Color::Rgb(245, 242, 235),
            surface: Color::Rgb(236, 231, 221),
            highlight: Color::Rgb(225, 218, 207),
            focused_border: Color::Rgb(166, 52, 14),
            progress_bar: Color::Rgb(0, 95, 86),
            sparkline: Color::Rgb(0, 95, 86),
            on_accent: Color::Rgb(245, 242, 235),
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

    /// One Dark opaque dark theme (WCAG AA >= 4.5:1).
    pub fn one_dark() -> Self {
        Self {
            name: ThemeName::OneDark,
            primary: Color::Rgb(97, 175, 239),
            secondary: Color::Rgb(86, 182, 194),
            success: Color::Rgb(152, 195, 121),
            warning: Color::Rgb(229, 192, 123),
            error: Color::Rgb(242, 134, 142),
            text: Color::Rgb(200, 206, 218),
            subtle: Color::Rgb(140, 149, 166),
            border: Color::Rgb(62, 68, 81),
            bg: Color::Rgb(30, 34, 42),
            surface: Color::Rgb(40, 44, 52),
            highlight: Color::Rgb(50, 56, 66),
            focused_border: Color::Rgb(97, 175, 239),
            progress_bar: Color::Rgb(86, 182, 194),
            sparkline: Color::Rgb(86, 182, 194),
            on_accent: Color::Rgb(24, 27, 33),
        }
    }

    /// Monokai opaque dark theme (WCAG AA >= 4.5:1).
    pub fn monokai() -> Self {
        Self {
            name: ThemeName::Monokai,
            primary: Color::Rgb(253, 151, 31),
            secondary: Color::Rgb(102, 217, 239),
            success: Color::Rgb(166, 226, 46),
            warning: Color::Rgb(230, 219, 116),
            error: Color::Rgb(255, 118, 156),
            text: Color::Rgb(248, 248, 242),
            subtle: Color::Rgb(148, 145, 130),
            border: Color::Rgb(73, 72, 62),
            bg: Color::Rgb(30, 31, 28),
            surface: Color::Rgb(39, 40, 34),
            highlight: Color::Rgb(52, 53, 46),
            focused_border: Color::Rgb(253, 151, 31),
            progress_bar: Color::Rgb(102, 217, 239),
            sparkline: Color::Rgb(102, 217, 239),
            on_accent: Color::Rgb(24, 25, 22),
        }
    }

    /// Everforest Dark opaque theme (WCAG AA >= 4.5:1).
    pub fn everforest() -> Self {
        Self {
            name: ThemeName::Everforest,
            primary: Color::Rgb(230, 152, 117),
            secondary: Color::Rgb(131, 192, 146),
            success: Color::Rgb(167, 192, 128),
            warning: Color::Rgb(219, 188, 127),
            error: Color::Rgb(242, 146, 148),
            text: Color::Rgb(211, 198, 170),
            subtle: Color::Rgb(148, 163, 152),
            border: Color::Rgb(71, 82, 88),
            bg: Color::Rgb(35, 42, 46),
            surface: Color::Rgb(45, 53, 59),
            highlight: Color::Rgb(52, 63, 68),
            focused_border: Color::Rgb(230, 152, 117),
            progress_bar: Color::Rgb(131, 192, 146),
            sparkline: Color::Rgb(131, 192, 146),
            on_accent: Color::Rgb(25, 30, 33),
        }
    }

    /// Tokyo Night opaque dark theme (WCAG AA >= 4.5:1).
    pub fn tokyo_night() -> Self {
        Self {
            name: ThemeName::TokyoNight,
            primary: Color::Rgb(122, 162, 247),
            secondary: Color::Rgb(125, 207, 255),
            success: Color::Rgb(158, 206, 106),
            warning: Color::Rgb(224, 175, 104),
            error: Color::Rgb(247, 118, 142),
            text: Color::Rgb(192, 202, 245),
            subtle: Color::Rgb(128, 140, 184),
            border: Color::Rgb(59, 66, 97),
            bg: Color::Rgb(22, 22, 30),
            surface: Color::Rgb(26, 27, 38),
            highlight: Color::Rgb(36, 40, 59),
            focused_border: Color::Rgb(122, 162, 247),
            progress_bar: Color::Rgb(125, 207, 255),
            sparkline: Color::Rgb(125, 207, 255),
            on_accent: Color::Rgb(18, 19, 27),
        }
    }

    /// Nord opaque dark theme (WCAG AA >= 4.5:1).
    pub fn nord() -> Self {
        Self {
            name: ThemeName::Nord,
            primary: Color::Rgb(136, 192, 208),
            secondary: Color::Rgb(143, 188, 187),
            success: Color::Rgb(163, 190, 140),
            warning: Color::Rgb(235, 203, 139),
            error: Color::Rgb(242, 152, 158),
            text: Color::Rgb(229, 233, 240),
            subtle: Color::Rgb(148, 162, 184),
            border: Color::Rgb(76, 86, 106),
            bg: Color::Rgb(36, 41, 51),
            surface: Color::Rgb(46, 52, 64),
            highlight: Color::Rgb(59, 66, 82),
            focused_border: Color::Rgb(136, 192, 208),
            progress_bar: Color::Rgb(143, 188, 187),
            sparkline: Color::Rgb(143, 188, 187),
            on_accent: Color::Rgb(26, 30, 38),
        }
    }

    /// Dracula opaque dark theme (WCAG AA >= 4.5:1).
    pub fn dracula() -> Self {
        Self {
            name: ThemeName::Dracula,
            primary: Color::Rgb(189, 147, 249),
            secondary: Color::Rgb(139, 233, 253),
            success: Color::Rgb(80, 250, 123),
            warning: Color::Rgb(241, 250, 140),
            error: Color::Rgb(255, 128, 138),
            text: Color::Rgb(248, 248, 242),
            subtle: Color::Rgb(146, 158, 196),
            border: Color::Rgb(68, 71, 90),
            bg: Color::Rgb(33, 34, 44),
            surface: Color::Rgb(40, 42, 54),
            highlight: Color::Rgb(52, 55, 70),
            focused_border: Color::Rgb(189, 147, 249),
            progress_bar: Color::Rgb(139, 233, 253),
            sparkline: Color::Rgb(139, 233, 253),
            on_accent: Color::Rgb(26, 27, 36),
        }
    }

    /// Catppuccin Mocha opaque dark theme (WCAG AA >= 4.5:1).
    pub fn catppuccin() -> Self {
        Self {
            name: ThemeName::Catppuccin,
            primary: Color::Rgb(250, 179, 135),
            secondary: Color::Rgb(148, 226, 213),
            success: Color::Rgb(166, 227, 161),
            warning: Color::Rgb(249, 226, 175),
            error: Color::Rgb(243, 139, 168),
            text: Color::Rgb(205, 214, 244),
            subtle: Color::Rgb(147, 153, 178),
            border: Color::Rgb(69, 71, 90),
            bg: Color::Rgb(24, 24, 37),
            surface: Color::Rgb(30, 30, 46),
            highlight: Color::Rgb(49, 50, 68),
            focused_border: Color::Rgb(250, 179, 135),
            progress_bar: Color::Rgb(148, 226, 213),
            sparkline: Color::Rgb(148, 226, 213),
            on_accent: Color::Rgb(17, 17, 27),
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
            ThemeName::OneDark => Self::one_dark(),
            ThemeName::Monokai => Self::monokai(),
            ThemeName::Everforest => Self::everforest(),
            ThemeName::TokyoNight => Self::tokyo_night(),
            ThemeName::Nord => Self::nord(),
            ThemeName::Dracula => Self::dracula(),
            ThemeName::Catppuccin => Self::catppuccin(),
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

    /// Blend `color` ~50% toward `self.bg` when both are truecolor RGB.
    /// Non-RGB themes fall back to leaving the color unchanged (callers also
    /// apply `Modifier::DIM`).
    pub fn dim_toward_bg(&self, color: Color) -> Color {
        match (Self::rgb_triplet(color), Self::rgb_triplet(self.bg)) {
            (Some((r1, g1, b1)), Some((r2, g2, b2))) => Color::Rgb(
                ((u16::from(r1) + u16::from(r2)) / 2) as u8,
                ((u16::from(g1) + u16::from(g2)) / 2) as u8,
                ((u16::from(b1) + u16::from(b2)) / 2) as u8,
            ),
            _ => color,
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

/// Config-directory override from the test seam or `RUSTRESS_TUI_CONFIG_DIR`.
fn config_dir_override() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_CONFIG_DIR.with(|cell| cell.borrow().clone()) {
        return Some(dir);
    }
    std::env::var("RUSTRESS_TUI_CONFIG_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

/// The unified `config.toml` path from the process environment.
pub fn unified_config_path() -> Option<PathBuf> {
    crate::core::config_file::config_path_from(
        config_dir_override().as_ref().and_then(|dir| dir.to_str()),
        std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
    )
}

/// The legacy `tui.toml` path from the process environment.
pub fn tui_config_path() -> Option<PathBuf> {
    crate::core::config_file::legacy_tui_path_from(
        config_dir_override().as_ref().and_then(|dir| dir.to_str()),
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

/// `[tui]` settings from the unified config file, if it is readable TOML.
fn unified_tui_settings() -> crate::core::config_file::TuiSettings {
    let Some(path) = unified_config_path() else {
        return Default::default();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Default::default();
    };
    crate::core::config_file::parse_tui_settings(&text).unwrap_or_default()
}

fn load_key(key: &str) -> Option<String> {
    let unified = unified_tui_settings();
    let from_unified = match key {
        "persisted_theme" => unified.persisted_theme,
        "theme.name" => unified.theme_name,
        _ => None,
    };
    if let Some(value) = from_unified.and_then(|value| ThemeName::parse(&value)) {
        return Some(value.as_str().to_string());
    }
    // Read-only migration: the legacy file is consulted only for a key the
    // unified file does not carry, and is never rewritten.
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

/// Insert or replace one `[tui]` key, preserving table scope, inline
/// comments on table headers, CRLF vs LF line endings, and comments.
fn upsert_tui_key(text: &str, key: &str, assignment: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let dotted_key = format!("tui.{key}");
    let mut lines: Vec<String> = Vec::new();
    let mut in_root = true;
    let mut in_tui = false;
    let mut replaced = false;
    let mut tui_header_idx: Option<usize> = None;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if let Some(table) = parse_table_header(trimmed) {
            in_root = false;
            in_tui = table == "tui";
            if in_tui && tui_header_idx.is_none() {
                tui_header_idx = Some(lines.len());
            }
            lines.push(raw_line.to_string());
            continue;
        }
        if in_tui && is_assignment(trimmed, key) {
            if !replaced {
                let trailing_comment = split_inline_comment(raw_line);
                if let Some(comment) = trailing_comment {
                    lines.push(format!("{assignment}{comment}"));
                } else {
                    lines.push(assignment.to_string());
                }
                replaced = true;
            }
            continue;
        }
        if in_root && is_assignment(trimmed, &dotted_key) {
            if !replaced {
                let trailing_comment = split_inline_comment(raw_line);
                if let Some(comment) = trailing_comment {
                    lines.push(format!("tui.{assignment}{comment}"));
                } else {
                    lines.push(format!("tui.{assignment}"));
                }
                replaced = true;
            }
            continue;
        }
        lines.push(raw_line.to_string());
    }

    if !replaced {
        if let Some(idx) = tui_header_idx {
            lines.insert(idx + 1, assignment.to_string());
        } else {
            if lines.iter().any(|line| !line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[tui]".to_string());
            lines.push(assignment.to_string());
        }
    }

    let mut out = lines.join(eol);
    out.push_str(eol);
    out
}

/// Extract the bare table name from `[name]` or `[name] # comment`.
fn parse_table_header(trimmed: &str) -> Option<&str> {
    let rest = trimmed.strip_prefix('[')?;
    // Ignore array-of-tables `[[foo]]`.
    if rest.starts_with('[') {
        return None;
    }
    let close = rest.find(']')?;
    let after = rest[close + 1..].trim_start();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    Some(rest[..close].trim())
}

/// Preserve an inline TOML comment (and its preceding whitespace) outside quotes.
fn split_inline_comment(line: &str) -> Option<&str> {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => {
                    let prefix_ws_start = line[..idx]
                        .rfind(|c: char| !c.is_whitespace())
                        .map_or(idx, |pos| {
                            pos + line[pos..].chars().next().map_or(1, char::len_utf8)
                        });
                    return Some(&line[prefix_ws_start..]);
                }
                _ => {}
            }
        }
    }
    None
}

fn is_assignment(line: &str, key: &str) -> bool {
    line.strip_prefix(key)
        .is_some_and(|rest| rest.trim_start().starts_with('='))
}

/// Persist a picker choice in the unified config file's `[tui]` table,
/// preserving any other keys already in the file.
pub fn persist_theme(name: ThemeName) -> std::io::Result<()> {
    let path = unified_config_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no config home"))?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    if !existing.trim().is_empty() {
        toml::from_str::<toml::Table>(&existing).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("refusing to rewrite invalid config.toml: {e}"),
            )
        })?;
    }
    let updated = upsert_tui_key(
        &existing,
        "persisted_theme",
        &format!("persisted_theme = \"{}\"", name.as_str()),
    );
    toml::from_str::<toml::Table>(&updated).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("theme update would produce invalid TOML: {e}"),
        )
    })?;
    crate::core::persist::atomic_write(&path, updated.as_bytes(), true)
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
        assert_eq!(Theme::rgb_triplet(theme.bg), Some((28, 28, 27)));
        assert_eq!(Theme::rgb_triplet(theme.surface), Some((38, 38, 36)));
        assert_eq!(Theme::rgb_triplet(theme.highlight), Some((48, 48, 46)));
        assert_eq!(Theme::rgb_triplet(theme.border), Some((66, 66, 62)));
        assert_eq!(Theme::rgb_triplet(theme.text), Some((235, 233, 228)));
        assert_eq!(Theme::rgb_triplet(theme.subtle), Some((154, 152, 146)));
        assert_eq!(Theme::rgb_triplet(theme.primary), Some((248, 114, 62)));
        assert_eq!(Theme::rgb_triplet(theme.secondary), Some((0, 203, 189)));
        assert_eq!(Theme::rgb_triplet(theme.warning), Some((232, 163, 61)));
        assert_eq!(Theme::rgb_triplet(theme.error), Some((245, 116, 120)));
        assert_eq!(Theme::rgb_triplet(theme.on_accent), Some((28, 28, 27)));
    }

    #[test]
    fn light_palette_keeps_a_dark_border_on_a_light_bg() {
        let theme = Theme::rustress_light();
        assert_eq!(Theme::rgb_triplet(theme.bg), Some((245, 242, 235)));
        assert_eq!(Theme::rgb_triplet(theme.surface), Some((236, 231, 221)));
        assert_eq!(Theme::rgb_triplet(theme.highlight), Some((225, 218, 207)));
        assert_eq!(Theme::rgb_triplet(theme.border), Some((196, 188, 174)));
        assert_eq!(Theme::rgb_triplet(theme.text), Some((31, 30, 28)));
        assert_eq!(Theme::rgb_triplet(theme.subtle), Some((84, 80, 72)));
        assert_eq!(Theme::rgb_triplet(theme.primary), Some((166, 52, 14)));
        assert_eq!(Theme::rgb_triplet(theme.secondary), Some((0, 95, 86)));
        assert_eq!(Theme::rgb_triplet(theme.warning), Some((122, 72, 0)));
        assert_eq!(Theme::rgb_triplet(theme.error), Some((168, 24, 38)));
        assert_eq!(Theme::rgb_triplet(theme.on_accent), Some((245, 242, 235)));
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
        for name_enum in ThemeName::all() {
            if matches!(name_enum, ThemeName::Terminal | ThemeName::Mono) {
                continue;
            }
            let name = name_enum.as_str();
            let theme = Theme::from_name(name_enum);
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
    fn all_named_themes_parse_and_round_trip() {
        assert_eq!(ThemeName::all().len(), 11);
        for name in ThemeName::all() {
            assert_eq!(ThemeName::parse(name.as_str()), Some(name));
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

    #[test]
    fn upsert_tui_key_respects_table_scope_comments_and_crlf() {
        let updated = super::upsert_tui_key(
            "[headers]\r\ntui.persisted_theme = \"keep\"\r\n\r\n[tui] # theme settings\r\npersisted_theme = \"nord\" # favorite\r\n",
            "persisted_theme",
            "persisted_theme = \"dracula\"",
        );
        assert!(updated.contains("\r\n"), "must preserve CRLF: {updated:?}");
        assert!(
            updated.contains("[headers]\r\ntui.persisted_theme = \"keep\""),
            "must not strip tui.<key> inside unrelated table: {updated:?}"
        );
        assert!(
            updated.contains("[tui] # theme settings\r\npersisted_theme = \"dracula\" # favorite"),
            "must handle [tui] # comment and replace in place keeping inline comment: {updated:?}"
        );
    }
}
