//! Help overlay — displays all keybindings and commands.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

pub fn render(frame: &mut Frame, state: &AppState) {
    if !state.help_mode {
        return;
    }

    let area = frame.area();
    let popup = centered_rect(58, 50, area);

    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" hl-cli Help ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));

    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let key_style = Style::default().fg(Color::Cyan);
    let desc_style = Style::default().fg(Color::White);
    let section_style = Style::default()
        .fg(Color::Yellow)
        .add_modifier(Modifier::BOLD);
    let dim_style = Style::default().fg(Color::DarkGray);

    let lines = vec![
        Line::from(Span::styled("  NAVIGATION", section_style)),
        key_desc("  Tab/S-Tab", "Cycle favorite assets", key_style, desc_style),
        key_desc("  1-9      ", "Switch to favorite by number", key_style, desc_style),
        key_desc("  /        ", "Search all assets", key_style, desc_style),
        key_desc("  r        ", "Refresh data", key_style, desc_style),
        Line::from(Span::raw("")),
        Line::from(Span::styled("  TRADING", section_style)),
        key_desc("  b        ", "Open buy modal", key_style, desc_style),
        key_desc("  s        ", "Open sell modal", key_style, desc_style),
        key_desc("  j/k ↑↓   ", "Select position", key_style, desc_style),
        key_desc("  x        ", "Cancel orders (selected position)", key_style, desc_style),
        key_desc("  X        ", "Cancel all orders (active asset)", key_style, desc_style),
        key_desc("  t        ", "Attach trailing stop (selected pos)", key_style, desc_style),
        key_desc("  T        ", "Remove trailing stop", key_style, desc_style),
        Line::from(Span::raw("")),
        Line::from(Span::styled("  MODES", section_style)),
        key_desc("  :        ", "Command mode", key_style, desc_style),
        key_desc("  @        ", "Claude agent", key_style, desc_style),
        key_desc("  M        ", "Momentum bot", key_style, desc_style),
        key_desc("  ?        ", "This help", key_style, desc_style),
        key_desc("  q        ", "Quit", key_style, desc_style),
        Line::from(Span::raw("")),
        Line::from(Span::styled("  COMMANDS", section_style)),
        key_desc("  :b <sz> [coin] <px|m>  ", "Buy order", key_style, desc_style),
        key_desc("  :s <sz> [coin] <px|m>  ", "Sell order", key_style, desc_style),
        key_desc("  :cancel [coin|all]     ", "Cancel orders", key_style, desc_style),
        key_desc("  :lev <coin> <leverage> ", "Set leverage", key_style, desc_style),
        key_desc("  :switch <coin>         ", "Switch asset", key_style, desc_style),
        key_desc("  :agent                 ", "Enter agent mode", key_style, desc_style),
        key_desc("  :trail [coin] [method] [val]", "Attach trail", key_style, desc_style),
        key_desc("  :untrail [coin]        ", "Remove trail", key_style, desc_style),
        key_desc("  :trails                ", "List active trails", key_style, desc_style),
        key_desc("  :bot                   ", "Enter bot mode", key_style, desc_style),
        key_desc("  :help                  ", "This help", key_style, desc_style),
        Line::from(Span::raw("")),
        Line::from(Span::styled("  BOT MODE (M)", section_style)),
        key_desc("  S        ", "Start bot", key_style, desc_style),
        key_desc("  x        ", "Stop bot", key_style, desc_style),
        key_desc("  P        ", "Pause/resume", key_style, desc_style),
        key_desc("  Enter    ", "Confirm signal (semi mode)", key_style, desc_style),
        key_desc("  n        ", "Reject signal", key_style, desc_style),
        key_desc("  Esc      ", "Back to normal view", key_style, desc_style),
        Line::from(Span::raw("")),
        Line::from(Span::styled("  ORDER MODAL (b/s)", section_style)),
        key_desc("  Tab      ", "Switch field (size/price)", key_style, desc_style),
        key_desc("  Ctrl+r   ", "Toggle reduce-only", key_style, desc_style),
        key_desc("  m        ", "Market order (in price field)", key_style, desc_style),
        key_desc("  Enter    ", "Submit    Esc  Cancel", key_style, desc_style),
        Line::from(Span::raw("")),
        Line::from(Span::styled(
            "           Press any key to close",
            dim_style,
        )),
    ];

    let paragraph = Paragraph::new(lines);
    frame.render_widget(paragraph, inner);
}

fn key_desc<'a>(key: &'a str, desc: &'a str, key_style: Style, desc_style: Style) -> Line<'a> {
    Line::from(vec![
        Span::styled(key, key_style),
        Span::styled(desc, desc_style),
    ])
}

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
