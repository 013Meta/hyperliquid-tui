mod agent;
mod api;
mod app;
mod bot;
mod config;
mod hotkeys;
mod indicators;
mod regime;
mod trading;
mod ui;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "hl", about = "Hyperliquid trading terminal")]
struct Cli {
    /// Path to config file (default: ~/.hl-cli/config.toml)
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Use testnet instead of mainnet
    #[arg(long)]
    testnet: bool,

    /// Start in read-only mode (no trading)
    #[arg(long)]
    readonly: bool,

    /// Demo mode — connect to public feeds only, no private key needed
    #[arg(long)]
    demo: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    // Load .env file from project root (silently skip if missing)
    let _ = dotenvy::dotenv();

    let cli = Cli::parse();

    // Initialize logging to file (TUI owns stdout)
    let log_dir = dirs::home_dir()
        .unwrap_or_default()
        .join(".hl-cli")
        .join("logs");
    std::fs::create_dir_all(&log_dir)?;

    let log_file = std::fs::File::create(log_dir.join("hl-cli.log"))?;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "hl_cli=info,warn".into()),
        )
        .with_writer(log_file)
        .with_ansi(false)
        .init();

    // Load config
    let config_path = cli.config.unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_default()
            .join(".hl-cli")
            .join("config.toml")
    });
    let config = config::AppConfig::load(&config_path, cli.testnet)?;

    // Auto-detect demo mode if no private key is set
    let readonly = cli.readonly || cli.demo || config.private_key().is_err();

    // Run the app
    let mut app = app::App::new(config, readonly).await?;
    app.run().await
}
