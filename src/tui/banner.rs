use crate::tui::theme::Theme;

/// ASCII art for the RUSTRESS banner (colour is applied per line).
const ART_LINES: [&str; 6] = [
    "██████╗ ██╗   ██╗███████╗████████╗██████╗ ███████╗███████╗███████╗",
    "██╔══██╗██║   ██║██╔════╝╚══██╔══╝██╔══██╗██╔════╝██╔════╝██╔════╝",
    "██████╔╝██║   ██║███████╗   ██║   ██████╔╝█████╗  ███████╗███████╗",
    "██╔══██╗██║   ██║╚════██║   ██║   ██╔══██╗██╔══╝  ╚════██║╚════██║",
    "██║  ██║╚██████╔╝███████║   ██║   ██║  ██║███████╗███████║███████║",
    "╚═╝  ╚═╝ ╚═════╝ ╚══════╝   ╚═╝   ╚═╝  ╚═╝╚══════╝╚══════╝╚══════╝",
];

/// Interpolate one channel from `from` to `to` at step `step` of `steps`.
fn lerp_channel(from: u8, to: u8, step: usize, steps: usize) -> u8 {
    let from = i32::from(from);
    let to = i32::from(to);
    let steps = steps.max(1) as i32;
    ((from * (steps - step as i32) + to * step as i32 + steps / 2) / steps) as u8
}

/// True-colour foreground escape for an RGB triplet; empty for non-RGB.
fn fg_escape(rgb: Option<(u8, u8, u8)>) -> String {
    match rgb {
        Some((r, g, b)) => format!("\x1b[38;2;{r};{g};{b}m"),
        None => String::new(),
    }
}

/// Wrap one line in `escape` plus a reset; plain text when `escape` is empty.
fn styled_line(escape: &str, text: &str) -> String {
    if escape.is_empty() {
        format!("{text}\n")
    } else {
        format!("{escape}{text}\x1b[0m\n")
    }
}

/// The full banner, graded from the theme's primary to its border colour.
///
/// The version line returns to the primary colour. A theme whose primary
/// or border is not an RGB colour (monochrome) yields plain text with no
/// escapes; callers also strip ANSI for non-TTY destinations, so the
/// stripped text is identical either way.
pub fn banner_from_theme(theme: &Theme) -> String {
    let version = crate::core::constants::VERSION;
    let primary = Theme::rgb_triplet(theme.primary);
    let border = Theme::rgb_triplet(theme.border);
    let last_step = ART_LINES.len() - 1;

    let mut out = String::new();
    for (step, line) in ART_LINES.iter().enumerate() {
        let escape = match (primary, border) {
            (Some(from), Some(to)) => fg_escape(Some((
                lerp_channel(from.0, to.0, step, last_step),
                lerp_channel(from.1, to.1, step, last_step),
                lerp_channel(from.2, to.2, step, last_step),
            ))),
            _ => String::new(),
        };
        out.push_str(&styled_line(&escape, line));
    }
    let version_text = format!("v{version} | High-Performance Load Testing Engine");
    out.push_str(&styled_line(&fg_escape(primary), &version_text));
    out
}

/// The banner in the detected theme (`RUSTRESS_THEME` / `COLORFGBG` /
/// `NO_COLOR` all apply; see [`Theme::select_kind`]).
pub fn banner() -> String {
    banner_from_theme(&Theme::default())
}

/// Compact inline banner for CLI help (shorter width), in `theme` colours.
pub fn short_banner_from_theme(theme: &Theme) -> String {
    let version = crate::core::constants::VERSION;
    match Theme::rgb_triplet(theme.primary) {
        Some(rgb) => format!(
            "\x1b[1;38;2;{};{};{}m  RUSTRESS\x1b[0m v{version}\n",
            rgb.0, rgb.1, rgb.2
        ),
        None => format!("  RUSTRESS v{version}\n"),
    }
}

/// The compact banner in the detected theme.
pub fn short_banner() -> String {
    short_banner_from_theme(&Theme::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    use crate::tui::theme::Theme;

    #[test]
    fn test_banner_contains_rustress() {
        let b = banner();
        assert!(b.contains("RUSTRESS") || b.contains("████"));
    }

    #[test]
    fn test_banner_has_version() {
        let b = banner();
        assert!(b.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))));
    }

    #[test]
    fn test_short_banner_not_empty() {
        let b = short_banner();
        assert!(b.contains("RUSTRESS"));
    }

    #[test]
    fn dark_banner_grades_from_primary_to_border() {
        let b = banner_from_theme(&Theme::dark());
        assert!(
            b.starts_with("\x1b[38;2;248;114;62m"),
            "first line must start at the rustress ember primary: {b:?}"
        );
        assert!(
            b.contains("\x1b[38;2;66;66;62m"),
            "last art line must reach the rustress border: {b:?}"
        );
    }

    #[test]
    fn art_lines_spell_eight_characters_rustress() {
        // Each row is 8 letters: R U S T R E S S (66 columns wide).
        for (i, line) in ART_LINES.iter().enumerate() {
            assert_eq!(
                line.chars().count(),
                66,
                "banner line {i} should be 66 columns for RUSTRESS: {line}"
            );
        }
    }

    #[test]
    fn light_banner_uses_the_light_primary() {
        let b = banner_from_theme(&Theme::light());
        assert!(
            b.starts_with("\x1b[38;2;166;52;14m"),
            "first line must start at the light primary: {b:?}"
        );
    }

    #[test]
    fn monochrome_banner_has_no_escapes() {
        let b = banner_from_theme(&Theme::monochrome());
        assert!(!b.contains('\x1b'), "monochrome must stay plain: {b:?}");
        assert!(b.contains("████"), "the art must survive: {b:?}");
        assert!(
            !short_banner_from_theme(&Theme::monochrome()).contains('\x1b'),
            "the short monochrome banner must stay plain"
        );
        // The non-RGB arm is exercised through Color::Reset directly.
        assert_eq!(Theme::rgb_triplet(Color::Reset), None);
    }
}
