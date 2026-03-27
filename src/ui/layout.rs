//! Main TUI layout — arranges all panels.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::Frame;

use crate::app::AppState;

use super::{agent, bot, chart, command, help, order_modal, orderbook, orders, pnl, positions, ticker};

/// Layout regions for the TUI.
pub struct Regions {
    pub ticker: Rect,
    pub chart: Rect,
    pub orderbook: Rect,
    pub pnl: Rect,
    pub positions: Rect,
    pub orders: Rect,
    pub command: Rect,
}

/// Layout regions for agent mode.
pub struct AgentRegions {
    pub ticker: Rect,
    pub chat: Rect,
    pub account: Rect,
    pub positions: Rect,
    pub orders: Rect,
    pub command: Rect,
}

pub fn compute_regions(area: Rect) -> Regions {
    // Vertical: ticker | main | positions | orders | command
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),    // ticker bar
            Constraint::Min(10),     // main area (orderbook + pnl)
            Constraint::Length(8),   // positions
            Constraint::Length(8),   // orders
            Constraint::Length(3),    // command bar
        ])
        .split(area);

    // Main area: chart+orderbook stacked (left) + account summary (right)
    let main_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(65), // chart + orderbook stacked
            Constraint::Percentage(35), // account summary / pnl
        ])
        .split(vertical[1]);

    // Stack chart on top, orderbook below
    let left_stack = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(55), // chart
            Constraint::Percentage(45), // orderbook
        ])
        .split(main_split[0]);

    Regions {
        ticker: vertical[0],
        chart: left_stack[0],
        orderbook: left_stack[1],
        pnl: main_split[1],
        positions: vertical[2],
        orders: vertical[3],
        command: vertical[4],
    }
}

fn compute_agent_regions(area: Rect) -> AgentRegions {
    // Vertical: ticker | main | positions | orders | command
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),    // ticker bar
            Constraint::Min(10),     // main area (chat + account sidebar)
            Constraint::Length(6),   // positions (slightly smaller in agent mode)
            Constraint::Length(5),   // orders (slightly smaller in agent mode)
            Constraint::Length(3),    // command bar (agent input)
        ])
        .split(area);

    // Main area: chat (left) + account sidebar (right)
    let main_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(70), // chat
            Constraint::Percentage(30), // account summary
        ])
        .split(vertical[1]);

    AgentRegions {
        ticker: vertical[0],
        chat: main_split[0],
        account: main_split[1],
        positions: vertical[2],
        orders: vertical[3],
        command: vertical[4],
    }
}

/// Render the full TUI layout.
pub fn render(frame: &mut Frame, state: &AppState) {
    if state.bot_mode {
        render_bot_layout(frame, state);
    } else if state.agent_mode {
        render_agent_layout(frame, state);
    } else {
        render_normal_layout(frame, state);
    }
}

fn render_bot_layout(frame: &mut Frame, state: &AppState) {
    bot::render(frame, state);

    // Command input overlay — rendered on top of bot hints when in command mode
    if state.command_mode {
        let area = frame.area();
        let cmd_area = ratatui::layout::Rect {
            x: area.x,
            y: area.height.saturating_sub(2),
            width: area.width,
            height: 2,
        };
        command::render(frame, &cmd_area, state);
    }

    // Overlays (rendered last, on top)
    help::render(frame, state);
}

fn render_normal_layout(frame: &mut Frame, state: &AppState) {
    let regions = compute_regions(frame.area());

    ticker::render(frame, &regions.ticker, state);
    chart::render(
        frame,
        &regions.chart,
        &state.chart_candles,
        &state.chart_sr_levels,
        &state.active_asset,
        state.chart_tf.label(),
    );
    orderbook::render(frame, &regions.orderbook, state);
    pnl::render(frame, &regions.pnl, state);
    positions::render(frame, &regions.positions, state);
    orders::render(frame, &regions.orders, state);
    command::render(frame, &regions.command, state);

    // Overlays (rendered last, on top)
    order_modal::render(frame, state);
    help::render(frame, state);
}

fn render_agent_layout(frame: &mut Frame, state: &AppState) {
    let regions = compute_agent_regions(frame.area());

    ticker::render(frame, &regions.ticker, state);
    agent::render(frame, &regions.chat, state);
    pnl::render(frame, &regions.account, state);
    positions::render(frame, &regions.positions, state);
    orders::render(frame, &regions.orders, state);
    command::render(frame, &regions.command, state);

    order_modal::render(frame, state);
    help::render(frame, state);
}
