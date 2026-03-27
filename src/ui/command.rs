//! Command bar — vim-style command input at the bottom.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

pub fn render(frame: &mut Frame, area: &Rect, state: &AppState) {
    if state.search_mode {
        render_search(frame, area, state);
        return;
    }

    if state.agent_mode {
        render_agent_input(frame, area, state);
        return;
    }

    if state.bot_mode && !state.command_mode {
        // Bot mode has its own command hints rendered by ui::bot
        return;
    }

    let content = if state.command_mode {
        Line::from(vec![
            Span::styled(":", Style::default().fg(Color::Yellow)),
            Span::styled(&state.command_input, Style::default().fg(Color::White)),
            Span::styled("_", Style::default().fg(Color::Yellow)),
        ])
    } else if let Some(msg) = &state.status_message {
        let color = if state.status_is_error {
            Color::Red
        } else {
            Color::Green
        };
        Line::from(Span::styled(format!(" {msg}"), Style::default().fg(color)))
    } else {
        Line::from(Span::styled(
            " ':' cmd  'b' buy  's' sell  't' trail  '@' agent  'M' bot  '?' help  'q' quit",
            Style::default().fg(Color::DarkGray),
        ))
    };

    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(content).block(block);
    frame.render_widget(paragraph, *area);
}

fn render_agent_input(frame: &mut Frame, area: &Rect, state: &AppState) {
    let thinking_indicator = if state.agent_thinking {
        Span::styled("  thinking...", Style::default().fg(Color::Yellow))
    } else {
        Span::styled(
            "  Enter send  Esc exit  PgUp/PgDn scroll",
            Style::default().fg(Color::DarkGray),
        )
    };

    let input_line = Line::from(vec![
        Span::styled(
            "@> ",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(&state.agent_input, Style::default().fg(Color::White)),
        Span::styled("_", Style::default().fg(Color::Green)),
        thinking_indicator,
    ]);

    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(Color::Green));

    let paragraph = Paragraph::new(input_line).block(block);
    frame.render_widget(paragraph, *area);
}

fn render_search(frame: &mut Frame, area: &Rect, state: &AppState) {
    // Search results popup — render above the command bar
    let results_height = state.search_results.len().min(10) as u16;
    if results_height > 0 && area.y >= results_height {
        let popup = Rect {
            x: area.x,
            y: area.y - results_height,
            width: area.width.min(40),
            height: results_height,
        };

        // Clear the area behind the popup
        frame.render_widget(Clear, popup);

        let mut lines: Vec<Line> = Vec::new();
        for (i, name) in state.search_results.iter().enumerate().take(10) {
            let is_selected = i == state.search_selected;
            let price = state.mid_prices.get(name)
                .map(|p| format!("  ${p}"))
                .unwrap_or_default();

            let style = if is_selected {
                Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };

            let price_style = if is_selected {
                Style::default().fg(Color::Black).bg(Color::Cyan)
            } else {
                Style::default().fg(Color::DarkGray)
            };

            lines.push(Line::from(vec![
                Span::styled(format!(" {name:<10}"), style),
                Span::styled(price, price_style),
            ]));
        }

        let popup_widget = Paragraph::new(lines)
            .style(Style::default().bg(Color::Rgb(30, 30, 30)));
        frame.render_widget(popup_widget, popup);
    }

    // Search input bar
    let input_line = Line::from(vec![
        Span::styled("/", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::styled(&state.search_input, Style::default().fg(Color::White)),
        Span::styled("_", Style::default().fg(Color::Cyan)),
        Span::styled(
            "  ↑↓ navigate  Enter select  Esc cancel",
            Style::default().fg(Color::DarkGray),
        ),
    ]);

    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(Color::Cyan));

    let paragraph = Paragraph::new(input_line).block(block);
    frame.render_widget(paragraph, *area);
}
