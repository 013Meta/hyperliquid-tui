//! WebSocket manager for real-time market data and user updates.

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::collections::HashSet;
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{error, info, warn};

use super::types::WsMessage;

/// Events pushed from the WebSocket to the app.
#[derive(Debug, Clone)]
pub enum WsEvent {
    /// L2 order book update for a coin
    L2Book {
        coin: String,
        data: serde_json::Value,
    },
    /// Trade occurred
    Trade {
        coin: String,
        data: serde_json::Value,
    },
    /// User order status update
    OrderUpdate(serde_json::Value),
    /// User fill
    UserFill(serde_json::Value),
    /// All mid-prices update
    AllMids(HashMap<String, String>),
    /// Real-time account state (clearinghouse + open orders + spot) via webData2
    WebData2 {
        clearinghouse_state: serde_json::Value,
        open_orders: Vec<serde_json::Value>,
        spot_state: Option<serde_json::Value>,
    },
    /// Connection status change
    Connected,
    Disconnected,
}

/// Commands sent to the WebSocket task.
#[derive(Debug)]
pub enum WsCommand {
    Subscribe(WsSubscription),
    Unsubscribe(WsSubscription),
    Shutdown,
}

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub enum WsSubscription {
    L2Book(String),      // coin
    Trades(String),      // coin
    AllMids,             // all mid-prices
    OrderUpdates,        // user order updates
    UserFills,           // user fills
    WebData2,            // real-time account state (replaces polling)
}

/// Spawn the WebSocket manager as a background task.
/// Returns channels for events (rx) and commands (tx).
pub fn spawn_ws_manager(
    ws_url: String,
    user_address: String,
) -> (mpsc::UnboundedReceiver<WsEvent>, mpsc::UnboundedSender<WsCommand>) {
    let (event_tx, event_rx) = mpsc::unbounded_channel();
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();

    tokio::spawn(ws_loop(ws_url, user_address, event_tx, cmd_rx));

    (event_rx, cmd_tx)
}

async fn ws_loop(
    ws_url: String,
    user_address: String,
    event_tx: mpsc::UnboundedSender<WsEvent>,
    mut cmd_rx: mpsc::UnboundedReceiver<WsCommand>,
) {
    let mut active_subs: HashSet<WsSubscription> = HashSet::new();
    let mut backoff_ms: u64 = 1000;

    loop {
        info!("connecting to WebSocket: {ws_url}");

        match connect_async(&ws_url).await {
            Ok((ws_stream, _)) => {
                backoff_ms = 1000; // Reset backoff on success
                let _ = event_tx.send(WsEvent::Connected);

                let (mut write, mut read) = ws_stream.split();

                // Resubscribe to all active subscriptions
                for sub in &active_subs {
                    let msg = sub_to_ws_message(sub, &user_address);
                    if let Ok(text) = serde_json::to_string(&msg) {
                        let _ = write.send(Message::Text(text.into())).await;
                    }
                }

                loop {
                    tokio::select! {
                        // Incoming WS message
                        msg = read.next() => {
                            match msg {
                                Some(Ok(Message::Text(text))) => {
                                    match serde_json::from_str::<WsMessage>(&text) {
                                        Ok(ws_msg) => {
                                            if let Some(event) = parse_ws_message(ws_msg) {
                                                let _ = event_tx.send(event);
                                            }
                                        }
                                        Err(_) => {
                                            // Log unparseable messages (subscriptionResponse, etc)
                                            let preview: String = text.chars().take(200).collect();
                                            info!("ws non-channel msg: {preview}");
                                        }
                                    }
                                }
                                Some(Ok(Message::Ping(data))) => {
                                    let _ = write.send(Message::Pong(data)).await;
                                }
                                Some(Err(e)) => {
                                    warn!("WebSocket error: {e}");
                                    break;
                                }
                                None => {
                                    warn!("WebSocket stream ended");
                                    break;
                                }
                                _ => {}
                            }
                        }

                        // Command from app
                        cmd = cmd_rx.recv() => {
                            match cmd {
                                Some(WsCommand::Subscribe(sub)) => {
                                    let msg = sub_to_ws_message(&sub, &user_address);
                                    if let Ok(text) = serde_json::to_string(&msg) {
                                        let _ = write.send(Message::Text(text.into())).await;
                                    }
                                    active_subs.insert(sub);
                                }
                                Some(WsCommand::Unsubscribe(sub)) => {
                                    let msg = unsub_to_ws_message(&sub, &user_address);
                                    if let Ok(text) = serde_json::to_string(&msg) {
                                        let _ = write.send(Message::Text(text.into())).await;
                                    }
                                    active_subs.remove(&sub);
                                }
                                Some(WsCommand::Shutdown) | None => {
                                    info!("WebSocket shutdown requested");
                                    return;
                                }
                            }
                        }
                    }
                }

                let _ = event_tx.send(WsEvent::Disconnected);
            }
            Err(e) => {
                error!("WebSocket connection failed: {e}");
            }
        }

        // Exponential backoff for reconnection
        info!("reconnecting in {backoff_ms}ms...");
        tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
        backoff_ms = (backoff_ms * 2).min(30_000);
    }
}

fn sub_to_ws_message(sub: &WsSubscription, user_address: &str) -> serde_json::Value {
    match sub {
        WsSubscription::L2Book(coin) => json!({
            "method": "subscribe",
            "subscription": {"type": "l2Book", "coin": coin}
        }),
        WsSubscription::Trades(coin) => json!({
            "method": "subscribe",
            "subscription": {"type": "trades", "coin": coin}
        }),
        WsSubscription::AllMids => json!({
            "method": "subscribe",
            "subscription": {"type": "allMids"}
        }),
        WsSubscription::OrderUpdates => json!({
            "method": "subscribe",
            "subscription": {"type": "orderUpdates", "user": user_address}
        }),
        WsSubscription::UserFills => json!({
            "method": "subscribe",
            "subscription": {"type": "userFills", "user": user_address}
        }),
        WsSubscription::WebData2 => json!({
            "method": "subscribe",
            "subscription": {"type": "webData2", "user": user_address}
        }),
    }
}

fn unsub_to_ws_message(sub: &WsSubscription, user_address: &str) -> serde_json::Value {
    match sub {
        WsSubscription::L2Book(coin) => json!({
            "method": "unsubscribe",
            "subscription": {"type": "l2Book", "coin": coin}
        }),
        WsSubscription::Trades(coin) => json!({
            "method": "unsubscribe",
            "subscription": {"type": "trades", "coin": coin}
        }),
        WsSubscription::AllMids => json!({
            "method": "unsubscribe",
            "subscription": {"type": "allMids"}
        }),
        WsSubscription::OrderUpdates => json!({
            "method": "unsubscribe",
            "subscription": {"type": "orderUpdates", "user": user_address}
        }),
        WsSubscription::UserFills => json!({
            "method": "unsubscribe",
            "subscription": {"type": "userFills", "user": user_address}
        }),
        WsSubscription::WebData2 => json!({
            "method": "unsubscribe",
            "subscription": {"type": "webData2", "user": user_address}
        }),
    }
}

fn parse_ws_message(msg: WsMessage) -> Option<WsEvent> {
    match msg.channel.as_str() {
        "l2Book" => {
            let coin = msg.data.get("coin")?.as_str()?.to_string();
            Some(WsEvent::L2Book { coin, data: msg.data })
        }
        "trades" => {
            // trades come as array, extract coin from first trade
            let trades = msg.data.as_array()?;
            let coin = trades.first()?.get("coin")?.as_str()?.to_string();
            Some(WsEvent::Trade { coin, data: msg.data })
        }
        "allMids" => {
            // data: {"mids": {"BTC": "12345.6", "ETH": "789.0", ...}}
            let mids_val = msg.data.get("mids")?;
            let mids: HashMap<String, String> =
                serde_json::from_value(mids_val.clone()).ok()?;
            Some(WsEvent::AllMids(mids))
        }
        "orderUpdates" => Some(WsEvent::OrderUpdate(msg.data)),
        "userFills" => Some(WsEvent::UserFill(msg.data)),
        "webData2" => {
            // webData2 pushes: { clearinghouseState: {...}, openOrders: [...], spotState: {...}, ... }
            let cs = msg.data.get("clearinghouseState").cloned()
                .unwrap_or(serde_json::Value::Null);
            let orders = msg.data.get("openOrders")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let spot = msg.data.get("spotState").cloned();
            info!("webData2 received: cs_null={}, orders_len={}, has_spot={}", cs.is_null(), orders.len(), spot.is_some());
            Some(WsEvent::WebData2 {
                clearinghouse_state: cs,
                open_orders: orders,
                spot_state: spot,
            })
        }
        other => {
            info!("ws unhandled channel: {other}");
            None
        }
    }
}
