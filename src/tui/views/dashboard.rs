use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Gauge, Padding, Paragraph, Sparkline};

use super::helpers::{
    horizontal_chunks, render_kpi_card, render_metric_card, render_surface_panel,
    status_badge_text, vertical_chunks,
};
use crate::core::config::{Config, Mode};
use crate::core::snapshot::StatsSnapshot;
use crate::tui::theme::Theme;
use std::time::{Duration, Instant};

/// Phase labels for the ramp profile.
fn phase_label(elapsed: Duration, ramp_up: u64, steady: u64, ramp_down: u64) -> &'static str {
    let secs = elapsed.as_secs_f64();
    if secs < ramp_up as f64 {
        "Ramp Up"
    } else if secs < ramp_up.saturating_add(steady) as f64 {
        "Steady"
    } else if secs < ramp_up.saturating_add(steady).saturating_add(ramp_down) as f64 {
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
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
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

fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn http_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved",
        302 => "Found",
        304 => "Not Mod",
        400 => "Bad Req",
        401 => "Unauth",
        403 => "Forbid",
        404 => "Not Found",
        429 => "Too Many",
        500 => "ServerErr",
        502 => "Bad Gw",
        503 => "Unavail",
        504 => "Timeout",
        _ => "",
    }
}

/// Service-time and instantaneous RPS history for sparklines.
#[derive(Debug, Clone)]
pub struct LatencyHistory {
    pub p50: Vec<u64>,
    pub p90: Vec<u64>,
    /// P99 in whole milliseconds (kept for export/tests).
    pub p99: Vec<u64>,
    /// P99 in microseconds: sub-ms endpoints stay visible on the sparkline
    /// instead of truncating to a flat zero.
    pub p99_us: Vec<u64>,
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
            p99_us: Vec::with_capacity(max_len),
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
        self.p99_us
            .push((snap.p99_service_ms * 1000.0).round() as u64);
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
        while self.p99_us.len() > self.max_len {
            self.p99_us.remove(0);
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
    pub target_url: String,
    pub max_concurrency: u32,
    pub latency_history: LatencyHistory,
    pub width: u16,
    pub height: u16,
    /// Wheel scroll offset for the response-codes/errors panel (TU-18).
    pub scroll_offset: usize,
    /// Frozen elapsed time captured when the run transitions to FINISHED/FAILED.
    pub frozen_elapsed: Option<Duration>,
    /// Last computed max scroll offset for clamping ScrollDown.
    max_scroll: usize,
    /// Clickable `[Export]` chip rect recorded during render.
    pub export_rect: Rect,
}

impl DashboardView {
    pub fn new(ramp_up: u64, steady: u64, ramp_down: u64, target_rps: u32, mode: String) -> Self {
        Self {
            stats: StatsSnapshot::default(),
            start_time: Instant::now(),
            last_sample_time: Instant::now(),
            duration: Duration::from_secs(ramp_up.saturating_add(steady).saturating_add(ramp_down)),
            ramp_up,
            steady,
            ramp_down,
            target_value: target_rps as f64,
            mode,
            status: "IDLE".to_string(),
            target_url: String::new(),
            max_concurrency: 0,
            latency_history: LatencyHistory::new(60),
            width: 80,
            height: 24,
            scroll_offset: 0,
            frozen_elapsed: None,
            max_scroll: 0,
            export_rect: Rect::default(),
        }
    }

    /// True once the dashboard holds recorded run data eligible for export.
    pub fn has_exportable_data(&self) -> bool {
        self.stats.requests > 0
    }

    /// True when a left-click hit the `[Export]` chip and it is enabled.
    pub fn export_hit(&self, col: u16, row: u16) -> bool {
        self.has_exportable_data()
            && self.export_rect.width > 0
            && col >= self.export_rect.x
            && col < self.export_rect.x.saturating_add(self.export_rect.width)
            && row >= self.export_rect.y
            && row < self.export_rect.y.saturating_add(self.export_rect.height)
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
        self.target_url = cfg.url.clone();
        self.max_concurrency = cfg.max_concurrency;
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
        // Sample at most every 100 ms: a 60-slot ring then spans 6 s, dense
        // enough that a sparkline is readable a few seconds into a run.
        if self.latency_history.p99.is_empty() || last_sample >= 0.1 {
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
        self.export_rect = Rect::default();
        if area.width < 60 || area.height < 16 {
            let inner = render_surface_panel(
                frame,
                area,
                Span::styled(" Dashboard ", theme.title_style().bg(theme.bg)),
                Alignment::Left,
                Style::default().fg(theme.border),
                Padding::horizontal(1),
                theme,
            );
            frame.render_widget(
                Paragraph::new("Terminal too small — resize to at least 60x16")
                    .style(Style::default().fg(theme.text).bg(theme.surface)),
                inner,
            );
            return;
        }

        let frame_area = frame.area();
        let spacious = frame_area.width >= 120 && frame_area.height >= 34;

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

        let card_h = if area.height >= 26 { 4 } else { 3 };
        let show_invalid_strip = !s.measurement_valid;
        // Spacious frames get one extra row so 200/429/500 all fit.
        let bottom_h = if area.height >= 28 { 5 } else { 4 };
        let mut constraints = vec![
            Constraint::Length(1),        // Context strip
            Constraint::Length(card_h),   // KPI Row 1
            Constraint::Length(card_h),   // KPI Row 2
            Constraint::Min(5),           // Charts
            Constraint::Length(bottom_h), // Progress + Response Codes
        ];
        if show_invalid_strip {
            constraints.push(Constraint::Length(1));
        }
        let chunks = vertical_chunks(area, constraints);

        // ── Context strip ──
        let export_label = "[Export]";
        let export_w = export_label.chars().count() as u16;
        let strip_split = horizontal_chunks(
            chunks[0],
            vec![Constraint::Min(1), Constraint::Length(export_w)],
        );
        let (badge_text, badge_style) = status_badge_text(&self.status, theme);
        let mut strip_spans = vec![
            Span::styled(badge_text, badge_style),
            Span::styled(format!(" ({phase})"), theme.subtle_style()),
            Span::raw(" | "),
            Span::raw(format!(
                "Elapsed {} / {}",
                format_duration(elapsed),
                format_duration(self.duration)
            )),
            Span::raw(" | "),
            Span::raw(format!(
                "Target {:.0} {}",
                self.target_value,
                if self.mode == "rps" { "RPS" } else { "VUs" }
            )),
        ];
        if self.max_concurrency > 0 {
            strip_spans.push(Span::raw(format!(" | {} max conc", self.max_concurrency)));
        }
        if !self.target_url.is_empty() {
            strip_spans.push(Span::styled(
                format!(" | {}", self.target_url),
                theme.subtle_style(),
            ));
        }
        frame.render_widget(
            Paragraph::new(Line::from(strip_spans))
                .style(Style::default().bg(theme.surface).fg(theme.text)),
            strip_split[0],
        );
        let export_style = if self.has_exportable_data() {
            Style::default()
                .fg(theme.secondary)
                .bg(theme.highlight)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.subtle).bg(theme.surface)
        };
        frame.render_widget(
            Paragraph::new(Span::styled(export_label, export_style))
                .style(Style::default().bg(theme.surface)),
            strip_split[1],
        );
        self.export_rect = strip_split[1];

        // ── KPI Row 1 ──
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
        render_metric_card(frame, row1[0], "Requests", &format_count(s.requests), theme);
        render_kpi_card(
            frame,
            row1[1],
            "Live RPS",
            &format!("{live_rps:.1}"),
            Style::default()
                .fg(theme.secondary)
                .bg(theme.surface)
                .add_modifier(Modifier::BOLD),
            theme,
        );
        render_metric_card(frame, row1[2], "Inflight", &s.inflight.to_string(), theme);
        let success_rate = if s.requests > 0 {
            format!("{:.1}%", s.success as f64 / s.requests as f64 * 100.0)
        } else {
            "-".to_string()
        };
        let sr_color = if s.requests == 0 || s.success as f64 / (s.requests.max(1)) as f64 >= 0.95 {
            theme.success
        } else {
            theme.warning
        };
        render_kpi_card(
            frame,
            row1[3],
            "Success",
            &success_rate,
            Style::default()
                .fg(sr_color)
                .bg(theme.surface)
                .add_modifier(Modifier::BOLD),
            theme,
        );
        let err_color = if s.fail > 0 { theme.error } else { theme.text };
        render_kpi_card(
            frame,
            row1[4],
            "Errors",
            &format_count(s.fail),
            Style::default()
                .fg(err_color)
                .bg(theme.surface)
                .add_modifier(Modifier::BOLD),
            theme,
        );

        // ── KPI Row 2 (Service Time) ──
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
        render_service_card(frame, row2[0], "P50 (svc)", s.p50_service_ms, theme);
        render_service_card(frame, row2[1], "P90 (svc)", s.p90_service_ms, theme);
        render_service_card(frame, row2[2], "P95 (svc)", s.p95_service_ms, theme);
        render_service_card(frame, row2[3], "P99 (svc)", s.p99_service_ms, theme);
        render_service_card(frame, row2[4], "Max (svc)", s.max_service_ms, theme);

        // ── Charts row ──
        let chart_chunks = horizontal_chunks(
            chunks[3],
            vec![Constraint::Percentage(50), Constraint::Percentage(50)],
        );
        let is_idle_empty = self.status == "IDLE" && self.latency_history.p99.is_empty();
        let chart_pad = if spacious {
            Padding::new(2, 2, 1, 1)
        } else {
            Padding::horizontal(1)
        };
        render_service_sparkline(
            frame,
            chart_chunks[0],
            &self.latency_history,
            s,
            is_idle_empty,
            chart_pad,
            theme,
        );
        render_rps_sparkline(
            frame,
            chart_chunks[1],
            self,
            live_rps,
            is_idle_empty,
            chart_pad,
            theme,
        );

        // ── Bottom row: progress gauge + status codes & errors ──
        let bottom_chunks = horizontal_chunks(
            chunks[4],
            vec![Constraint::Percentage(36), Constraint::Percentage(64)],
        );
        render_progress_gauge(frame, bottom_chunks[0], pct, elapsed, phase, self, theme);
        self.max_scroll =
            render_status_codes(frame, bottom_chunks[1], s, theme, self.scroll_offset);
        // The wheel can queue more offsets than the panel has content (D7).
        // Rendering already clamps the effective offset; clamp the stored
        // state too so it never outlives a resize or a new run.
        self.scroll_offset = self.scroll_offset.min(self.max_scroll);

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

fn format_ms(ms: f64) -> String {
    if ms < 10.0 && ms > 0.0 {
        format!("{ms:.1}ms")
    } else {
        format!("{:.0}ms", ms.round())
    }
}

/// Service-time axis label: microseconds under 1 ms, milliseconds above.
fn format_us_axis(value_us: u64, max_us: u64) -> String {
    if max_us < 1000 {
        format!("{value_us}µs")
    } else if value_us == 0 {
        "0ms".to_string()
    } else if max_us < 10_000 {
        format!("{:.1}ms", value_us as f64 / 1000.0)
    } else {
        format!("{:.0}ms", (value_us as f64 / 1000.0).round())
    }
}

fn render_service_card(frame: &mut Frame<'_>, area: Rect, title: &str, ms: f64, theme: &Theme) {
    let color = if ms < 100.0 {
        theme.success
    } else if ms < 500.0 {
        theme.warning
    } else {
        theme.error
    };
    let value_style = Style::default()
        .fg(color)
        .bg(theme.surface)
        .add_modifier(Modifier::BOLD);
    render_kpi_card(frame, area, title, &format_ms(ms), value_style, theme);
}

fn render_service_sparkline(
    frame: &mut Frame<'_>,
    area: Rect,
    history: &LatencyHistory,
    s: &StatsSnapshot,
    is_idle_empty: bool,
    padding: Padding,
    theme: &Theme,
) {
    let surface_style = Style::default().bg(theme.surface).fg(theme.text);
    let inner = render_surface_panel(
        frame,
        area,
        Span::styled(" Service Time (P99 ms) ", theme.title_style().bg(theme.bg)),
        Alignment::Left,
        Style::default().fg(theme.border),
        padding,
        theme,
    );
    if inner.height == 0 || inner.width < 10 {
        return;
    }

    let rows = vertical_chunks(inner, vec![Constraint::Min(1), Constraint::Length(1)]);
    // Auto-scale to the observed microsecond max. An all-zero history keeps a
    // 1 ms floor so the axis stays meaningful; any real sample scales to it.
    let observed_max = history.p99_us.iter().copied().max().unwrap_or(0);
    let max_us = if observed_max == 0 {
        1000
    } else {
        observed_max.max(10)
    };

    if is_idle_empty {
        let pad = rows[0].height / 2;
        let lines: Vec<Line> = (0..pad)
            .map(|_| Line::from(""))
            .chain(std::iter::once(Line::from(Span::styled(
                "Waiting for load run... press Ctrl+R to start",
                theme.subtle_style(),
            ))))
            .collect();
        frame.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .style(surface_style),
            rows[0],
        );
    } else {
        let plot_cols = horizontal_chunks(rows[0], vec![Constraint::Length(7), Constraint::Min(4)]);
        let y_h = plot_cols[0].height as usize;
        let mut y_lines = Vec::with_capacity(y_h);
        for i in 0..y_h {
            let label = if i == 0 {
                format_us_axis(max_us, max_us)
            } else if i + 1 == y_h {
                format_us_axis(0, max_us)
            } else if i == y_h / 2 {
                format_us_axis(max_us / 2, max_us)
            } else {
                String::new()
            };
            y_lines.push(Line::from(Span::styled(
                format!("{label:>7}"),
                theme.subtle_style(),
            )));
        }
        frame.render_widget(Paragraph::new(y_lines).style(surface_style), plot_cols[0]);

        let spark = Sparkline::default()
            .data(&history.p99_us)
            .max(max_us)
            .style(Style::default().fg(theme.primary).bg(theme.surface))
            .bar_set(ratatui::symbols::bar::NINE_LEVELS);
        frame.render_widget(spark, plot_cols[1]);
    }

    let footer = format!(
        "cur {} | mean {} | q-wait {:.1}ms",
        format_ms(s.p99_service_ms),
        format_ms(s.mean_service_ms),
        s.avg_queue_wait_ms
    );
    frame.render_widget(
        Paragraph::new(Span::styled(footer, theme.subtle_style())).style(surface_style),
        rows[1],
    );
}

fn render_rps_sparkline(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &DashboardView,
    live_rps: f64,
    is_idle_empty: bool,
    padding: Padding,
    theme: &Theme,
) {
    let history = &view.latency_history;
    let target = view.target_value as u64;
    let bytes = view.stats.bytes;
    let surface_style = Style::default().bg(theme.surface).fg(theme.text);
    let inner = render_surface_panel(
        frame,
        area,
        Span::styled(" Throughput (live RPS) ", theme.title_style().bg(theme.bg)),
        Alignment::Left,
        Style::default().fg(theme.border),
        padding,
        theme,
    );
    if inner.height == 0 || inner.width < 10 {
        return;
    }

    let rows = vertical_chunks(inner, vec![Constraint::Min(1), Constraint::Length(1)]);
    let max_rps = history
        .rps
        .iter()
        .copied()
        .max()
        .filter(|&v| v > 0)
        .unwrap_or(target.max(1));

    if is_idle_empty {
        let pad = rows[0].height / 2;
        let lines: Vec<Line> = (0..pad)
            .map(|_| Line::from(""))
            .chain(std::iter::once(Line::from(Span::styled(
                "No samples yet",
                theme.subtle_style(),
            ))))
            .collect();
        frame.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .style(surface_style),
            rows[0],
        );
    } else {
        let plot_cols = horizontal_chunks(rows[0], vec![Constraint::Length(7), Constraint::Min(4)]);
        let y_h = plot_cols[0].height as usize;
        let mut y_lines = Vec::with_capacity(y_h);
        for i in 0..y_h {
            let label = if i == 0 {
                format!("{max_rps:>6}")
            } else if i + 1 == y_h {
                "     0".to_string()
            } else if i == y_h / 2 {
                format!("{:>6}", max_rps / 2)
            } else {
                String::new()
            };
            y_lines.push(Line::from(Span::styled(label, theme.subtle_style())));
        }
        frame.render_widget(Paragraph::new(y_lines).style(surface_style), plot_cols[0]);

        let spark = Sparkline::default()
            .data(&history.rps)
            .max(max_rps)
            .style(Style::default().fg(theme.sparkline).bg(theme.surface))
            .bar_set(ratatui::symbols::bar::NINE_LEVELS);
        frame.render_widget(spark, plot_cols[1]);
    }

    let footer = format!(
        "target {target} | live {live_rps:.1} | {}",
        format_bytes(bytes)
    );
    frame.render_widget(
        Paragraph::new(Span::styled(footer, theme.subtle_style())).style(surface_style),
        rows[1],
    );
}

fn render_progress_gauge(
    frame: &mut Frame<'_>,
    area: Rect,
    pct: f64,
    elapsed: Duration,
    phase: &str,
    view: &DashboardView,
    theme: &Theme,
) {
    let total = &view.duration;
    let dropped_results = view.stats.dropped_results;
    let title = if dropped_results > 0 {
        format!(" Progress (ring drop {dropped_results}) ")
    } else {
        " Progress ".to_string()
    };
    let surface_style = Style::default().bg(theme.surface).fg(theme.text);
    let inner = render_surface_panel(
        frame,
        area,
        Span::styled(title, theme.title_style().bg(theme.bg)),
        Alignment::Left,
        Style::default().fg(theme.border),
        Padding::horizontal(1),
        theme,
    );
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let gauge = Gauge::default()
        .style(surface_style)
        .gauge_style(Style::default().fg(theme.progress_bar).bg(theme.highlight))
        .percent(pct as u16)
        .label(format!(
            "{:.0}% {} / {} ({phase})",
            pct,
            format_duration(elapsed),
            format_duration(*total),
        ));

    frame.render_widget(gauge, inner);
}

fn render_status_codes(
    frame: &mut Frame<'_>,
    area: Rect,
    s: &StatsSnapshot,
    theme: &Theme,
    scroll_offset: usize,
) -> usize {
    let surface_style = Style::default().bg(theme.surface).fg(theme.text);
    let inner = render_surface_panel(
        frame,
        area,
        Span::styled(
            " Response Codes / Errors ",
            theme.title_style().bg(theme.bg),
        ),
        Alignment::Left,
        Style::default().fg(theme.border),
        Padding::horizontal(1),
        theme,
    );
    let total = s.requests.max(1);
    let mut lines = vec![];
    let mut codes: Vec<_> = s.status_codes.iter().collect();
    codes.sort_by_key(|(code, _)| **code);

    let prefix_width: usize = 28; // "200 OK      8,126 ( 99.8%) "
    let max_bar = (inner.width as usize).saturating_sub(prefix_width);

    for (code, count) in &codes {
        let pct = (**count as f64) / (total as f64) * 100.0;
        let bar_len = ((pct / 100.0) * max_bar as f64).round() as usize;
        let bar = "█".repeat(bar_len.min(max_bar));
        let reason = http_reason(**code);
        let code_style = if **code >= 200 && **code < 300 {
            Style::default().fg(theme.success)
        } else if **code >= 400 {
            Style::default().fg(theme.error)
        } else {
            Style::default().fg(theme.warning)
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{:>3} {reason:<7}", code), code_style),
            Span::styled(
                format!("{:>6} ({:>5.1}%) ", format_count(**count), pct),
                Style::default().fg(theme.text),
            ),
            Span::styled(bar, Style::default().fg(theme.secondary)),
        ]));
    }

    let mut errs: Vec<_> = s.error_counts.iter().collect();
    errs.sort_by(|a, b| b.1.cmp(a.1));
    for (msg, count) in errs {
        let max_msg = (inner.width as usize).saturating_sub(12).max(8);
        let truncated: String = msg.chars().take(max_msg).collect();
        lines.push(Line::from(vec![
            Span::styled("ERR ", theme.error_style()),
            Span::styled(
                format!("{:>5} ", format_count(*count)),
                Style::default().fg(theme.text),
            ),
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
    frame.render_widget(Paragraph::new(visible_lines).style(surface_style), inner);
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

    #[test]
    fn sub_ms_p99_survives_in_microseconds_on_the_sparkline() {
        let mut history = LatencyHistory::new(10);
        let snap = StatsSnapshot {
            p99_service_ms: 0.6,
            ..StatsSnapshot::default()
        };
        history.push(&snap, 1.0);
        assert_eq!(history.p99, vec![0], "the ms ring keeps legacy truncation");
        assert_eq!(history.p99_us, vec![600], "sub-ms p99 stays visible in µs");

        let mut view = DashboardView::new(0, 60, 0, 100, "rps".to_string());
        view.latency_history = history;
        view.status = "RUNNING".to_string();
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
            text.contains("600µs"),
            "axis must label sub-ms maxima in µs: {text}"
        );
    }

    #[test]
    fn three_common_status_codes_fit_at_120x34() {
        let mut view = DashboardView::new(0, 60, 0, 100, "rps".to_string());
        view.stats.requests = 110;
        view.stats.status_codes.insert(200, 100);
        view.stats.status_codes.insert(429, 8);
        view.stats.status_codes.insert(500, 2);
        let theme = Theme::rustress();
        let backend = ratatui::backend::TestBackend::new(120, 34);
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
        for row in ["200 OK", "429 Too Many", "500 ServerErr"] {
            assert!(
                text.contains(row),
                "{row} is clipped at 120x34 (bottom row too short): {text}"
            );
        }
    }
}
