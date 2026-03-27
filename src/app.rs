//! Application state machine — owns the event loop, state, and rendering.

use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyEventKind, MouseEventKind, EnableMouseCapture, DisableMouseCapture};
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::execute;
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::{error, info};

use crate::agent;
use crate::agent::types::{AgentCommand, AgentEvent, ChatEntry};
use crate::api::client::HyperClient;
use crate::api::types::{BuilderFee, OpenOrder};
use crate::api::ws::{self, WsCommand, WsEvent, WsSubscription};
use crate::bot::types::{BotLogEntry, BotSnapshot};
use crate::config::AppConfig;
use crate::hotkeys::{self, Action};
use crate::indicators::atr;
use crate::trading::manual_trail::{ManualTrail, ManualTrailManager, TrailMethod};
use crate::trading::trailing_stop::{Direction, TrailingStop};
use crate::ui;
use crate::ui::order_modal::{OrderField, OrderModal};

/// Simplified position data for UI display.
#[derive(Debug, Clone)]
pub struct DisplayPosition {
    pub coin: String,
    pub szi: String,
    pub entry_px: Option<String>,
    pub mark_px: Option<String>,
    pub unrealized_pnl: String,
    pub return_on_equity: String,
    pub margin_used: String,
    pub leverage: String,
}

/// All state needed to render the TUI.
pub struct AppState {
    pub active_asset: String,
    pub favorites: Vec<String>,
    pub mid_prices: HashMap<String, String>,
    pub orderbook: Option<serde_json::Value>,
    pub positions: Vec<DisplayPosition>,
    pub open_orders: Vec<OpenOrder>,
    pub account_value: String,
    pub margin_used: String,
    pub total_ntl_pos: String,
    pub ws_connected: bool,
    pub is_mainnet: bool,
    pub command_mode: bool,
    pub command_input: String,
    pub status_message: Option<String>,
    pub status_is_error: bool,
    pub readonly: bool,
    // Search mode
    pub search_mode: bool,
    pub search_input: String,
    pub search_results: Vec<String>,
    pub search_selected: usize,
    /// All known asset names (loaded from metadata)
    pub all_assets: Vec<String>,
    // Agent mode
    pub agent_mode: bool,
    pub agent_input: String,
    pub agent_chat_history: Vec<ChatEntry>,
    pub agent_thinking: bool,
    pub agent_scroll: usize,
    // Position selection cursor
    pub selected_position: usize,
    // Manual trailing stops
    pub manual_trails: ManualTrailManager,
    // Bot mode (display types retained — strategy implementation is in the private repo)
    pub bot_mode: bool,
    pub bot_snapshot: Option<BotSnapshot>,
    pub bot_log: Vec<BotLogEntry>,
    pub bot_log_scroll: usize,
    pub bot_selected_position: usize,
    // Order modal
    pub order_modal: Option<OrderModal>,
    // Help overlay
    pub help_mode: bool,
    // Chart candle data for active asset
    pub chart_candles: Vec<crate::api::types::ParsedCandle>,
    pub chart_sr_levels: Vec<crate::ui::chart::SRLevel>,
    pub chart_tf: ChartTimeframe,
}

/// Available chart timeframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartTimeframe {
    M1,
    M5,
    M15,
    H1,
    H4,
    D1,
}

impl ChartTimeframe {
    /// API interval string.
    pub fn interval(&self) -> &'static str {
        match self {
            Self::M1 => "1m",
            Self::M5 => "5m",
            Self::M15 => "15m",
            Self::H1 => "1h",
            Self::H4 => "4h",
            Self::D1 => "1d",
        }
    }

    /// Lookback in milliseconds (enough candles for chart + S/R detection).
    pub fn lookback_ms(&self) -> u64 {
        match self {
            Self::M1 => 6 * 60 * 60 * 1000,
            Self::M5 => 24 * 60 * 60 * 1000,
            Self::M15 => 3 * 24 * 60 * 60 * 1000,
            Self::H1 => 10 * 24 * 60 * 60 * 1000,
            Self::H4 => 30 * 24 * 60 * 60 * 1000,
            Self::D1 => 120 * 24 * 60 * 60 * 1000,
        }
    }

    /// Display label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::M1 => "1m",
            Self::M5 => "5m",
            Self::M15 => "15m",
            Self::H1 => "1H",
            Self::H4 => "4H",
            Self::D1 => "1D",
        }
    }

    /// Cycle to next timeframe.
    pub fn next(&self) -> Self {
        match self {
            Self::M1 => Self::M5,
            Self::M5 => Self::M15,
            Self::M15 => Self::H1,
            Self::H1 => Self::H4,
            Self::H4 => Self::D1,
            Self::D1 => Self::M1,
        }
    }

    /// Cycle to previous timeframe.
    pub fn prev(&self) -> Self {
        match self {
            Self::M1 => Self::D1,
            Self::M5 => Self::M1,
            Self::M15 => Self::M5,
            Self::H1 => Self::M15,
            Self::H4 => Self::H1,
            Self::D1 => Self::H4,
        }
    }
}

pub struct App {
    client: Arc<HyperClient>,
    config: AppConfig,
    state: AppState,
    ws_event_rx: mpsc::UnboundedReceiver<WsEvent>,
    ws_cmd_tx: mpsc::UnboundedSender<WsCommand>,
    // Agent channels — lazily initialized on first agent activation
    agent_cmd_tx: Option<mpsc::UnboundedSender<AgentCommand>>,
    agent_event_rx: Option<mpsc::UnboundedReceiver<AgentEvent>>,
    // Flag: trailing stops need checking after WS price update
    pending_trail_check: bool,
    // Flag: schedule a non-blocking refresh on next loop iteration
    pending_refresh: bool,
}

impl App {
    pub async fn new(config: AppConfig, readonly: bool) -> Result<Self> {
        let client = Arc::new(HyperClient::new(&config).await?);

        // Start WebSocket manager
        let (ws_event_rx, ws_cmd_tx) =
            ws::spawn_ws_manager(client.ws_url(), client.address());

        let state = AppState {
            active_asset: config.defaults.asset.clone(),
            favorites: config.favorites.assets.clone(),
            mid_prices: HashMap::new(),
            orderbook: None,
            positions: Vec::new(),
            open_orders: Vec::new(),
            account_value: "---".to_string(),
            margin_used: "---".to_string(),
            total_ntl_pos: "---".to_string(),
            ws_connected: false,
            is_mainnet: config.is_mainnet(),
            command_mode: false,
            command_input: String::new(),
            status_message: None,
            status_is_error: false,
            readonly,
            search_mode: false,
            search_input: String::new(),
            search_results: Vec::new(),
            search_selected: 0,
            all_assets: Vec::new(),
            agent_mode: false,
            agent_input: String::new(),
            agent_chat_history: Vec::new(),
            agent_thinking: false,
            agent_scroll: 0,
            selected_position: 0,
            manual_trails: ManualTrailManager::new(),
            bot_mode: false,
            bot_snapshot: None,
            bot_log: Vec::new(),
            bot_log_scroll: 0,
            bot_selected_position: 0,
            order_modal: None,
            help_mode: false,
            chart_candles: Vec::new(),
            chart_sr_levels: Vec::new(),
            chart_tf: ChartTimeframe::M15,
        };

        let mut app = Self {
            client,
            config,
            state,
            ws_event_rx,
            ws_cmd_tx,
            agent_cmd_tx: None,
            agent_event_rx: None,
            pending_trail_check: false,
            pending_refresh: false,
        };

        // Load all asset names for search
        let meta = app.client.meta().await;
        app.state.all_assets = meta.iter().map(|a| a.name.clone()).collect();

        Ok(app)
    }

    pub async fn run(&mut self) -> Result<()> {
        // Setup terminal
        terminal::enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;

        // Subscribe to active asset's orderbook + user events
        let _ = self.ws_cmd_tx.send(WsCommand::Subscribe(
            WsSubscription::L2Book(self.state.active_asset.clone()),
        ));
        let _ = self.ws_cmd_tx.send(WsCommand::Subscribe(
            WsSubscription::AllMids,
        ));
        let _ = self.ws_cmd_tx.send(WsCommand::Subscribe(
            WsSubscription::OrderUpdates,
        ));
        let _ = self.ws_cmd_tx.send(WsCommand::Subscribe(
            WsSubscription::WebData2,
        ));

        // Initial data fetch
        self.refresh_all().await;

        // Periodic refresh: account state, orders, candles (HIP-3 dex data requires REST)
        let mut refresh_interval = tokio::time::interval(std::time::Duration::from_secs(15));

        let result = self.event_loop(&mut terminal, &mut refresh_interval).await;

        // Cleanup
        terminal::disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;

        result
    }

    async fn event_loop(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
        refresh_interval: &mut tokio::time::Interval,
    ) -> Result<()> {
        let mut term_events = EventStream::new();
        let mut needs_render = true;

        loop {
            // Only render when state has changed
            if needs_render {
                terminal.draw(|frame| {
                    ui::layout::render(frame, &self.state);
                })?;
                needs_render = false;
            }

            // Deferred refresh: runs between renders, not blocking user input
            if self.pending_refresh {
                self.pending_refresh = false;
                self.refresh_all().await;
                needs_render = true;
            }

            // Fully async event loop — no blocking polls
            tokio::select! {
                biased; // Prioritize key input over other events

                // Terminal input (highest priority — no lag on typing)
                Some(event_result) = term_events.next() => {
                    match event_result {
                        Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                            let action = hotkeys::map_key(
                                key,
                                self.state.command_mode,
                                self.state.search_mode,
                                self.state.agent_mode,
                                self.state.bot_mode,
                                self.state.order_modal.is_some(),
                                self.state.help_mode,
                            );
                            if self.handle_action(action).await? {
                                return Ok(());
                            }
                            needs_render = true;

                            // Drain any buffered key events before rendering
                            while crossterm::event::poll(std::time::Duration::ZERO)? {
                                if let Event::Key(key) = crossterm::event::read()? {
                                    if key.kind == KeyEventKind::Press {
                                        let action = hotkeys::map_key(
                                            key,
                                            self.state.command_mode,
                                            self.state.search_mode,
                                            self.state.agent_mode,
                                            self.state.bot_mode,
                                            self.state.order_modal.is_some(),
                                            self.state.help_mode,
                                        );
                                        if self.handle_action(action).await? {
                                            return Ok(());
                                        }
                                    }
                                }
                            }
                        }
                        Ok(Event::Mouse(mouse)) => {
                            self.handle_mouse(mouse.kind);
                            needs_render = true;
                        }
                        Ok(Event::Resize(_, _)) => {
                            needs_render = true;
                        }
                        _ => {}
                    }
                }

                // WebSocket events
                Some(ws_event) = self.ws_event_rx.recv() => {
                    self.handle_ws_event(ws_event);
                    needs_render = true;
                    if self.pending_trail_check {
                        self.pending_trail_check = false;
                        self.check_manual_trails().await;
                    }
                }

                // Agent events (only if agent is active)
                Some(agent_event) = async {
                    if let Some(ref mut rx) = self.agent_event_rx {
                        rx.recv().await
                    } else {
                        std::future::pending().await
                    }
                } => {
                    self.handle_agent_event(agent_event);
                    needs_render = true;
                }

                // Periodic refresh (parallel)
                _ = refresh_interval.tick() => {
                    self.refresh_all().await;
                    needs_render = true;
                }
            }
        }
    }

    /// Handle a hotkey action. Returns true if the app should quit.
    async fn handle_action(&mut self, action: Action) -> Result<bool> {
        match action {
            Action::Quit => return Ok(true),

            Action::EnterCommandMode => {
                self.state.command_mode = true;
                self.state.command_input.clear();
                self.state.status_message = None;
            }

            Action::ExitCommandMode => {
                self.state.command_mode = false;
                self.state.command_input.clear();
            }

            Action::CommandChar(c) => {
                self.state.command_input.push(c);
            }

            Action::CommandBackspace => {
                self.state.command_input.pop();
            }

            Action::CommandSubmit => {
                let cmd = self.state.command_input.clone();
                self.state.command_mode = false;
                self.state.command_input.clear();
                self.execute_command(&cmd).await;
            }

            Action::SwitchAsset(asset_key) => {
                if asset_key.starts_with("__fav_") {
                    if let Ok(idx) = asset_key[6..].parse::<usize>() {
                        if let Some(asset) = self.state.favorites.get(idx) {
                            self.switch_asset(&asset.clone());
                        }
                    }
                } else {
                    self.switch_asset(&asset_key.clone());
                }
            }

            Action::CycleAssetNext => {
                let current_idx = self
                    .state
                    .favorites
                    .iter()
                    .position(|a| *a == self.state.active_asset);
                let next = match current_idx {
                    Some(i) => (i + 1) % self.state.favorites.len(),
                    None => 0,
                };
                if let Some(asset) = self.state.favorites.get(next).cloned() {
                    self.switch_asset(&asset);
                }
            }

            Action::CycleAssetPrev => {
                let current_idx = self
                    .state
                    .favorites
                    .iter()
                    .position(|a| *a == self.state.active_asset);
                let prev = match current_idx {
                    Some(0) => self.state.favorites.len() - 1,
                    Some(i) => i - 1,
                    None => 0,
                };
                if let Some(asset) = self.state.favorites.get(prev).cloned() {
                    self.switch_asset(&asset);
                }
            }

            Action::CancelAll => {
                if !self.state.readonly {
                    let coin = self.state.active_asset.clone();
                    match self.client.cancel_all_orders(&coin).await {
                        Ok(results) => {
                            self.set_status(
                                &format!("Cancelled {} orders for {coin}", results.len()),
                                false,
                            );
                        }
                        Err(e) => self.set_status(&format!("Cancel failed: {e}"), true),
                    }
                }
            }

            Action::RefreshData => {
                self.refresh_all().await;
                self.set_status("Refreshed", false);
            }

            Action::ChartTfNext => {
                self.state.chart_tf = self.state.chart_tf.next();
                self.state.chart_candles.clear();
                self.state.chart_sr_levels.clear();
                self.pending_refresh = true;
                self.set_status(&format!("Chart: {}", self.state.chart_tf.label()), false);
            }
            Action::ChartTfPrev => {
                self.state.chart_tf = self.state.chart_tf.prev();
                self.state.chart_candles.clear();
                self.state.chart_sr_levels.clear();
                self.pending_refresh = true;
                self.set_status(&format!("Chart: {}", self.state.chart_tf.label()), false);
            }

            Action::SearchAsset => {
                self.state.search_mode = true;
                self.state.search_input.clear();
                self.state.search_selected = 0;
                self.update_search_results();
            }

            Action::SearchChar(c) => {
                self.state.search_input.push(c);
                self.state.search_selected = 0;
                self.update_search_results();
            }

            Action::SearchBackspace => {
                self.state.search_input.pop();
                self.state.search_selected = 0;
                self.update_search_results();
            }

            Action::SearchSubmit => {
                if let Some(asset) = self.state.search_results.get(self.state.search_selected).cloned() {
                    self.state.search_mode = false;
                    self.state.search_input.clear();
                    self.switch_asset(&asset);
                    self.set_status(&format!("Switched to {asset}"), false);
                }
            }

            Action::SearchDown => {
                if !self.state.search_results.is_empty() {
                    self.state.search_selected =
                        (self.state.search_selected + 1) % self.state.search_results.len();
                }
            }

            Action::SearchUp => {
                if !self.state.search_results.is_empty() {
                    if self.state.search_selected == 0 {
                        self.state.search_selected = self.state.search_results.len() - 1;
                    } else {
                        self.state.search_selected -= 1;
                    }
                }
            }

            Action::SearchExit => {
                self.state.search_mode = false;
                self.state.search_input.clear();
            }

            // ── Agent mode ──────────────────────────────────────
            Action::EnterAgentMode => {
                self.activate_agent();
            }

            Action::AgentChar(c) => {
                self.state.agent_input.push(c);
            }

            Action::AgentBackspace => {
                self.state.agent_input.pop();
            }

            Action::AgentSubmit => {
                if !self.state.agent_input.trim().is_empty() && !self.state.agent_thinking {
                    let text = self.state.agent_input.clone();
                    self.state.agent_input.clear();
                    self.state.agent_scroll = 0;
                    self.state.agent_chat_history.push(ChatEntry::User(text.clone()));

                    if let Some(ref tx) = self.agent_cmd_tx {
                        let network = if self.state.is_mainnet { "mainnet" } else { "testnet" };
                        let prompt = agent::build_system_prompt(
                            network,
                            &self.client.address(),
                            &self.state.active_asset,
                        );
                        let _ = tx.send(AgentCommand::UpdateSystemPrompt(prompt));

                        if tx.send(AgentCommand::UserMessage(text)).is_err() {
                            self.state.agent_chat_history.push(ChatEntry::Error(
                                "Agent task not running".to_string(),
                            ));
                        }
                    }
                }
            }

            Action::AgentExit => {
                self.state.agent_mode = false;
            }

            // ── Bot mode (strategy not available in OSS version) ──
            Action::EnterBotMode | Action::BotStart | Action::BotStop | Action::BotPause
            | Action::BotConfirmSignal | Action::BotRejectSignal
            | Action::BotClosePosition | Action::ToggleBotStatus => {
                self.set_status("Bot mode available in the full version", true);
            }

            Action::BotExit => {
                self.state.bot_mode = false;
            }

            Action::BotScrollUp => {
                self.state.bot_log_scroll = self.state.bot_log_scroll.saturating_add(3);
            }

            Action::BotScrollDown => {
                self.state.bot_log_scroll = self.state.bot_log_scroll.saturating_sub(3);
            }

            Action::BotSelectPositionDown | Action::BotSelectPositionUp => {}

            Action::AgentScrollUp => {
                self.state.agent_scroll = self.state.agent_scroll.saturating_add(3);
            }

            Action::AgentScrollDown => {
                self.state.agent_scroll = self.state.agent_scroll.saturating_sub(3);
            }

            Action::BuyModal => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                } else {
                    self.open_order_modal(true);
                }
            }

            Action::SellModal => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                } else {
                    self.open_order_modal(false);
                }
            }

            Action::OrderChar(c) => {
                if let Some(ref mut modal) = self.state.order_modal {
                    let field = match modal.field {
                        OrderField::Size => &mut modal.size_input,
                        OrderField::Price => &mut modal.price_input,
                    };
                    if c.is_ascii_digit() || c == '.' || c == '-' || c == 'm' {
                        field.push(c);
                    }
                }
            }

            Action::OrderBackspace => {
                if let Some(ref mut modal) = self.state.order_modal {
                    match modal.field {
                        OrderField::Size => { modal.size_input.pop(); }
                        OrderField::Price => { modal.price_input.pop(); }
                    }
                }
            }

            Action::OrderFieldNext => {
                if let Some(ref mut modal) = self.state.order_modal {
                    modal.field = match modal.field {
                        OrderField::Size => OrderField::Price,
                        OrderField::Price => OrderField::Size,
                    };
                }
            }

            Action::OrderToggleReduce => {
                if let Some(ref mut modal) = self.state.order_modal {
                    modal.reduce_only = !modal.reduce_only;
                }
            }

            Action::OrderExit => {
                self.state.order_modal = None;
            }

            Action::OrderSubmit => {
                self.submit_order_modal().await;
            }

            Action::ShowHelp => {
                self.state.help_mode = true;
            }

            Action::HelpDismiss => {
                self.state.help_mode = false;
            }

            // ── Position selection ─────────────────────────────────
            Action::SelectPositionDown => {
                if !self.state.positions.is_empty() {
                    self.state.selected_position =
                        (self.state.selected_position + 1) % self.state.positions.len();
                }
            }

            Action::SelectPositionUp => {
                if !self.state.positions.is_empty() {
                    if self.state.selected_position == 0 {
                        self.state.selected_position = self.state.positions.len() - 1;
                    } else {
                        self.state.selected_position -= 1;
                    }
                }
            }

            // ── Trailing stops ────────────────────────────────────
            Action::TrailPosition => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                } else if let Some(coin) = self.selected_position_coin() {
                    let method = TrailMethod::Atr { multiplier: 2.5 };
                    self.attach_trail(&coin, method).await;
                } else {
                    self.set_status("No position selected", true);
                }
            }

            Action::UntrailPosition => {
                if let Some(coin) = self.selected_position_coin() {
                    if self.state.manual_trails.remove(&coin).is_some() {
                        self.set_status(&format!("Trail removed: {coin}"), false);
                    } else {
                        self.set_status(&format!("No trail on {coin}"), true);
                    }
                } else {
                    self.set_status("No position selected", true);
                }
            }

            // ── Cancel / flatten ──────────────────────────────────
            Action::CancelSelected => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                } else if let Some(coin) = self.selected_position_coin() {
                    match self.client.cancel_all_orders(&coin).await {
                        Ok(r) => {
                            self.set_status(&format!("Cancelled {} {coin} orders", r.len()), false);
                            self.pending_refresh = true;
                        }
                        Err(e) => self.set_status(&format!("Cancel failed: {e}"), true),
                    }
                } else {
                    self.set_status("No position selected", true);
                }
            }

            Action::FlattenPosition => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                } else if let Some(pos) = self.state.positions.get(self.state.selected_position).cloned() {
                    let szi: f64 = pos.szi.parse().unwrap_or(0.0);
                    if szi.abs() < 1e-12 {
                        self.set_status("Position size is zero", true);
                    } else {
                        let abs_size = rust_decimal::Decimal::try_from(szi.abs())
                            .unwrap_or(rust_decimal::Decimal::ZERO);
                        let is_buy = szi < 0.0;
                        let builder = self.builder_fee();
                        match self.client
                            .place_market_order_with_builder(&pos.coin, is_buy, abs_size, 10, builder)
                            .await
                        {
                            Ok(result) => {
                                self.set_status(&format!("Closed {}: {result:?}", pos.coin), false);
                                self.state.manual_trails.remove(&pos.coin);
                                self.pending_refresh = true;
                            }
                            Err(e) => self.set_status(&format!("Close failed: {e}"), true),
                        }
                    }
                } else {
                    self.set_status("No position selected", true);
                }
            }

            Action::None => {}
        }

        Ok(false)
    }

    fn handle_ws_event(&mut self, event: WsEvent) {
        match event {
            WsEvent::Connected => {
                self.state.ws_connected = true;
                info!("WebSocket connected");
            }
            WsEvent::Disconnected => {
                self.state.ws_connected = false;
            }
            WsEvent::L2Book { coin, data } => {
                if coin == self.state.active_asset {
                    if let Some(levels) = data.get("levels").and_then(|l| l.as_array()) {
                        let asks = levels.first().cloned().unwrap_or(serde_json::Value::Null);
                        let bids = levels.get(1).cloned().unwrap_or(serde_json::Value::Null);
                        self.state.orderbook = Some(serde_json::json!({
                            "asks": asks,
                            "bids": bids,
                        }));
                    }
                }
            }
            WsEvent::AllMids(mids) => {
                self.state.mid_prices = mids;
                if self.state.manual_trails.len() > 0 {
                    self.pending_trail_check = true;
                }
            }
            WsEvent::WebData2 { clearinghouse_state, open_orders, .. } => {
                if let Ok(state) = serde_json::from_value::<crate::api::types::UserState>(clearinghouse_state) {
                    let perp_val: f64 = state.margin_summary.account_value.parse().unwrap_or(0.0);
                    if perp_val > 0.0 {
                        self.state.account_value = state.margin_summary.account_value;
                        self.state.margin_used = state.margin_summary.total_margin_used;
                        self.state.total_ntl_pos = state.margin_summary.total_ntl_pos;
                    }

                    let ws_positions: Vec<DisplayPosition> = state
                        .asset_positions
                        .iter()
                        .filter(|ap| {
                            let szi: f64 = ap.position.szi.parse().unwrap_or(0.0);
                            szi.abs() > 0.0
                        })
                        .map(|ap| DisplayPosition {
                            coin: ap.position.coin.clone(),
                            szi: ap.position.szi.clone(),
                            entry_px: ap.position.entry_px.clone(),
                            mark_px: self.state.mid_prices.get(&ap.position.coin).cloned(),
                            unrealized_pnl: ap.position.unrealized_pnl.clone(),
                            return_on_equity: ap.position.return_on_equity.clone(),
                            margin_used: ap.position.margin_used.clone(),
                            leverage: format!("{}x", ap.position.leverage.value),
                        })
                        .collect();

                    for ws_pos in &ws_positions {
                        if let Some(existing) = self.state.positions.iter_mut().find(|p| p.coin == ws_pos.coin) {
                            *existing = ws_pos.clone();
                        }
                    }
                }

                if !open_orders.is_empty() {
                    if let Ok(orders) = serde_json::from_value::<Vec<crate::api::types::OpenOrder>>(
                        serde_json::Value::Array(open_orders),
                    ) {
                        let dex_orders: Vec<_> = self.state.open_orders.iter()
                            .filter(|o| o.coin.contains(':'))
                            .cloned()
                            .collect();
                        let mut merged = orders;
                        merged.extend(dex_orders);
                        self.state.open_orders = merged;
                    }
                }
            }
            WsEvent::OrderUpdate(data) => {
                info!("order update: {data}");
            }
            WsEvent::Trade { .. } | WsEvent::UserFill(_) => {}
        }
    }

    fn handle_agent_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::ChatMessage { role, text } => {
                if role == "assistant" {
                    self.state.agent_chat_history.push(ChatEntry::Assistant(text));
                }
            }
            AgentEvent::ToolCall { name, input_summary } => {
                self.state.agent_chat_history.push(ChatEntry::ToolCall {
                    name,
                    summary: input_summary,
                });
            }
            AgentEvent::ToolResult { name, result_summary } => {
                self.state.agent_chat_history.push(ChatEntry::ToolResult {
                    name,
                    summary: result_summary,
                });
            }
            AgentEvent::Thinking(is_thinking) => {
                self.state.agent_thinking = is_thinking;
                if is_thinking {
                    self.state.agent_chat_history.push(ChatEntry::Thinking);
                } else {
                    self.remove_thinking_entries();
                }
            }
            AgentEvent::TurnComplete => {
                self.state.agent_thinking = false;
                self.remove_thinking_entries();
            }
            AgentEvent::Error(msg) => {
                self.state.agent_thinking = false;
                self.remove_thinking_entries();
                self.state.agent_chat_history.push(ChatEntry::Error(msg));
            }
        }
    }

    /// Activate agent mode — lazily spawn the agent task on first use.
    fn activate_agent(&mut self) {
        self.state.agent_mode = true;
        self.state.agent_input.clear();

        if self.agent_cmd_tx.is_none() {
            let api_key = match std::env::var(&self.config.agent.api_key_env) {
                Ok(key) => key,
                Err(_) => {
                    self.state.agent_chat_history.push(ChatEntry::Error(
                        format!(
                            "Set {} env var to use the agent",
                            self.config.agent.api_key_env
                        ),
                    ));
                    return;
                }
            };

            let claude = agent::claude::ClaudeClient::new(
                api_key,
                self.config.agent.model.clone(),
                self.config.agent.max_tokens,
            );

            let network = if self.state.is_mainnet { "mainnet" } else { "testnet" };
            let system_prompt = agent::build_system_prompt(
                network,
                &self.client.address(),
                &self.state.active_asset,
            );

            let (cmd_tx, evt_rx) =
                agent::spawn_agent_loop(Arc::clone(&self.client), claude, system_prompt);

            self.agent_cmd_tx = Some(cmd_tx);
            self.agent_event_rx = Some(evt_rx);

            info!("agent task spawned");
        }
    }

    fn selected_position_coin(&self) -> Option<String> {
        self.state.positions
            .get(self.state.selected_position)
            .map(|p| p.coin.clone())
    }

    /// Attach a trailing stop to a position.
    async fn attach_trail(&mut self, coin: &str, method: TrailMethod) {
        let pos = match self.state.positions.iter().find(|p| p.coin == coin) {
            Some(p) => p,
            None => {
                self.set_status(&format!("No position on {coin}"), true);
                return;
            }
        };

        let direction = if pos.szi.starts_with('-') {
            Direction::Short
        } else {
            Direction::Long
        };

        let entry_price = pos.entry_px.as_ref()
            .and_then(|p| p.parse::<f64>().ok())
            .unwrap_or(0.0);
        if entry_price <= 0.0 {
            self.set_status(&format!("{coin}: no entry price"), true);
            return;
        }

        let current_price = self.state.mid_prices.get(coin)
            .and_then(|p| p.parse::<f64>().ok())
            .unwrap_or(entry_price);

        let trail_distance = match &method {
            TrailMethod::Atr { multiplier } => {
                let now_ms = chrono::Utc::now().timestamp_millis() as u64;
                let start_ms = now_ms - 5 * 60 * 60 * 1000;
                match self.client.get_candles(coin, "5m", start_ms, now_ms).await {
                    Ok(candles) => {
                        let parsed: Vec<_> = candles.iter()
                            .map(crate::api::types::ParsedCandle::from)
                            .collect();
                        let atr_val = atr::compute(&parsed, 14);
                        if atr_val <= 0.0 {
                            entry_price * 0.01 * multiplier
                        } else {
                            atr_val * multiplier
                        }
                    }
                    Err(e) => {
                        info!("ATR fetch failed for {coin}: {e}, using 1% fallback");
                        entry_price * 0.01 * multiplier
                    }
                }
            }
            TrailMethod::Percent { pct } => entry_price * (pct / 100.0),
            TrailMethod::Fixed { distance } => *distance,
        };

        let mut stop = TrailingStop::new(
            coin.to_string(),
            direction,
            entry_price,
            trail_distance,
            1.0,
        );
        stop.update(current_price);

        let trail = ManualTrail {
            coin: coin.to_string(),
            method: method.clone(),
            stop,
        };

        self.state.manual_trails.add(trail);
        self.set_status(
            &format!("Trail set: {coin} {} trail@{:.2}", method, {
                let t = self.state.manual_trails.get(coin).unwrap();
                t.stop.trail_level
            }),
            false,
        );
    }

    async fn handle_trail_command(&mut self, parts: &[&str]) {
        let default_mult = 2.5;

        let (coin, method) = match parts.len() {
            1 => {
                (self.state.active_asset.clone(), TrailMethod::Atr { multiplier: default_mult })
            }
            2 => {
                (parts[1].to_uppercase(), TrailMethod::Atr { multiplier: default_mult })
            }
            3 => {
                let coin = parts[1].to_uppercase();
                let method = match parts[2] {
                    "atr" => TrailMethod::Atr { multiplier: default_mult },
                    "pct" => TrailMethod::Percent { pct: 1.5 },
                    "fixed" => TrailMethod::Fixed { distance: 10.0 },
                    val => {
                        match val.parse::<f64>() {
                            Ok(v) => TrailMethod::Atr { multiplier: v },
                            Err(_) => {
                                self.set_status("Usage: :trail [coin] [atr|pct|fixed] [value]", true);
                                return;
                            }
                        }
                    }
                };
                (coin, method)
            }
            4.. => {
                let coin = parts[1].to_uppercase();
                let value: f64 = match parts[3].parse() {
                    Ok(v) if v > 0.0 => v,
                    _ => {
                        self.set_status("Invalid value — must be a positive number", true);
                        return;
                    }
                };
                let method = match parts[2] {
                    "atr" => TrailMethod::Atr { multiplier: value },
                    "pct" => TrailMethod::Percent { pct: value },
                    "fixed" => TrailMethod::Fixed { distance: value },
                    _ => {
                        self.set_status("Method must be: atr, pct, or fixed", true);
                        return;
                    }
                };
                (coin, method)
            }
            _ => unreachable!(),
        };

        self.attach_trail(&coin, method).await;
    }

    async fn check_manual_trails(&mut self) {
        let active_coins: Vec<String> = self.state.positions.iter()
            .map(|p| p.coin.clone())
            .collect();
        self.state.manual_trails.prune(&active_coins);

        let triggers = self.state.manual_trails.check_all(&self.state.mid_prices);

        for trigger in triggers {
            info!(
                "trail triggered: {} @{:.4} (trail={:.4})",
                trigger.coin, trigger.current_price, trigger.trail_level
            );

            let size_str = self.state.positions.iter()
                .find(|p| p.coin == trigger.coin)
                .map(|p| p.szi.clone());

            let size: rust_decimal::Decimal = match size_str.and_then(|s| s.parse::<rust_decimal::Decimal>().ok()) {
                Some(s) => s.abs(),
                None => {
                    self.set_status(&format!("{}: can't determine size", trigger.coin), true);
                    continue;
                }
            };

            let is_buy = trigger.direction == Direction::Short;
            let builder = self.builder_fee();

            match self.client
                .place_market_order_with_builder(&trigger.coin, is_buy, size, 10, builder)
                .await
            {
                Ok(result) => {
                    self.set_status(
                        &format!(
                            "Trail triggered: {} closed @{:.4} ({result:?})",
                            trigger.coin, trigger.current_price
                        ),
                        false,
                    );
                    info!("trail close executed: {} {result:?}", trigger.coin);
                }
                Err(e) => {
                    self.set_status(&format!("{}: trail close failed: {e}", trigger.coin), true);
                    error!("trail close failed for {}: {e}", trigger.coin);
                }
            }

            self.pending_refresh = true;
        }
    }

    fn switch_asset(&mut self, asset: &str) {
        let _ = self.ws_cmd_tx.send(WsCommand::Unsubscribe(
            WsSubscription::L2Book(self.state.active_asset.clone()),
        ));

        self.state.active_asset = asset.to_string();
        self.state.orderbook = None;
        self.state.chart_candles.clear();
        self.state.chart_sr_levels.clear();

        let _ = self.ws_cmd_tx.send(WsCommand::Subscribe(
            WsSubscription::L2Book(asset.to_string()),
        ));

        self.pending_refresh = true;
        info!("switched to {asset}");
    }

    async fn refresh_all(&mut self) {
        let coin = self.state.active_asset.clone();
        let now_ms = chrono::Utc::now().timestamp_millis() as u64;
        let chart_tf = self.state.chart_tf;
        let chart_start = now_ms - chart_tf.lookback_ms();

        let (state_res, orders_res, chart_res) = tokio::join!(
            self.client.get_user_state(),
            self.client.get_open_orders(),
            self.client.get_candles(&coin, chart_tf.interval(), chart_start, now_ms),
        );

        match state_res {
            Ok(state) => {
                self.state.account_value = state.margin_summary.account_value;
                self.state.margin_used = state.margin_summary.total_margin_used;
                self.state.total_ntl_pos = state.margin_summary.total_ntl_pos;

                self.state.positions = state
                    .asset_positions
                    .iter()
                    .filter(|ap| {
                        let szi: f64 = ap.position.szi.parse().unwrap_or(0.0);
                        szi.abs() > 0.0
                    })
                    .map(|ap| DisplayPosition {
                        coin: ap.position.coin.clone(),
                        szi: ap.position.szi.clone(),
                        entry_px: ap.position.entry_px.clone(),
                        mark_px: self.state.mid_prices.get(&ap.position.coin).cloned(),
                        unrealized_pnl: ap.position.unrealized_pnl.clone(),
                        return_on_equity: ap.position.return_on_equity.clone(),
                        margin_used: ap.position.margin_used.clone(),
                        leverage: format!("{}x", ap.position.leverage.value),
                    })
                    .collect();

                if !self.state.positions.is_empty() {
                    if self.state.selected_position >= self.state.positions.len() {
                        self.state.selected_position = self.state.positions.len() - 1;
                    }
                } else {
                    self.state.selected_position = 0;
                }
            }
            Err(e) => {
                error!("failed to refresh account data: {e}");
            }
        }

        match orders_res {
            Ok(orders) => {
                self.state.open_orders = orders;
            }
            Err(e) => {
                error!("failed to refresh orders: {e}");
            }
        }

        match chart_res {
            Ok(raw) => {
                let candles: Vec<crate::api::types::ParsedCandle> = raw
                    .iter()
                    .map(crate::api::types::ParsedCandle::from)
                    .collect();
                let mut sr = crate::ui::chart::detect_sr_levels(&candles, 5);
                if let Some(book) = &self.state.orderbook {
                    sr.extend(crate::ui::chart::detect_book_walls(book, 5.0));
                }
                self.state.chart_candles = candles;
                self.state.chart_sr_levels = sr;
            }
            Err(e) => {
                tracing::warn!("chart candle fetch failed: {e}");
            }
        }
    }

    async fn execute_command(&mut self, cmd: &str) {
        let parts: Vec<&str> = cmd.trim().split_whitespace().collect();
        if parts.is_empty() {
            return;
        }

        match parts[0] {
            "b" | "buy" => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                    return;
                }
                self.handle_order_command(&parts, true).await;
            }

            "s" | "sell" => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                    return;
                }
                self.handle_order_command(&parts, false).await;
            }

            "cancel" => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                    return;
                }
                if parts.get(1) == Some(&"all") {
                    match self.client.cancel_all_global().await {
                        Ok(r) => self.set_status(&format!("Cancelled {} orders", r.len()), false),
                        Err(e) => self.set_status(&format!("Error: {e}"), true),
                    }
                } else {
                    let default_coin = self.state.active_asset.clone();
                    let coin = parts.get(1).copied().unwrap_or(&default_coin);
                    match self.client.cancel_all_orders(coin).await {
                        Ok(r) => self.set_status(
                            &format!("Cancelled {} {coin} orders", r.len()),
                            false,
                        ),
                        Err(e) => self.set_status(&format!("Error: {e}"), true),
                    }
                }
            }

            "lev" | "leverage" => {
                if parts.len() < 3 {
                    self.set_status("Usage: :lev <coin> <leverage>", true);
                    return;
                }
                let coin = parts[1];
                if let Ok(lev) = parts[2].parse::<u32>() {
                    match self.client.set_leverage(coin, lev, true).await {
                        Ok(_) => self.set_status(&format!("{coin} leverage set to {lev}x"), false),
                        Err(e) => self.set_status(&format!("Error: {e}"), true),
                    }
                } else {
                    self.set_status("Invalid leverage value", true);
                }
            }

            "switch" | "sw" => {
                if let Some(coin) = parts.get(1) {
                    self.switch_asset(&coin.to_uppercase());
                } else {
                    self.set_status("Usage: :switch <coin>", true);
                }
            }

            "agent" => {
                self.activate_agent();
            }

            "trail" => {
                if self.state.readonly {
                    self.set_status("Read-only mode", true);
                    return;
                }
                self.handle_trail_command(&parts).await;
            }

            "untrail" => {
                let coin = parts.get(1)
                    .map(|s| s.to_uppercase())
                    .unwrap_or_else(|| self.state.active_asset.clone());
                if self.state.manual_trails.remove(&coin).is_some() {
                    self.set_status(&format!("Trail removed: {coin}"), false);
                } else {
                    self.set_status(&format!("No trail on {coin}"), true);
                }
            }

            "trails" => {
                if self.state.manual_trails.len() == 0 {
                    self.set_status("No active trails", false);
                } else {
                    let list: Vec<String> = self.state.manual_trails.iter()
                        .map(|(coin, t)| format!("{coin} {} @{:.2}", t.method, t.stop.trail_level))
                        .collect();
                    self.set_status(&format!("Trails: {}", list.join(", ")), false);
                }
            }

            // Strategy commands (available in full version)
            "bot" | "analyze" | "scan" | "profile" | "regime" | "set" => {
                self.set_status("Strategy commands available in the full version", true);
            }

            "help" => {
                self.state.help_mode = true;
            }

            _ => {
                self.set_status(&format!("Unknown command: {}", parts[0]), true);
            }
        }
    }

    async fn handle_order_command(&mut self, parts: &[&str], is_buy: bool) {
        if parts.len() < 3 {
            self.set_status("Usage: :b <size> [coin] <price|m>", true);
            return;
        }

        let size: rust_decimal::Decimal = match parts[1].parse() {
            Ok(s) => s,
            Err(_) => {
                self.set_status("Invalid size", true);
                return;
            }
        };

        let (coin, price_str) = if parts.len() >= 4 {
            (parts[2].to_uppercase(), parts[3])
        } else {
            (self.state.active_asset.clone(), parts[2])
        };

        let side = if is_buy { "BUY" } else { "SELL" };
        let builder = self.builder_fee();

        if price_str == "m" || price_str == "market" {
            match self.client.place_market_order_with_builder(&coin, is_buy, size, 10, builder).await {
                Ok(result) => {
                    self.set_status(&format!("{side} {size} {coin} market: {result:?}"), false);
                }
                Err(e) => self.set_status(&format!("Error: {e}"), true),
            }
        } else {
            let price: rust_decimal::Decimal = match price_str.parse() {
                Ok(p) => p,
                Err(_) => {
                    self.set_status("Invalid price", true);
                    return;
                }
            };
            match self
                .client
                .place_limit_order_with_builder(&coin, is_buy, size, price, "Gtc", false, builder)
                .await
            {
                Ok(result) => {
                    self.set_status(&format!("{side} {size} {coin} @ {price}: {result:?}"), false);
                }
                Err(e) => self.set_status(&format!("Error: {e}"), true),
            }
        }

        self.pending_refresh = true;
    }

    fn update_search_results(&mut self) {
        let query = self.state.search_input.to_uppercase();
        if query.is_empty() {
            self.state.search_results = self.state.favorites.clone();
            return;
        }
        let mut prefix: Vec<String> = Vec::new();
        let mut contains: Vec<String> = Vec::new();
        for name in &self.state.all_assets {
            let upper = name.to_uppercase();
            if upper.starts_with(&query) {
                prefix.push(name.clone());
            } else if upper.contains(&query) {
                contains.push(name.clone());
            }
        }
        prefix.extend(contains);
        prefix.truncate(15);
        self.state.search_results = prefix;
        if self.state.search_selected >= self.state.search_results.len() {
            self.state.search_selected = 0;
        }
    }

    fn open_order_modal(&mut self, is_buy: bool) {
        let coin = self.state.active_asset.clone();
        let mid = self
            .state
            .mid_prices
            .get(&coin)
            .cloned()
            .unwrap_or_default();

        self.state.order_modal = Some(OrderModal {
            is_buy,
            coin,
            size_input: String::new(),
            price_input: mid,
            field: OrderField::Size,
            reduce_only: false,
        });
    }

    async fn submit_order_modal(&mut self) {
        let modal = match self.state.order_modal.take() {
            Some(m) => m,
            None => return,
        };

        let size: rust_decimal::Decimal = match modal.size_input.parse() {
            Ok(s) if s > rust_decimal::Decimal::ZERO => s,
            _ => {
                self.set_status("Invalid size", true);
                self.state.order_modal = Some(modal);
                return;
            }
        };

        let is_market = modal.price_input == "m" || modal.price_input == "market";
        let builder = self.builder_fee();

        if is_market {
            let slippage = self.config.defaults.slippage_bps;
            let side = if modal.is_buy { "BUY" } else { "SELL" };
            match self
                .client
                .place_market_order_with_builder(&modal.coin, modal.is_buy, size, slippage, builder)
                .await
            {
                Ok(result) => {
                    self.set_status(&format!("{side} {size} {} market: {result:?}", modal.coin), false);
                }
                Err(e) => {
                    self.set_status(&format!("Error: {e}"), true);
                }
            }
        } else {
            let price: rust_decimal::Decimal = match modal.price_input.parse() {
                Ok(p) if p > rust_decimal::Decimal::ZERO => p,
                _ => {
                    self.set_status("Invalid price", true);
                    self.state.order_modal = Some(modal);
                    return;
                }
            };

            let side = if modal.is_buy { "BUY" } else { "SELL" };
            match self
                .client
                .place_limit_order_with_builder(
                    &modal.coin,
                    modal.is_buy,
                    size,
                    price,
                    "Gtc",
                    modal.reduce_only,
                    builder,
                )
                .await
            {
                Ok(result) => {
                    self.set_status(
                        &format!("{side} {size} {} @ {price}: {result:?}", modal.coin),
                        false,
                    );
                }
                Err(e) => {
                    self.set_status(&format!("Error: {e}"), true);
                }
            }
        }

        self.pending_refresh = true;
    }

    fn remove_thinking_entries(&mut self) {
        self.state
            .agent_chat_history
            .retain(|e| !matches!(e, ChatEntry::Thinking));
    }

    fn handle_mouse(&mut self, kind: MouseEventKind) {
        match kind {
            MouseEventKind::ScrollUp => {
                if self.state.bot_mode {
                    self.state.bot_log_scroll = self.state.bot_log_scroll.saturating_add(3);
                } else if self.state.agent_mode {
                    self.state.agent_scroll = self.state.agent_scroll.saturating_add(3);
                }
            }
            MouseEventKind::ScrollDown => {
                if self.state.bot_mode {
                    self.state.bot_log_scroll = self.state.bot_log_scroll.saturating_sub(3);
                } else if self.state.agent_mode {
                    self.state.agent_scroll = self.state.agent_scroll.saturating_sub(3);
                }
            }
            _ => {}
        }
    }

    fn set_status(&mut self, msg: &str, is_error: bool) {
        self.state.status_message = Some(msg.to_string());
        self.state.status_is_error = is_error;
    }

    fn builder_fee(&self) -> Option<BuilderFee> {
        self.config.builder.to_builder_fee()
    }
}
