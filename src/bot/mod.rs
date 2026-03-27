//! Momentum bot — strategy module.
//!
//! The full implementation (signal generation, multi-timeframe scanning,
//! regime-aware entry filtering, adaptive position sizing) lives in the
//! private repository. This skeleton retains the channel protocol and
//! display types so the TUI compiles and can render the bot panel.
//!
//! Architecture: the bot runs as an async tokio task communicating with
//! the main App via mpsc channels (`BotCommand` / `BotEvent`).

pub mod types;
