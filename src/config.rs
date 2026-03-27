use anyhow::{Context, Result};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub account: AccountConfig,
    #[serde(default)]
    pub defaults: DefaultsConfig,
    #[serde(default)]
    pub risk: RiskConfig,
    #[serde(default)]
    pub hotkeys: HotkeyConfig,
    #[serde(default)]
    pub favorites: FavoritesConfig,
    #[serde(default)]
    pub agent: AgentConfig,
    #[serde(default)]
    pub builder: BuilderConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountConfig {
    /// Environment variable name holding the private key
    #[serde(default = "default_key_env")]
    pub private_key_env: String,
    /// "mainnet" or "testnet" — overridden by --testnet flag
    #[serde(default = "default_network")]
    pub network: String,
    /// Master wallet address (e.g. your Ledger address).
    /// Required when using an agent wallet — info queries and WS
    /// subscriptions use this address instead of the signer's address.
    #[serde(default)]
    pub wallet_address: Option<String>,
    /// Vault or subaccount address (if trading on behalf of one).
    /// Included in the signing payload and exchange request envelope.
    #[serde(default)]
    pub vault_address: Option<String>,
    /// HIP-3 deployer dex names to query (e.g. ["xyz"]).
    /// Positions/orders on these dexes are fetched alongside the default perp dex.
    #[serde(default)]
    pub dexes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultsConfig {
    /// Default active asset on startup
    #[serde(default = "default_asset")]
    pub asset: String,
    /// Default leverage
    #[serde(default = "default_leverage")]
    pub leverage: u32,
    /// Market order slippage tolerance in basis points
    #[serde(default = "default_slippage")]
    pub slippage_bps: u32,
    /// Default notional size in USD for quick orders
    #[serde(default = "default_size_usd")]
    pub default_size_usd: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskConfig {
    /// Maximum single position notional in USD
    #[serde(default = "default_max_position")]
    pub max_position_usd: Decimal,
    /// Maximum daily loss before lockout
    #[serde(default = "default_max_daily_loss")]
    pub max_daily_loss_usd: Decimal,
    /// Maximum number of simultaneous open positions
    #[serde(default = "default_max_open")]
    pub max_open_positions: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyConfig {
    #[serde(default = "default_buy_key")]
    pub buy: String,
    #[serde(default = "default_sell_key")]
    pub sell: String,
    #[serde(default = "default_cancel_key")]
    pub cancel: String,
    #[serde(default = "default_cancel_all_key")]
    pub cancel_all: String,
    #[serde(default = "default_flatten_key")]
    pub flatten: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoritesConfig {
    #[serde(default = "default_favorites")]
    pub assets: Vec<String>,
}

/// Claude agent configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    /// Environment variable name holding the Anthropic API key.
    #[serde(default = "default_agent_key_env")]
    pub api_key_env: String,
    /// Claude model to use.
    #[serde(default = "default_agent_model")]
    pub model: String,
    /// Max tokens per response.
    #[serde(default = "default_agent_max_tokens")]
    pub max_tokens: u32,
}

/// Builder fee configuration for revenue collection.
/// Fee is collected by Hyperliquid and forwarded to the builder address.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderConfig {
    /// Builder wallet address (must be registered with Hyperliquid).
    #[serde(default)]
    pub address: Option<String>,
    /// Fee in tenths of a basis point. 1 bps = 10, 3 bps = 30, etc.
    /// 0.03% = 3 bps = 30 tenths of a bps.
    #[serde(default)]
    pub fee: Option<u32>,
}

impl Default for BuilderConfig {
    fn default() -> Self {
        Self {
            address: None,
            fee: None,
        }
    }
}

impl BuilderConfig {
    /// Returns a BuilderFee if both address and fee are configured.
    pub fn to_builder_fee(&self) -> Option<crate::api::types::BuilderFee> {
        match (&self.address, self.fee) {
            (Some(addr), Some(f)) if !addr.is_empty() && f > 0 => {
                Some(crate::api::types::BuilderFee {
                    b: addr.clone(),
                    f,
                })
            }
            _ => None,
        }
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            api_key_env: default_agent_key_env(),
            model: default_agent_model(),
            max_tokens: default_agent_max_tokens(),
        }
    }
}

// ── Defaults ──────────────────────────────────────────────────

fn default_agent_key_env() -> String { "ANTHROPIC_API_KEY".into() }
fn default_agent_model() -> String { "claude-sonnet-4-6".into() }
fn default_agent_max_tokens() -> u32 { 4096 }
fn default_key_env() -> String { "HL_PRIVATE_KEY".into() }
fn default_network() -> String { "mainnet".into() }
fn default_asset() -> String { "BTC".into() }
fn default_leverage() -> u32 { 5 }
fn default_slippage() -> u32 { 10 }
fn default_size_usd() -> Decimal { Decimal::new(1000, 0) }
fn default_max_position() -> Decimal { Decimal::new(50_000, 0) }
fn default_max_daily_loss() -> Decimal { Decimal::new(5000, 0) }
fn default_max_open() -> u32 { 5 }
fn default_buy_key() -> String { "b".into() }
fn default_sell_key() -> String { "s".into() }
fn default_cancel_key() -> String { "x".into() }
fn default_cancel_all_key() -> String { "X".into() }
fn default_flatten_key() -> String { "C-x".into() }
fn default_favorites() -> Vec<String> {
    vec!["BTC".into(), "ETH".into(), "SOL".into(), "HYPE".into()]
}

// ── Loading ───────────────────────────────────────────────────

impl AppConfig {
    pub fn load(path: &Path, testnet_flag: bool) -> Result<Self> {
        let mut config = if path.exists() {
            let contents = std::fs::read_to_string(path)
                .with_context(|| format!("failed to read config: {}", path.display()))?;
            toml::from_str::<AppConfig>(&contents)
                .with_context(|| format!("failed to parse config: {}", path.display()))?
        } else {
            // Create default config directory and file
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let default = AppConfig::default();
            let contents = toml::to_string_pretty(&default)?;
            std::fs::write(path, &contents)?;
            tracing::info!("created default config at {}", path.display());
            default
        };

        if testnet_flag {
            config.account.network = "testnet".into();
        }

        Ok(config)
    }

    pub fn is_mainnet(&self) -> bool {
        self.account.network == "mainnet"
    }

    pub fn private_key(&self) -> Result<String> {
        std::env::var(&self.account.private_key_env).with_context(|| {
            format!(
                "private key not found in env var '{}'",
                self.account.private_key_env
            )
        })
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            account: AccountConfig {
                private_key_env: default_key_env(),
                network: default_network(),
                wallet_address: None,
                vault_address: None,
                dexes: Vec::new(),
            },
            defaults: DefaultsConfig::default(),
            risk: RiskConfig::default(),
            hotkeys: HotkeyConfig::default(),
            favorites: FavoritesConfig::default(),
            agent: AgentConfig::default(),
            builder: BuilderConfig::default(),
        }
    }
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            asset: default_asset(),
            leverage: default_leverage(),
            slippage_bps: default_slippage(),
            default_size_usd: default_size_usd(),
        }
    }
}

impl Default for RiskConfig {
    fn default() -> Self {
        Self {
            max_position_usd: default_max_position(),
            max_daily_loss_usd: default_max_daily_loss(),
            max_open_positions: default_max_open(),
        }
    }
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            buy: default_buy_key(),
            sell: default_sell_key(),
            cancel: default_cancel_key(),
            cancel_all: default_cancel_all_key(),
            flatten: default_flatten_key(),
        }
    }
}

impl Default for FavoritesConfig {
    fn default() -> Self {
        Self {
            assets: default_favorites(),
        }
    }
}
