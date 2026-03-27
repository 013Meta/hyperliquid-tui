//! HTTP client for Hyperliquid Info + Exchange endpoints.

use alloy_signer_local::PrivateKeySigner;
use anyhow::{Context, Result};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::signing;
use super::types::*;
use crate::config::{AccountConfig, AppConfig};

const MAINNET_URL: &str = "https://api.hyperliquid.xyz";
const TESTNET_URL: &str = "https://api.hyperliquid-testnet.xyz";

pub struct HyperClient {
    http: Client,
    signer: PrivateKeySigner,
    base_url: String,
    is_mainnet: bool,
    /// Master wallet address (Ledger) — used for info queries & WS.
    /// Falls back to signer address if not set.
    wallet_address: Option<String>,
    /// Vault or subaccount address — included in signing & request envelope.
    vault_address: Option<String>,
    /// HIP-3 deployer dex names to query alongside the default dex.
    dexes: Vec<String>,
    /// Cached asset metadata — loaded on init, refreshable
    meta: Arc<RwLock<Vec<AssetMeta>>>,
    /// Maps coin name → exchange asset ID.
    /// Default perps: position in universe (0, 1, 2, ...).
    /// HIP-3 dex coins: 100000 + perp_dex_index * 10000 + position_in_dex_universe.
    coin_to_asset_id: Arc<RwLock<HashMap<String, u32>>>,
}

impl HyperClient {
    pub async fn new(config: &AppConfig) -> Result<Self> {
        let private_key = config.private_key()?;
        let signer = signing::signer_from_key(&private_key)?;
        let is_mainnet = config.is_mainnet();
        let base_url = if is_mainnet { MAINNET_URL } else { TESTNET_URL };

        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()?;

        let client = Self {
            http,
            signer,
            base_url: base_url.to_string(),
            is_mainnet,
            wallet_address: config.account.wallet_address.clone(),
            vault_address: config.account.vault_address.clone(),
            dexes: config.account.dexes.clone(),
            meta: Arc::new(RwLock::new(Vec::new())),
            coin_to_asset_id: Arc::new(RwLock::new(HashMap::new())),
        };

        // Load asset metadata on startup
        client.refresh_meta().await?;

        Ok(client)
    }

    /// Create a client from an AccountConfig (used for bot's separate account).
    pub async fn from_account(account: &AccountConfig) -> Result<Self> {
        let private_key = std::env::var(&account.private_key_env).with_context(|| {
            format!("bot private key not found in env var '{}'", account.private_key_env)
        })?;
        let signer = signing::signer_from_key(&private_key)?;
        let is_mainnet = account.network == "mainnet";
        let base_url = if is_mainnet { MAINNET_URL } else { TESTNET_URL };

        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()?;

        let client = Self {
            http,
            signer,
            base_url: base_url.to_string(),
            is_mainnet,
            wallet_address: account.wallet_address.clone(),
            vault_address: account.vault_address.clone(),
            dexes: account.dexes.clone(),
            meta: Arc::new(RwLock::new(Vec::new())),
            coin_to_asset_id: Arc::new(RwLock::new(HashMap::new())),
        };

        client.refresh_meta().await?;
        Ok(client)
    }

    /// Reload asset metadata from the exchange (default perps + configured HIP-3 dexes).
    /// Computes correct asset IDs: default perps use universe index,
    /// HIP-3 dex coins use `100000 + perp_dex_index * 10000 + index_in_dex`.
    pub async fn refresh_meta(&self) -> Result<()> {
        let resp = self.info_request(&serde_json::json!({"type": "meta"})).await?;
        let meta: MetaResponse = serde_json::from_value(resp)
            .context("failed to parse meta response")?;

        let mut m = self.meta.write().await;
        let mut ids = self.coin_to_asset_id.write().await;
        *m = meta.universe.clone();
        ids.clear();

        // Default perps: asset_id = position in universe
        for (i, asset) in meta.universe.iter().enumerate() {
            ids.insert(asset.name.clone(), i as u32);
        }

        // HIP-3 dex assets: need perpDexs list to determine each dex's offset
        if !self.dexes.is_empty() {
            // Fetch the global perp dex list to determine indices
            let dex_offsets = self.compute_dex_offsets().await;

            let futures: Vec<_> = self.dexes.iter()
                .map(|dex| async move {
                    let resp = self.info_request(&serde_json::json!({"type": "meta", "dex": dex})).await;
                    (dex.clone(), resp)
                })
                .collect();

            for (dex, resp) in futures_util::future::join_all(futures).await {
                if let Ok(resp) = resp {
                    if let Ok(dex_meta) = serde_json::from_value::<MetaResponse>(resp) {
                        let offset = dex_offsets.get(&dex).copied().unwrap_or(110000);
                        tracing::info!(
                            "loaded {} assets from dex '{dex}' (offset {offset})",
                            dex_meta.universe.len()
                        );
                        for (i, asset) in dex_meta.universe.iter().enumerate() {
                            ids.insert(asset.name.clone(), offset + i as u32);
                        }
                        m.extend(dex_meta.universe);
                    }
                }
            }
        }

        tracing::info!("loaded {} assets ({} unique IDs)", m.len(), ids.len());
        Ok(())
    }

    /// Fetch perpDexs list and compute offset for each dex.
    /// Offset = 100000 + perp_dex_index * 10000 (index 0 = default dex, skipped).
    async fn compute_dex_offsets(&self) -> HashMap<String, u32> {
        let mut offsets = HashMap::new();
        match self.info_request(&serde_json::json!({"type": "perpDexs"})).await {
            Ok(resp) => {
                if let Some(dexes) = resp.as_array() {
                    // First entry is the default dex (index 0), skip it.
                    // Builder dexes start at index 1 → offset 110000.
                    for (i, dex) in dexes.iter().skip(1).enumerate() {
                        if let Some(name) = dex.get("name").and_then(|n| n.as_str()) {
                            let offset = 110000 + (i as u32) * 10000;
                            tracing::debug!("dex '{name}' → offset {offset}");
                            offsets.insert(name.to_string(), offset);
                        }
                    }
                }
            }
            Err(e) => {
                tracing::warn!("failed to fetch perpDexs: {e}, using default offsets");
                // Fallback: assign offsets sequentially for configured dexes
                for (i, dex) in self.dexes.iter().enumerate() {
                    offsets.insert(dex.clone(), 110000 + (i as u32) * 10000);
                }
            }
        }
        offsets
    }

    pub async fn meta(&self) -> Vec<AssetMeta> {
        self.meta.read().await.clone()
    }

    /// Resolve asset name → exchange asset ID, using cached mapping.
    /// Handles both default perps ("BTC") and HIP-3 dex coins ("xyz:BRENTOIL").
    pub async fn asset_index(&self, name: &str) -> Result<u32> {
        let ids = self.coin_to_asset_id.read().await;
        ids.get(name)
            .copied()
            .with_context(|| format!("unknown asset: {name}"))
    }

    /// Get size decimals for an asset.
    pub async fn sz_decimals(&self, name: &str) -> u32 {
        let meta = self.meta.read().await;
        sz_decimals(name, &meta)
    }

    // ── Info Endpoint ────────────────────────────────────────

    pub(crate) async fn info_request(&self, body: &serde_json::Value) -> Result<serde_json::Value> {
        let url = format!("{}/info", self.base_url);
        let resp = self
            .http
            .post(&url)
            .json(body)
            .send()
            .await
            .context("info request failed")?;

        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            anyhow::bail!("info request returned {status}: {text}");
        }

        serde_json::from_str(&text).context("failed to parse info response")
    }

    // ── Exchange Endpoint ────────────────────────────────────

    pub(crate) async fn exchange_request(&self, action: &ExchangeAction) -> Result<ExchangeResponse> {
        let nonce = timestamp_ms();
        let signature = signing::sign_l1_action(
            &self.signer,
            action,
            self.vault_address.as_deref(),
            nonce,
            self.is_mainnet,
        )
        .await?;

        let request = ExchangeRequest {
            action: action.clone(),
            nonce,
            signature,
            vault_address: self.vault_address.clone(),
            expires_after: None,
        };

        let url = format!("{}/exchange", self.base_url);
        if tracing::enabled!(tracing::Level::DEBUG) {
            if let Ok(body) = serde_json::to_string(&request) {
                tracing::debug!("exchange request: {body}");
            }
        }
        let resp = self
            .http
            .post(&url)
            .json(&request)
            .send()
            .await
            .context("exchange request failed")?;

        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            tracing::error!("exchange {status}: {text}");
            anyhow::bail!("exchange request returned {status}: {text}");
        }

        serde_json::from_str(&text).with_context(|| {
            format!("failed to parse exchange response: {text}")
        })
    }

    pub fn ws_url(&self) -> String {
        if self.is_mainnet {
            "wss://api.hyperliquid.xyz/ws".to_string()
        } else {
            "wss://api.hyperliquid-testnet.xyz/ws".to_string()
        }
    }

    /// Returns the address used for info queries and WS subscriptions.
    /// If a master wallet_address is configured (agent wallet setup),
    /// returns that; otherwise returns the signer's own address.
    pub fn address(&self) -> String {
        if let Some(ref addr) = self.wallet_address {
            addr.clone()
        } else {
            format!("0x{}", hex::encode(self.signer.address()))
        }
    }

    /// Returns the list of HIP-3 dex names to query.
    pub fn dexes(&self) -> &[String] {
        &self.dexes
    }

    /// Returns the vault/subaccount address if configured.
    pub fn vault_address(&self) -> Option<&str> {
        self.vault_address.as_deref()
    }
}

fn timestamp_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}
