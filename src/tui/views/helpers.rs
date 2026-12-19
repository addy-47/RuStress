use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Paragraph};

use crate::tui::theme::Theme;

/// Render a centered, opaque KPI card with a muted top label and bold value.
pub fn render_kpi_card(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    value: &str,
    value_style: Style,
    theme: &Theme,
) {
    let block = Block::default()
        .title(Span::styled(format!(" {title} "), theme.subtle_style()))
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.surface));

    let inner = block.inner(area);
    frame.render_widget(
        Block::default().style(Style::default().bg(theme.surface)),
        inner,
    );
    let top_pad = inner.height.saturating_sub(1) / 2;
    let lines: Vec<ratatui::text::Line> = (0..top_pad)
        .map(|_| ratatui::text::Line::from(""))
        .chain(std::iter::once(ratatui::text::Line::from(Span::styled(
            value,
            value_style,
        ))))
        .collect();

    let paragraph = Paragraph::new(lines)
        .alignment(Alignment::Center)
        .style(Style::default().bg(theme.surface))
        .block(block);
    frame.render_widget(paragraph, area);
}

/// Render a metric card (bordered opaque box with title and centered bold value).
pub fn render_metric_card(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    value: &str,
    theme: &Theme,
) {
    let value_style = Style::default()
        .fg(theme.text)
        .bg(theme.surface)
        .add_modifier(Modifier::BOLD);
    render_kpi_card(frame, area, title, value, value_style, theme);
}

/// Render a status badge (IDLE/RUNNING/DRAINING/FINISHED/FAILED) in `theme` colours.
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
