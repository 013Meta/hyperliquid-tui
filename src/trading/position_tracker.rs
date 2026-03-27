//! Tracks open positions with their associated trailing stops.

use rust_decimal::Decimal;
use std::collections::HashMap;

use super::trailing_stop::{Direction, TrailingStop};

/// An open position with its trailing stop and metadata.
#[derive(Debug, Clone)]
pub struct TrackedPosition {
    pub asset: String,
    pub direction: Direction,
    pub entry_price: f64,
    pub size: Decimal,
    pub size_usd: Decimal,
    pub trailing_stop: TrailingStop,
    /// Exchange order ID for the stop loss trigger order
    pub sl_order_id: Option<u64>,
    pub entry_time: f64,
    /// Metadata from the signal that triggered this entry
    pub signal_meta: HashMap<String, String>,
}

/// Manages all tracked positions from the momentum strategy.
#[derive(Debug, Default)]
pub struct PositionTracker {
    positions: HashMap<String, TrackedPosition>,
}

impl PositionTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, pos: TrackedPosition) {
        self.positions.insert(pos.asset.clone(), pos);
    }

    pub fn remove(&mut self, asset: &str) -> Option<TrackedPosition> {
        self.positions.remove(asset)
    }

    pub fn get(&self, asset: &str) -> Option<&TrackedPosition> {
        self.positions.get(asset)
    }

    pub fn get_mut(&mut self, asset: &str) -> Option<&mut TrackedPosition> {
        self.positions.get_mut(asset)
    }

    pub fn contains(&self, asset: &str) -> bool {
        self.positions.contains_key(asset)
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &TrackedPosition)> {
        self.positions.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut TrackedPosition)> {
        self.positions.iter_mut()
    }

    pub fn assets(&self) -> Vec<String> {
        self.positions.keys().cloned().collect()
    }
}
