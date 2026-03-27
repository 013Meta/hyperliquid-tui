//! Channel protocol and display types for the momentum bot.

use crate::api::types::ParsedCandle;

/// Trend direction from multi-timeframe momentum scoring.
/// (Full indicator implementation is in the private repository.)
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrendDirection {
    Up,
    Down,
    None,
}

impl std::fmt::Display for TrendDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrendDirection::Up => write!(f, "▲"),
            TrendDirection::Down => write!(f, "▼"),
            TrendDirection::None => write!(f, "—"),
        }
    }
}

/// Execution mode for the bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotMode {
    /// Fully automatic — enters and exits without confirmation.
    Auto,
    /// Signals require manual confirmation before execution.
    Semi,
    /// Watch-only — scans and logs but never places orders.
    Monitor,
}

impl BotMode {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "auto" => BotMode::Auto,
            "monitor" => BotMode::Monitor,
            _ => BotMode::Semi,
        }
    }
}

impl std::fmt::Display for BotMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BotMode::Auto => write!(f, "Auto"),
            BotMode::Semi => write!(f, "Semi"),
            BotMode::Monitor => write!(f, "Monitor"),
        }
    }
}

/// Bot status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotStatus {
    Stopped,
    Running,
    Paused,
}

impl std::fmt::Display for BotStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BotStatus::Stopped => write!(f, "STOPPED"),
            BotStatus::Running => write!(f, "RUNNING"),
            BotStatus::Paused => write!(f, "PAUSED"),
        }
    }
}

/// A live config update sent to the running bot task.
#[derive(Debug, Clone)]
pub enum ConfigUpdate {
    Mode(String),
    MinAdx(f64),
    MinTrendStrength(f64),
    MinVolSurge(f64),
    AtrMultiplier(f64),
    SizeUsd(rust_decimal::Decimal),
    MaxPositions(u32),
    LoopInterval(u64),
    MaxFlips(u32),
}

/// Commands sent from the UI thread to the bot task.
#[derive(Debug)]
pub enum BotCommand {
    Start,
    Stop,
    Pause,
    Resume,
    ConfirmSignal(String),   // coin name
    RejectSignal(String),    // coin name
    UpdateConfig(ConfigUpdate),
    LoadProfile(crate::regime::types::StyleProfile),
    SetCoins(Vec<String>),
    SetMatchThreshold(f64),
    /// Close a specific bot position by coin name (from UI).
    ClosePosition(String),
    /// Inject a log message from outside the bot task (e.g. background analyze).
    InjectLog(LogLevel, String),
}

/// Events sent from the bot task to the UI thread.
#[derive(Debug, Clone)]
pub enum BotEvent {
    StateUpdate(BotSnapshot),
    Log(BotLogEntry),
    SignalPending(EntrySignal),
    StatusChange(BotStatus),
    Error(String),
}

/// Current settings snapshot for UI display.
#[derive(Debug, Clone, Default)]
pub struct BotSettingsSnapshot {
    pub min_adx: f64,
    pub min_trend_strength: f64,
    pub min_vol_surge: f64,
    pub atr_multiplier: f64,
    pub size_usd: String,
    pub max_positions: u32,
    pub loop_interval_sec: u64,
    pub max_flips: u32,
}

/// Full snapshot of bot state for UI rendering.
#[derive(Debug, Clone, Default)]
pub struct BotSnapshot {
    pub status: String,
    pub mode: String,
    pub cycle: u64,
    pub scanner_rows: Vec<CoinScanRow>,
    pub position_rows: Vec<BotPositionRow>,
    // Circuit breaker stats
    pub bankroll: String,
    pub daily_pnl: String,
    pub daily_trades: String,
    pub consecutive_losses: u32,
    pub consecutive_wins: u32,
    pub drawdown_pct: String,
    pub cb_tripped: bool,
    // Liquidation tracking
    pub liq_tier: String,
    pub liq_size_mult: String,
    pub recent_liquidations: usize,
    // Pending signals (semi mode)
    pub pending_signals: Vec<EntrySignal>,
    // Current settings
    pub settings: BotSettingsSnapshot,
    // Regime / profile
    pub profile_loaded: bool,
    pub profile_summary: Option<String>,
}

/// One row in the scanner table.
#[derive(Debug, Clone)]
pub struct CoinScanRow {
    pub coin: String,
    pub trend_dir: TrendDirection,
    pub strength: f64,
    pub adx: f64,
    pub adx_15m: f64,
    pub adx_1h: f64,
    pub adx_4h: f64,
    pub adx_1d: f64,
    pub vol_surge: f64,
    pub signal: Option<String>, // "LONG", "SHORT", or None
    pub regime: Option<String>,    // "Trend-S", "Break", etc.
    pub match_score: Option<f64>,  // 0.0-1.0
    pub atr_pct: Option<f64>,
}

/// One row in the bot positions table.
#[derive(Debug, Clone)]
pub struct BotPositionRow {
    pub coin: String,
    pub direction: String,
    pub entry_price: f64,
    pub current_price: f64,
    pub trail_level: f64,
    pub pnl_pct: f64,
    pub hold_time_secs: f64,
}

/// A pending entry signal.
#[derive(Debug, Clone)]
pub struct EntrySignal {
    pub coin: String,
    pub direction: String,
    pub trend_strength: f64,
    pub adx: f64,
    pub vol_surge: f64,
    pub price: f64,
    pub atr_pct: f64,
    pub regime: Option<String>,
    pub match_score: Option<f64>,
}

/// Log severity levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Signal,
    Entry,
    Exit,
    Warning,
    Error,
}

impl std::fmt::Display for LogLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LogLevel::Info => write!(f, "INFO"),
            LogLevel::Signal => write!(f, "SIGNAL"),
            LogLevel::Entry => write!(f, "ENTRY"),
            LogLevel::Exit => write!(f, "EXIT"),
            LogLevel::Warning => write!(f, "WARN"),
            LogLevel::Error => write!(f, "ERROR"),
        }
    }
}

/// A single log entry for the event log panel.
#[derive(Debug, Clone)]
pub struct BotLogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub message: String,
}

/// Candle data for all timeframes for a single coin.
pub struct CandleSet {
    pub candles_1m: Vec<ParsedCandle>,
    pub candles_5m: Vec<ParsedCandle>,
    pub candles_15m: Vec<ParsedCandle>,
    pub candles_30m: Vec<ParsedCandle>,
    pub candles_1h: Vec<ParsedCandle>,
    pub candles_4h: Vec<ParsedCandle>,
    pub candles_1d: Vec<ParsedCandle>,
}
