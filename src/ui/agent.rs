//! Agent chat panel — scrollable conversation view.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::agent::types::ChatEntry;
use crate::app::AppState;

/// Wrap a styled line to fit within `max_width`, preserving style.
fn wrap_line(text: &str, style: Style, max_width: usize) -> Vec<Line<'static>> {
    if max_width == 0 {
        return vec![Line::from(Span::styled(text.to_string(), style))];
    }
    let mut result = Vec::new();
    let mut remaining = text;
    while remaining.chars().count() > max_width {
        // Find a char boundary at or before max_width
        let split_at: usize = remaining
            .char_indices()
            .nth(max_width)
            .map(|(i, _)| i)
            .unwrap_or(remaining.len());
        let (chunk, rest) = remaining.split_at(split_at);
        result.push(Line::from(Span::styled(chunk.to_string(), style)));
        remaining = rest;
    }
    if !remaining.is_empty() {
        result.push(Line::from(Span::styled(remaining.to_string(), style)));
    }
    result
}

pub fn render(frame: &mut Frame, area: &Rect, state: &AppState) {
    let inner_width = area.width.saturating_sub(2) as usize; // -2 for borders
    let mut lines: Vec<Line> = Vec::new();

    for entry in &state.agent_chat_history {
        match entry {
            ChatEntry::User(text) => {
                lines.push(Line::from(Span::styled(
                    " You:",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )));
                let style = Style::default().fg(Color::White);
                for line in text.lines() {
                    let formatted = format!("   {line}");
                    lines.extend(wrap_line(&formatted, style, inner_width));
                }
                lines.push(Line::from(Span::raw("")));
            }
            ChatEntry::Assistant(text) => {
                lines.push(Line::from(Span::styled(
                    " Claude:",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                )));
                let style = Style::default().fg(Color::White);
                for line in text.lines() {
                    let formatted = format!("   {line}");
                    lines.extend(wrap_line(&formatted, style, inner_width));
                }
                lines.push(Line::from(Span::raw("")));
            }
            ChatEntry::ToolCall { name, summary } => {
                let detail = if summary.is_empty() {
                    String::new()
                } else {
                    format!(" ({summary})")
                };
                let text = format!("   [{name}{detail}]");
                let style = Style::default().fg(Color::Yellow);
                lines.extend(wrap_line(&text, style, inner_width));
            }
            ChatEntry::ToolResult { name, summary } => {
                // Show a condensed result — use char boundary, not byte boundary
                let display = if summary.chars().count() > 80 {
                    let truncated: String = summary.chars().take(80).collect();
                    format!("{truncated}...")
                } else {
                    summary.clone()
                };
                let text = format!("   {name} -> {display}");
                let style = Style::default().fg(Color::DarkGray);
                lines.extend(wrap_line(&text, style, inner_width));
            }
            ChatEntry::Error(msg) => {
                lines.push(Line::from(Span::styled(
                    format!("   Error: {msg}"),
                    Style::default().fg(Color::Red),
                )));
                lines.push(Line::from(Span::raw("")));
            }
            ChatEntry::Thinking => {
                lines.push(Line::from(Span::styled(
                    "   thinking...",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::DIM),
                )));
            }
        }
    }

    // Scroll: agent_scroll represents lines scrolled UP from the bottom.
    // 0 = pinned to bottom (auto-scroll), N = N lines above the bottom.
    let visible_height = area.height.saturating_sub(2) as usize; // -2 for border
    let total_lines = lines.len();
    let scroll = if total_lines > visible_height {
        let max_scroll = total_lines - visible_height;
        let offset_from_bottom = state.agent_scroll.min(max_scroll);
        (max_scroll - offset_from_bottom) as u16
    } else {
        0
    };

    let block = Block::default()
        .title(" Agent Chat ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Green));

    let paragraph = Paragraph::new(lines)
        .block(block)
        .scroll((scroll, 0));

    frame.render_widget(paragraph, *area);
}
