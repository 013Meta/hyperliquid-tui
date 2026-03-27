//! Average True Range — Wilder's smoothing.
//! Used for trailing stop distance calculation.

use crate::api::types::ParsedCandle;

/// Compute ATR using Wilder's smoothing (EMA with alpha = 1/period).
/// Returns 0.0 if insufficient data.
pub fn compute(candles: &[ParsedCandle], period: usize) -> f64 {
    if candles.len() < period + 1 {
        return 0.0;
    }

    let tr_list: Vec<f64> = candles
        .windows(2)
        .map(|w| {
            let (prev, curr) = (&w[0], &w[1]);
            let hl = curr.h - curr.l;
            let hc = (curr.h - prev.c).abs();
            let lc = (curr.l - prev.c).abs();
            hl.max(hc).max(lc)
        })
        .collect();

    if tr_list.len() < period {
        return if tr_list.is_empty() {
            0.0
        } else {
            tr_list.iter().sum::<f64>() / tr_list.len() as f64
        };
    }

    // Initial ATR = SMA of first `period` TRs
    let mut atr: f64 = tr_list[..period].iter().sum::<f64>() / period as f64;
    let alpha = 1.0 / period as f64;

    // Wilder's smoothing for remaining
    for tr in &tr_list[period..] {
        atr = atr * (1.0 - alpha) + tr * alpha;
    }

    atr
}

/// Compute ATR as a percentage of the last close price.
/// Normalizes ATR for cross-asset comparison (BTC $60k vs HYPE $15).
pub fn compute_pct(candles: &[ParsedCandle], period: usize) -> f64 {
    let atr = compute(candles, period);
    let last_close = candles.last().map(|c| c.c).unwrap_or(0.0);
    if last_close > 0.0 {
        atr / last_close
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_candle(o: f64, h: f64, l: f64, c: f64) -> ParsedCandle {
        ParsedCandle { time: 0, o, h, l, c, v: 100.0 }
    }

    #[test]
    fn insufficient_data_returns_zero() {
        let candles = vec![make_candle(100.0, 105.0, 95.0, 102.0)];
        assert_eq!(compute(&candles, 14), 0.0);
    }

    #[test]
    fn basic_atr_calculation() {
        // Generate enough candles for ATR(3)
        let candles = vec![
            make_candle(100.0, 110.0, 90.0, 105.0),
            make_candle(105.0, 115.0, 95.0, 110.0),
            make_candle(110.0, 120.0, 100.0, 115.0),
            make_candle(115.0, 125.0, 105.0, 120.0),
            make_candle(120.0, 130.0, 110.0, 125.0),
        ];
        let atr = compute(&candles, 3);
        assert!(atr > 0.0, "ATR should be positive");
    }
}
