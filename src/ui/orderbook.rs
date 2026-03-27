//! L2 order book display — asks on top (reversed), spread in middle, bids below.
//! Shows price, size, cumulative total, and a depth bar visualization.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::AppState;

/// Parse a level's price and size from JSON.
fn parse_level(level: &serde_json::Value) -> Option<(f64, f64)> {
    let px = level.get("px")?.as_str()?.parse::<f64>().ok()?;
    let sz = level.get("sz")?.as_str()?.parse::<f64>().ok()?;
    Some((px, sz))
}

/// Format a number compactly: 1234.5 → "1,234.5", 0.0023 → "0.0023"
fn fmt_num(val: f64, decimals: usize) -> String {
    if val.abs() >= 1_000_000.0 {
        format!("{:.1}M", val / 1_000_000.0)
    } else if val.abs() >= 10_000.0 {
        format!("{:.1}K", val / 1_000.0)
    } else {
        format!("{:.decimals$}", val)
    }
}

/// Determine decimal places to show for price based on magnitude.
fn price_decimals(px: f64) -> usize {
    if px >= 10_000.0 {
        1
    } else if px >= 100.0 {
        2
    } else if px >= 1.0 {
        3
    } else if px >= 0.01 {
        4
    } else {
        6
    }
}

/// Determine decimal places for size.
fn size_decimals(sz: f64) -> usize {
    if sz >= 100.0 {
        1
    } else if sz >= 1.0 {
        2
    } else {
        3
    }
}

pub fn render(frame: &mut Frame, area: &Rect, state: &AppState) {
    let inner_height = area.height.saturating_sub(2) as usize; // borders
    if inner_height < 3 {
        return;
    }

    let mut lines: Vec<Line> = Vec::new();

    if let Some(book) = &state.orderbook {
        let asks_raw = book.get("asks").and_then(|a| a.as_array());
        let bids_raw = book.get("bids").and_then(|b| b.as_array());

        // Parse levels
        let asks: Vec<(f64, f64)> = asks_raw
            .map(|a| a.iter().filter_map(parse_level).collect())
            .unwrap_or_default();
        let bids: Vec<(f64, f64)> = bids_raw
            .map(|b| b.iter().filter_map(parse_level).collect())
            .unwrap_or_default();

        // Spread takes 1 line, header takes 1 line
        let levels_per_side = (inner_height.saturating_sub(2)) / 2;

        // Compute cumulative totals
        let ask_levels: Vec<(f64, f64, f64)> = {
            let mut cum = 0.0;
            asks.iter()
                .take(levels_per_side)
                .map(|&(px, sz)| {
                    cum += sz;
                    (px, sz, cum)
                })
                .collect()
        };
        let bid_levels: Vec<(f64, f64, f64)> = {
            let mut cum = 0.0;
            bids.iter()
                .take(levels_per_side)
                .map(|&(px, sz)| {
                    cum += sz;
                    (px, sz, cum)
                })
                .collect()
        };

        // Max cumulative for depth bar scaling
        let max_cum = ask_levels
            .last()
            .map(|l| l.2)
            .unwrap_or(1.0)
            .max(bid_levels.last().map(|l| l.2).unwrap_or(1.0));

        // Inner width for depth bars (account for border + padding)
        let bar_width = area.width.saturating_sub(4) as usize;

        // Determine formatting
        let sample_px = asks.first().or(bids.first()).map(|l| l.0).unwrap_or(1.0);
        let sample_sz = asks.first().or(bids.first()).map(|l| l.1).unwrap_or(1.0);
        let px_dec = price_decimals(sample_px);
        let sz_dec = size_decimals(sample_sz);

        // Header
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:>12}  {:>10}  {:>10}", "PRICE", "SIZE", "TOTAL"),
                Style::default().fg(Color::DarkGray),
            ),
        ]));

        // ── Asks (reversed: highest at top, lowest near spread) ──
        for &(px, sz, cum) in ask_levels.iter().rev() {
            let depth_pct = cum / max_cum;
            let bar_chars = (depth_pct * bar_width as f64) as usize;

            let px_str = format!("{:>12}", fmt_num(px, px_dec));
            let sz_str = format!("{:>10}", fmt_num(sz, sz_dec));
            let cum_str = format!("{:>10}", fmt_num(cum, sz_dec));
            let line_text = format!("{}  {}  {}", px_str, sz_str, cum_str);

            // Build the line with background depth bar
            let mut spans = Vec::new();
            // The depth bar fills from the right
            let text_len = line_text.len();
            let bar_start = if bar_width > bar_chars {
                bar_width - bar_chars
            } else {
                0
            };

            for (i, ch) in line_text.chars().enumerate() {
                let in_bar = i >= bar_start && i < bar_width;
                let style = if i < px_str.len() {
                    // Price column
                    let base = Style::default().fg(Color::LightRed);
                    if in_bar {
                        base.bg(Color::Rgb(60, 20, 20))
                    } else {
                        base
                    }
                } else {
                    // Size/total columns
                    let base = Style::default().fg(Color::Rgb(160, 160, 160));
                    if in_bar {
                        base.bg(Color::Rgb(60, 20, 20))
                    } else {
                        base
                    }
                };
                spans.push(Span::styled(ch.to_string(), style));
            }
            // Fill remaining width with depth bar background
            if text_len < bar_width {
                let fill = bar_width - text_len;
                for i in 0..fill {
                    let pos = text_len + i;
                    let in_bar = pos >= bar_start;
                    let style = if in_bar {
                        Style::default().bg(Color::Rgb(60, 20, 20))
                    } else {
                        Style::default()
                    };
                    spans.push(Span::styled(" ", style));
                }
            }

            lines.push(Line::from(spans));
        }

        // ── Spread ──
        let (spread_str, spread_bps) = match (asks.first(), bids.first()) {
            (Some(&(ask_px, _)), Some(&(bid_px, _))) => {
                let spread = ask_px - bid_px;
                let bps = if bid_px > 0.0 {
                    spread / bid_px * 10000.0
                } else {
                    0.0
                };
                (fmt_num(spread, px_dec), format!("{bps:.2}%"))
            }
            _ => ("---".to_string(), "".to_string()),
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("     Spread  {:>10}  {:>10}", spread_str, spread_bps),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));

        // ── Bids (best bid at top, descending) ──
        for &(px, sz, cum) in &bid_levels {
            let depth_pct = cum / max_cum;
            let bar_chars = (depth_pct * bar_width as f64) as usize;

            let px_str = format!("{:>12}", fmt_num(px, px_dec));
            let sz_str = format!("{:>10}", fmt_num(sz, sz_dec));
            let cum_str = format!("{:>10}", fmt_num(cum, sz_dec));
            let line_text = format!("{}  {}  {}", px_str, sz_str, cum_str);

            let mut spans = Vec::new();
            let text_len = line_text.len();
            let bar_start = if bar_width > bar_chars {
                bar_width - bar_chars
            } else {
                0
            };

            for (i, ch) in line_text.chars().enumerate() {
                let in_bar = i >= bar_start && i < bar_width;
                let style = if i < px_str.len() {
                    let base = Style::default().fg(Color::LightGreen);
                    if in_bar {
                        base.bg(Color::Rgb(20, 50, 20))
                    } else {
                        base
                    }
                } else {
                    let base = Style::default().fg(Color::Rgb(160, 160, 160));
                    if in_bar {
                        base.bg(Color::Rgb(20, 50, 20))
                    } else {
                        base
                    }
                };
                spans.push(Span::styled(ch.to_string(), style));
            }
            if text_len < bar_width {
                let fill = bar_width - text_len;
                for i in 0..fill {
                    let pos = text_len + i;
                    let in_bar = pos >= bar_start;
                    let style = if in_bar {
                        Style::default().bg(Color::Rgb(20, 50, 20))
                    } else {
                        Style::default()
                    };
                    spans.push(Span::styled(" ", style));
                }
            }

            lines.push(Line::from(spans));
        }
    } else {
        lines.push(Line::from(Span::styled(
            " Waiting for orderbook data...",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let block = Block::default()
        .title(format!(" Order Book — {} ", state.active_asset))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}
