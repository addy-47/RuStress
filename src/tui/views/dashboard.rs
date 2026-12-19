use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, Paragraph, Sparkline};

use super::helpers::{horizontal_chunks, render_metric_card, status_badge_text, vertical_chunks};
use crate::core::config::{Config, Mode};
use crate::core::snapshot::StatsSnapshot;
use crate::tui::theme::Theme;
use std::time::{Duration, Instant};

/// Phase labels for the ramp profile.
fn phase_label(elapsed: Duration, ramp_up: u64, steady: u64, ramp_down: u64) -> &'static str {
    let secs = elapsed.as_secs_f64();
    if secs < ramp_up as f64 {
        "Ramp Up"
    } else if secs < (ramp_up + steady) as f64 {
        "Steady State"
    } else if secs < (ramp_up + steady + ramp_down) as f64 {
        "Ramp Down"
    } else {
        "Complete"
    }
}

fn progress_pct(elapsed: Duration, total: Duration) -> f64 {
    if total.is_zero() {
        return 0.0;
    }
    (elapsed.as_secs_f64() / total.as_secs_f64() * 100.0).min(100.0)
}

fn format_duration(d: Duration) -> String {
    let total_secs = d.as_secs();
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Service-time and instantaneous RPS history for sparklines.
#[derive(Debug, Clone)]
pub struct LatencyHistory {
    pub p50: Vec<u64>,
    pub p90: Vec<u64>,
    pub p99: Vec<u64>,
    pub rps: Vec<u64>,
    pub max_len: usize,
    prev_requests: u64,
    prev_elapsed_secs: f64,
}

impl LatencyHistory {
    pub fn new(max_len: usize) -> Self {
        Self {
            p50: Vec::with_capacity(max_len),
            p90: Vec::with_capacity(max_len),
            p99: Vec::with_capacity(max_len),
            rps: Vec::with_capacity(max_len),
            max_len,
            prev_requests: 0,
            prev_elapsed_secs: 0.0,
        }
    }

    /// Record one sample using **instantaneous** RPS (`delta_requests / delta_secs`).
    pub fn push(&mut self, snap: &StatsSnapshot, elapsed_secs: f64) {
        let delta_secs = elapsed_secs - self.prev_elapsed_secs;
        if delta_secs <= 0.0 {
            return;
        }
        let delta_reqs = snap.requests.saturating_sub(self.prev_requests);
        let inst_rps = (delta_reqs as f64 / delta_secs).round() as u64;
        self.prev_requests = snap.requests;
        self.prev_elapsed_secs = elapsed_secs;

        self.p50.push(snap.p50_service_ms as u64);
        self.p90.push(snap.p90_service_ms as u64);
        self.p99.push(snap.p99_service_ms as u64);
        self.rps.push(inst_rps);

        while self.p50.len() > self.max_len {
            self.p50.remove(0);
        }
        while self.p90.len() > self.max_len {
            self.p90.remove(0);
        }
        while self.p99.len() > self.max_len {
            self.p99.remove(0);
        }
        while self.rps.len() > self.max_len {
            self.rps.remove(0);
        }
    }

    /// Most recent instantaneous RPS sample.
    pub fn latest_rps(&self) -> u64 {
        self.rps.last().copied().unwrap_or(0)
    }
}

/// Dashboard view state.
pub struct DashboardView {
    pub stats: StatsSnapshot,
    pub start_time: Instant,
    pub last_sample_time: Instant,
    pub duration: Duration,
    pub ramp_up: u64,
    pub steady: u64,
    pub ramp_down: u64,
    pub target_value: f64,
    pub mode: String,
    pub status: String,
    pub latency_history: LatencyHistory,
    pub width: u16,
    pub height: u16,
    /// Wheel scroll offset for the response-codes/errors panel (TU-18).
    pub scroll_offset: usize,
    /// Frozen elapsed time captured when the run transitions to FINISHED/FAILED.
    pub frozen_elapsed: Option<Duration>,
    /// Last computed max scroll offset for clamping ScrollDown.
    max_scroll: usize,
}

impl DashboardView {
    pub fn new(ramp_up: u64, steady: u64, ramp_down: u64, target_rps: u32, mode: String) -> Self {
        Self {
            stats: StatsSnapshot::default(),
            start_time: Instant::now(),
            last_sample_time: Instant::now(),
            duration: Duration::from_secs(ramp_up + steady + ramp_down),
            ramp_up,
            steady,
            ramp_down,
            target_value: target_rps as f64,
            mode,
            status: "IDLE".to_string(),
            latency_history: LatencyHistory::new(60),
            width: 80,
            height: 24,
            scroll_offset: 0,
            frozen_elapsed: None,
            max_scroll: 0,
        }
    }

    /// Effective elapsed duration: frozen when IDLE/FINISHED/FAILED.
    pub fn effective_elapsed(&self) -> Duration {
        match self.status.as_str() {
            "IDLE" => Duration::ZERO,
            "FINISHED" | "FAILED" => self
                .frozen_elapsed
                .unwrap_or_else(|| self.start_time.elapsed().min(self.duration)),
            _ => self.start_time.elapsed(),
        }
    }

    /// Freeze elapsed timer on run completion or failure.
    pub fn freeze_elapsed(&mut self) {
        if self.frozen_elapsed.is_none() {
            self.frozen_elapsed = Some(self.start_time.elapsed());
        }
    }

    /// Wheel scrolling for dashboard panels (TU-18), clamped against the
    /// last rendered max scroll so repeated ScrollDown cannot overshoot.
    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        use crossterm::event::MouseEventKind;
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                let cap = self.max_scroll.max(1);
                if self.scroll_offset < cap {
                    self.scroll_offset = (self.scroll_offset + 1).min(cap);
                }
            }
            MouseEventKind::ScrollUp => {
                self.scroll_offset = self.scroll_offset.saturating_sub(1);
            }
            _ => {}
        }
    }

    /// Reset every run-scoped field from the config that just started.
    pub fn refresh_from_config(&mut self, cfg: &Config) {
        self.ramp_up = cfg.ramp_up_secs;
        self.steady = cfg.steady_dur_secs;
        self.ramp_down = cfg.ramp_down_secs;
        self.duration = cfg.total_duration();
        self.target_value = if cfg.mode == Mode::Users {
            cfg.num_users as f64
        } else {
            cfg.target_rps as f64
        };
        self.mode = format!("{:?}", cfg.mode).to_lowercase();
        self.stats = StatsSnapshot::default();
        self.latency_history = LatencyHistory::new(60);
        self.scroll_offset = 0;
        self.max_scroll = 0;
        self.frozen_elapsed = None;
        self.last_sample_time = Instant::now();
        self.start_time = Instant::now();
        self.status = "RUNNING".to_string();
    }

    pub fn update_stats(&mut self, snap: StatsSnapshot) {
        let elapsed = self.start_time.elapsed().as_secs_f64();
        let last_sample = self.last_sample_time.elapsed().as_secs_f64();
        if last_sample >= 1.0 {
            self.latency_history.push(&snap, elapsed);
            self.last_sample_time = Instant::now();
        }
        self.stats = snap;
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        if area.width < 60 || area.height < 16 {
            let block = Block::default()
                .title(" Dashboard ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(theme.border))
                .style(Style::default().bg(theme.surface));
            frame.render_widget(
                Paragraph::new("Terminal too small — resize to at least 60x16")
                    .style(Style::default().fg(theme.text))
                    .block(block),
                area,
            );
            return;
        }

        let elapsed = self.effective_elapsed();
        let pct = if self.status == "IDLE" {
            0.0
        } else {
            progress_pct(elapsed, self.duration)
        };
        let phase = match self.status.as_str() {
            "IDLE" => "Idle",
            "FINISHED" => "Complete",
            "FAILED" => "Failed",
            _ => phase_label(elapsed, self.ramp_up, self.steady, self.ramp_down),
        };
        let s = &self.stats;
        let live_rps = if self.latency_history.latest_rps() > 0 {
            self.latency_history.latest_rps() as f64
        } else if elapsed.as_secs_f64() > 0.0 {
            s.requests as f64 / elapsed.as_secs_f64()
        } else {
            0.0
        };

        // Reserve a dedicated row for the validity warning when invalid so it
        // never paints over box borders.
        let show_invalid_strip = !s.measurement_valid || s.dropped_scheduled > 0;
        let mut constraints = vec![
            Constraint::Length(1), // Status bar
            Constraint::Length(3), // Metric cards row 1
            Constraint::Length(3), // Metric cards row 2
            Constraint::Min(4),    // Sparkline charts
            Constraint::Length(4), // Bottom row (Progress + Response Codes/Errors)
        ];
        if show_invalid_strip {
            constraints.push(Constraint::Length(1));
        }
        let chunks = vertical_chunks(area, constraints);

        // ── Status bar ──
        let (badge_text, badge_style) = status_badge_text(&self.status, theme);
        let status_line = Line::from(vec![
            Span::styled(badge_text, badge_style),
            Span::raw(" "),
            Span::styled(
                phase,
                Style::default()
                    .fg(theme.subtle)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" | "),
            Span::raw(format!("Elapsed {}", format_duration(elapsed))),
            Span::raw(" | "),
            Span::raw(format!("Bytes {}", format_bytes(s.bytes))),
            Span::raw(" | "),
            Span::raw(format!(
                "{} {:.0}",
                if self.mode == "rps" { "RPS" } else { "VUs" },
                self.target_value
            )),
        ]);
        frame.render_widget(
            Paragraph::new(status_line).style(Style::default().bg(theme.surface).fg(theme.text)),
            chunks[0],
        );

        // ── Metric cards row 1 ──
        let row1 = horizontal_chunks(
            chunks[1],
            vec![
                Constraint::Percentage(20),
                Constraint::Percentage(20),
                Constraint::Percentage(20),
                Constraint::Percentage(20),
                Constraint::Percentage(20),
            ],
        );
        render_metric_card(frame, row1[0], "Requests", &s.requests.to_string(), theme);
        render_metric_card(
            frame,
            row1[1],
            "Live RPS",
            &format!("{:.1}", live_rps),
            theme,
        );
        render_metric_card(frame, row1[2], "Inflight", &s.inflight.to_string(), theme);
        let success_rate = if s.requests > 0 {
            format!("{:.1}%", s.success as f64 / s.requests as f64 * 100.0)
        } else {
            "-".to_string()
        };
        let sr_style = if s.requests == 0 || s.success as f64 / (s.requests.max(1)) as f64 >= 0.95 {
            Style::default()
                .fg(theme.success)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD)
        };
        render_success_card(frame, row1[3], "Success", &success_rate, sr_style, theme);
        render_metric_card(frame, row1[4], "Errors", &s.fail.to_string(), theme);

        // ── Metric cards row 2 (service times + queue wait) ──
        let row2 = horizontal_chunks(
            chunks[2],
            vec![
                Constraint::Percentage(20),
                Constraint::Percentage(20),
                Constraint::Percentage(20),
                Constraint::Percentage(20),
                Constraint::Percentage(20),
            ],
        );
        render_service_card(frame, row2[0], "P50", s.p50_service_ms, theme);
        render_service_card(frame, row2[1], "P90", s.p90_service_ms, theme);
        render_service_card(frame, row2[2], "P99", s.p99_service_ms, theme);
        render_service_card(frame, row2[3], "Mean", s.mean_service_ms, theme);
        render_service_card(frame, row2[4], "Q-Wait", s.avg_queue_wait_ms, theme);

        // ── Sparkline charts ──
        let chart_chunks = horizontal_chunks(
            chunks[3],
            vec![Constraint::Percentage(50), Constraint::Percentage(50)],
        );
        render_service_sparkline(frame, chart_chunks[0], &self.latency_history, theme);
        render_rps_sparkline(
            frame,
            chart_chunks[1],
            &self.latency_history,
            self.target_value as u64,
            theme,
        );

        // ── Bottom row: progress gauge + status codes & errors ──
        let bottom_chunks = horizontal_chunks(
            chunks[4],
            vec![Constraint::Percentage(38), Constraint::Percentage(62)],
        );
        render_progress_gauge(
            frame,
            bottom_chunks[0],
            pct,
            elapsed,
            &self.duration,
            s.dropped_results,
            theme,
        );
        self.max_scroll =
            render_status_codes(frame, bottom_chunks[1], s, theme, self.scroll_offset);

        if show_invalid_strip {
            render_shed_notice(frame, chunks[5], s, theme);
        }
    }
}

/// Render validity notice in its own reserved row so it never paints over borders.
fn render_shed_notice(frame: &mut Frame<'_>, strip: Rect, s: &StatsSnapshot, theme: &Theme) {
    if strip.width < 10 || strip.height < 1 {
        return;
    }
    let notice = if let Some(rss) = s.rss_breach_mb {
        format!(
            " ! MEASUREMENT INVALID — RSS watchdog breached at {rss} MiB (dropped_scheduled={}) ",
            s.dropped_scheduled
        )
    } else if s.dropped_scheduled > 0 {
        format!(
            " ! MEASUREMENT INVALID — {} request(s) shed; raise --max-concurrency or lower rate ",
            s.dropped_scheduled
        )
    } else {
        " ! MEASUREMENT INVALID ".to_string()
    };
    let style = theme.invalid_badge_style();
    frame.render_widget(Paragraph::new(notice).style(style), strip);
}

fn render_success_card(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    value: &str,
    style: Style,
    theme: &Theme,
) {
    let block = Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(theme.primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.surface));
    frame.render_widget(Paragraph::new(value).style(style).block(block), area);
}

fn render_service_card(frame: &mut Frame<'_>, area: Rect, title: &str, ms: f64, theme: &Theme) {
    let block = Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.surface));
    let val = if ms < 10.0 && ms > 0.0 {
        format!("{:.1}ms", ms)
    } else {
        format!("{:.0}ms", ms.round())
    };
    let style = if ms < 100.0 {
        Style::default()
            .fg(theme.success)
            .add_modifier(Modifier::BOLD)
    } else if ms < 500.0 {
        Style::default()
            .fg(theme.warning)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(theme.error)
            .add_modifier(Modifier::BOLD)
    };
    frame.render_widget(Paragraph::new(val).style(style).block(block), area);
}

fn render_service_sparkline(
    frame: &mut Frame<'_>,
    area: Rect,
    history: &LatencyHistory,
    theme: &Theme,
) {
    let block = Block::default()
        .title(Span::styled(" Service Time (P99 ms) ", theme.title_style()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.surface));

    let max_service = history
        .p99
        .iter()
        .copied()
        .max()
        .filter(|&v| v > 0)
        .unwrap_or(100);
    let spark = Sparkline::default()
        .data(&history.p99)
        .max(max_service)
        .style(Style::default().fg(theme.primary))
        .bar_set(ratatui::symbols::bar::NINE_LEVELS);

    frame.render_widget(block.clone(), area);
    let inner = block.inner(area);
    if inner.height > 0 {
        frame.render_widget(spark, inner);
    }
}

fn render_rps_sparkline(
    frame: &mut Frame<'_>,
    area: Rect,
    history: &LatencyHistory,
    target: u64,
    theme: &Theme,
) {
    let block = Block::default()
        .title(Span::styled(" Requests/sec (live) ", theme.title_style()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.surface));

    let max_rps = history
        .rps
        .iter()
        .copied()
        .max()
        .filter(|&v| v > 0)
        .unwrap_or(target.max(1));
    let spark = Sparkline::default()
        .data(&history.rps)
        .max(max_rps)
        .style(Style::default().fg(theme.sparkline))
        .bar_set(ratatui::symbols::bar::NINE_LEVELS);

    frame.render_widget(block.clone(), area);
    let inner = block.inner(area);
    if inner.height > 0 {
        frame.render_widget(spark, inner);
    }
}

fn render_progress_gauge(
    frame: &mut Frame<'_>,
    area: Rect,
    pct: f64,
    elapsed: Duration,
    total: &Duration,
    dropped_results: u64,
    theme: &Theme,
) {
    let title = if dropped_results > 0 {
        format!(" Progress (ring drop {dropped_results}) ")
    } else {
        " Progress ".to_string()
    };
    let block = Block::default()
        .title(Span::styled(title, theme.title_style()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.surface));

    let gauge = Gauge::default()
        .block(block)
        .gauge_style(Style::default().fg(theme.progress_bar))
        .percent(pct as u16)
        .label(format!(
            "{:.0}% {} / {}",
            pct,
            format_duration(elapsed),
            format_duration(*total),
        ));

    frame.render_widget(gauge, area);
}

fn render_status_codes(
    frame: &mut Frame<'_>,
    area: Rect,
    s: &StatsSnapshot,
    theme: &Theme,
    scroll_offset: usize,
) -> usize {
    let block = Block::default()
        .title(Span::styled(
            " Response Codes / Errors ",
            theme.title_style(),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.surface));

    let inner = block.inner(area);
    let total = s.requests.max(1);
    let mut lines = vec![];
    let mut codes: Vec<_> = s.status_codes.iter().collect();
    codes.sort_by_key(|(code, _)| **code);

    // Width-safe bar calculation so bars never overflow at 80 columns.
    let prefix_width: usize = 19; // "200 12345 (100.0%) "
    let max_bar = (inner.width as usize).saturating_sub(prefix_width);

    for (code, count) in &codes {
        let pct = (**count as f64) / (total as f64) * 100.0;
        let bar_len = ((pct / 100.0) * max_bar as f64).round() as usize;
        let bar = "█".repeat(bar_len.min(max_bar));
        let code_style = if **code >= 200 && **code < 300 {
            Style::default().fg(theme.success)
        } else if **code >= 400 {
            Style::default().fg(theme.error)
        } else {
            Style::default().fg(theme.warning)
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{:>3} ", code), code_style),
            Span::styled(
                format!("{:>5} ({:>5.1}%) ", count, pct),
                Style::default().fg(theme.text),
            ),
            Span::styled(bar, Style::default().fg(theme.primary)),
        ]));
    }

    let mut errs: Vec<_> = s.error_counts.iter().collect();
    errs.sort_by(|a, b| b.1.cmp(a.1));
    for (msg, count) in errs {
        let max_msg = (inner.width as usize).saturating_sub(12).max(8);
        let truncated: String = msg.chars().take(max_msg).collect();
        lines.push(Line::from(vec![
            Span::styled("ERR ", theme.error_style()),
            Span::styled(format!("{:>5} ", count), Style::default().fg(theme.text)),
            Span::styled(truncated, theme.subtle_style()),
        ]));
    }

    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (waiting for responses...)",
            theme.subtle_style(),
        )));
    }

    let inner_height = inner.height as usize;
    let max_offset = lines.len().saturating_sub(inner_height.max(1));
    let effective = scroll_offset.min(max_offset);
    let visible_lines: Vec<Line> = lines.into_iter().skip(effective).collect();
    frame.render_widget(Paragraph::new(visible_lines).block(block), area);
    max_offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_offset_clamps_to_content_never_blank() {
        let mut view = DashboardView::new(0, 60, 0, 100, "rps".to_string());
        view.stats.requests = 5;
        view.stats.status_codes.insert(200, 5);
        view.scroll_offset = 999;
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                view.render(frame, area, &theme);
            })
            .expect("test draw");
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(text.contains("200"), "panel must not scroll blank: {text}");
    }

    #[test]
    fn instantaneous_rps_uses_delta_not_cumulative_average() {
        let mut history = LatencyHistory::new(10);
        let mut snap = StatsSnapshot {
            requests: 100,
            ..StatsSnapshot::default()
        };
        history.push(&snap, 1.0);
        assert_eq!(history.latest_rps(), 100);

        // Next second only adds 20 requests -> instantaneous RPS is 20, not 60.
        snap.requests = 120;
        history.push(&snap, 2.0);
        assert_eq!(history.latest_rps(), 20);
    }

    #[test]
    fn service_time_sparkline_label_and_elapsed_freeze() {
        let mut view = DashboardView::new(0, 60, 0, 100, "rps".to_string());
        assert_eq!(view.effective_elapsed(), Duration::ZERO, "IDLE stays at 0");
        view.status = "RUNNING".to_string();
        view.freeze_elapsed();
        view.status = "FINISHED".to_string();
        let frozen = view.effective_elapsed();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(view.effective_elapsed(), frozen);

        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                view.render(frame, area, &theme);
            })
            .expect("draw");
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(
            text.contains("Service Time (P99 ms)"),
            "chart must be labeled Service Time: {text}"
        );
        assert!(
            !text.contains("Latency (P99 ms)"),
            "must never mislabel as Latency: {text}"
        );
    }
}
