use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Paragraph};

use crate::tui::theme::Theme;

/// Render a metric card (bordered box with title, value, and optional sparkline).
pub fn render_metric_card(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    value: &str,
    theme: &Theme,
) {
    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border));

    let paragraph = Paragraph::new(value)
        .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD))
        .block(block);
    frame.render_widget(paragraph, area);
}

/// Render a status badge (RUNNING/DRAINING/FINISHED) in `theme` colours.
pub fn status_badge_text(status: &str, theme: &Theme) -> (String, Style) {
    theme.status_badge(status)
}

/// Split a rectangle into rows with given constraints.
pub fn vertical_chunks(area: Rect, constraints: Vec<Constraint>) -> Vec<Rect> {
    Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints(constraints)
        .split(area)
        .to_vec()
}

/// Split a rectangle into columns.
pub fn horizontal_chunks(area: Rect, constraints: Vec<Constraint>) -> Vec<Rect> {
    Layout::default()
        .direction(ratatui::layout::Direction::Horizontal)
        .constraints(constraints)
        .split(area)
        .to_vec()
}
