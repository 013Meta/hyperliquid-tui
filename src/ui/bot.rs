//! Bot page rendering — scanner, positions, circuit breaker, event log.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Row, Table};
use ratatui::Frame;

use crate::app::AppState;
use crate::bot::types::*;

/// Regions for the bot layout.
pub struct BotRegions {
    pub header: Rect,
    pub scanner: Rect,
    pub positions: Rect,
    pub circuit_breaker: Rect,
    pub event_log: Rect,
    pub command: Rect,
}

pub fn compute_bot_regions(area: Rect) -> BotRegions {
    use ratatui::layout::{Constraint, Direction, Layout};

    // Vertical: header | main | bottom | command
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(6),    // header bar (status + settings + profile)
            Constraint::Min(8),      // main area (scanner + positions)
            Constraint::Length(10),   // bottom area (circuit breaker + event log)
            Constraint::Length(4),    // command hints (hotkeys + commands)
        ])
        .split(area);

    // Main area: scanner (left) + positions (right)
    let main_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(70),
            Constraint::Percentage(30),
        ])
        .split(vertical[1]);

    // Bottom area: circuit breaker (left) + event log (right)
    let bottom_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(22),
            Constraint::Min(30),
        ])
        .split(vertical[2]);

    BotRegions {
        header: vertical[0],
        scanner: main_split[0],
        positions: main_split[1],
        circuit_breaker: bottom_split[0],
        event_log: bottom_split[1],
        command: vertical[3],
    }
}

/// Render the full bot layout.
pub fn render(frame: &mut Frame, state: &AppState) {
    let regions = compute_bot_regions(frame.area());

    render_header(frame, &regions.header, state);
    render_scanner(frame, &regions.scanner, state);
    render_positions(frame, &regions.positions, state);
    render_circuit_breaker(frame, &regions.circuit_breaker, state);
    render_event_log(frame, &regions.event_log, state);
    render_command_hints(frame, &regions.command, state);
}

fn render_header(frame: &mut Frame, area: &Rect, state: &AppState) {
    let (status_str, mode_str, cycle) = if let Some(snap) = &state.bot_snapshot {
        (snap.status.as_str(), snap.mode.as_str(), snap.cycle)
    } else {
        ("STOPPED", "—", 0)
    };

    let status_color = match status_str {
        "RUNNING" => Color::Green,
        "PAUSED" => Color::Yellow,
        _ => Color::Red,
    };

    let title = Line::from(vec![
        Span::styled(" Momentum Bot", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::styled(" │ ", Style::default().fg(Color::DarkGray)),
        Span::styled(status_str, Style::default().fg(status_color).add_modifier(Modifier::BOLD)),
        Span::styled(" │ ", Style::default().fg(Color::DarkGray)),
        Span::styled(mode_str, Style::default().fg(Color::White)),
        Span::styled(" │ ", Style::default().fg(Color::DarkGray)),
        Span::styled(format!("Cycle {cycle}"), Style::default().fg(Color::DarkGray)),
    ]);

    let settings_line = if let Some(snap) = &state.bot_snapshot {
        let s = &snap.settings;
        let dim = Style::default().fg(Color::DarkGray);
        let val = Style::default().fg(Color::White);
        Line::from(vec![
            Span::styled(" ADX≥", dim), Span::styled(format!("{:.0}", s.min_adx), val),
            Span::styled("  STR≥", dim), Span::styled(format!("{:.2}", s.min_trend_strength), val),
            Span::styled("  VOL≥", dim), Span::styled(format!("{:.1}", s.min_vol_surge), val),
            Span::styled("  ATR×", dim), Span::styled(format!("{:.1}", s.atr_multiplier), val),
            Span::styled("  $", dim), Span::styled(&s.size_usd, val),
            Span::styled("  POS≤", dim), Span::styled(format!("{}", s.max_positions), val),
            Span::styled("  FLIP≤", dim), Span::styled(format!("{}", s.max_flips), val),
            Span::styled(format!("  {}s", s.loop_interval_sec), dim),
            Span::styled("  (:set to change)", Style::default().fg(Color::Rgb(80, 80, 80))),
        ])
    } else {
        Line::from(Span::styled(
            " :set <key> <value> to configure",
            Style::default().fg(Color::DarkGray),
        ))
    };

    // Profile summary line (if loaded)
    let profile_line = state.bot_snapshot.as_ref()
        .and_then(|s| s.profile_summary.as_ref())
        .map(|summary| {
            Line::from(Span::styled(
                format!(" {summary}"),
                Style::default().fg(Color::Cyan),
            ))
        });

    let mut lines = vec![title, settings_line];
    if let Some(pl) = profile_line {
        lines.push(pl);
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}

fn regime_color(regime: &str) -> Color {
    match regime {
        "Break" => Color::Magenta,
        "Trend-S" => Color::Green,
        "Trend-W" => Color::Rgb(0, 140, 0),
        "Choppy" => Color::Red,
        "Range" => Color::DarkGray,
        _ => Color::DarkGray,
    }
}

fn match_score_color(score: f64) -> Color {
    if score > 0.8 {
        Color::Green
    } else if score > 0.6 {
        Color::Yellow
    } else if score > 0.4 {
        Color::White
    } else {
        Color::DarkGray
    }
}

/// Color-code ADX values by trend strength.
fn adx_color(adx: f64) -> Color {
    if adx >= 40.0 {
        Color::Green       // Strong trend
    } else if adx >= 25.0 {
        Color::Rgb(0, 180, 0) // Trending
    } else if adx >= 20.0 {
        Color::Yellow      // Weak trend
    } else {
        Color::DarkGray    // No trend
    }
}

fn render_scanner(frame: &mut Frame, area: &Rect, state: &AppState) {
    let has_profile = state.bot_snapshot.as_ref().map_or(false, |s| s.profile_loaded);

    let block = Block::default()
        .title(" Scanner — Multi-TF ADX ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let mut header_cells = vec!["COIN", "DIR", "STR"];
    if has_profile { header_cells.push("MATCH"); }
    header_cells.extend(["15m", "1h", "4h", "1d", "VOL", "ATR%", "REGIME", "SIG"]);

    let header = Row::new(header_cells)
        .style(Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD));

    let rows: Vec<Row> = if let Some(snap) = &state.bot_snapshot {
        snap.scanner_rows
            .iter()
            .map(|row| {
                let regime_str = row.regime.as_deref().unwrap_or("--");
                let r_color = regime_color(regime_str);

                let sig = row.signal.as_deref().unwrap_or("--");
                let sig_color = match sig {
                    "LONG" => Color::Green,
                    "SHORT" => Color::Red,
                    _ => Color::DarkGray,
                };

                let dir_str = format!("{}", row.trend_dir);
                let dir_color = match row.trend_dir {
                    crate::bot::types::TrendDirection::Up => Color::Green,
                    crate::bot::types::TrendDirection::Down => Color::Red,
                    crate::bot::types::TrendDirection::None => Color::DarkGray,
                };

                let atr_str = row.atr_pct
                    .map(|v| format!("{:.2}", v * 100.0))
                    .unwrap_or_else(|| "--".into());

                let mut cells = vec![
                    ratatui::text::Text::styled(row.coin.clone(), Style::default().fg(Color::White)),
                    ratatui::text::Text::styled(dir_str, Style::default().fg(dir_color)),
                    ratatui::text::Text::styled(format!("{:.2}", row.strength), Style::default().fg(Color::White)),
                ];

                if has_profile {
                    let score = row.match_score.unwrap_or(0.0);
                    let score_style = Style::default().fg(match_score_color(score));
                    let score_style = if score > 0.8 {
                        score_style.add_modifier(Modifier::BOLD)
                    } else {
                        score_style
                    };
                    cells.push(ratatui::text::Text::styled(
                        format!("{:.0}%", score * 100.0),
                        score_style,
                    ));
                }

                cells.extend([
                    // Multi-TF ADX columns
                    ratatui::text::Text::styled(format!("{:.0}", row.adx_15m), Style::default().fg(adx_color(row.adx_15m))),
                    ratatui::text::Text::styled(format!("{:.0}", row.adx_1h), Style::default().fg(adx_color(row.adx_1h))),
                    ratatui::text::Text::styled(format!("{:.0}", row.adx_4h), Style::default().fg(adx_color(row.adx_4h))),
                    ratatui::text::Text::styled(format!("{:.0}", row.adx_1d), Style::default().fg(adx_color(row.adx_1d))),
                    ratatui::text::Text::styled(format!("{:.1}", row.vol_surge), Style::default().fg(Color::White)),
                    ratatui::text::Text::styled(atr_str, Style::default().fg(Color::White)),
                    ratatui::text::Text::styled(regime_str.to_string(), Style::default().fg(r_color)),
                    ratatui::text::Text::styled(sig.to_string(), Style::default().fg(sig_color)),
                ]);

                let r = Row::new(cells);

                // Highlight rows with a signal
                if row.signal.is_some() {
                    return r.style(Style::default().bg(Color::Rgb(30, 30, 60)));
                }

                r
            })
            .collect()
    } else {
        vec![Row::new(vec!["Waiting for scan..."])]
    };

    let mut widths = vec![
        ratatui::layout::Constraint::Length(12), // COIN
        ratatui::layout::Constraint::Length(5),  // DIR
        ratatui::layout::Constraint::Length(5),  // STR
    ];
    if has_profile {
        widths.push(ratatui::layout::Constraint::Length(5)); // MATCH
    }
    widths.extend([
        ratatui::layout::Constraint::Length(4),  // 15m ADX
        ratatui::layout::Constraint::Length(4),  // 1h ADX
        ratatui::layout::Constraint::Length(4),  // 4h ADX
        ratatui::layout::Constraint::Length(4),  // 1d ADX
        ratatui::layout::Constraint::Length(5),  // VOL
        ratatui::layout::Constraint::Length(5),  // ATR%
        ratatui::layout::Constraint::Length(8),  // REGIME
        ratatui::layout::Constraint::Length(6),  // SIG
    ]);

    let table = Table::new(rows, widths)
        .header(header)
        .block(block);

    frame.render_widget(table, *area);
}

fn render_positions(frame: &mut Frame, area: &Rect, state: &AppState) {
    let block = Block::default()
        .title(" Bot Positions ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let header = Row::new(vec!["COIN", "DIR", "ENTRY", "TRAIL", "PnL%", "TIME"])
        .style(Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD));

    let rows: Vec<Row> = if let Some(snap) = &state.bot_snapshot {
        snap.position_rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let is_selected = i == state.bot_selected_position;
                let pnl_color = if row.pnl_pct >= 0.0 { Color::Green } else { Color::Red };
                let hold_mins = (row.hold_time_secs / 60.0) as u32;
                let dir_color = if row.direction == "LONG" { Color::Green } else { Color::Red };
                let indicator = if is_selected { ">" } else { " " };
                let coin_style = if is_selected {
                    Style::default().fg(Color::Cyan)
                } else {
                    Style::default().fg(Color::White)
                };
                let bg = if is_selected {
                    Style::default().bg(Color::Rgb(40, 40, 50))
                } else {
                    Style::default()
                };

                Row::new(vec![
                    ratatui::text::Text::styled(format!("{indicator}{}", row.coin), coin_style),
                    ratatui::text::Text::styled(row.direction.clone(), Style::default().fg(dir_color)),
                    ratatui::text::Text::styled(format!("{:.2}", row.entry_price), Style::default().fg(Color::White)),
                    ratatui::text::Text::styled(format!("{:.2}", row.trail_level), Style::default().fg(Color::Yellow)),
                    ratatui::text::Text::styled(format!("{:+.1}%", row.pnl_pct * 100.0), Style::default().fg(pnl_color)),
                    ratatui::text::Text::styled(format!("{hold_mins}m"), Style::default().fg(Color::DarkGray)),
                ]).style(bg)
            })
            .collect()
    } else {
        vec![]
    };

    if rows.is_empty() && state.bot_snapshot.as_ref().map_or(true, |s| s.position_rows.is_empty()) {
        let empty = Paragraph::new(Line::from(Span::styled(
            " No active positions",
            Style::default().fg(Color::DarkGray),
        )))
        .block(block);
        frame.render_widget(empty, *area);
        return;
    }

    let widths = [
        ratatui::layout::Constraint::Length(7),
        ratatui::layout::Constraint::Length(6),
        ratatui::layout::Constraint::Length(10),
        ratatui::layout::Constraint::Length(10),
        ratatui::layout::Constraint::Length(7),
        ratatui::layout::Constraint::Length(5),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(block);

    frame.render_widget(table, *area);
}

fn render_circuit_breaker(frame: &mut Frame, area: &Rect, state: &AppState) {
    let block = Block::default()
        .title(" Circuit Breaker ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let (bankroll, daily_pnl, trades, losses, dd, tripped, liq_tier, liq_size_mult, recent_liqs) =
        if let Some(snap) = &state.bot_snapshot {
            (
                snap.bankroll.as_str(),
                snap.daily_pnl.as_str(),
                snap.daily_trades.as_str(),
                snap.consecutive_losses,
                snap.drawdown_pct.as_str(),
                snap.cb_tripped,
                snap.liq_tier.as_str(),
                snap.liq_size_mult.as_str(),
                snap.recent_liquidations,
            )
        } else {
            ("---", "---", "---", 0, "---", false, "None", "100%", 0)
        };

    let pnl_color = if daily_pnl.starts_with('+') || daily_pnl.starts_with('0') {
        Color::Green
    } else {
        Color::Red
    };

    let tripped_indicator = if tripped {
        Span::styled(" TRIPPED", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD))
    } else {
        Span::raw("")
    };

    let lines = vec![
        Line::from(vec![
            Span::styled(" Bankroll ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("${bankroll}"), Style::default().fg(Color::White)),
        ]),
        Line::from(vec![
            Span::styled(" Daily    ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("${daily_pnl}"), Style::default().fg(pnl_color)),
        ]),
        Line::from(vec![
            Span::styled(" Trades   ", Style::default().fg(Color::DarkGray)),
            Span::styled(trades.to_string(), Style::default().fg(Color::White)),
        ]),
        Line::from(vec![
            Span::styled(" Losses   ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("{losses}"), Style::default().fg(if losses > 0 { Color::Red } else { Color::White })),
        ]),
        Line::from(vec![
            Span::styled(" DD       ", Style::default().fg(Color::DarkGray)),
            Span::styled(dd.to_string(), Style::default().fg(Color::White)),
            tripped_indicator,
        ]),
        Line::from(vec![
            Span::styled(" Liq      ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                if recent_liqs > 0 {
                    format!("{liq_tier} size={liq_size_mult}")
                } else {
                    "—".to_string()
                },
                Style::default().fg(if recent_liqs > 0 { Color::Red } else { Color::DarkGray }),
            ),
        ]),
    ];

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}

fn render_event_log(frame: &mut Frame, area: &Rect, state: &AppState) {
    let block = Block::default()
        .title(" Event Log ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let inner = block.inner(*area);
    let visible_lines = inner.height as usize;

    let log_len = state.bot_log.len();
    let scroll = state.bot_log_scroll.min(log_len.saturating_sub(visible_lines));

    let start = if log_len > visible_lines + scroll {
        log_len - visible_lines - scroll
    } else {
        0
    };
    let end = (start + visible_lines).min(log_len);

    let lines: Vec<Line> = state.bot_log[start..end]
        .iter()
        .map(|entry| {
            let level_color = match entry.level {
                LogLevel::Info => Color::DarkGray,
                LogLevel::Signal => Color::Yellow,
                LogLevel::Entry => Color::Green,
                LogLevel::Exit => Color::Cyan,
                LogLevel::Warning => Color::Yellow,
                LogLevel::Error => Color::Red,
            };

            Line::from(vec![
                Span::styled(
                    format!("{} ", entry.timestamp),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    format!("{:<6} ", entry.level),
                    Style::default().fg(level_color),
                ),
                Span::styled(&entry.message, Style::default().fg(Color::White)),
            ])
        })
        .collect();

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}

fn render_command_hints(frame: &mut Frame, area: &Rect, state: &AppState) {
    let key = Style::default().fg(Color::Cyan);
    let dim = Style::default().fg(Color::DarkGray);

    // Check for pending signals in semi mode
    let has_pending = state
        .bot_snapshot
        .as_ref()
        .map_or(false, |s| !s.pending_signals.is_empty());

    let is_running = state
        .bot_snapshot
        .as_ref()
        .map_or(false, |s| s.status == "RUNNING");
    let is_paused = state
        .bot_snapshot
        .as_ref()
        .map_or(false, |s| s.status == "PAUSED");

    // Line 1: hotkeys
    let mut hotkey_spans = vec![
        Span::styled(" S", key), Span::styled(" start  ", dim),
        Span::styled("x", key), Span::styled(" stop  ", dim),
    ];

    if is_running {
        hotkey_spans.extend([Span::styled("P", key), Span::styled(" pause  ", dim)]);
    } else if is_paused {
        hotkey_spans.extend([Span::styled("P", key), Span::styled(" resume  ", dim)]);
    }

    hotkey_spans.extend([Span::styled("Esc", key), Span::styled(" back", dim)]);

    if has_pending {
        hotkey_spans.extend([
            Span::styled("  │ ", dim),
            Span::styled(
                "SIGNAL PENDING — Enter confirm  n reject",
                Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            ),
        ]);
    }

    // Line 2: commands
    let cmd_spans = vec![
        Span::styled(" :analyze", key), Span::styled(" [days] [coin]  ", dim),
        Span::styled(":scan", key), Span::styled(" all|top N|coins  ", dim),
        Span::styled(":profile", key), Span::styled("  ", dim),
        Span::styled(":regime", key), Span::styled(" <coin>  ", dim),
        Span::styled(":set", key), Span::styled(" <key> <val>", dim),
    ];

    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(vec![
        Line::from(hotkey_spans),
        Line::from(cmd_spans),
    ]).block(block);
    frame.render_widget(paragraph, *area);
}
