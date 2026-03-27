//! Circuit breaker — pre-trade risk checks with liquidation-aware tiers
//! and adaptive position sizing.

use chrono::{Datelike, Utc};
use rust_decimal::Decimal;

use crate::regime::types::Regime;

#[derive(Debug, Clone)]
pub struct CircuitBreakerConfig {
    pub max_drawdown_pct: f64,
    pub max_daily_loss: Decimal,
    pub max_trades_per_day: u32,
    pub consecutive_loss_cooldown: u32,
    pub cooldown_sec: u64,
    pub max_positions: u32,
}

/// A recorded liquidation event for the rolling window.
#[derive(Debug, Clone)]
pub struct LiquidationEvent {
    pub timestamp: f64,
    pub coin: String,
    pub equity_at_liq: Decimal,
    pub regime: Option<String>,
    pub position_size_usd: Decimal,
}

/// Response tier after liquidation(s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiquidationTier {
    /// No recent liquidations
    None,
    /// First liq in 48h: 30min cooldown, 50% size reduction
    First,
    /// Second liq in 48h: 4h cooldown, 75% size reduction, max 1 position
    Second,
    /// Third+ liq in 48h: 24h halt
    Third,
}

impl std::fmt::Display for LiquidationTier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LiquidationTier::None => write!(f, "None"),
            LiquidationTier::First => write!(f, "Tier1(50%size,30m)"),
            LiquidationTier::Second => write!(f, "Tier2(25%size,4h,1pos)"),
            LiquidationTier::Third => write!(f, "Tier3(24h halt)"),
        }
    }
}

/// Streak state for adaptive position sizing.
#[derive(Debug, Clone, Copy)]
pub struct StreakState {
    pub consecutive_wins: u32,
    pub consecutive_losses: u32,
}

impl StreakState {
    /// Multiplier based on recent performance.
    /// 2+ wins → 1.2, 3+ wins → 1.5
    /// 2+ losses → 0.75, 3+ losses → 0.5
    pub fn multiplier(&self) -> f64 {
        if self.consecutive_wins >= 3 {
            1.5
        } else if self.consecutive_wins >= 2 {
            1.2
        } else if self.consecutive_losses >= 3 {
            0.5
        } else if self.consecutive_losses >= 2 {
            0.75
        } else {
            1.0
        }
    }
}

/// Regime-based position size multiplier.
pub fn regime_size_multiplier(regime: &Regime) -> f64 {
    match regime {
        Regime::Breakout => 1.0,
        Regime::TrendingStrong => 0.8,
        Regime::TrendingWeak => 0.5,
        Regime::VolatileChoppy => 0.3,
        Regime::Ranging => 0.2,
    }
}

/// Adaptive position sizing engine.
/// Returns the USD notional for a new position.
pub fn compute_position_size(
    equity: Decimal,
    risk_fraction: f64,
    regime: &Regime,
    streak: &StreakState,
    liq_size_mult: f64,
    bootstrap_threshold: Decimal,
    bootstrap_active: bool,
) -> Decimal {
    let risk_frac = Decimal::try_from(risk_fraction).unwrap_or(Decimal::new(2, 2));
    let regime_mult = Decimal::try_from(regime_size_multiplier(regime))
        .unwrap_or(Decimal::ONE);
    let streak_mult = Decimal::try_from(streak.multiplier())
        .unwrap_or(Decimal::ONE);
    let liq_mult = Decimal::try_from(liq_size_mult).unwrap_or(Decimal::ONE);

    let mut notional = equity * risk_frac * regime_mult * streak_mult * liq_mult;

    // Bootstrap mode: cap at equity * 0.05 (5%) to protect small accounts
    if bootstrap_active && equity < bootstrap_threshold {
        let cap = equity * Decimal::new(5, 2);
        notional = notional.min(cap);
    }

    // Floor: at least $1 notional (or 0 if equity is 0)
    if equity > Decimal::ZERO {
        notional.max(Decimal::ONE)
    } else {
        Decimal::ZERO
    }
}

#[derive(Debug)]
pub struct CircuitBreaker {
    config: CircuitBreakerConfig,
    bankroll: Decimal,
    high_water_mark: Decimal,
    daily_pnl: Decimal,
    daily_trades: u32,
    consecutive_losses: u32,
    consecutive_wins: u32,
    last_loss_time: f64,
    day_ordinal: u32,
    tripped: bool,
    // Liquidation tracking
    liquidation_events: Vec<LiquidationEvent>,
    liq_cooldown_until: Option<f64>,
    liq_size_reduction: f64,
    liq_max_positions_override: Option<u32>,
    /// Regime at time of most recent liquidation (block re-entry in same regime)
    liq_regime: Option<String>,
    /// Set true after a profitable session clears the size reduction
    profitable_session_since_liq: bool,
}

#[derive(Debug)]
pub struct TradeCheck {
    pub allowed: bool,
    pub reason: String,
}

const LIQ_WINDOW_SECS: f64 = 48.0 * 3600.0; // 48 hours

impl CircuitBreaker {
    pub fn new(config: CircuitBreakerConfig, initial_bankroll: Decimal) -> Self {
        Self {
            config,
            bankroll: initial_bankroll,
            high_water_mark: initial_bankroll,
            daily_pnl: Decimal::ZERO,
            daily_trades: 0,
            consecutive_losses: 0,
            consecutive_wins: 0,
            last_loss_time: 0.0,
            day_ordinal: Utc::now().ordinal(),
            tripped: false,
            liquidation_events: Vec::new(),
            liq_cooldown_until: None,
            liq_size_reduction: 1.0,
            liq_max_positions_override: None,
            liq_regime: None,
            profitable_session_since_liq: false,
        }
    }

    fn now_secs() -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64()
    }

    /// Prune liquidation events older than 48 hours.
    fn prune_liq_events(&mut self) {
        let cutoff = Self::now_secs() - LIQ_WINDOW_SECS;
        self.liquidation_events.retain(|e| e.timestamp > cutoff);
    }

    /// Current liquidation tier based on events in the rolling 48h window.
    pub fn liquidation_tier(&mut self) -> LiquidationTier {
        self.prune_liq_events();
        match self.liquidation_events.len() {
            0 => LiquidationTier::None,
            1 => LiquidationTier::First,
            2 => LiquidationTier::Second,
            _ => LiquidationTier::Third,
        }
    }

    /// Record a liquidation event and apply the appropriate response tier.
    pub fn record_liquidation(
        &mut self,
        coin: &str,
        equity: Decimal,
        regime: Option<&str>,
        position_size_usd: Decimal,
    ) {
        let now = Self::now_secs();

        self.liquidation_events.push(LiquidationEvent {
            timestamp: now,
            coin: coin.to_string(),
            equity_at_liq: equity,
            regime: regime.map(|s| s.to_string()),
            position_size_usd,
        });

        self.liq_regime = regime.map(|s| s.to_string());
        self.profitable_session_since_liq = false;

        // Apply tier response
        let tier = self.liquidation_tier();
        match tier {
            LiquidationTier::None => {} // shouldn't happen right after recording
            LiquidationTier::First => {
                self.liq_cooldown_until = Some(now + 30.0 * 60.0); // 30 min
                self.liq_size_reduction = 0.50;
                self.liq_max_positions_override = None;
            }
            LiquidationTier::Second => {
                self.liq_cooldown_until = Some(now + 4.0 * 3600.0); // 4 hours
                self.liq_size_reduction = 0.25;
                self.liq_max_positions_override = Some(1);
            }
            LiquidationTier::Third => {
                self.liq_cooldown_until = Some(now + 24.0 * 3600.0); // 24 hours
                self.liq_size_reduction = 0.0; // no trading
                self.liq_max_positions_override = Some(0);
            }
        }
    }

    /// Check if a new trade is allowed.
    /// `current_regime` is the regime of the coin being considered (for liq regime check).
    pub fn check_can_trade(
        &mut self,
        open_position_count: usize,
        current_regime: Option<&str>,
    ) -> TradeCheck {
        let now_ordinal = Utc::now().ordinal();
        let now = Self::now_secs();

        // Reset daily counters at UTC midnight
        if now_ordinal != self.day_ordinal {
            self.day_ordinal = now_ordinal;
            self.daily_pnl = Decimal::ZERO;
            self.daily_trades = 0;
            self.tripped = false;
        }

        if self.tripped {
            return TradeCheck {
                allowed: false,
                reason: "circuit breaker tripped for the day".into(),
            };
        }

        // Liquidation cooldown check
        if let Some(until) = self.liq_cooldown_until {
            if now < until {
                let remaining = (until - now) / 60.0;
                let tier = self.liquidation_tier();
                return TradeCheck {
                    allowed: false,
                    reason: format!("liq cooldown {tier} ({remaining:.0}m remaining)"),
                };
            }
        }

        // After liq cooldown expires, check regime — don't re-enter same regime
        // that caused the liquidation (until a profitable session clears it)
        if !self.profitable_session_since_liq {
            if let (Some(liq_regime), Some(curr_regime)) = (&self.liq_regime, current_regime) {
                if liq_regime == curr_regime {
                    return TradeCheck {
                        allowed: false,
                        reason: format!("blocked: same regime ({liq_regime}) as recent liquidation"),
                    };
                }
            }
        }

        // Drawdown check
        if self.high_water_mark > Decimal::ZERO {
            let drawdown = (self.high_water_mark - self.bankroll) / self.high_water_mark;
            let max_dd = Decimal::try_from(self.config.max_drawdown_pct).unwrap_or(Decimal::ONE);
            if drawdown >= max_dd {
                self.tripped = true;
                return TradeCheck {
                    allowed: false,
                    reason: format!("drawdown {drawdown} >= {max_dd}"),
                };
            }
        }

        // Daily loss
        if self.daily_pnl <= -self.config.max_daily_loss {
            self.tripped = true;
            return TradeCheck {
                allowed: false,
                reason: format!(
                    "daily loss ${} >= ${}",
                    self.daily_pnl.abs(),
                    self.config.max_daily_loss
                ),
            };
        }

        // Daily trade limit
        if self.daily_trades >= self.config.max_trades_per_day {
            return TradeCheck {
                allowed: false,
                reason: format!("daily trade limit ({})", self.config.max_trades_per_day),
            };
        }

        // Consecutive loss cooldown
        if self.consecutive_losses >= self.config.consecutive_loss_cooldown {
            let elapsed = now - self.last_loss_time;
            if elapsed < self.config.cooldown_sec as f64 {
                let remaining = self.config.cooldown_sec as f64 - elapsed;
                return TradeCheck {
                    allowed: false,
                    reason: format!("loss cooldown ({remaining:.0}s remaining)"),
                };
            }
        }

        // Max concurrent positions (with liq override)
        let max_pos = self
            .liq_max_positions_override
            .unwrap_or(self.config.max_positions) as usize;
        if open_position_count >= max_pos {
            return TradeCheck {
                allowed: false,
                reason: format!("max positions ({max_pos})"),
            };
        }

        TradeCheck {
            allowed: true,
            reason: "ok".into(),
        }
    }

    pub fn record_trade(&mut self) {
        self.daily_trades += 1;
    }

    pub fn record_result(&mut self, pnl: Decimal) {
        self.daily_pnl += pnl;
        self.bankroll += pnl;

        if pnl >= Decimal::ZERO {
            self.consecutive_losses = 0;
            self.consecutive_wins += 1;
            self.high_water_mark = self.high_water_mark.max(self.bankroll);
            // A profitable trade after liquidation clears the regime block
            // and size reduction persists until a profitable *session* (daily_pnl > 0)
            if self.daily_pnl > Decimal::ZERO && !self.profitable_session_since_liq {
                self.profitable_session_since_liq = true;
                self.liq_size_reduction = 1.0;
                self.liq_max_positions_override = None;
                self.liq_regime = None;
            }
        } else {
            self.consecutive_losses += 1;
            self.consecutive_wins = 0;
            self.last_loss_time = Self::now_secs();
        }
    }

    /// Size multiplier from liquidation tier (1.0 = full, 0.5 = halved, etc.)
    pub fn liq_size_multiplier(&self) -> f64 {
        self.liq_size_reduction
    }

    /// Current streak state for adaptive sizing.
    pub fn streak(&self) -> StreakState {
        StreakState {
            consecutive_wins: self.consecutive_wins,
            consecutive_losses: self.consecutive_losses,
        }
    }

    // Accessors for UI display
    pub fn bankroll(&self) -> Decimal { self.bankroll }
    pub fn daily_pnl(&self) -> Decimal { self.daily_pnl }
    pub fn daily_trades(&self) -> u32 { self.daily_trades }
    pub fn consecutive_losses(&self) -> u32 { self.consecutive_losses }
    pub fn consecutive_wins(&self) -> u32 { self.consecutive_wins }
    pub fn is_tripped(&self) -> bool { self.tripped }
    pub fn recent_liquidations(&self) -> usize { self.liquidation_events.len() }

    pub fn set_max_positions(&mut self, n: u32) {
        self.config.max_positions = n;
    }

    pub fn drawdown_pct(&self) -> f64 {
        if self.high_water_mark == Decimal::ZERO {
            return 0.0;
        }
        let dd = (self.high_water_mark - self.bankroll) / self.high_water_mark;
        dd.try_into().unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_cb() -> CircuitBreaker {
        let config = CircuitBreakerConfig {
            max_drawdown_pct: 0.10,
            max_daily_loss: Decimal::new(50, 0),
            max_trades_per_day: 20,
            consecutive_loss_cooldown: 3,
            cooldown_sec: 300,
            max_positions: 3,
        };
        CircuitBreaker::new(config, Decimal::new(1000, 0))
    }

    #[test]
    fn liq_tier_escalation() {
        let mut cb = make_cb();
        assert_eq!(cb.liquidation_tier(), LiquidationTier::None);

        cb.record_liquidation("CL", Decimal::new(500, 0), Some("Break"), Decimal::new(200, 0));
        assert_eq!(cb.liquidation_tier(), LiquidationTier::First);
        assert!((cb.liq_size_multiplier() - 0.5).abs() < 0.01);

        cb.record_liquidation("CL", Decimal::new(300, 0), Some("Break"), Decimal::new(100, 0));
        assert_eq!(cb.liquidation_tier(), LiquidationTier::Second);
        assert!((cb.liq_size_multiplier() - 0.25).abs() < 0.01);

        cb.record_liquidation("CL", Decimal::new(200, 0), Some("Choppy"), Decimal::new(50, 0));
        assert_eq!(cb.liquidation_tier(), LiquidationTier::Third);
        assert!((cb.liq_size_multiplier()).abs() < 0.01);
    }

    #[test]
    fn liq_cooldown_blocks_trading() {
        let mut cb = make_cb();
        cb.record_liquidation("CL", Decimal::new(500, 0), Some("Break"), Decimal::new(200, 0));
        // Should be in cooldown
        let check = cb.check_can_trade(0, Some("Trend-S"));
        assert!(!check.allowed);
        assert!(check.reason.contains("liq cooldown"));
    }

    #[test]
    fn profitable_session_clears_liq_state() {
        let mut cb = make_cb();
        cb.record_liquidation("CL", Decimal::new(500, 0), Some("Break"), Decimal::new(200, 0));
        // Clear cooldown manually for test
        cb.liq_cooldown_until = None;
        // Record enough profit to make daily_pnl positive
        cb.record_result(Decimal::new(100, 0));
        assert!(cb.profitable_session_since_liq);
        assert!((cb.liq_size_multiplier() - 1.0).abs() < 0.01);
    }

    #[test]
    fn streak_multipliers() {
        let s = StreakState { consecutive_wins: 3, consecutive_losses: 0 };
        assert!((s.multiplier() - 1.5).abs() < 0.01);

        let s = StreakState { consecutive_wins: 2, consecutive_losses: 0 };
        assert!((s.multiplier() - 1.2).abs() < 0.01);

        let s = StreakState { consecutive_wins: 0, consecutive_losses: 3 };
        assert!((s.multiplier() - 0.5).abs() < 0.01);

        let s = StreakState { consecutive_wins: 0, consecutive_losses: 2 };
        assert!((s.multiplier() - 0.75).abs() < 0.01);

        let s = StreakState { consecutive_wins: 1, consecutive_losses: 0 };
        assert!((s.multiplier() - 1.0).abs() < 0.01);
    }

    #[test]
    fn regime_multipliers() {
        assert!((regime_size_multiplier(&Regime::Breakout) - 1.0).abs() < 0.01);
        assert!((regime_size_multiplier(&Regime::TrendingStrong) - 0.8).abs() < 0.01);
        assert!((regime_size_multiplier(&Regime::TrendingWeak) - 0.5).abs() < 0.01);
        assert!((regime_size_multiplier(&Regime::VolatileChoppy) - 0.3).abs() < 0.01);
        assert!((regime_size_multiplier(&Regime::Ranging) - 0.2).abs() < 0.01);
    }

    #[test]
    fn adaptive_sizing_basic() {
        let equity = Decimal::new(1000, 0);
        let streak = StreakState { consecutive_wins: 0, consecutive_losses: 0 };
        let size = compute_position_size(
            equity, 0.02, &Regime::Breakout, &streak, 1.0,
            Decimal::new(500, 0), false,
        );
        // 1000 * 0.02 * 1.0 * 1.0 * 1.0 = 20
        assert_eq!(size, Decimal::new(20, 0));
    }

    #[test]
    fn adaptive_sizing_with_regime_and_streak() {
        let equity = Decimal::new(1000, 0);
        let streak = StreakState { consecutive_wins: 3, consecutive_losses: 0 };
        let size = compute_position_size(
            equity, 0.02, &Regime::TrendingStrong, &streak, 1.0,
            Decimal::new(500, 0), false,
        );
        // 1000 * 0.02 * 0.8 * 1.5 * 1.0 = 24
        assert_eq!(size, Decimal::new(24, 0));
    }

    #[test]
    fn adaptive_sizing_after_liq() {
        let equity = Decimal::new(1000, 0);
        let streak = StreakState { consecutive_wins: 0, consecutive_losses: 0 };
        let size = compute_position_size(
            equity, 0.02, &Regime::Breakout, &streak, 0.5,
            Decimal::new(500, 0), false,
        );
        // 1000 * 0.02 * 1.0 * 1.0 * 0.5 = 10
        assert_eq!(size, Decimal::new(10, 0));
    }

    #[test]
    fn bootstrap_mode_caps_size() {
        let equity = Decimal::new(200, 0); // below 500 threshold
        let streak = StreakState { consecutive_wins: 3, consecutive_losses: 0 };
        let size = compute_position_size(
            equity, 0.05, &Regime::Breakout, &streak, 1.0,
            Decimal::new(500, 0), true,
        );
        // Uncapped: 200 * 0.05 * 1.0 * 1.5 = 15
        // Cap: 200 * 0.05 = 10
        assert_eq!(size, Decimal::new(10, 0));
    }
}
