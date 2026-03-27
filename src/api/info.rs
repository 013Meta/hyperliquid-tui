//! Info endpoint queries — all read-only market and account data.

use anyhow::{Context, Result};
use futures_util::future::join_all;
use serde_json::json;

use super::client::HyperClient;
use super::types::*;

impl HyperClient {
    /// Get all mid prices for perpetual assets, including HIP-3 dexes.
    pub async fn get_all_mids(&self) -> Result<std::collections::HashMap<String, String>> {
        let mut mids: std::collections::HashMap<String, String> = match self
            .info_request(&json!({"type": "allMids"}))
            .await
        {
            Ok(resp) => serde_json::from_value(resp).context("failed to parse allMids")?,
            Err(e) => {
                tracing::warn!("allMids default fetch failed: {e}");
                std::collections::HashMap::new()
            }
        };

        // Fetch HIP-3 dex mids in parallel (even if default fetch failed)
        if !self.dexes().is_empty() {
            let futures: Vec<_> = self.dexes().iter()
                .map(|dex| async move {
                    let resp = self.info_request(&json!({"type": "allMids", "dex": dex})).await;
                    resp
                })
                .collect();
            for (dex, result) in self.dexes().iter().zip(join_all(futures).await) {
                match result {
                    Ok(resp) => {
                        match serde_json::from_value::<std::collections::HashMap<String, String>>(resp) {
                            Ok(dex_mids) => {
                                tracing::debug!("allMids dex '{dex}': {} coins", dex_mids.len());
                                mids.extend(dex_mids);
                            }
                            Err(e) => tracing::warn!("failed to parse allMids for dex '{dex}': {e}"),
                        }
                    }
                    Err(e) => tracing::warn!("failed to fetch allMids for dex '{dex}': {e}"),
                }
            }
        }

        Ok(mids)
    }

    /// Get L2 order book for an asset.
    pub async fn get_l2_book(&self, coin: &str) -> Result<L2Book> {
        let resp = self
            .info_request(&json!({
                "type": "l2Book",
                "coin": coin
            }))
            .await?;
        serde_json::from_value(resp).context("failed to parse l2Book")
    }

    /// Get user account state for a single dex (default "" or a HIP-3 dex name).
    async fn get_user_state_for_dex(&self, dex: &str) -> Result<UserState> {
        let address = self.address();
        let resp = self
            .info_request(&json!({
                "type": "clearinghouseState",
                "user": address,
                "dex": dex
            }))
            .await?;
        serde_json::from_value(resp).context("failed to parse user state")
    }

    /// Get user state for a subaccount via the subAccounts endpoint.
    /// Queries the master (wallet_address) and extracts the matching subaccount (vault_address).
    async fn get_subaccount_state(&self) -> Result<UserState> {
        let master = self.address(); // wallet_address = master EOA
        let sub_addr = self.vault_address()
            .context("vault_address required for subaccount query")?
            .to_string();

        let resp = self.info_request(&json!({
            "type": "subAccounts",
            "user": master
        })).await?;

        let subs = resp.as_array()
            .context("subAccounts response is not an array")?;

        for sub in subs {
            let addr = sub.get("subAccountUser")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if addr.eq_ignore_ascii_case(&sub_addr) {
                if let Some(cs) = sub.get("clearinghouseState") {
                    return serde_json::from_value(cs.clone())
                        .context("failed to parse subaccount clearinghouseState");
                }
            }
        }

        anyhow::bail!("subaccount {} not found under master {}", &sub_addr, master)
    }

    /// Get user account state, aggregated across default perps + all configured HIP-3 dexes.
    /// With portfolio margin, HIP-3 dex clearinghouseState already includes the correct
    /// account value (collateral is shared), so no spot balance addition is needed.
    /// For subaccounts (vault_address set), uses the subAccounts endpoint.
    pub async fn get_user_state(&self) -> Result<UserState> {
        // If vault_address is set and different from wallet_address, this is a subaccount
        if self.vault_address().is_some() {
            return self.get_subaccount_state().await;
        }
        // Query all dexes in parallel (default "" + configured HIP-3 dexes)
        let mut all_dexes: Vec<String> = vec!["".to_string()];
        all_dexes.extend(self.dexes().iter().cloned());

        let futures: Vec<_> = all_dexes.iter()
            .map(|dex| self.get_user_state_for_dex(dex))
            .collect();
        let results = join_all(futures).await;

        // With portfolio margin, each dex returns the same shared account value.
        // Use the max account value across dexes (not sum) to avoid double-counting,
        // but merge positions and sum notional/margin from all dexes.
        let mut combined: Option<UserState> = None;
        let mut max_account_value: f64 = 0.0;

        for (i, result) in results.into_iter().enumerate() {
            let dex_label = &all_dexes[i];
            match &result {
                Ok(state) => tracing::debug!(
                    "user_state dex='{}': account_value={}",
                    dex_label, state.margin_summary.account_value
                ),
                Err(e) => tracing::debug!("user_state dex='{}': error={e}", dex_label),
            }
            if let Ok(dex_state) = result {
                let dex_val: f64 = dex_state.margin_summary.account_value.parse().unwrap_or(0.0);
                if dex_val > max_account_value {
                    max_account_value = dex_val;
                }

                match combined.as_mut() {
                    None => combined = Some(dex_state),
                    Some(ref mut base) => {
                        base.asset_positions.extend(dex_state.asset_positions);

                        let base_ntl: f64 = base.margin_summary.total_ntl_pos.parse().unwrap_or(0.0);
                        let dex_ntl: f64 = dex_state.margin_summary.total_ntl_pos.parse().unwrap_or(0.0);
                        base.margin_summary.total_ntl_pos = format!("{:.6}", base_ntl + dex_ntl);

                        let base_margin: f64 = base.margin_summary.total_margin_used.parse().unwrap_or(0.0);
                        let dex_margin: f64 = dex_state.margin_summary.total_margin_used.parse().unwrap_or(0.0);
                        base.margin_summary.total_margin_used = format!("{:.6}", base_margin + dex_margin);
                    }
                }
            }
        }

        let mut state = combined.context("failed to fetch user state from any dex")?;
        // Use the max across dexes (portfolio margin shares collateral)
        state.margin_summary.account_value = format!("{:.6}", max_account_value);

        Ok(state)
    }

    /// Get open orders for a single dex.
    async fn get_open_orders_for_dex(&self, dex: &str) -> Result<Vec<OpenOrder>> {
        let address = self.address();
        let resp = self
            .info_request(&json!({
                "type": "openOrders",
                "user": address,
                "dex": dex
            }))
            .await?;
        serde_json::from_value(resp).context("failed to parse open orders")
    }

    /// Get open orders, aggregated across default perps + all configured HIP-3 dexes.
    /// All dex queries run in parallel.
    pub async fn get_open_orders(&self) -> Result<Vec<OpenOrder>> {
        let mut combined = self.get_open_orders_for_dex("").await?;

        if !self.dexes().is_empty() {
            let futures: Vec<_> = self.dexes().iter()
                .map(|dex| self.get_open_orders_for_dex(dex))
                .collect();
            for result in join_all(futures).await {
                if let Ok(dex_orders) = result {
                    combined.extend(dex_orders);
                }
            }
        }

        Ok(combined)
    }

    /// Get candle data for an asset.
    pub async fn get_candles(
        &self,
        coin: &str,
        interval: &str,
        start_time: u64,
        end_time: u64,
    ) -> Result<Vec<Candle>> {
        let resp = self
            .info_request(&json!({
                "type": "candleSnapshot",
                "req": {
                    "coin": coin,
                    "interval": interval,
                    "startTime": start_time,
                    "endTime": end_time
                }
            }))
            .await?;
        serde_json::from_value(resp).context("failed to parse candles")
    }

    /// Get funding rates for all assets.
    pub async fn get_funding_rates(&self) -> Result<Vec<serde_json::Value>> {
        let resp: serde_json::Value = self
            .info_request(&json!({"type": "metaAndAssetCtxs"}))
            .await?;

        // Returns [meta, [assetCtx, ...]]
        if let Some(arr) = resp.as_array() {
            if arr.len() >= 2 {
                if let Some(ctxs) = arr[1].as_array() {
                    return Ok(ctxs.clone());
                }
            }
        }

        Ok(vec![])
    }

    /// Get top N assets by 24h notional volume, across default perps + HIP-3 dexes.
    pub async fn get_top_by_volume(&self, n: usize) -> Result<Vec<String>> {
        let mut volumes: Vec<(String, f64)> = Vec::new();

        // Fetch default perps
        let default_vols = self.fetch_asset_volumes("").await?;
        volumes.extend(default_vols);

        // Fetch HIP-3 dexes in parallel
        if !self.dexes().is_empty() {
            let futures: Vec<_> = self.dexes().iter()
                .map(|dex| self.fetch_asset_volumes(dex))
                .collect();
            for result in join_all(futures).await {
                if let Ok(dex_vols) = result {
                    volumes.extend(dex_vols);
                }
            }
        }

        // Sort by volume descending
        volumes.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        Ok(volumes.into_iter().take(n).map(|(name, _)| name).collect())
    }

    /// Fetch (coin, 24h_volume) pairs from metaAndAssetCtxs for a specific dex.
    async fn fetch_asset_volumes(&self, dex: &str) -> Result<Vec<(String, f64)>> {
        let mut req = json!({"type": "metaAndAssetCtxs"});
        if !dex.is_empty() {
            req["dex"] = json!(dex);
        }
        let resp: serde_json::Value = self.info_request(&req).await?;

        let mut result = Vec::new();
        let empty = vec![];
        if let Some(arr) = resp.as_array() {
            if arr.len() >= 2 {
                // arr[0] = meta with universe[], arr[1] = [assetCtx, ...]
                let names: Vec<String> = arr[0]["universe"]
                    .as_array()
                    .unwrap_or(&empty)
                    .iter()
                    .filter_map(|u| u["name"].as_str().map(String::from))
                    .collect();
                let ctxs = arr[1].as_array().unwrap_or(&empty);

                for (name, ctx) in names.into_iter().zip(ctxs.iter()) {
                    let vol = ctx["dayNtlVlm"]
                        .as_str()
                        .and_then(|s| s.parse::<f64>().ok())
                        .or_else(|| ctx["dayNtlVlm"].as_f64())
                        .unwrap_or(0.0);
                    result.push((name, vol));
                }
            }
        }

        Ok(result)
    }

    /// Get recent user fills for a single dex.
    async fn get_user_fills_for_dex(&self, dex: &str) -> Result<Vec<Fill>> {
        let address = self.address();
        let mut req = json!({
            "type": "userFills",
            "user": address
        });
        if !dex.is_empty() {
            req["dex"] = json!(dex);
        }
        let resp = self.info_request(&req).await?;
        serde_json::from_value(resp).context("failed to parse user fills")
    }

    /// Get recent user fills, aggregated across default perps + all configured HIP-3 dexes.
    /// All dex queries run in parallel.
    pub async fn get_user_fills(&self) -> Result<Vec<Fill>> {
        let mut combined = self.get_user_fills_for_dex("").await?;

        if !self.dexes().is_empty() {
            let futures: Vec<_> = self.dexes().iter()
                .map(|dex| self.get_user_fills_for_dex(dex))
                .collect();
            for result in join_all(futures).await {
                if let Ok(dex_fills) = result {
                    combined.extend(dex_fills);
                }
            }
        }

        combined.sort_by(|a, b| b.time.cmp(&a.time));
        Ok(combined)
    }

    /// Get user fills within a time range for a single dex.
    async fn get_user_fills_by_time_for_dex(
        &self,
        start_ms: u64,
        end_ms: u64,
        dex: &str,
    ) -> Result<Vec<Fill>> {
        let address = self.address();
        let mut req = json!({
            "type": "userFillsByTime",
            "user": address,
            "startTime": start_ms,
            "endTime": end_ms
        });
        if !dex.is_empty() {
            req["dex"] = json!(dex);
        }
        let resp = self.info_request(&req).await?;
        serde_json::from_value(resp).context("failed to parse user fills by time")
    }

    /// Get user fills within a time range, aggregated across all dexes.
    /// All dex queries run in parallel.
    pub async fn get_user_fills_by_time(
        &self,
        start_ms: u64,
        end_ms: u64,
    ) -> Result<Vec<Fill>> {
        let mut combined = self
            .get_user_fills_by_time_for_dex(start_ms, end_ms, "")
            .await?;

        if !self.dexes().is_empty() {
            let futures: Vec<_> = self.dexes().iter()
                .map(|dex| self.get_user_fills_by_time_for_dex(start_ms, end_ms, dex))
                .collect();
            for result in join_all(futures).await {
                if let Ok(dex_fills) = result {
                    combined.extend(dex_fills);
                }
            }
        }

        combined.sort_by(|a, b| b.time.cmp(&a.time));
        Ok(combined)
    }
}
