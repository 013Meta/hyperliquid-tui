//! Account summary / P&L panel.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

pub fn render(frame: &mut Frame, area: &Rect, state: &AppState) {
    let mut lines = Vec::new();

    let account_value = &state.account_value;
    let margin_used = &state.margin_used;
    let total_ntl = &state.total_ntl_pos;

    lines.push(Line::from(vec![
        Span::styled(" Account Value  ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("${account_value}"),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    lines.push(Line::from(vec![
        Span::styled(" Margin Used    ", Style::default().fg(Color::DarkGray)),
        Span::styled(format!("${margin_used}"), Style::default().fg(Color::Yellow)),
    ]));

    lines.push(Line::from(vec![
        Span::styled(" Notional Pos   ", Style::default().fg(Color::DarkGray)),
        Span::styled(format!("${total_ntl}"), Style::default().fg(Color::White)),
    ]));

    // Total unrealized PnL across all positions
    let total_upnl: f64 = state
        .positions
        .iter()
        .filter_map(|p| p.unrealized_pnl.parse::<f64>().ok())
        .sum();

    let pnl_color = if total_upnl >= 0.0 {
        Color::Green
    } else {
        Color::Red
    };

    lines.push(Line::from(vec![
        Span::styled(" Unrealized PnL ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("${total_upnl:+.2}"),
            Style::default().fg(pnl_color).add_modifier(Modifier::BOLD),
        ),
    ]));

    lines.push(Line::from(Span::raw("")));
    lines.push(Line::from(Span::styled(
        " ─── Quick Keys ───",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled(" b", Style::default().fg(Color::Cyan)),
        Span::styled(" buy  ", Style::default().fg(Color::DarkGray)),
        Span::styled("s", Style::default().fg(Color::Cyan)),
        Span::styled(" sell  ", Style::default().fg(Color::DarkGray)),
        Span::styled(":", Style::default().fg(Color::Cyan)),
        Span::styled(" cmd", Style::default().fg(Color::DarkGray)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(" x", Style::default().fg(Color::Cyan)),
        Span::styled(" cancel  ", Style::default().fg(Color::DarkGray)),
        Span::styled("/", Style::default().fg(Color::Cyan)),
        Span::styled(" search  ", Style::default().fg(Color::DarkGray)),
        Span::styled("@", Style::default().fg(Color::Cyan)),
        Span::styled(" agent", Style::default().fg(Color::DarkGray)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(" q", Style::default().fg(Color::Cyan)),
        Span::styled(" quit  ", Style::default().fg(Color::DarkGray)),
        Span::styled("?", Style::default().fg(Color::Cyan)),
        Span::styled(" help  ", Style::default().fg(Color::DarkGray)),
        Span::styled("M", Style::default().fg(Color::Cyan)),
        Span::styled(" bot", Style::default().fg(Color::DarkGray)),
    ]));

    lines.push(Line::from(Span::raw("")));
    lines.push(Line::from(Span::styled(
        " ─── Commands ───",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled(" :analyze", Style::default().fg(Color::Cyan)),
        Span::styled(" [days] [coin]", Style::default().fg(Color::DarkGray)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(" :scan", Style::default().fg(Color::Cyan)),
        Span::styled(" all|top N|coins", Style::default().fg(Color::DarkGray)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(" :profile", Style::default().fg(Color::Cyan)),
        Span::styled("  ", Style::default().fg(Color::DarkGray)),
        Span::styled(":regime", Style::default().fg(Color::Cyan)),
        Span::styled(" <coin>", Style::default().fg(Color::DarkGray)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(" :set", Style::default().fg(Color::Cyan)),
        Span::styled(" <key> <val>", Style::default().fg(Color::DarkGray)),
    ]));

    let block = Block::default()
        .title(" Account ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}
