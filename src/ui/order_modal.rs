//! Order entry modal — overlay for quick buy/sell.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

/// Render the order modal as a centered overlay.
pub fn render(frame: &mut Frame, state: &AppState) {
    let modal = &state.order_modal;
    if modal.is_none() {
        return;
    }
    let modal = modal.as_ref().unwrap();

    let area = frame.area();
    let popup = centered_rect(40, 14, area);

    // Clear background
    frame.render_widget(Clear, popup);

    let is_buy = modal.is_buy;
    let side_str = if is_buy { "Buy" } else { "Sell" };
    let border_color = if is_buy { Color::Green } else { Color::Red };
    let side_color = border_color;

    let block = Block::default()
        .title(format!(" {side_str} {} ", modal.coin))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color));

    // Inner area for content
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Size label + input
            Constraint::Length(1), // Price label + input
            Constraint::Length(1), // spacer
            Constraint::Length(1), // Order type
            Constraint::Length(1), // Reduce-only
            Constraint::Length(1), // spacer
            Constraint::Length(1), // Notional
            Constraint::Length(1), // Mid price reference
            Constraint::Length(1), // spacer
            Constraint::Length(1), // Hints
            Constraint::Min(0),
        ])
        .split(inner);

    // Size field
    let size_focused = modal.field == OrderField::Size;
    let size_style = field_style(size_focused);
    let size_label_style = label_style(size_focused);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Size:   ", size_label_style),
            Span::styled(&modal.size_input, size_style),
            cursor_span(size_focused),
        ])),
        rows[0],
    );

    // Price field
    let price_focused = modal.field == OrderField::Price;
    let price_style = field_style(price_focused);
    let price_label_style = label_style(price_focused);
    let price_hint = if modal.price_input.is_empty() || modal.price_input == "m" {
        Span::styled(
            if modal.price_input == "m" {
                " MARKET"
            } else {
                ""
            },
            Style::default().fg(Color::Yellow),
        )
    } else {
        Span::raw("")
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Price:  ", price_label_style),
            Span::styled(&modal.price_input, price_style),
            cursor_span(price_focused),
            price_hint,
        ])),
        rows[1],
    );

    // Order type
    let type_str = if modal.price_input == "m" || modal.price_input == "market" {
        "Market (IOC)"
    } else {
        "Limit (GTC)"
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Type:   ", Style::default().fg(Color::DarkGray)),
            Span::styled(type_str, Style::default().fg(Color::White)),
        ])),
        rows[3],
    );

    // Reduce-only
    let reduce_str = if modal.reduce_only { "[x]" } else { "[ ]" };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Reduce: ", Style::default().fg(Color::DarkGray)),
            Span::styled(reduce_str, Style::default().fg(Color::White)),
            Span::styled(" (r to toggle)", Style::default().fg(Color::DarkGray)),
        ])),
        rows[4],
    );

    // Notional calculation
    let notional_str = compute_notional(&modal.size_input, &modal.price_input, state);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Notional: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                notional_str,
                Style::default()
                    .fg(side_color)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        rows[6],
    );

    // Mid price reference
    let mid_str = state
        .mid_prices
        .get(&modal.coin)
        .map(|p| format!("${p}"))
        .unwrap_or_else(|| "---".to_string());
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Mid:      ", Style::default().fg(Color::DarkGray)),
            Span::styled(mid_str, Style::default().fg(Color::White)),
        ])),
        rows[7],
    );

    // Hints
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Enter", Style::default().fg(Color::Cyan)),
            Span::styled(" submit  ", Style::default().fg(Color::DarkGray)),
            Span::styled("Tab", Style::default().fg(Color::Cyan)),
            Span::styled(" field  ", Style::default().fg(Color::DarkGray)),
            Span::styled("Esc", Style::default().fg(Color::Cyan)),
            Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
        ])),
        rows[9],
    );
}

fn field_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::White).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

fn label_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

fn cursor_span(focused: bool) -> Span<'static> {
    if focused {
        Span::styled("_", Style::default().fg(Color::Cyan))
    } else {
        Span::raw("")
    }
}

fn compute_notional(size_str: &str, price_str: &str, state: &AppState) -> String {
    let size: f64 = match size_str.parse() {
        Ok(s) if s > 0.0 => s,
        _ => return "---".to_string(),
    };

    let price: f64 = if price_str == "m" || price_str == "market" || price_str.is_empty() {
        // Use mid price for market orders
        if let Some(modal) = &state.order_modal {
            state
                .mid_prices
                .get(&modal.coin)
                .and_then(|p| p.parse().ok())
                .unwrap_or(0.0)
        } else {
            0.0
        }
    } else {
        match price_str.parse() {
            Ok(p) if p > 0.0 => p,
            _ => return "---".to_string(),
        }
    };

    if price <= 0.0 {
        return "---".to_string();
    }

    format!("${:.2}", size * price)
}

/// Center a rectangle of given width and height within the parent area.
fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let x = area.x + (area.width.saturating_sub(width)) / 2;
    let y = area.y + (area.height.saturating_sub(height)) / 2;
    Rect {
        x,
        y,
        width: width.min(area.width),
        height: height.min(area.height),
    }
}

// ── Types ────────────────────────────────────────────────────

/// State for the order entry modal.
#[derive(Debug, Clone)]
pub struct OrderModal {
    pub is_buy: bool,
    pub coin: String,
    pub size_input: String,
    pub price_input: String,
    pub field: OrderField,
    pub reduce_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OrderField {
    Size,
    Price,
}
