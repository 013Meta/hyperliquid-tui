//! Top ticker bar — current asset, price, 24h change, funding.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

pub fn render(frame: &mut Frame, area: &Rect, state: &AppState) {
    let active = &state.active_asset;
    let price_str = state
        .mid_prices
        .get(active)
        .cloned()
        .unwrap_or_else(|| "---".to_string());

    let ws_status = if state.ws_connected { "WS:OK" } else { "WS:--" };

    let network = if state.is_mainnet { "MAINNET" } else { "TESTNET" };
    let network_color = if state.is_mainnet {
        Color::Green
    } else {
        Color::Yellow
    };

    let line = Line::from(vec![
        Span::styled(
            format!(" {active} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("${price_str}"),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  │  "),
        Span::styled(ws_status, Style::default().fg(Color::DarkGray)),
        Span::raw("  │  "),
        Span::styled(network, Style::default().fg(network_color)),
        Span::raw("  │  "),
        Span::styled(
            format!("Fav: {}", state.favorites.join(" ")),
            Style::default().fg(Color::DarkGray),
        ),
    ]);

    let block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(line).block(block);
    frame.render_widget(paragraph, *area);
}
