use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

// ── Asset Metadata ───────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetMeta {
    pub name: String,
    pub sz_decimals: u32,
    pub max_leverage: u32,
    pub only_isolated: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaResponse {
    pub universe: Vec<AssetMeta>,
}

// ── Order Types ──────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct OrderWire {
    pub a: u32,        // asset index
    pub b: bool,       // is_buy
    pub p: String,     // price (wire format string)
    pub s: String,     // size (wire format string)
    pub r: bool,       // reduce_only
    pub t: OrderTypeWire,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub c: Option<String>, // client order id
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum OrderTypeWire {
    Limit(LimitOrderType),
    Trigger(TriggerOrderType),
}

#[derive(Debug, Clone, Serialize)]
pub struct LimitOrderType {
    pub limit: LimitTif,
}

#[derive(Debug, Clone, Serialize)]
pub struct LimitTif {
    pub tif: String, // "Gtc", "Ioc", "Alo"
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerOrderType {
    pub trigger: TriggerParams,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerParams {
    pub trigger_px: String,
    pub is_market: bool,
    pub tpsl: String, // "tp" or "sl"
}

#[derive(Debug, Clone, Serialize)]
pub struct BuilderFee {
    pub b: String, // builder address
    pub f: u32,    // fee in tenths of basis points
}

// ── Exchange Actions ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type")]
#[serde(rename_all = "camelCase")]
pub enum ExchangeAction {
    #[serde(rename = "order")]
    Order {
        orders: Vec<OrderWire>,
        grouping: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        builder: Option<BuilderFee>,
    },
    #[serde(rename = "cancel")]
    Cancel { cancels: Vec<CancelWire> },
    #[serde(rename = "cancelByCloid")]
    CancelByCloid { cancels: Vec<CancelByCloidWire> },
    #[serde(rename = "modify")]
    Modify { oid: u64, order: OrderWire },
    #[serde(rename = "batchModify")]
    BatchModify { modifies: Vec<ModifyWire> },
    #[serde(rename = "updateLeverage")]
    UpdateLeverage {
        asset: u32,
        #[serde(rename = "isCross")]
        is_cross: bool,
        leverage: u32,
    },
    #[serde(rename = "updateIsolatedMargin")]
    UpdateIsolatedMargin {
        asset: u32,
        #[serde(rename = "isBuy")]
        is_buy: bool,
        ntli: i64, // microdollars
    },
    #[serde(rename = "scheduleCancel")]
    ScheduleCancel {
        #[serde(skip_serializing_if = "Option::is_none")]
        time: Option<u64>,
    },
    #[serde(rename = "twapOrder")]
    TwapOrder { twap: TwapWire },
    #[serde(rename = "twapCancel")]
    TwapCancel { a: u32, t: u64 },
}

#[derive(Debug, Clone, Serialize)]
pub struct CancelWire {
    pub a: u32, // asset
    pub o: u64, // order id
}

#[derive(Debug, Clone, Serialize)]
pub struct CancelByCloidWire {
    pub asset: u32,
    pub cloid: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModifyWire {
    pub oid: u64,
    pub order: OrderWire,
}

#[derive(Debug, Clone, Serialize)]
pub struct TwapWire {
    pub a: u32,   // asset
    pub b: bool,  // is_buy
    pub s: String, // size
    pub r: bool,  // reduce_only
    pub m: u32,   // duration minutes
    pub t: bool,  // randomize
}

// ── Exchange Request Envelope ────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeRequest {
    pub action: ExchangeAction,
    pub nonce: u64,
    pub signature: Signature,
    pub vault_address: Option<String>,
    pub expires_after: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Signature {
    pub r: String,
    pub s: String,
    pub v: u8,
}

// ── Exchange Responses ───────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct ExchangeResponse {
    pub status: String,
    pub response: Option<ExchangeResponseData>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ExchangeResponseData {
    Typed {
        #[serde(rename = "type")]
        response_type: String,
        data: Option<serde_json::Value>,
    },
    /// Fallback for unexpected shapes
    Raw(serde_json::Value),
}

impl ExchangeResponseData {
    pub fn data(&self) -> Option<&serde_json::Value> {
        match self {
            ExchangeResponseData::Typed { data, .. } => data.as_ref(),
            ExchangeResponseData::Raw(v) => Some(v),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct OrderStatusFilled {
    #[serde(rename = "totalSz")]
    pub total_sz: String,
    #[serde(rename = "avgPx")]
    pub avg_px: String,
    pub oid: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OrderStatusResting {
    pub oid: u64,
}

// ── Info Responses ───────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserState {
    pub margin_summary: MarginSummary,
    pub cross_margin_summary: MarginSummary,
    pub asset_positions: Vec<AssetPosition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginSummary {
    pub account_value: String,
    pub total_ntl_pos: String,
    pub total_raw_usd: String,
    pub total_margin_used: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetPosition {
    pub position: PositionData,
    #[serde(rename = "type")]
    pub position_type: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionData {
    pub coin: String,
    pub entry_px: Option<String>,
    pub leverage: LeverageInfo,
    pub liquidation_px: Option<String>,
    pub margin_used: String,
    pub position_value: String,
    pub return_on_equity: String,
    pub szi: String, // signed size (negative = short)
    pub unrealized_pnl: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeverageInfo {
    #[serde(rename = "type")]
    pub leverage_type: String,
    pub value: u32,
    pub raw_usd: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenOrder {
    pub coin: String,
    pub limit_px: String,
    pub oid: u64,
    pub side: String,
    pub sz: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct L2Book {
    pub levels: Vec<Vec<L2Level>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct L2Level {
    pub px: String,
    pub sz: String,
    pub n: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Candle {
    #[serde(rename = "t")]
    pub time: u64,
    #[serde(rename = "T")]
    pub close_time: u64,
    pub s: String, // symbol
    pub i: String, // interval
    pub o: String, // open
    pub c: String, // close
    pub h: String, // high
    pub l: String, // low
    pub v: String, // volume
    pub n: u64,    // num trades
}

/// Parsed candle with f64 values for indicator computation.
/// We use f64 here (not Decimal) because indicators are analytical,
/// not financial — precision loss is acceptable for ADX/ATR/etc.
#[derive(Debug, Clone)]
pub struct ParsedCandle {
    pub time: u64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: f64,
}

impl From<&Candle> for ParsedCandle {
    fn from(c: &Candle) -> Self {
        Self {
            time: c.time,
            o: c.o.parse().unwrap_or(0.0),
            h: c.h.parse().unwrap_or(0.0),
            l: c.l.parse().unwrap_or(0.0),
            c: c.c.parse().unwrap_or(0.0),
            v: c.v.parse().unwrap_or(0.0),
        }
    }
}

// ── Fill / Trade History ─────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fill {
    pub coin: String,
    pub px: String,
    pub sz: String,
    pub side: String, // "A" (sell) or "B" (buy)
    pub time: u64,
    pub oid: u64,
    pub closed_pnl: String,
    pub fee: String,
    pub dir: String,          // "Open Long", "Close Short", etc.
    pub start_position: String,
}

// ── WebSocket Messages ───────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct WsSubscription {
    pub method: String,
    pub subscription: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WsMessage {
    pub channel: String,
    pub data: serde_json::Value,
}

// ── Helpers ──────────────────────────────────────────────────

/// Convert a Decimal to Hyperliquid's wire format string.
/// Max 8 decimal places, trailing zeros stripped.
/// Matches the SDK's `float_to_string_for_hashing`.
pub fn decimal_to_wire(d: Decimal) -> String {
    // Round to 8 decimal places (HL wire format max precision)
    let rounded = d.round_dp(8);
    let mut s = rounded.normalize().to_string();
    // Safety: strip trailing zeros after decimal point
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        "0".to_string()
    } else {
        s
    }
}

/// Determine the asset index from name + metadata universe.
pub fn asset_index(name: &str, universe: &[AssetMeta]) -> Option<u32> {
    universe.iter().position(|a| a.name == name).map(|i| i as u32)
}

/// Get size decimals for an asset from metadata.
pub fn sz_decimals(name: &str, universe: &[AssetMeta]) -> u32 {
    universe
        .iter()
        .find(|a| a.name == name)
        .map(|a| a.sz_decimals)
        .unwrap_or(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_to_wire_precision() {
        use rust_decimal::Decimal;
        // Division produces many decimal places — must be capped at 8
        let size = Decimal::new(20497, 2) / Decimal::new(2015, 4); // 204.97 / 0.2015
        let wire = decimal_to_wire(size);
        let decimal_places = wire.find('.').map(|p| wire.len() - p - 1).unwrap_or(0);
        assert!(decimal_places <= 8, "wire has {decimal_places} decimals: {wire}");

        // Clean values
        assert_eq!(decimal_to_wire(Decimal::new(100, 0)), "100");
        assert_eq!(decimal_to_wire(Decimal::new(1005, 1)), "100.5");
        assert_eq!(decimal_to_wire(Decimal::new(0, 0)), "0");
    }

    #[test]
    fn request_json_matches_python_sdk_format() {
        let order = OrderWire {
            a: 4, b: false, p: "35.5".into(), s: "0.1".into(), r: false,
            t: OrderTypeWire::Limit(LimitOrderType { limit: LimitTif { tif: "Ioc".into() } }),
            c: None,
        };
        let request = ExchangeRequest {
            action: ExchangeAction::Order {
                orders: vec![order],
                grouping: "na".into(),
                builder: None,
            },
            nonce: 1710000000000,
            signature: Signature { r: "0xabc".into(), s: "0xdef".into(), v: 27 },
            vault_address: None,
            expires_after: None,
        };
        let v: serde_json::Value = serde_json::to_value(&request).unwrap();

        // Must always include vaultAddress and expiresAfter (even as null)
        assert!(v.get("vaultAddress").is_some(), "vaultAddress must be present");
        assert!(v.get("expiresAfter").is_some(), "expiresAfter must be present");
        assert!(v["vaultAddress"].is_null());
        assert!(v["expiresAfter"].is_null());

        // Action structure
        assert_eq!(v["action"]["type"], "order");
        assert_eq!(v["action"]["orders"][0]["a"], 4);
        assert_eq!(v["action"]["orders"][0]["t"]["limit"]["tif"], "Ioc");
    }
}
