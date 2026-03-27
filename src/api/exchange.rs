//! Exchange endpoint — order placement, cancellation, modification.

use anyhow::{Context, Result};
use futures_util::future::join_all;
use rust_decimal::Decimal;
use tracing::info;

use super::client::HyperClient;
use super::types::*;

/// Result of placing an order — simplified for consumption.
#[derive(Debug, Clone)]
pub enum OrderResult {
    Filled { oid: u64, avg_px: String, total_sz: String },
    Resting { oid: u64 },
    Error { message: String },
}

impl HyperClient {
    /// Place a limit order (GTC, IOC, or ALO).
    pub async fn place_limit_order(
        &self,
        coin: &str,
        is_buy: bool,
        size: Decimal,
        price: Decimal,
        tif: &str, // "Gtc", "Ioc", "Alo"
        reduce_only: bool,
    ) -> Result<OrderResult> {
        self.place_limit_order_with_builder(coin, is_buy, size, price, tif, reduce_only, None)
            .await
    }

    /// Place a limit order with optional builder fee.
    pub async fn place_limit_order_with_builder(
        &self,
        coin: &str,
        is_buy: bool,
        size: Decimal,
        price: Decimal,
        tif: &str, // "Gtc", "Ioc", "Alo"
        reduce_only: bool,
        builder: Option<BuilderFee>,
    ) -> Result<OrderResult> {
        let asset_idx = self.asset_index(coin).await?;

        let order = OrderWire {
            a: asset_idx,
            b: is_buy,
            p: decimal_to_wire(price),
            s: decimal_to_wire(size),
            r: reduce_only,
            t: OrderTypeWire::Limit(LimitOrderType {
                limit: LimitTif { tif: tif.to_string() },
            }),
            c: None,
        };

        let action = ExchangeAction::Order {
            orders: vec![order],
            grouping: "na".to_string(),
            builder,
        };

        let side = if is_buy { "BUY" } else { "SELL" };
        info!("{side} {coin} size={size} price={price} tif={tif} reduce_only={reduce_only}");

        let resp = self.exchange_request(&action).await?;
        parse_order_response(resp)
    }

    /// Place a market order (IOC with slippage).
    pub async fn place_market_order(
        &self,
        coin: &str,
        is_buy: bool,
        size: Decimal,
        slippage_bps: u32,
    ) -> Result<OrderResult> {
        self.place_market_order_with_builder(coin, is_buy, size, slippage_bps, None)
            .await
    }

    /// Place a market order with optional builder fee.
    pub async fn place_market_order_with_builder(
        &self,
        coin: &str,
        is_buy: bool,
        size: Decimal,
        slippage_bps: u32,
        builder: Option<BuilderFee>,
    ) -> Result<OrderResult> {
        // Get current mid price and apply slippage
        let mids = self.get_all_mids().await?;
        let mid_str = mids
            .get(coin)
            .with_context(|| format!("no mid price for {coin}"))?;
        let mid: Decimal = mid_str
            .parse()
            .with_context(|| format!("invalid mid price: {mid_str}"))?;

        let slippage = Decimal::new(slippage_bps as i64, 4); // bps to decimal
        let price = if is_buy {
            mid * (Decimal::ONE + slippage)
        } else {
            mid * (Decimal::ONE - slippage)
        };

        // Round price: 5 significant figures, then (6 - sz_decimals) decimal places
        // Matches Python SDK: round(float(f"{px:.5g}"), 6 - sz_decimals)
        let sz_dec = self.sz_decimals(coin).await;
        let price = round_price_hl(price, sz_dec);

        self.place_limit_order_with_builder(coin, is_buy, size, price, "Ioc", false, builder)
            .await
    }

    /// Place a trigger order (stop loss or take profit).
    pub async fn place_trigger_order(
        &self,
        coin: &str,
        is_buy: bool,
        size: Decimal,
        trigger_px: Decimal,
        tpsl: &str, // "tp" or "sl"
        reduce_only: bool,
        builder: Option<BuilderFee>,
    ) -> Result<OrderResult> {
        let asset_idx = self.asset_index(coin).await?;
        let sz_dec = self.sz_decimals(coin).await;
        let trigger_px = round_price_hl(trigger_px, sz_dec);

        let order = OrderWire {
            a: asset_idx,
            b: is_buy,
            p: decimal_to_wire(trigger_px),
            s: decimal_to_wire(size),
            r: reduce_only,
            t: OrderTypeWire::Trigger(TriggerOrderType {
                trigger: TriggerParams {
                    trigger_px: decimal_to_wire(trigger_px),
                    is_market: true,
                    tpsl: tpsl.to_string(),
                },
            }),
            c: None,
        };

        let action = ExchangeAction::Order {
            orders: vec![order],
            grouping: "na".to_string(),
            builder,
        };

        info!(
            "TRIGGER {coin} {} size={size} trigger={trigger_px} tpsl={tpsl}",
            if is_buy { "BUY" } else { "SELL" }
        );

        let resp = self.exchange_request(&action).await?;
        parse_order_response(resp)
    }

    /// Cancel a single order by OID.
    pub async fn cancel_order(&self, coin: &str, oid: u64) -> Result<ExchangeResponse> {
        let asset_idx = self.asset_index(coin).await?;

        let action = ExchangeAction::Cancel {
            cancels: vec![CancelWire { a: asset_idx, o: oid }],
        };

        info!("CANCEL {coin} oid={oid}");
        self.exchange_request(&action).await
    }

    /// Cancel all open orders for a specific coin (parallel).
    pub async fn cancel_all_orders(&self, coin: &str) -> Result<Vec<ExchangeResponse>> {
        let orders = self.get_open_orders().await?;

        let futures: Vec<_> = orders.iter()
            .filter(|o| o.coin == coin)
            .map(|o| self.cancel_order(coin, o.oid))
            .collect();

        let mut results = Vec::new();
        for result in join_all(futures).await {
            match result {
                Ok(resp) => results.push(resp),
                Err(e) => tracing::warn!("failed to cancel order: {e}"),
            }
        }

        Ok(results)
    }

    /// Cancel ALL open orders across all assets (parallel).
    pub async fn cancel_all_global(&self) -> Result<Vec<ExchangeResponse>> {
        let orders = self.get_open_orders().await?;

        let futures: Vec<_> = orders.iter()
            .map(|o| self.cancel_order(&o.coin, o.oid))
            .collect();

        let mut results = Vec::new();
        for result in join_all(futures).await {
            match result {
                Ok(resp) => results.push(resp),
                Err(e) => tracing::warn!("failed to cancel order: {e}"),
            }
        }

        Ok(results)
    }

    /// Modify an existing order.
    pub async fn modify_order(
        &self,
        coin: &str,
        oid: u64,
        is_buy: bool,
        new_size: Decimal,
        new_price: Decimal,
        tif: &str,
        reduce_only: bool,
    ) -> Result<ExchangeResponse> {
        let asset_idx = self.asset_index(coin).await?;

        let order = OrderWire {
            a: asset_idx,
            b: is_buy,
            p: decimal_to_wire(new_price),
            s: decimal_to_wire(new_size),
            r: reduce_only,
            t: OrderTypeWire::Limit(LimitOrderType {
                limit: LimitTif { tif: tif.to_string() },
            }),
            c: None,
        };

        let action = ExchangeAction::Modify { oid, order };

        info!("MODIFY {coin} oid={oid} size={new_size} price={new_price}");
        self.exchange_request(&action).await
    }

    /// Set leverage for an asset.
    pub async fn set_leverage(
        &self,
        coin: &str,
        leverage: u32,
        is_cross: bool,
    ) -> Result<ExchangeResponse> {
        let asset_idx = self.asset_index(coin).await?;

        let action = ExchangeAction::UpdateLeverage {
            asset: asset_idx,
            is_cross,
            leverage,
        };

        info!("LEVERAGE {coin} {leverage}x cross={is_cross}");
        self.exchange_request(&action).await
    }

    /// Schedule cancel (dead man's switch).
    pub async fn schedule_cancel(&self, time: Option<u64>) -> Result<ExchangeResponse> {
        let action = ExchangeAction::ScheduleCancel { time };
        info!("SCHEDULE_CANCEL time={time:?}");
        self.exchange_request(&action).await
    }

    /// Place a TWAP order.
    pub async fn place_twap(
        &self,
        coin: &str,
        is_buy: bool,
        size: Decimal,
        duration_minutes: u32,
        randomize: bool,
    ) -> Result<ExchangeResponse> {
        let asset_idx = self.asset_index(coin).await?;

        let action = ExchangeAction::TwapOrder {
            twap: TwapWire {
                a: asset_idx,
                b: is_buy,
                s: decimal_to_wire(size),
                r: false,
                m: duration_minutes,
                t: randomize,
            },
        };

        info!(
            "TWAP {coin} {} size={size} duration={duration_minutes}min",
            if is_buy { "BUY" } else { "SELL" }
        );
        self.exchange_request(&action).await
    }
}

// ── Helpers ──────────────────────────────────────────────────

fn parse_order_response(resp: ExchangeResponse) -> Result<OrderResult> {
    if resp.status != "ok" {
        // Include the response body for better error diagnostics
        let detail = resp.response
            .and_then(|r| r.data().map(|d| d.to_string()))
            .unwrap_or_default();
        return Ok(OrderResult::Error {
            message: if detail.is_empty() {
                format!("status: {}", resp.status)
            } else {
                format!("status: {} — {}", resp.status, detail)
            },
        });
    }

    let data = resp
        .response
        .and_then(|r| r.data().cloned())
        .unwrap_or(serde_json::Value::Null);

    let statuses = data
        .get("statuses")
        .and_then(|s| s.as_array())
        .cloned()
        .unwrap_or_default();

    if statuses.is_empty() {
        return Ok(OrderResult::Error {
            message: "no statuses in response".to_string(),
        });
    }

    let status = &statuses[0];

    if let Some(filled) = status.get("filled") {
        Ok(OrderResult::Filled {
            oid: filled.get("oid").and_then(|o| o.as_u64()).unwrap_or(0),
            avg_px: filled
                .get("avgPx")
                .and_then(|p| p.as_str())
                .unwrap_or("0")
                .to_string(),
            total_sz: filled
                .get("totalSz")
                .and_then(|s| s.as_str())
                .unwrap_or("0")
                .to_string(),
        })
    } else if let Some(resting) = status.get("resting") {
        Ok(OrderResult::Resting {
            oid: resting.get("oid").and_then(|o| o.as_u64()).unwrap_or(0),
        })
    } else if let Some(error) = status.get("error") {
        Ok(OrderResult::Error {
            message: error.as_str().unwrap_or("unknown error").to_string(),
        })
    } else {
        Ok(OrderResult::Error {
            message: format!("unexpected status: {status}"),
        })
    }
}

/// Round price to match Hyperliquid's tick size rules.
/// Public so the bot can pre-round trigger prices.
/// Python SDK: round(float(f"{px:.5g}"), 6 - sz_decimals)
/// 1. Round to 5 significant figures
/// 2. Then round to (6 - sz_decimals) decimal places
pub fn round_price_hl(price: Decimal, sz_decimals: u32) -> Decimal {
    use rust_decimal::prelude::*;

    // Step 1: Round to 5 significant figures
    // Find the number of digits before the decimal point to determine sig fig rounding
    let px_f64: f64 = price.to_string().parse().unwrap_or(0.0);
    if px_f64 == 0.0 {
        return Decimal::ZERO;
    }
    let magnitude = px_f64.abs().log10().floor() as i32;
    // For 5 sig figs: round to (5 - 1 - magnitude) decimal places
    // e.g. 72030.5 → magnitude=4 → round to 0 dp → 72031
    // e.g. 0.08938 → magnitude=-2 → round to 6 dp
    let sig_dp = (4 - magnitude).max(0) as u32;
    let sig5 = price.round_dp(sig_dp);

    // Step 2: Round to max_decimals = 6 - sz_decimals
    let max_dp = 6u32.saturating_sub(sz_decimals);
    sig5.round_dp(max_dp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_round_price_hl() {
        // BTC: sz_decimals=5, max_dp=1
        assert_eq!(round_price_hl(Decimal::from_str("72102.1234").unwrap(), 5), Decimal::from_str("72102.0").unwrap());
        assert_eq!(round_price_hl(Decimal::from_str("72030.5").unwrap(), 5), Decimal::from_str("72030.0").unwrap());

        // ETH: sz_decimals=4, max_dp=2
        assert_eq!(round_price_hl(Decimal::from_str("2135.5678").unwrap(), 4), Decimal::from_str("2135.60").unwrap());

        // SOL: sz_decimals=2, max_dp=4
        assert_eq!(round_price_hl(Decimal::from_str("187.1234").unwrap(), 2), Decimal::from_str("187.12").unwrap());

        // DYDX: sz_decimals=1, max_dp=5
        assert_eq!(round_price_hl(Decimal::from_str("0.089383").unwrap(), 1), Decimal::from_str("0.08938").unwrap());
    }
}
