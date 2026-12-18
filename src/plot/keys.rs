//! `p` on a closed map: one bar per key, the share of the rows of the view that have
//! it, the most common first. `Tab` turns the bars into the sum of each key's values,
//! for the keys that hold numbers and are not ids (the others are left out, and the
//! title says how many), the largest sum first; a bar is as long as its sum's size, a
//! sum below zero in the warning colour, and shares of the total only when no sum is
//! below zero. `Enter` charts the key under the cursor as `p` charts its column, with `Esc`
//! back to the keys; `f` keeps the rows that have it; `o` goes to the first of them.
//!
//! The numbers come from what the map's reader keeps, over the rows of the view: the
//! app hands them over ([`Chart::set_keys`]) before every key and every frame where the
//! view has changed, as it hands over all rows to a histogram.

use super::data::{KeyBar, KeyBars};
use super::{bars, draw, rows, say, scale, Chart, Data, Kind, Outcome};
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// The two views of the keys.
pub const SHARES: &str = "Share of rows";
pub const SUMS: &str = "Sum of values";

/// The keys of the chart's key bar.
pub fn key_bar(sums: bool) -> Vec<(&'static str, &'static str, u8)> {
    vec![
        ("j k", "Key", 1),
        ("Enter", "Chart the key", 10),
        ("f", "Keep its rows", 8),
        ("o", "Go to row", 2),
        ("Tab", if sums { "Shares" } else { "Sums" }, 8),
    ]
}

impl Chart {
    /// The keys of a closed map, counted by the app over the view at `version`, or why
    /// there are none.
    pub fn set_keys(&mut self, keys: Result<KeyBars, String>, version: u64) {
        self.data = Some(keys.map(Data::Keys));
        self.version = Some(version);
    }

    /// The map whose keys this chart draws, when they must be counted again for the
    /// view at `version`.
    pub fn keys_wanted(&self, version: u64) -> Option<String> {
        match &self.kind {
            Kind::Keys { map } if self.version != Some(version) || self.data.is_none() => {
                Some(map.clone())
            }
            _ => None,
        }
    }

    fn key_bars(&self) -> Option<&KeyBars> {
        match &self.data {
            Some(Ok(Data::Keys(k))) => Some(k),
            _ => None,
        }
    }

    /// The keys drawn in the view on screen, in their order: every key by its rows, or
    /// the keys that hold numbers by their sum.
    fn key_lines(&self) -> Vec<KeyBar> {
        let Some(k) = self.key_bars() else {
            return Vec::new();
        };
        if !self.on(SUMS) {
            return k.keys.clone();
        }
        let mut lines: Vec<KeyBar> = k.keys.iter().filter(|b| summed(b)).cloned().collect();
        lines.sort_by(|a, b| {
            let larger = match (a.exact, b.exact) {
                (Some(x), Some(y)) => y.cmp(&x),
                _ => b.sum.unwrap_or(0.0).total_cmp(&a.sum.unwrap_or(0.0)),
            };
            larger.then_with(|| a.key.cmp(&b.key))
        });
        lines
    }

    /// The line of the key under the cursor.
    fn key_at(&self, lines: &[KeyBar]) -> usize {
        self.value
            .as_ref()
            .and_then(|v| lines.iter().position(|l| l.key == *v))
            .unwrap_or(0)
    }

    pub(super) fn keys_key(&mut self, key: &KeyEvent, map: &str) -> Outcome {
        let lines = self.key_lines();
        if lines.is_empty() {
            return Outcome::Stay;
        }
        let at = self.key_at(&lines);
        let last = lines.len() - 1;
        let page = self.room_lines() as isize;
        let to = match key.code {
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Char('l') | KeyCode::Right => {
                Some((at + 1).min(last))
            }
            KeyCode::Char('k') | KeyCode::Up | KeyCode::Char('h') | KeyCode::Left => {
                Some(at.saturating_sub(1))
            }
            KeyCode::PageDown => Some(at.saturating_add_signed(page).min(last)),
            KeyCode::PageUp => Some(at.saturating_add_signed(-page)),
            KeyCode::Char('g') | KeyCode::Home => Some(0),
            KeyCode::Char('G') | KeyCode::End => Some(last),
            _ => None,
        };
        if let Some(to) = to {
            self.value = Some(lines[to].key.clone());
            return Outcome::Stay;
        }
        let line = &lines[at];
        match key.code {
            KeyCode::Enter => Outcome::ChartKey {
                map: map.to_string(),
                key: line.key.clone(),
            },
            KeyCode::Char('f') => Outcome::KeepKey {
                map: map.to_string(),
                key: line.key.clone(),
            },
            KeyCode::Char('o') => match line.first {
                Some(row) => Outcome::GoToRow(row),
                None => Outcome::Say(" No row has this key ".to_string()),
            },
            _ => Outcome::Stay,
        }
    }

    /// `M`: the keys drawn, with their type and rows, or their sums.
    #[allow(clippy::type_complexity)]
    pub(super) fn keys_table(
        &mut self,
        map: &str,
    ) -> Result<(Vec<String>, Vec<bool>, Vec<Vec<String>>, String), String> {
        let Some(k) = self.key_bars() else {
            return Err("Nothing drawn to copy".to_string());
        };
        let total = k.rows;
        let lines = self.key_lines();
        let named = |n: usize| {
            format!(
                "{} {}",
                scale::count(n),
                if n == 1 { "key" } else { "keys" }
            )
        };
        if self.on(SUMS) {
            // Shares only of a total no sum below zero takes from.
            let whole = whole(&lines);
            let mut header = vec![format!("key of {map}"), "sum".to_string()];
            if whole.is_some() {
                header.push("share of the sum".to_string());
            }
            header.push("rows".to_string());
            let table = lines
                .iter()
                .map(|l| {
                    let mut line = vec![l.key.clone(), sum_text(l)];
                    if let Some(whole) = whole {
                        line.push(bars::share_of(l.sum.unwrap_or(0.0), whole));
                    }
                    line.push(scale::count(l.rows));
                    line
                })
                .collect();
            let right = (0..header.len()).map(|i| i > 0).collect();
            return Ok((header, right, table, named(lines.len())));
        }
        let header = vec![
            format!("key of {map}"),
            "type".to_string(),
            "rows".to_string(),
            "share of rows".to_string(),
        ];
        let table = lines
            .iter()
            .map(|l| {
                vec![
                    l.key.clone(),
                    l.kind.word().to_string(),
                    scale::count(l.rows),
                    scale::share(l.rows, total),
                ]
            })
            .collect();
        Ok((
            header,
            vec![false, false, true, true],
            table,
            named(lines.len()),
        ))
    }

    /// The parts of the title: the map, what the bars are, the rows, the keys. In the
    /// sums, the keys summed and how many are left out and why: that count always
    /// shows, so when the title is too long for `room` the rows go first, then the
    /// map's name is cut.
    pub(super) fn keys_title(&self, k: &KeyBars, room: u16) -> Vec<String> {
        let keys = |n: usize| {
            format!(
                "{} {}",
                scale::count(n),
                if n == 1 { "key" } else { "keys" }
            )
        };
        if !self.on(SUMS) {
            return vec![
                format!("keys of {}", k.map),
                "share of rows with each".to_string(),
                rows(k.rows),
                keys(k.keys.len()),
            ];
        }
        let numbers = k.keys.iter().filter(|b| summed(b)).count();
        let out = k.keys.len() - numbers;
        let texts = k.keys.iter().any(|b| b.sum.is_none());
        let ids = k.keys.iter().any(|b| b.sum.is_some() && b.id);
        let why = match (texts, ids) {
            (true, true) => "not numbers or ids",
            (false, true) => "ids",
            _ => "not numbers",
        };
        let head = |map: &str| format!("sums of {} of {map}", keys(numbers));
        let mut parts = vec![head(&k.map)];
        if out > 0 {
            parts.push(format!("{} left out: {why}", scale::count(out)));
        }
        parts.push(rows(k.rows));
        let over = |parts: &[String]| (draw::width(&parts.join(" · ")) + 2).saturating_sub(room);
        if over(&parts) == 0 || out == 0 {
            return parts;
        }
        parts.pop();
        parts.push("…".to_string());
        let over = over(&parts);
        if over > 0 {
            let map_w = draw::width(&k.map).saturating_sub(over).max(1);
            parts[0] = head(&super::cut(&k.map, map_w));
        }
        parts
    }

    pub(super) fn render_keys(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let lines = self.key_lines();
        let Some(total) = self.key_bars().map(|k| k.rows) else {
            return;
        };
        if lines.is_empty() {
            let why = if self.on(SUMS) {
                "No key holds numbers to sum: Tab goes back to the shares"
            } else {
                "No key has a value in these rows"
            };
            say(buf, inner, theme, why);
            return;
        }
        if inner.height < 3 || inner.width < 30 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let sums = self.on(SUMS);
        let at = self.key_at(&lines);
        // The lines that fit, the readout under them; the cursor's line always on screen.
        let room = (inner.height as usize).saturating_sub(2).max(1);
        if at < self.top {
            self.top = at;
        } else if at >= self.top + room {
            self.top = at + 1 - room;
        }
        self.top = self.top.min(lines.len().saturating_sub(room));
        let whole = whole(&lines);
        let amount = |l: &KeyBar| {
            if sums {
                l.sum.unwrap_or(0.0)
            } else {
                l.rows as f64
            }
        };
        let numbers: Vec<String> = lines
            .iter()
            .map(|l| match sums {
                true => sum_text(l),
                false => scale::count(l.rows),
            })
            .collect();
        let shares: Vec<String> = lines
            .iter()
            .map(|l| match (sums, whole) {
                (true, Some(whole)) => bars::share_of(l.sum.unwrap_or(0.0), whole),
                (true, None) => String::new(),
                (false, _) => scale::share(l.rows, total),
            })
            .collect();
        let widest = |t: &mut dyn Iterator<Item = usize>| t.max().unwrap_or(0) as u16;
        let name_w = widest(&mut lines.iter().map(|l| draw::width(&l.key) as usize))
            .min((inner.width / 3).max(10));
        let kind_w = widest(&mut lines.iter().map(|l| l.kind.word().len()));
        let num_w = widest(&mut numbers.iter().map(|n| draw::width(n) as usize));
        let share_w = widest(&mut shares.iter().map(|n| draw::width(n) as usize));
        let x0 = inner.x + 1;
        let right = inner.right() - 1;
        let num_end = right - share_w - if share_w > 0 { 2 } else { 0 };
        let kind_x = x0 + name_w + 2;
        let bar_x = kind_x + kind_w + 2;
        let bar_end = num_end.saturating_sub(num_w + 2);
        if bar_end < bar_x + 4 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let bar_w = (bar_end - bar_x) as f64;
        let max = lines.iter().map(|l| amount(l).abs()).fold(0.0f64, f64::max);
        let dim = Style::default().fg(theme.fg_dim);
        for (row, i) in (self.top..lines.len()).take(room).enumerate() {
            let line = &lines[i];
            let y = inner.y + row as u16;
            let here = i == at;
            if here {
                for x in inner.x..inner.right() {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(Style::default().bg(theme.bg_sel));
                    }
                }
            }
            let name = if here {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            draw::put(buf, inner, x0, y, &super::cut(&line.key, name_w), name);
            draw::put(buf, inner, kind_x, y, line.kind.word(), dim);
            let v = amount(line);
            if v != 0.0 && max > 0.0 {
                let eighths = ((v.abs() / max * bar_w * 8.0).round() as usize).max(1);
                let colour = match (here, v < 0.0) {
                    (true, _) => theme.accent,
                    (false, true) => theme.warn,
                    (false, false) => theme.info,
                };
                let bar = draw::side_bar(eighths);
                draw::put(buf, inner, bar_x, y, &bar, Style::default().fg(colour));
            }
            let number = &numbers[i];
            let fg = Style::default().fg(theme.fg);
            draw::put(buf, inner, num_end - draw::width(number), y, number, fg);
            let share = &shares[i];
            draw::put(buf, inner, right - draw::width(share), y, share, dim);
        }
        // The readout of the key under the cursor.
        let line = &lines[at];
        let rest = match (sums, line.sum, whole) {
            (true, Some(sum), Some(whole)) => format!(
                "   sum {} · {} of the sum · {} with it",
                sum_text(line),
                bars::share_of(sum, whole),
                rows(line.rows)
            ),
            (true, Some(_), None) => {
                format!("   sum {} · {} with it", sum_text(line), rows(line.rows))
            }
            _ => format!(
                "   {} · {} of rows have it · {}",
                rows(line.rows),
                scale::share(line.rows, total),
                line.kind.word()
            ),
        };
        let y = inner.bottom() - 1;
        let accent = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);
        let x = draw::put(buf, inner, x0, y, &line.key, accent);
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }
}

/// Whether a key is in the sums: it holds numbers, and they are not ids.
fn summed(bar: &KeyBar) -> bool {
    bar.sum.is_some() && !bar.id
}

/// The total of the sums, when a share of it reads: no sum below zero, and above zero.
fn whole(lines: &[KeyBar]) -> Option<f64> {
    let sums: Vec<f64> = lines.iter().filter_map(|l| l.sum).collect();
    let total: f64 = sums.iter().sum();
    (sums.iter().all(|v| *v >= 0.0) && total > 0.0).then_some(total)
}

/// A key's sum as it reads, with no digit it does not have: a sum of whole numbers
/// exactly; a sum of decimals with two decimals at most, and never more than the 15
/// digits a float holds (`1.23456789012345e22` past them).
fn sum_text(bar: &KeyBar) -> String {
    if let Some(whole) = bar.exact {
        return crate::app::group_digits(&whole.to_string());
    }
    let v = bar.sum.unwrap_or(0.0);
    match v.abs() {
        a if a < 1e13 => bars::amount(v),
        a if a < 1e15 => bars::amount(v.round()),
        _ => {
            let text = format!("{v:.14e}");
            let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
            let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
            format!("{mantissa}e{exponent}")
        }
    }
}
