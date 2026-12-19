//! The unified user configuration file (L2-T2).
//!
//! One file, `$XDG_CONFIG_HOME/rustress/config.toml` (fallback
//! `~/.config/rustress/config.toml`), carries both the load-test `Config`
//! fields and the interactive `[tui]` settings. The `[tui]` table is split off
//! before the load fields are deserialized, so `Config` keeps its
//! `deny_unknown_fields` typo protection instead of learning about TUI keys.
//!
//! The legacy `tui.toml` is never written again; its keys are migrated
//! read-only when the unified file has nothing to say about them.

use std::path::PathBuf;

use crate::core::config::Config;

/// Name of the unified configuration file.
pub const CONFIG_FILE_NAME: &str = "config.toml";

/// Name of the pre-unification TUI-only configuration file.
pub const LEGACY_TUI_FILE_NAME: &str = "tui.toml";

/// The `[tui]` section of the unified configuration file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TuiSettings {
    /// Theme saved by the theme picker.
    pub persisted_theme: Option<String>,
    /// Theme named by hand (`[tui.theme] name = "..."`).
    pub theme_name: Option<String>,
}

/// `<xdg or ~/.config>/rustress`, the directory holding config.toml.
pub fn config_dir_from(xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(xdg) = xdg.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(xdg).join("rustress"));
    }
    home.filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".config").join("rustress"))
}

/// Path of the unified config file, honouring an explicit directory override.
pub fn config_path_from(
    override_dir: Option<&str>,
    xdg: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = override_dir.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join(CONFIG_FILE_NAME));
    }
    config_dir_from(xdg, home).map(|dir| dir.join(CONFIG_FILE_NAME))
}

/// Path of the legacy TUI-only config file, honouring the same override.
pub fn legacy_tui_path_from(
    override_dir: Option<&str>,
    xdg: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = override_dir.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join(LEGACY_TUI_FILE_NAME));
    }
    config_dir_from(xdg, home).map(|dir| dir.join(LEGACY_TUI_FILE_NAME))
}

/// Read `[tui]` out of a TOML document, or `None` when the document is not
/// valid TOML.
pub fn parse_tui_settings(text: &str) -> Option<TuiSettings> {
    let table: toml::Table = toml::from_str(text).ok()?;
    Some(tui_settings_from_table(&table))
}

fn tui_settings_from_table(table: &toml::Table) -> TuiSettings {
    let Some(tui) = table.get("tui").and_then(toml::Value::as_table) else {
        return TuiSettings::default();
    };
    let read = |key: &str| {
        tui.get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_string)
    };
    TuiSettings {
        persisted_theme: read("persisted_theme"),
        theme_name: tui
            .get("theme")
            .and_then(toml::Value::as_table)
            .and_then(|theme| theme.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_string),
    }
}

/// Split a unified config document into the load `Config` and `[tui]` settings.
///
/// `[tui]` is removed before `Config` deserializes, so load-only typos still
/// fail loudly (`deny_unknown_fields`) while TUI keys are accepted.
pub fn split_config_document(text: &str) -> Result<(Config, TuiSettings), String> {
    let mut table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    if table.get("tui").is_some_and(|value| !value.is_table()) {
        return Err("'tui' must be a TOML table".to_string());
    }
    let tui = tui_settings_from_table(&table);
    table.remove("tui");
    let cfg: Config = toml::Value::Table(table)
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string())?;
    Ok((cfg, tui))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_follow_xdg_then_home_then_override() {
        assert_eq!(
            config_path_from(None, Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/xdg/rustress/config.toml"))
        );
        assert_eq!(
            config_path_from(None, None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/rustress/config.toml"))
        );
        assert_eq!(
            config_path_from(Some("/override"), Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/override/config.toml"))
        );
        assert_eq!(config_path_from(None, Some(""), None), None);
    }

    #[test]
    fn the_tui_table_is_split_off_before_config_deserializes() {
        let text = "url = \"http://127.0.0.1:1/x\"\ntarget_rps = 5\n\
                    [tui]\npersisted_theme = \"light\"\n[tui.theme]\nname = \"mono\"\n";
        let (cfg, tui) = split_config_document(text).expect("split");
        assert_eq!(cfg.url, "http://127.0.0.1:1/x");
        assert_eq!(cfg.target_rps, 5);
        assert_eq!(tui.persisted_theme.as_deref(), Some("light"));
        assert_eq!(tui.theme_name.as_deref(), Some("mono"));
    }

    #[test]
    fn a_load_typo_still_fails_after_the_split() {
        let err = split_config_document("url = \"http://x\"\ntargt_rps = 1\n")
            .expect_err("typo must fail");
        assert!(err.contains("unknown field"), "{err}");
    }

    #[test]
    fn a_non_table_tui_section_is_rejected() {
        assert!(split_config_document("tui = 3\n").is_err());
    }

    #[test]
    fn invalid_toml_has_no_tui_settings() {
        assert_eq!(parse_tui_settings("{broken"), None);
        assert_eq!(
            parse_tui_settings("url = \"http://x\"\n"),
            Some(TuiSettings::default())
        );
    }
}
