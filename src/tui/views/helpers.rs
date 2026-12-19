use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Padding, Paragraph};

use crate::tui::theme::Theme;

/// Paint `area` with an opaque style strictly inside its bounds.
pub fn fill_rect(frame: &mut Frame<'_>, area: Rect, style: Style) {
    if area.width > 0 && area.height > 0 {
        frame.render_widget(Block::default().style(style), area);
    }
}

/// Render a bordered panel whose border/title sit on `theme.bg` and whose
/// interior strictly fills `theme.surface` (zero bg bleed past borders).
/// Returns the padded content `Rect` inside the panel.
pub fn render_surface_panel<'a>(
    frame: &mut Frame<'_>,
    area: Rect,
    title: Span<'a>,
    title_alignment: Alignment,
    border_style: Style,
    padding: Padding,
    theme: &Theme,
) -> Rect {
    let outer_style = Style::default().bg(theme.bg).fg(theme.text);
    let block = Block::default()
        .title(title)
        .title_alignment(title_alignment)
        .borders(Borders::ALL)
        .border_style(border_style.bg(theme.bg))
        .style(outer_style);
    let border_inner = block.inner(area);
    frame.render_widget(block, area);
    fill_rect(
        frame,
        border_inner,
        Style::default().bg(theme.surface).fg(theme.text),
    );
    Block::default().padding(padding).inner(border_inner)
}

/// Render a centered, opaque KPI card with a muted top label and bold value.
pub fn render_kpi_card(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    value: &str,
    value_style: Style,
    theme: &Theme,
) {
    let inner = render_surface_panel(
        frame,
        area,
        Span::styled(format!(" {title} "), theme.subtle_style().bg(theme.bg)),
        Alignment::Center,
        Style::default().fg(theme.border),
        Padding::horizontal(1),
        theme,
    );
    if inner.height == 0 || inner.width == 0 {
        return;
    }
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
        .style(Style::default().bg(theme.surface).fg(theme.text));
    frame.render_widget(paragraph, inner);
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
