//! Candlestick chart with support/resistance levels.
//! Renders OHLC candles using Unicode characters with S/R from swing points + orderbook walls.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::api::types::ParsedCandle;

/// A support or resistance level to draw on the chart.
#[derive(Debug, Clone)]
pub struct SRLevel {
    pub price: f64,
    pub kind: SRKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SRKind {
    Support,
    Resistance,
    /// Large orderbook wall (bid or ask)
    BookWall,
}

/// Detect swing high/low S/R levels from candle data.
/// A swing high: candle high > N neighbors on each side.
/// A swing low: candle low < N neighbors on each side.
pub fn detect_sr_levels(candles: &[ParsedCandle], lookback: usize) -> Vec<SRLevel> {
    if candles.len() < lookback * 2 + 1 {
        return Vec::new();
    }

    let last_price = candles.last().map(|c| c.c).unwrap_or(0.0);
    let mut supports: Vec<SRLevel> = Vec::new();
    let mut resistances: Vec<SRLevel> = Vec::new();

    for i in lookback..candles.len() - lookback {
        // Swing high check
        let is_swing_high = (1..=lookback).all(|j| {
            candles[i].h >= candles[i - j].h && candles[i].h >= candles[i + j].h
        });
        if is_swing_high {
            // Deduplicate: skip if too close to an existing resistance (0.5%)
            let dominated = resistances.iter().any(|l: &SRLevel| {
                (l.price - candles[i].h).abs() / l.price < 0.005
            });
            if !dominated {
                resistances.push(SRLevel {
                    price: candles[i].h,
                    kind: SRKind::Resistance,
                });
            }
        }

        // Swing low check
        let is_swing_low = (1..=lookback).all(|j| {
            candles[i].l <= candles[i - j].l && candles[i].l <= candles[i + j].l
        });
        if is_swing_low {
            let dominated = supports.iter().any(|l: &SRLevel| {
                (l.price - candles[i].l).abs() / l.price < 0.005
            });
            if !dominated {
                supports.push(SRLevel {
                    price: candles[i].l,
                    kind: SRKind::Support,
                });
            }
        }
    }

    // Keep only the 2 nearest supports (below price) and 2 nearest resistances (above)
    supports.sort_by(|a, b| {
        let da = (last_price - a.price).abs();
        let db = (last_price - b.price).abs();
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    resistances.sort_by(|a, b| {
        let da = (a.price - last_price).abs();
        let db = (b.price - last_price).abs();
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut levels: Vec<SRLevel> = Vec::new();
    levels.extend(supports.into_iter().filter(|l| l.price < last_price).take(2));
    levels.extend(resistances.into_iter().filter(|l| l.price > last_price).take(2));
    levels
}

/// Detect significant orderbook walls from L2 data.
/// Returns S/R levels for bid/ask levels with size > threshold × average.
pub fn detect_book_walls(orderbook: &serde_json::Value, threshold: f64) -> Vec<SRLevel> {
    let mut levels = Vec::new();

    for (side, kind) in [("bids", SRKind::Support), ("asks", SRKind::Resistance)] {
        if let Some(arr) = orderbook.get(side).and_then(|v| v.as_array()) {
            let parsed: Vec<(f64, f64)> = arr
                .iter()
                .filter_map(|level| {
                    let px = level.get("px")?.as_str()?.parse::<f64>().ok()?;
                    let sz = level.get("sz")?.as_str()?.parse::<f64>().ok()?;
                    Some((px, sz))
                })
                .collect();

            if parsed.is_empty() {
                continue;
            }

            let avg_sz: f64 = parsed.iter().map(|(_, sz)| sz).sum::<f64>() / parsed.len() as f64;
            let wall_threshold = avg_sz * threshold;

            for &(px, sz) in &parsed {
                if sz >= wall_threshold {
                    levels.push(SRLevel {
                        price: px,
                        kind: SRKind::BookWall,
                    });
                }
            }
        }
    }

    levels
}

/// Render a candlestick chart with S/R levels.
pub fn render(
    frame: &mut Frame,
    area: &Rect,
    candles: &[ParsedCandle],
    sr_levels: &[SRLevel],
    asset: &str,
    tf_label: &str,
) {
    let inner_height = area.height.saturating_sub(2) as usize; // borders
    let inner_width = area.width.saturating_sub(2) as usize;

    if inner_height < 4 || inner_width < 10 || candles.is_empty() {
        let block = Block::default()
            .title(format!(" {asset} {tf_label} "))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray));
        let p = Paragraph::new(Line::from(Span::styled(
            " Waiting for candle data...",
            Style::default().fg(Color::DarkGray),
        )))
        .block(block);
        frame.render_widget(p, *area);
        return;
    }

    // Price axis takes ~8 chars on the left
    let price_axis_width = 8;
    let chart_width = inner_width.saturating_sub(price_axis_width + 1); // +1 for separator

    // Each candle takes 2 columns (1 body + 1 gap)
    let candle_cols = 2;
    let visible_candles = (chart_width / candle_cols).min(candles.len());
    let candles = &candles[candles.len() - visible_candles..];

    // Find price range across visible candles
    let mut price_min = f64::MAX;
    let mut price_max = f64::MIN;
    for c in candles {
        price_min = price_min.min(c.l);
        price_max = price_max.max(c.h);
    }

    // Extend range slightly for padding (5%)
    let range = price_max - price_min;
    if range < 1e-12 {
        // All prices identical — can't render
        let block = Block::default()
            .title(format!(" {asset} {tf_label} "))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray));
        let p = Paragraph::new(Line::from(Span::styled(
            " Insufficient price range",
            Style::default().fg(Color::DarkGray),
        )))
        .block(block);
        frame.render_widget(p, *area);
        return;
    }
    let padding = range * 0.05;
    let price_min = price_min - padding;
    let price_max = price_max + padding;
    let price_range = price_max - price_min;

    // Map price to row (0 = top = highest price, inner_height-1 = bottom = lowest)
    let price_to_row = |price: f64| -> usize {
        let frac = (price_max - price) / price_range;
        let row = (frac * (inner_height - 1) as f64).round() as usize;
        row.min(inner_height - 1)
    };

    // Build a 2D grid: [row][col] with styled characters
    // Each cell: (char, fg_color, bg_color)
    let total_chart_cols = visible_candles * candle_cols;
    let mut grid: Vec<Vec<(char, Color, Option<Color>)>> =
        vec![vec![(' ', Color::DarkGray, None); total_chart_cols]; inner_height];

    // Draw S/R levels first (background, so candles draw over them)
    for level in sr_levels {
        if level.price < price_min || level.price > price_max {
            continue;
        }
        let row = price_to_row(level.price);
        match level.kind {
            SRKind::Support => {
                // Solid thin line — subtle teal
                for col in 0..total_chart_cols {
                    grid[row][col] = ('⎯', Color::Rgb(40, 150, 100), None);
                }
            }
            SRKind::Resistance => {
                // Solid thin line — subtle coral
                for col in 0..total_chart_cols {
                    grid[row][col] = ('⎯', Color::Rgb(180, 70, 70), None);
                }
            }
            SRKind::BookWall => {
                // Sparse dots — dim yellow
                for col in 0..total_chart_cols {
                    if col % 4 == 0 {
                        grid[row][col] = ('·', Color::Rgb(140, 130, 50), None);
                    }
                }
            }
        }
    }

    // Soft muted colors for candles
    let bull_fg = Color::Rgb(80, 180, 120);    // muted green
    let bear_fg = Color::Rgb(200, 100, 100);   // muted red
    let bull_bg = Color::Rgb(25, 55, 35);      // dark green fill
    let bear_bg = Color::Rgb(55, 25, 25);      // dark red fill
    let bull_wick = Color::Rgb(60, 130, 90);   // dimmer green wick
    let bear_wick = Color::Rgb(150, 75, 75);   // dimmer red wick

    // Draw candles
    for (i, candle) in candles.iter().enumerate() {
        let col = i * candle_cols; // Body column
        let is_bullish = candle.c >= candle.o;
        let fg = if is_bullish { bull_fg } else { bear_fg };
        let wick_fg = if is_bullish { bull_wick } else { bear_wick };
        let body_bg = if is_bullish { bull_bg } else { bear_bg };

        let body_top = if is_bullish { candle.c } else { candle.o };
        let body_bot = if is_bullish { candle.o } else { candle.c };

        let row_high = price_to_row(candle.h);
        let row_low = price_to_row(candle.l);
        let row_body_top = price_to_row(body_top);
        let row_body_bot = price_to_row(body_bot);

        // Draw upper wick
        for row in row_high..row_body_top {
            grid[row][col] = ('│', wick_fg, None);
        }

        // Draw body
        if row_body_top == row_body_bot {
            // Doji or very small body
            grid[row_body_top][col] = ('─', fg, None);
        } else {
            for row in row_body_top..=row_body_bot {
                grid[row][col] = ('┃', fg, Some(body_bg));
            }
        }

        // Draw lower wick
        for row in (row_body_bot + 1)..=row_low {
            if grid[row][col].0 == ' ' || grid[row][col].0 == '─' || grid[row][col].0 == '┄' {
                grid[row][col] = ('│', wick_fg, None);
            }
        }
    }

    // Determine price label format
    let px_dec = if price_max >= 10_000.0 {
        1
    } else if price_max >= 100.0 {
        2
    } else if price_max >= 1.0 {
        3
    } else if price_max >= 0.01 {
        4
    } else {
        6
    };

    // Build output lines with price axis
    let mut lines: Vec<Line> = Vec::with_capacity(inner_height);

    for row in 0..inner_height {
        let mut spans: Vec<Span> = Vec::new();

        // Price axis label (every 4th row + first + last)
        let show_label = row == 0 || row == inner_height - 1 || row % 4 == 0;
        let price_at_row = price_max - (row as f64 / (inner_height - 1) as f64) * price_range;

        if show_label {
            spans.push(Span::styled(
                format!("{:>width$.dec$}", price_at_row, width = price_axis_width, dec = px_dec),
                Style::default().fg(Color::DarkGray),
            ));
        } else {
            spans.push(Span::styled(
                " ".repeat(price_axis_width),
                Style::default(),
            ));
        }

        // Separator
        spans.push(Span::styled("│", Style::default().fg(Color::Rgb(40, 40, 40))));

        // Chart data
        for col in 0..total_chart_cols.min(chart_width) {
            let (ch, fg, bg) = grid[row][col];
            let mut style = Style::default().fg(fg);
            if let Some(bg_color) = bg {
                style = style.bg(bg_color);
            }
            spans.push(Span::styled(ch.to_string(), style));
        }

        // Fill remaining width
        let used = price_axis_width + 1 + total_chart_cols.min(chart_width);
        if used < inner_width {
            spans.push(Span::raw(" ".repeat(inner_width - used)));
        }

        lines.push(Line::from(spans));
    }

    // Last close price + change info in title
    let last = candles.last().unwrap();
    let first_open = candles.first().unwrap().o;
    let change_pct = if first_open > 0.0 {
        (last.c - first_open) / first_open * 100.0
    } else {
        0.0
    };
    let change_sign = if change_pct >= 0.0 { "+" } else { "" };

    let sr_count = sr_levels
        .iter()
        .filter(|l| l.price >= price_min && l.price <= price_max)
        .count();

    let title = format!(
        " {asset} {tf_label}  {:.px_dec$}  {change_sign}{change_pct:.2}%  S/R:{sr_count}  [/] TF ",
        last.c,
        px_dec = px_dec,
    );

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, *area);
}
