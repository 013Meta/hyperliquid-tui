//! ATR-based trailing stop engine with optional hard stop-loss and
//! breakeven promotion.

/// Tracks an ATR-based trailing stop for an open position.
#[derive(Debug, Clone)]
pub struct TrailingStop {
    pub asset: String,
    pub direction: Direction,
    pub entry_price: f64,
    pub atr_at_entry: f64,
    pub atr_multiplier: f64,
    pub trail_level: f64,
    /// Hard stop loss level — absolute floor, never moves
    pub hard_sl: Option<f64>,
    /// Breakeven threshold as percentage (e.g., 1.0 = 1%)
    pub breakeven_pct: f64,
    /// Whether breakeven has been triggered (stop moved to entry)
    pub breakeven_triggered: bool,
    pub highest_price: f64,
    pub lowest_price: f64,
    pub created_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Long,
    Short,
}

impl std::fmt::Display for Direction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Direction::Long => write!(f, "LONG"),
            Direction::Short => write!(f, "SHORT"),
        }
    }
}

impl TrailingStop {
    pub fn new(
        asset: String,
        direction: Direction,
        entry_price: f64,
        atr: f64,
        multiplier: f64,
    ) -> Self {
        Self::with_risk(asset, direction, entry_price, atr, multiplier, 0.0, 0.0)
    }

    /// Create with full risk parameters.
    /// `sl_multiplier`: hard SL distance = sl_multiplier * ATR (0 = disabled)
    /// `breakeven_pct`: move stop to entry when PnL >= this % (0 = disabled)
    pub fn with_risk(
        asset: String,
        direction: Direction,
        entry_price: f64,
        atr: f64,
        multiplier: f64,
        sl_multiplier: f64,
        breakeven_pct: f64,
    ) -> Self {
        let trail_distance = atr * multiplier;
        let trail_level = match direction {
            Direction::Long => entry_price - trail_distance,
            Direction::Short => entry_price + trail_distance,
        };

        // Hard stop loss — tighter than the trailing stop, never moves
        let hard_sl = if sl_multiplier > 0.0 {
            let sl_distance = atr * sl_multiplier;
            Some(match direction {
                Direction::Long => entry_price - sl_distance,
                Direction::Short => entry_price + sl_distance,
            })
        } else {
            None
        };

        Self {
            asset,
            direction,
            entry_price,
            atr_at_entry: atr,
            atr_multiplier: multiplier,
            trail_level,
            hard_sl,
            breakeven_pct,
            breakeven_triggered: false,
            highest_price: if direction == Direction::Long {
                entry_price
            } else {
                0.0
            },
            lowest_price: if direction == Direction::Short {
                entry_price
            } else {
                f64::INFINITY
            },
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs_f64(),
        }
    }

    /// Update trail based on current price. Returns true if trail level moved.
    pub fn update(&mut self, current_price: f64) -> bool {
        let old_trail = self.trail_level;
        let trail_distance = self.atr_at_entry * self.atr_multiplier;

        // Breakeven: once PnL exceeds threshold, move stop to entry price
        if !self.breakeven_triggered && self.breakeven_pct > 0.0 {
            let pnl_pct = self.unrealized_pnl_pct(current_price) * 100.0;
            if pnl_pct >= self.breakeven_pct {
                self.breakeven_triggered = true;
                // Move trail to at least breakeven (entry price)
                match self.direction {
                    Direction::Long => {
                        self.trail_level = self.trail_level.max(self.entry_price);
                    }
                    Direction::Short => {
                        self.trail_level = self.trail_level.min(self.entry_price);
                    }
                }
            }
        }

        match self.direction {
            Direction::Long => {
                self.highest_price = self.highest_price.max(current_price);
                let new_trail = self.highest_price - trail_distance;
                self.trail_level = self.trail_level.max(new_trail);
            }
            Direction::Short => {
                self.lowest_price = self.lowest_price.min(current_price);
                let new_trail = self.lowest_price + trail_distance;
                self.trail_level = self.trail_level.min(new_trail);
            }
        }

        self.trail_level != old_trail
    }

    /// Check if any stop has been triggered (hard SL or trailing).
    pub fn is_triggered(&self, current_price: f64) -> bool {
        // Hard stop loss check first
        if let Some(sl) = self.hard_sl {
            match self.direction {
                Direction::Long => {
                    if current_price <= sl {
                        return true;
                    }
                }
                Direction::Short => {
                    if current_price >= sl {
                        return true;
                    }
                }
            }
        }

        // Trailing stop check
        match self.direction {
            Direction::Long => current_price <= self.trail_level,
            Direction::Short => current_price >= self.trail_level,
        }
    }

    /// Current unrealized P&L as a ratio.
    pub fn unrealized_pnl_pct(&self, current_price: f64) -> f64 {
        match self.direction {
            Direction::Long => (current_price - self.entry_price) / self.entry_price,
            Direction::Short => (self.entry_price - current_price) / self.entry_price,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_trail_moves_up_not_down() {
        let mut ts = TrailingStop::new("BTC".into(), Direction::Long, 100.0, 5.0, 2.0);
        assert_eq!(ts.trail_level, 90.0); // 100 - 5*2

        // Price moves up → trail should follow
        assert!(ts.update(110.0));
        assert_eq!(ts.trail_level, 100.0); // 110 - 10

        // Price drops → trail should NOT drop
        assert!(!ts.update(105.0));
        assert_eq!(ts.trail_level, 100.0);
    }

    #[test]
    fn short_trail_moves_down_not_up() {
        let mut ts = TrailingStop::new("BTC".into(), Direction::Short, 100.0, 5.0, 2.0);
        assert_eq!(ts.trail_level, 110.0); // 100 + 5*2

        // Price drops → trail should follow
        assert!(ts.update(90.0));
        assert_eq!(ts.trail_level, 100.0); // 90 + 10

        // Price rises → trail should NOT rise
        assert!(!ts.update(95.0));
        assert_eq!(ts.trail_level, 100.0);
    }

    #[test]
    fn trigger_detection() {
        let ts = TrailingStop::new("BTC".into(), Direction::Long, 100.0, 5.0, 2.0);
        assert!(!ts.is_triggered(95.0));
        assert!(ts.is_triggered(90.0));
        assert!(ts.is_triggered(85.0));
    }

    #[test]
    fn hard_sl_sits_inside_trail_and_never_moves() {
        // trail = 100 - 5*3 = 85, hard SL = 100 - 5*1.5 = 92.5
        let mut ts = TrailingStop::with_risk(
            "BTC".into(), Direction::Long, 100.0, 5.0, 3.0, 1.5, 0.0,
        );
        assert_eq!(ts.hard_sl, Some(92.5));
        assert!(ts.is_triggered(92.0)); // hard SL fires before the trail
        ts.update(120.0);
        assert_eq!(ts.hard_sl, Some(92.5)); // trail moved, hard SL did not
    }

    #[test]
    fn hard_sl_short_direction() {
        let ts = TrailingStop::with_risk(
            "BTC".into(), Direction::Short, 100.0, 5.0, 3.0, 1.5, 0.0,
        );
        assert_eq!(ts.hard_sl, Some(107.5));
        assert!(ts.is_triggered(108.0));
        assert!(!ts.is_triggered(105.0));
    }

    #[test]
    fn breakeven_promotes_long_stop_to_entry() {
        // trail starts at 90; breakeven threshold 1%
        let mut ts = TrailingStop::with_risk(
            "BTC".into(), Direction::Long, 100.0, 5.0, 2.0, 0.0, 1.0,
        );
        ts.update(100.5); // +0.5% — below threshold
        assert!(!ts.breakeven_triggered);
        assert_eq!(ts.trail_level, 90.5);

        ts.update(101.0); // +1.0% — breakeven fires
        assert!(ts.breakeven_triggered);
        assert!(ts.trail_level >= 100.0);
    }

    #[test]
    fn breakeven_promotes_short_stop_to_entry() {
        let mut ts = TrailingStop::with_risk(
            "BTC".into(), Direction::Short, 100.0, 5.0, 2.0, 0.0, 1.0,
        );
        ts.update(99.0); // -1% move in our favor
        assert!(ts.breakeven_triggered);
        assert!(ts.trail_level <= 100.0);
    }

    #[test]
    fn pnl_pct_signs() {
        let long = TrailingStop::new("BTC".into(), Direction::Long, 100.0, 5.0, 2.0);
        assert!(long.unrealized_pnl_pct(110.0) > 0.0);
        assert!(long.unrealized_pnl_pct(90.0) < 0.0);
        let short = TrailingStop::new("BTC".into(), Direction::Short, 100.0, 5.0, 2.0);
        assert!(short.unrealized_pnl_pct(90.0) > 0.0);
        assert!(short.unrealized_pnl_pct(110.0) < 0.0);
    }
}
