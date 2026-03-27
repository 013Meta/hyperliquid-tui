//! Regime classification types and style profile for trade analysis.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Market regime classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Regime {
    Breakout,
    TrendingStrong,
    TrendingWeak,
    VolatileChoppy,
    Ranging,
}

impl Regime {
    pub fn short_label(&self) -> &'static str {
        match self {
            Regime::Breakout => "Break",
            Regime::TrendingStrong => "Trend-S",
            Regime::TrendingWeak => "Trend-W",
            Regime::VolatileChoppy => "Choppy",
            Regime::Ranging => "Range",
        }
    }
}

impl std::fmt::Display for Regime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.short_label())
    }
}

/// Trader style classification derived from median hold time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StyleClass {
    Scalper,    // < 5 min median hold
    DayTrader,  // 5 min – 4 hours
    SwingTrader, // > 4 hours
}

impl std::fmt::Display for StyleClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StyleClass::Scalper => write!(f, "Scalper"),
            StyleClass::DayTrader => write!(f, "DayTrader"),
            StyleClass::SwingTrader => write!(f, "SwingTrader"),
        }
    }
}

/// A percentile range (p25–p75) for an indicator value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndicatorRange {
    pub p25: f64,
    pub p75: f64,
}

impl IndicatorRange {
    pub fn new(p25: f64, p75: f64) -> Self {
        Self { p25, p75 }
    }

    pub fn center(&self) -> f64 {
        (self.p25 + self.p75) / 2.0
    }

    pub fn width(&self) -> f64 {
        (self.p75 - self.p25).abs()
    }

    /// Gaussian-like score: 1.0 at center, decays toward 0 outside range.
    pub fn score(&self, value: f64) -> f64 {
        let center = self.center();
        let half_width = self.width() / 2.0;
        if half_width <= 0.0 {
            return if (value - center).abs() < 0.001 { 1.0 } else { 0.0 };
        }
        let z = (value - center) / half_width;
        (-0.5 * z * z).exp()
    }
}

/// The "fingerprint" of a trader's winning pattern.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StyleProfile {
    // Trade metrics
    pub avg_hold_time_secs: f64,
    pub win_rate: f64,
    pub avg_winner_pct: f64,
    pub avg_loser_pct: f64,
    pub trade_count: usize,
    pub style_class: StyleClass,
    pub preferred_coins: Vec<String>,
    /// -1.0 all short .. +1.0 all long
    pub preferred_direction_bias: f64,
    // Indicator ranges during winning entries (p25–p75) — populated only with candle data
    #[serde(default)]
    pub winning_adx_range: Option<IndicatorRange>,
    #[serde(default)]
    pub winning_trend_str_range: Option<IndicatorRange>,
    #[serde(default)]
    pub winning_vol_surge_range: Option<IndicatorRange>,
    #[serde(default)]
    pub winning_atr_pct_range: Option<IndicatorRange>,
    #[serde(default)]
    pub winning_mom_1m_range: Option<IndicatorRange>,
    // How often each regime appeared in winning trades
    #[serde(default)]
    pub regime_weights: Option<HashMap<Regime, f64>>,
}

/// A reconstructed trade: entry fill(s) matched with exit fill(s).
#[derive(Debug, Clone)]
pub struct ReconstructedTrade {
    pub coin: String,
    pub direction: String, // "LONG" or "SHORT"
    pub entry_time: u64,
    pub exit_time: u64,
    pub entry_price: f64,
    pub exit_price: f64,
    pub size: f64,
    pub pnl: f64,
    pub pnl_pct: f64,
    pub hold_time_secs: f64,
    pub is_winner: bool,
}

