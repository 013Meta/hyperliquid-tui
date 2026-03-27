//! Order management — high-level operations built on top of the API client.

use anyhow::Result;
use rust_decimal::Decimal;
use tracing::info;

use crate::api::client::HyperClient;
use crate::api::exchange::OrderResult;
use crate::api::types::BuilderFee;

/// Place a bracket order: entry + stop loss + take profit.
pub async fn bracket_order(
    client: &HyperClient,
    coin: &str,
    is_buy: bool,
    size: Decimal,
    entry_price: Decimal,
    stop_loss: Decimal,
    take_profit: Decimal,
    builder: Option<BuilderFee>,
) -> Result<BracketResult> {
    // Place the entry order
    let entry_result = client
        .place_limit_order_with_builder(coin, is_buy, size, entry_price, "Gtc", false, builder.clone())
        .await?;

    let entry_oid = match &entry_result {
        OrderResult::Filled { oid, .. } | OrderResult::Resting { oid } => *oid,
        OrderResult::Error { .. } => {
            return Ok(BracketResult {
                entry: entry_result,
                stop_loss: None,
                take_profit: None,
            });
        }
    };

    // Place stop loss (opposite side, reduce only)
    let sl_result = client
        .place_trigger_order(coin, !is_buy, size, stop_loss, "sl", true, builder.clone())
        .await;

    // Place take profit (opposite side, reduce only)
    let tp_result = client
        .place_trigger_order(coin, !is_buy, size, take_profit, "tp", true, builder)
        .await;

    info!(
        "BRACKET {coin}: entry={entry_price} sl={stop_loss} tp={take_profit} oid={entry_oid}"
    );

    Ok(BracketResult {
        entry: entry_result,
        stop_loss: sl_result.ok(),
        take_profit: tp_result.ok(),
    })
}

#[derive(Debug)]
pub struct BracketResult {
    pub entry: OrderResult,
    pub stop_loss: Option<OrderResult>,
    pub take_profit: Option<OrderResult>,
}

/// Place scale-in orders: spread N orders evenly across a price range.
pub async fn scale_orders(
    client: &HyperClient,
    coin: &str,
    is_buy: bool,
    total_size: Decimal,
    price_low: Decimal,
    price_high: Decimal,
    num_orders: u32,
    builder: Option<BuilderFee>,
) -> Result<Vec<OrderResult>> {
    if num_orders == 0 {
        return Ok(vec![]);
    }

    let size_per = total_size / Decimal::from(num_orders);
    let price_step = if num_orders > 1 {
        (price_high - price_low) / Decimal::from(num_orders - 1)
    } else {
        Decimal::ZERO
    };

    let mut results = Vec::new();

    for i in 0..num_orders {
        let price = price_low + price_step * Decimal::from(i);
        let price = price.round_dp(6);

        match client
            .place_limit_order_with_builder(coin, is_buy, size_per, price, "Gtc", false, builder.clone())
            .await
        {
            Ok(result) => results.push(result),
            Err(e) => {
                tracing::warn!("scale order {i}/{num_orders} failed: {e}");
            }
        }
    }

    info!(
        "SCALE {coin} {num_orders} orders: {price_low}-{price_high} total_size={total_size}"
    );

    Ok(results)
}
