use ratatui::style::{Color, Modifier, Style};

/// Which palette a [`Theme`] selection resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    /// `NO_COLOR` is set: every field is [`Color::Reset`].
    Mono,
    Dark,
    Light,
}

/// Stress-themed color palette. Dark terminals get fiery reds/oranges/cyans.
pub struct Theme {
    pub primary: Color,   // Main accent (coral red)
    pub secondary: Color, // Secondary accent (cyan)
    pub success: Color,   // Green for success
    pub warning: Color,   // Orange/amber for warnings
    pub error: Color,     // Red for errors
    pub text: Color,
    pub subtle: Color,
    pub border: Color,
    pub bg: Color,
    pub surface: Color,   // Panel background
    pub highlight: Color, // Focused field background
    pub focused_border: Color,
    pub progress_bar: Color, // Progress bar fill
    pub sparkline: Color,    // Sparkline bar color
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            primary: Color::Rgb(196, 248, 245), // Aqua Foreground (#C4F8F5)
            secondary: Color::Rgb(44, 82, 77),  // Deep Aqua Accent (#2C524D)
            // Semantic hues stay saturated on dark: the pre-0.1.3 greys and
            // blue warning made success/error/warning indistinguishable.
            success: Color::Rgb(85, 239, 196),
            warning: Color::Rgb(253, 203, 110),
            error: Color::Rgb(255, 107, 107),
            text: Color::Rgb(196, 248, 245),   // Aqua Foreground
            subtle: Color::Rgb(142, 173, 202), // Bright Black/Blue (#8EADCA is approx 142,173,202)
            border: Color::Rgb(79, 137, 139),  // Bright Blue/Cyan (#4F898B)
            bg: Color::Reset,                  // Transparent background
            surface: Color::Reset,             // Transparent surface
            highlight: Color::Rgb(28, 27, 27), // Black Background (#1C1B1B)
            focused_border: Color::Rgb(196, 248, 245),
            progress_bar: Color::Rgb(44, 82, 77),
            sparkline: Color::Rgb(196, 248, 245),
        }
    }

    pub fn light() -> Self {
        Self {
            primary: Color::Rgb(214, 48, 49),
            secondary: Color::Rgb(0, 118, 163),
            success: Color::Rgb(0, 140, 105),
            warning: Color::Rgb(198, 92, 0),
            error: Color::Rgb(214, 48, 49),
            text: Color::Rgb(20, 20, 30),
            // Border and subtle text must stay visible on the near-white
            // background; the previous (200,200,220) border was not.
            subtle: Color::Rgb(85, 85, 110),
            border: Color::Rgb(105, 105, 135),
            bg: Color::Rgb(250, 250, 255),
            surface: Color::Rgb(240, 240, 250),
            highlight: Color::Rgb(230, 220, 245),
            focused_border: Color::Rgb(214, 48, 49),
            progress_bar: Color::Rgb(0, 149, 200),
            sparkline: Color::Rgb(214, 48, 49),
        }
    }

    /// Colour-free palette for `NO_COLOR`: every field resets.
    pub fn monochrome() -> Self {
        Self {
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
        }
    }

    pub fn from_kind(kind: ThemeKind) -> Self {
        match kind {
            ThemeKind::Mono => Self::monochrome(),
            ThemeKind::Dark => Self::dark(),
            ThemeKind::Light => Self::light(),
        }
    }

    /// Resolve the theme kind from environment values.
    ///
    /// Precedence, highest first:
    /// 1. `NO_COLOR` set to a non-empty value → monochrome. An empty
    ///    `NO_COLOR=""` means unset (no-color.org, cli-spec CL-8).
    /// 2. `RUSTRESS_THEME=dark|light` → that palette. Any other value is
    ///    ignored and selection falls through.
    /// 3. `COLORFGBG`: the last `;`-separated field is the background
    ///    colour index; 0–6 → dark, 7 → light. Malformed or out-of-range
    ///    values fall through.
    /// 4. Default dark.
    ///
    /// `COLORTERM` never decides: `truecolor` describes colour depth, not
    /// background luminance, so it must not force dark.
    pub fn select_kind(
        no_color: Option<&str>,
        rustress_theme: Option<&str>,
        colorfgbg: Option<&str>,
        _colorterm: Option<&str>,
    ) -> ThemeKind {
        if no_color.is_some_and(|value| !value.is_empty()) {
            return ThemeKind::Mono;
        }
        if let Some(kind) = rustress_theme.and_then(parse_theme_override) {
            return kind;
        }
        if let Some(kind) = colorfgbg.and_then(parse_colorfgbg_bg) {
            return kind;
        }
        ThemeKind::Dark
    }

    /// Resolve the theme kind from the process environment.
    pub fn detect_kind() -> ThemeKind {
        Self::select_kind(
            std::env::var("NO_COLOR").ok().as_deref(),
            std::env::var("RUSTRESS_THEME").ok().as_deref(),
            std::env::var("COLORFGBG").ok().as_deref(),
            std::env::var("COLORTERM").ok().as_deref(),
        )
    }

    /// True when the detected palette is the dark one (monochrome is not dark).
    pub fn detect_dark_mode() -> bool {
        Self::detect_kind() == ThemeKind::Dark
    }

    /// The `(r, g, b)` triplet of an RGB colour, else `None` (e.g. `Reset`).
    ///
    /// This is the one place outside the palette literals that unpacks an
    /// RGB colour, so banner code can interpolate theme colours without
    /// naming raw RGB values itself.
    pub fn rgb_triplet(color: Color) -> Option<(u8, u8, u8)> {
        match color {
            Color::Rgb(r, g, b) => Some((r, g, b)),
            _ => None,
        }
    }

    /// Text and style for a run-status badge.
    pub fn status_badge(&self, status: &str) -> (String, Style) {
        match status {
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
        // Foreground text uses primary: secondary is a dark accent that is
        // unreadable as text on the dark surface.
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
        Style::default()
            .fg(self.bg)
            .bg(self.primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn tab_inactive_style(&self) -> Style {
        Style::default().fg(self.subtle).bg(self.surface)
    }

    pub fn focused_field_style(&self) -> Style {
        Style::default()
            .fg(self.bg)
            .bg(self.primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn normal_field_style(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    pub fn focused_border_style(&self) -> Style {
        Style::default().fg(self.focused_border)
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
        Self::from_kind(Self::detect_kind())
    }
}

/// Parse a `RUSTRESS_THEME` override: `dark` or `light`, case-insensitive.
fn parse_theme_override(value: &str) -> Option<ThemeKind> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("dark") {
        Some(ThemeKind::Dark)
    } else if value.eq_ignore_ascii_case("light") {
        Some(ThemeKind::Light)
    } else {
        None
    }
}

/// Parse the background index from `COLORFGBG` (`fg;bg`): 0–6 dark, 7 light.
fn parse_colorfgbg_bg(value: &str) -> Option<ThemeKind> {
    let bg: i32 = value.rsplit(';').next()?.trim().parse().ok()?;
    match bg {
        0..=6 => Some(ThemeKind::Dark),
        7 => Some(ThemeKind::Light),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Theme, ThemeKind, parse_colorfgbg_bg};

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
        // Fallthrough reaches the dark default in selection.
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
        // An empty NO_COLOR means unset, so the override applies.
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
        ];
        assert!(
            fields
                .iter()
                .all(|field| *field == ratatui::style::Color::Reset),
            "monochrome must reset every field: {fields:?}"
        );
    }

    #[test]
    fn light_palette_keeps_a_dark_border_on_a_light_bg() {
        let theme = Theme::light();
        assert_eq!(
            Theme::rgb_triplet(theme.border),
            Some((105, 105, 135)),
            "the border must stay visible on the light background"
        );
        assert_eq!(Theme::rgb_triplet(theme.text), Some((20, 20, 30)));
    }
}
