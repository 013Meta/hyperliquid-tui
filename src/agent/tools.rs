//! Agent tool definitions and dispatch — calls HyperClient methods.

use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

use crate::api::client::HyperClient;
use super::types::ToolDefinition;

/// Return all tool definitions for the Claude system prompt.
pub fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "get_positions".into(),
            description: "Get current open positions with entry price, size, PnL, and leverage.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        },
        ToolDefinition {
            name: "get_open_orders".into(),
            description: "Get all resting/open orders with coin, side, size, and limit price.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        },
        ToolDefinition {
            name: "get_account_summary".into(),
            description: "Get account value, margin used, total notional position, and equity.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        },
        ToolDefinition {
            name: "get_trade_history".into(),
            description: "Get recent trade fills. Optionally filter by coin.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "coin": {
                        "type": "string",
                        "description": "Optional coin to filter fills (e.g. 'BTC', 'ETH')"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Max number of fills to return (default 20)"
                    }
                },
                "required": []
            }),
        },
        ToolDefinition {
            name: "get_candles".into(),
            description: "Get OHLCV candle data for an asset and timeframe.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "coin": {
                        "type": "string",
                        "description": "Asset name (e.g. 'BTC', 'ETH')"
                    },
                    "interval": {
                        "type": "string",
                        "description": "Candle interval: '1m','5m','15m','1h','4h','1d'"
                    },
                    "lookback_hours": {
                        "type": "number",
                        "description": "Hours of history to fetch (default 24)"
                    }
                },
                "required": ["coin", "interval"]
            }),
        },
        ToolDefinition {
            name: "get_orderbook".into(),
            description: "Get L2 order book (bids and asks) for an asset.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "coin": {
                        "type": "string",
                        "description": "Asset name (e.g. 'BTC')"
                    }
                },
                "required": ["coin"]
            }),
        },
        ToolDefinition {
            name: "get_mid_prices".into(),
            description: "Get current mid prices for all perpetual assets.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        },
        ToolDefinition {
            name: "get_funding_rates".into(),
            description: "Get current funding rates for all perpetual assets.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        },
        ToolDefinition {
            name: "calculate_risk_reward".into(),
            description: "Calculate risk:reward ratio from entry, stop loss, and take profit prices.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "entry": {
                        "type": "number",
                        "description": "Entry price"
                    },
                    "stop": {
                        "type": "number",
                        "description": "Stop loss price"
                    },
                    "target": {
                        "type": "number",
                        "description": "Take profit / target price"
                    },
                    "side": {
                        "type": "string",
                        "description": "'long' or 'short'"
                    }
                },
                "required": ["entry", "stop", "target", "side"]
            }),
        },
        ToolDefinition {
            name: "calculate_position_size".into(),
            description: "Calculate position size for a given risk percentage and stop distance.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "risk_pct": {
                        "type": "number",
                        "description": "Risk as % of account (e.g. 1.0 for 1%)"
                    },
                    "entry": {
                        "type": "number",
                        "description": "Entry price"
                    },
                    "stop": {
                        "type": "number",
                        "description": "Stop loss price"
                    }
                },
                "required": ["risk_pct", "entry", "stop"]
            }),
        },
    ]
}

/// Execute a tool by name with the given input, using the HyperClient.
pub async fn dispatch(
    client: &Arc<HyperClient>,
    tool_name: &str,
    input: &serde_json::Value,
) -> Result<String> {
    match tool_name {
        "get_positions" => {
            let state = client.get_user_state().await?;
            let positions: Vec<serde_json::Value> = state
                .asset_positions
                .iter()
                .filter(|ap| {
                    let szi: f64 = ap.position.szi.parse().unwrap_or(0.0);
                    szi.abs() > 0.0
                })
                .map(|ap| {
                    let p = &ap.position;
                    json!({
                        "coin": p.coin,
                        "size": p.szi,
                        "entry_price": p.entry_px,
                        "unrealized_pnl": p.unrealized_pnl,
                        "return_on_equity": p.return_on_equity,
                        "margin_used": p.margin_used,
                        "leverage": format!("{}x {}", p.leverage.value, p.leverage.leverage_type),
                        "liquidation_price": p.liquidation_px,
                    })
                })
                .collect();

            if positions.is_empty() {
                Ok("No open positions.".to_string())
            } else {
                Ok(serde_json::to_string_pretty(&positions)?)
            }
        }

        "get_open_orders" => {
            let orders = client.get_open_orders().await?;
            if orders.is_empty() {
                Ok("No open orders.".to_string())
            } else {
                let formatted: Vec<serde_json::Value> = orders
                    .iter()
                    .map(|o| {
                        json!({
                            "coin": o.coin,
                            "side": o.side,
                            "size": o.sz,
                            "limit_price": o.limit_px,
                            "oid": o.oid,
                        })
                    })
                    .collect();
                Ok(serde_json::to_string_pretty(&formatted)?)
            }
        }

        "get_account_summary" => {
            let state = client.get_user_state().await?;
            let summary = json!({
                "account_value": state.margin_summary.account_value,
                "total_margin_used": state.margin_summary.total_margin_used,
                "total_notional_position": state.margin_summary.total_ntl_pos,
                "total_raw_usd": state.margin_summary.total_raw_usd,
                "num_positions": state.asset_positions.iter()
                    .filter(|ap| ap.position.szi.parse::<f64>().unwrap_or(0.0).abs() > 0.0)
                    .count(),
            });
            Ok(serde_json::to_string_pretty(&summary)?)
        }

        "get_trade_history" => {
            let coin_filter = input.get("coin").and_then(|v| v.as_str());
            let limit = input
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20) as usize;

            let mut fills = client.get_user_fills().await?;

            if let Some(coin) = coin_filter {
                let coin_upper = coin.to_uppercase();
                fills.retain(|f| f.coin == coin_upper);
            }

            fills.truncate(limit);

            if fills.is_empty() {
                Ok("No fills found.".to_string())
            } else {
                let formatted: Vec<serde_json::Value> = fills
                    .iter()
                    .map(|f| {
                        json!({
                            "coin": f.coin,
                            "side": if f.side == "B" { "Buy" } else { "Sell" },
                            "direction": f.dir,
                            "price": f.px,
                            "size": f.sz,
                            "closed_pnl": f.closed_pnl,
                            "fee": f.fee,
                            "time": f.time,
                        })
                    })
                    .collect();
                Ok(serde_json::to_string_pretty(&formatted)?)
            }
        }

        "get_candles" => {
            let coin = input
                .get("coin")
                .and_then(|v| v.as_str())
                .unwrap_or("BTC");
            let interval = input
                .get("interval")
                .and_then(|v| v.as_str())
                .unwrap_or("1h");
            let lookback_hours = input
                .get("lookback_hours")
                .and_then(|v| v.as_f64())
                .unwrap_or(24.0);

            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64;
            let start_ms = now_ms - (lookback_hours * 3_600_000.0) as u64;

            let candles = client.get_candles(coin, interval, start_ms, now_ms).await?;

            // Summarize — return last N candles
            let last = candles.iter().rev().take(50).rev().collect::<Vec<_>>();
            let formatted: Vec<serde_json::Value> = last
                .iter()
                .map(|c| {
                    json!({
                        "time": c.time,
                        "open": c.o,
                        "high": c.h,
                        "low": c.l,
                        "close": c.c,
                        "volume": c.v,
                    })
                })
                .collect();
            Ok(serde_json::to_string_pretty(&formatted)?)
        }

        "get_orderbook" => {
            let coin = input
                .get("coin")
                .and_then(|v| v.as_str())
                .unwrap_or("BTC");

            let book = client.get_l2_book(coin).await?;
            // levels[0] = asks, levels[1] = bids (or vice versa depending on API)
            let formatted = json!({
                "coin": coin,
                "asks": book.levels.first().map(|lvls| {
                    lvls.iter().take(10).map(|l| json!({"px": l.px, "sz": l.sz, "n": l.n})).collect::<Vec<_>>()
                }).unwrap_or_default(),
                "bids": book.levels.get(1).map(|lvls| {
                    lvls.iter().take(10).map(|l| json!({"px": l.px, "sz": l.sz, "n": l.n})).collect::<Vec<_>>()
                }).unwrap_or_default(),
            });
            Ok(serde_json::to_string_pretty(&formatted)?)
        }

        "get_mid_prices" => {
            // Fetch mids and positions in parallel
            let (mids_res, state_res) = tokio::join!(
                client.get_all_mids(),
                client.get_user_state(),
            );
            let mids = mids_res?;
            // Return only the top assets to avoid flooding Claude's context.
            // Include all assets with positions, plus popular ones.
            let state = state_res.ok();
            let position_coins: Vec<String> = state
                .iter()
                .flat_map(|s| s.asset_positions.iter())
                .filter(|ap| ap.position.szi.parse::<f64>().unwrap_or(0.0).abs() > 0.0)
                .map(|ap| ap.position.coin.clone())
                .collect();

            let mut filtered: std::collections::BTreeMap<&String, &String> =
                std::collections::BTreeMap::new();
            for (coin, price) in &mids {
                if position_coins.contains(coin)
                    || ["BTC", "ETH", "SOL", "HYPE", "DOGE", "XRP", "AVAX", "ARB", "OP", "SUI",
                        "LINK", "WIF", "PEPE", "TIA", "JUP", "ONDO", "AAVE", "NEAR", "ADA", "DOT"]
                        .contains(&coin.as_str())
                {
                    filtered.insert(coin, price);
                }
            }
            // If the filtered set is too small, return all (e.g., HIP-3 dex)
            if filtered.len() < 5 {
                Ok(serde_json::to_string_pretty(&mids)?)
            } else {
                Ok(serde_json::to_string_pretty(&filtered)?)
            }
        }

        "get_funding_rates" => {
            let rates = client.get_funding_rates().await?;
            // rates is Vec<Value> of assetCtx objects
            let meta = client.meta().await;
            let formatted: Vec<serde_json::Value> = rates
                .iter()
                .enumerate()
                .filter_map(|(i, ctx)| {
                    let funding = ctx.get("funding")?.as_str()?;
                    let name = meta.get(i).map(|m| m.name.as_str()).unwrap_or("?");
                    Some(json!({
                        "coin": name,
                        "funding_rate": funding,
                        "open_interest": ctx.get("openInterest").and_then(|v| v.as_str()).unwrap_or("0"),
                    }))
                })
                .collect();
            Ok(serde_json::to_string_pretty(&formatted)?)
        }

        "calculate_risk_reward" => {
            let entry = input.get("entry").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let stop = input.get("stop").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let target = input.get("target").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let side = input
                .get("side")
                .and_then(|v| v.as_str())
                .unwrap_or("long");

            if entry <= 0.0 {
                return Ok("Error: entry price must be > 0".to_string());
            }

            let (risk, reward) = if side == "long" {
                ((entry - stop).abs(), (target - entry).abs())
            } else {
                ((stop - entry).abs(), (entry - target).abs())
            };

            let rr_ratio = if risk > 0.0 { reward / risk } else { 0.0 };

            let result = json!({
                "entry": entry,
                "stop_loss": stop,
                "target": target,
                "side": side,
                "risk_per_unit": format!("{risk:.4}"),
                "reward_per_unit": format!("{reward:.4}"),
                "risk_reward_ratio": format!("1:{rr_ratio:.2}"),
                "risk_pct": format!("{:.2}%", (risk / entry) * 100.0),
                "reward_pct": format!("{:.2}%", (reward / entry) * 100.0),
            });
            Ok(serde_json::to_string_pretty(&result)?)
        }

        "calculate_position_size" => {
            let risk_pct = input
                .get("risk_pct")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0);
            let entry = input.get("entry").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let stop = input.get("stop").and_then(|v| v.as_f64()).unwrap_or(0.0);

            // Get account value for calculation
            let state = client.get_user_state().await?;
            let account_value: f64 = state
                .margin_summary
                .account_value
                .parse()
                .unwrap_or(0.0);

            let risk_amount = account_value * (risk_pct / 100.0);
            let stop_distance = (entry - stop).abs();
            let position_size = if stop_distance > 0.0 {
                risk_amount / stop_distance
            } else {
                0.0
            };
            let notional = position_size * entry;

            let result = json!({
                "account_value": format!("{account_value:.2}"),
                "risk_pct": format!("{risk_pct:.1}%"),
                "risk_amount_usd": format!("{risk_amount:.2}"),
                "entry": entry,
                "stop": stop,
                "stop_distance": format!("{stop_distance:.4}"),
                "position_size": format!("{position_size:.4}"),
                "notional_usd": format!("{notional:.2}"),
            });
            Ok(serde_json::to_string_pretty(&result)?)
        }

        _ => Ok(format!("Unknown tool: {tool_name}")),
    }
}

/// Create a short summary of tool input for display.
pub fn input_summary(tool_name: &str, input: &serde_json::Value) -> String {
    match tool_name {
        "get_trade_history" => {
            let coin = input.get("coin").and_then(|v| v.as_str()).unwrap_or("all");
            format!("coin={coin}")
        }
        "get_candles" => {
            let coin = input.get("coin").and_then(|v| v.as_str()).unwrap_or("?");
            let interval = input.get("interval").and_then(|v| v.as_str()).unwrap_or("?");
            format!("{coin} {interval}")
        }
        "get_orderbook" => {
            let coin = input.get("coin").and_then(|v| v.as_str()).unwrap_or("?");
            coin.to_string()
        }
        "calculate_risk_reward" => {
            let entry = input.get("entry").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let stop = input.get("stop").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let target = input.get("target").and_then(|v| v.as_f64()).unwrap_or(0.0);
            format!("entry={entry} stop={stop} target={target}")
        }
        "calculate_position_size" => {
            let risk = input.get("risk_pct").and_then(|v| v.as_f64()).unwrap_or(0.0);
            format!("risk={risk}%")
        }
        _ => String::new(),
    }
}

/// Create a short summary of tool result for display.
pub fn result_summary(_tool_name: &str, result: &str) -> String {
    // Truncate long results for display — use char boundary, not byte boundary
    if result.len() <= 200 {
        result.to_string()
    } else {
        let truncated: String = result.chars().take(200).collect();
        format!("{truncated}...")
    }
}
