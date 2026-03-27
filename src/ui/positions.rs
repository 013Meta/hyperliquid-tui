//! Open positions panel.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

pub fn render(frame: &mut Frame, area: &Rect, state: &AppState) {
    let mut lines = Vec::new();

    // Header
    lines.push(Line::from(vec![
        Span::styled(
            format!(
                " {:>6}  {:>5}  {:>12}  {:>10}  {:>10}  {:>10}  {:>8}  {:>10}",
                "COIN", "SIDE", "SIZE", "ENTRY", "MARK", "uPnL", "ROE%", "TRAIL"
            ),
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    if state.positions.is_empty() {
        lines.push(Line::from(Span::styled(
            " No open positions",
            Style::default().fg(Color::DarkGray),
        )));
    }

    for (i, pos) in state.positions.iter().enumerate() {
        let is_selected = i == state.selected_position;
        let side = if pos.szi.starts_with('-') {
            "SHORT"
        } else {
            "LONG"
        };
        let side_color = if side == "LONG" {
            Color::Green
        } else {
            Color::Red
        };

        let upnl: f64 = pos.unrealized_pnl.parse().unwrap_or(0.0);
        let pnl_color = if upnl >= 0.0 {
            Color::Green
        } else {
            Color::Red
        };
        let roe: f64 = pos.return_on_equity.parse().unwrap_or(0.0);

        // Trail indicator
        let trail_str = if let Some(trail) = state.manual_trails.get(&pos.coin) {
            format!("{:.2}", trail.stop.trail_level)
        } else {
            "---".to_string()
        };
        let trail_color = if state.manual_trails.get(&pos.coin).is_some() {
            Color::Yellow
        } else {
            Color::DarkGray
        };

        let indicator = if is_selected { ">" } else { " " };
        let bg = if is_selected {
            Style::default().bg(Color::Rgb(40, 40, 50))
        } else {
            Style::default()
        };

        lines.push(Line::from(vec![
            Span::styled(
                format!("{indicator}{:>6}", pos.coin),
                bg.fg(if is_selected { Color::Cyan } else { Color::White }),
            ),
            Span::styled(format!("  {:>5}", side), bg.fg(side_color)),
            Span::styled(format!("  {:>12}", pos.szi), bg.fg(Color::White)),
            Span::styled(
                format!("  {:>10}", pos.entry_px.as_deref().unwrap_or("---")),
                bg.fg(Color::DarkGray),
            ),
            Span::styled(
                format!("  {:>10}", pos.mark_px.as_deref().unwrap_or("---")),
                bg.fg(Color::White),
            ),
            Span::styled(format!("  {:>+10.2}", upnl), bg.fg(pnl_color)),
            Span::styled(format!("  {:>+7.1}%", roe * 100.0), bg.fg(pnl_color)),
            Span::styled(format!("  {:>10}", trail_str), bg.fg(trail_color)),
        ]));
    }

    let block = Block::default()
        .title(format!(" Positions ({}) ", state.positions.len()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}
