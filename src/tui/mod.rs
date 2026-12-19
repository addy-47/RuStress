//! Interactive terminal dashboard (ratatui + crossterm).

pub mod app;
pub mod banner;
pub mod commands;
pub mod curl_import;
pub mod dialogs;
pub mod event;
pub mod fuzzy;
pub mod guard;
pub mod theme;
pub mod views;

pub use app::{App, run_tui};
pub use banner::{banner, banner_from_theme, short_banner, short_banner_from_theme};
pub use event::EventLoop;
pub use guard::TerminalGuard;
pub use theme::{Theme, ThemeKind, ThemeName};
