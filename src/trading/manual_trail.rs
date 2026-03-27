//! Manual trailing stops — attachable to any position via hotkey or command.

use std::collections::HashMap;

use super::trailing_stop::{Direction, TrailingStop};

/// How the trail distance is determined.
#[derive(Debug, Clone)]
pub enum TrailMethod {
    /// ATR-based: distance = multiplier * ATR(14) on 5m candles.
    Atr { multiplier: f64 },
    /// Percentage: distance = pct% of entry price.
    Percent { pct: f64 },
    /// Fixed dollar amount from peak.
    Fixed { distance: f64 },
}

impl std::fmt::Display for TrailMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrailMethod::Atr { multiplier } => write!(f, "ATR {multiplier:.1}x"),
            TrailMethod::Percent { pct } => write!(f, "{pct:.1}%"),
            TrailMethod::Fixed { distance } => write!(f, "${distance:.2}"),
        }
    }
}

/// A manually-attached trailing stop on a position.
#[derive(Debug, Clone)]
pub struct ManualTrail {
    pub coin: String,
    pub method: TrailMethod,
    pub stop: TrailingStop,
}

/// Manages all manually-attached trailing stops.
#[derive(Debug, Default)]
pub struct ManualTrailManager {
    trails: HashMap<String, ManualTrail>,
}

/// A triggered trail event — position needs to be closed.
#[derive(Debug)]
pub struct TrailTrigger {
    pub coin: String,
    pub direction: Direction,
    pub trail_level: f64,
    pub current_price: f64,
}

impl ManualTrailManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attach a trailing stop to a position.
    pub fn add(&mut self, trail: ManualTrail) {
        self.trails.insert(trail.coin.clone(), trail);
    }

    /// Remove a trailing stop.
    pub fn remove(&mut self, coin: &str) -> Option<ManualTrail> {
        self.trails.remove(coin)
    }

    /// Check if a coin has an active trail.
    pub fn get(&self, coin: &str) -> Option<&ManualTrail> {
        self.trails.get(coin)
    }

    /// Number of active trails.
    pub fn len(&self) -> usize {
        self.trails.len()
    }

    /// Update all trails with current prices and return any that triggered.
    pub fn check_all(&mut self, mids: &HashMap<String, String>) -> Vec<TrailTrigger> {
        let mut triggered = Vec::new();

        for trail in self.trails.values_mut() {
            let current_price = match mids.get(&trail.coin).and_then(|p| p.parse::<f64>().ok()) {
                Some(p) => p,
                None => continue,
            };

            trail.stop.update(current_price);

            if trail.stop.is_triggered(current_price) {
                triggered.push(TrailTrigger {
                    coin: trail.coin.clone(),
                    direction: trail.stop.direction,
                    trail_level: trail.stop.trail_level,
                    current_price,
                });
            }
        }

        // Remove triggered trails
        for t in &triggered {
            self.trails.remove(&t.coin);
        }

        triggered
    }

    /// Iterate over all active trails.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &ManualTrail)> {
        self.trails.iter()
    }

    /// Remove trails for positions that no longer exist.
    pub fn prune(&mut self, active_coins: &[String]) {
        self.trails.retain(|coin, _| active_coins.contains(coin));
    }
}

/// Compute the trail distance for a given method and entry price.
/// For ATR, the `atr_value` parameter must be pre-computed.
pub fn compute_trail_distance(method: &TrailMethod, entry_price: f64, atr_value: f64) -> f64 {
    match method {
        TrailMethod::Atr { multiplier } => atr_value * multiplier,
        TrailMethod::Percent { pct } => entry_price * (pct / 100.0),
        TrailMethod::Fixed { distance } => *distance,
    }
}
