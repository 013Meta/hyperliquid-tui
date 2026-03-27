//! Open orders panel.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

pub fn render(frame: &mut Frame, area: &Rect, state: &AppState) {
    let mut lines = Vec::new();

    // Header
    lines.push(Line::from(Span::styled(
        format!(
            " {:>6}  {:>4}  {:>12}  {:>12}  {:>10}  {:>8}",
            "COIN", "SIDE", "SIZE", "PRICE", "OID", "ACTION"
        ),
        Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    )));

    if state.open_orders.is_empty() {
        lines.push(Line::from(Span::styled(
            " No open orders",
            Style::default().fg(Color::DarkGray),
        )));
    }

    for (i, order) in state.open_orders.iter().enumerate() {
        let side_color = if order.side == "B" {
            Color::Green
        } else {
            Color::Red
        };

        lines.push(Line::from(vec![
            Span::styled(
                format!(" {:>6}", order.coin),
                Style::default().fg(Color::White),
            ),
            Span::styled(
                format!("  {:>4}", order.side),
                Style::default().fg(side_color),
            ),
            Span::styled(
                format!("  {:>12}", order.sz),
                Style::default().fg(Color::White),
            ),
            Span::styled(
                format!("  {:>12}", order.limit_px),
                Style::default().fg(Color::Yellow),
            ),
            Span::styled(
                format!("  {:>10}", order.oid),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                format!("  [x:{i}]"),
                Style::default().fg(Color::DarkGray),
            ),
        ]));
    }

    let block = Block::default()
        .title(format!(" Orders ({}) ", state.open_orders.len()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}
