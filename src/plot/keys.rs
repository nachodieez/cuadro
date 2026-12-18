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
//!
//! The same chart draws two more things ([`KeysOf`]):
//!
//! - a map keyed by data: the sum of the values per key over the rows of the view (or,
//!   when the values are not numbers, the rows with each key; `Tab` goes between the
//!   two when they are). Keys that are words or ids: the [`crate::config::DATA_KEY_BARS`]
//!   largest, the title saying how many keys there are in all. Keys that are numbers:
//!   every key in key order, so a map of `bin → count` draws its histogram; more keys
//!   than lines are put in ranges of the step ladder the histogram bins with. `Enter`
//!   opens the map's rows view (`L`) on the key or the range; `f` keeps the rows with
//!   the key here.
//! - a list column: its elements by the rows that hold them, the most rows first;
//!   `Enter` keeps the rows that hold the element.

use super::data::{KeyBar, KeyBars, KeysOf};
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
pub fn key_bar(of: KeysOf, sums: bool) -> Vec<(&'static str, &'static str, u8)> {
    match of {
        KeysOf::Map => vec![
            ("j k", "Key", 1),
            ("Enter", "Chart the key", 10),
            ("f", "Keep its rows", 8),
            ("o", "Go to row", 2),
            ("Tab", if sums { "Shares" } else { "Sums" }, 8),
        ],
        KeysOf::Data { sums: summed, .. } => {
            let mut keys = vec![
                ("j k", "Key", 1),
                ("Enter", "Its rows in a tab", 10),
                ("f", "Keep its rows", 8),
                ("o", "Go to row", 2),
            ];
            if summed {
                keys.push(("Tab", if sums { "Rows" } else { "Sums" }, 8));
            }
            keys
        }
        KeysOf::List => vec![
            ("j k", "Element", 1),
            ("Enter", "Keep its rows", 10),
            ("o", "Go to row", 2),
        ],
    }
}

/// The line `Enter` keeps in the rows view of a map keyed by data: the filters on its
/// key column that leave the line's key, or its range of keys.
///
/// A key is kept on its own text (`= 12345678901234563`), never through a decimal,
/// which would round a long id onto its neighbours; a range on its first and last key
/// as written. Nothing for an empty range: no key is there.
pub fn line_filters(line: &KeyBar) -> Vec<String> {
    if line.span.is_some() {
        return match &line.ends {
            Some((first, last)) if first == last => vec![format!("= {first}")],
            Some((first, last)) => vec![format!(">= {first}"), format!("<= {last}")],
            None => Vec::new(),
        };
    }
    match line.at {
        Some(_) => vec![format!("= {}", line.key)],
        // The rows view writes an empty key `""`, as it is drawn.
        None => vec![crate::app::value_list_query(
            &[Some(&crate::maps::key_shown(&line.key))],
            false,
        )],
    }
}

/// Keys that are numbers, in key order, put in ranges of one step of the ladder the
/// histogram bins with, as few as fill `room` lines: each range's sum is the sum of its
/// keys', and its rows the rows with any of its keys. An empty range keeps its line, so
/// the bars read as a histogram. Whole keys are placed exactly, by their distance from
/// a multiple of the step (so ids of 20 digits fall in the right range); keys with
/// decimals by their value.
fn ranges(lines: &[KeyBar], room: usize, rows: usize) -> Vec<KeyBar> {
    let whole: Option<Vec<i128>> = lines.iter().map(|l| l.key.parse::<i128>().ok()).collect();
    let integer = whole.is_some();
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return Vec::new();
    };
    let room = room.max(1);
    let spread = match &whole {
        Some(w) => (w[w.len() - 1] - w[0]) as f64,
        None => last.at.unwrap_or(0.0) - first.at.unwrap_or(0.0),
    };
    let mut step = scale::Step::at_least(spread / room as f64, integer);
    // Where each key stands, and the whole number the edges count from.
    let place = |step: scale::Step| -> (Vec<f64>, i128) {
        match &whole {
            Some(w) => {
                let s = (step.value().round() as i128).max(1);
                let base = w[0].div_euclid(s) * s;
                (w.iter().map(|k| (k - base) as f64).collect(), base)
            }
            None => (lines.iter().map(|l| l.at.unwrap_or(0.0)).collect(), 0),
        }
    };
    let (mut at, mut base) = place(step);
    let (lo, hi) = (at[0], at[at.len() - 1]);
    // Decimals too fine for their size have no ladder to count them on.
    if !integer && lo.abs().max(hi.abs()) / step.value() > 1e15 {
        return lines.to_vec();
    }
    let mut edges = super::hist::linear_edges(lo, hi, step, integer);
    while edges.len() - 1 > room {
        step = step.coarser();
        (at, base) = place(step);
        edges = super::hist::linear_edges(at[0], at[at.len() - 1], step, integer);
    }
    let n = edges.len() - 1;
    let mut out = Vec::with_capacity(n);
    let mut next = 0;
    let mut marks = vec![false; rows];
    for i in 0..n {
        let (from, to) = (edges[i], edges[i + 1]);
        let last = i + 1 == n;
        let closed = last && !integer;
        let mut members: Vec<&KeyBar> = Vec::new();
        while next < lines.len() && (at[next] < to || (closed && at[next] <= to)) {
            members.push(&lines[next]);
            next += 1;
        }
        marks.iter_mut().for_each(|m| *m = false);
        let mut held = 0;
        for line in &members {
            for &r in &line.rows_of {
                if let Some(mark) = marks.get_mut(r as usize) {
                    if !*mark {
                        *mark = true;
                        held += 1;
                    }
                }
            }
        }
        let g = scale::exact_grouped;
        let (label, span) = if integer {
            let (lo, top) = (base + from as i128, base + to as i128 - 1);
            let grouped = |v: i128| crate::app::group_digits(&v.to_string());
            let label = if top <= lo {
                grouped(lo)
            } else {
                format!("{} to {}", grouped(lo), grouped(top))
            };
            (label, (lo as f64, top as f64, true))
        } else {
            let label = format!("[{}, {}{}", g(from), g(to), if closed { ']' } else { ')' });
            (label, (from, to, closed))
        };
        let sum = members.iter().filter_map(|l| l.sum).reduce(|a, b| a + b);
        let exact = members
            .iter()
            .map(|l| l.exact)
            .try_fold(0i128, |a, e| Some(a + e?))
            .filter(|_| !members.is_empty());
        out.push(KeyBar {
            key: label,
            kind: lines[0].kind,
            rows: held,
            sum: sum.or(lines[0].sum.map(|_| 0.0)),
            exact: exact.or(lines[0].exact.map(|_| 0)),
            id: false,
            first: members.iter().filter_map(|l| l.first).min(),
            at: Some(span.0),
            rows_of: Vec::new(),
            span: Some(span),
            keys: members.len(),
            ends: match (members.first(), members.last()) {
                (Some(a), Some(b)) => Some((a.key.clone(), b.key.clone())),
                _ => None,
            },
        });
    }
    out
}

/// Two number keys in key order: whole ones exactly, others by value, then as written.
pub(crate) fn key_order(a: &KeyBar, b: &KeyBar) -> std::cmp::Ordering {
    let value = |l: &KeyBar| l.at.or_else(|| l.key.parse().ok()).unwrap_or(0.0);
    match (a.key.parse::<i128>(), b.key.parse::<i128>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        _ => value(a).total_cmp(&value(b)),
    }
    .then_with(|| a.key.cmp(&b.key))
}

/// Whether every key is a number: such keys are drawn in key order, so a map of
/// `bin → count` draws its histogram.
fn number_keys(keys: &[KeyBar]) -> bool {
    !keys.is_empty()
        && keys
            .iter()
            .all(|k| crate::maps::read::is_number_text(&k.key))
}

impl Chart {
    /// The views of the keys chart: shares and sums of a closed map's keys; sums and
    /// rows of the keys of a map keyed by data whose values are numbers; one view
    /// otherwise.
    pub(super) fn key_views(&self) -> &'static [&'static str] {
        match self.key_bars().map(|k| (k.of, k)) {
            Some((KeysOf::Data { sums: true, .. }, _)) => &[SUMS, SHARES],
            Some((KeysOf::Data { sums: false, .. } | KeysOf::List, _)) => &[],
            // Number keys with numbers under them open on their sums, in key order.
            Some((KeysOf::Map, k)) if number_keys(&k.keys) && k.keys.iter().any(summed) => {
                &[SUMS, SHARES]
            }
            _ => &[SHARES, SUMS],
        }
    }

    /// The total the sums are shares of: of the lines drawn, or of every key of a map
    /// keyed by data, whose lines may be its largest keys only.
    fn sum_total(&self, lines: &[KeyBar]) -> Option<f64> {
        match self.key_bars() {
            Some(k) if matches!(k.of, KeysOf::Data { .. }) => whole(&k.keys),
            _ => whole(lines),
        }
    }

    /// What the bars are, once they are counted.
    pub(super) fn keys_of(&self) -> KeysOf {
        self.key_bars().map(|k| k.of).unwrap_or_default()
    }

    /// The chart's key bar.
    pub(super) fn keys_bar(&self) -> Vec<(&'static str, &'static str, u8)> {
        key_bar(self.keys_of(), self.on(SUMS))
    }

    /// The status line's name of the chart.
    pub(super) fn keys_status(&self) -> String {
        match self.keys_of() {
            KeysOf::List => " Elements · rows holding each".to_string(),
            KeysOf::Data { .. } if !self.on(SUMS) => " Keys · Rows with each".to_string(),
            _ => format!(" Keys · {}", self.view_name().unwrap_or_default()),
        }
    }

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
        if let KeysOf::Data { numbers, .. } = k.of {
            let sums = self.on(SUMS);
            // The sums leave out a key with no number under it; its rows still count.
            let mut lines: Vec<KeyBar> = match sums {
                true => k.keys.iter().filter(|b| b.sum.is_some()).cloned().collect(),
                false => k.keys.clone(),
            };
            if numbers {
                lines.sort_by(key_order);
                if lines.len() > self.room_lines() {
                    lines = ranges(&lines, self.room_lines(), k.rows);
                }
                return lines;
            }
            lines.sort_by(|a, b| {
                let larger = match (sums, a.exact, b.exact) {
                    (true, Some(x), Some(y)) => y.cmp(&x),
                    (true, _, _) => b.sum.unwrap_or(0.0).total_cmp(&a.sum.unwrap_or(0.0)),
                    (false, _, _) => b.rows.cmp(&a.rows),
                };
                larger.then_with(|| a.key.cmp(&b.key))
            });
            lines.truncate(crate::config::DATA_KEY_BARS);
            return lines;
        }
        if k.of == KeysOf::List {
            return k.keys.clone();
        }
        let in_order = number_keys(&k.keys);
        if !self.on(SUMS) {
            let mut lines = k.keys.clone();
            if in_order {
                lines.sort_by(key_order);
            }
            return lines;
        }
        let mut lines: Vec<KeyBar> = k.keys.iter().filter(|b| summed(b)).cloned().collect();
        if in_order {
            lines.sort_by(key_order);
            return lines;
        }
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
        let of = self.keys_of();
        match (key.code, of) {
            (KeyCode::Enter | KeyCode::Char('f'), KeysOf::List) => Outcome::KeepElement {
                list: map.to_string(),
                element: line.key.clone(),
            },
            (KeyCode::Enter, KeysOf::Data { .. }) if line.span.is_some() && line.keys == 0 => {
                Outcome::Say(format!(" No key falls in {} ", line.key))
            }
            (KeyCode::Enter, KeysOf::Data { .. }) => Outcome::KeyRows {
                map: map.to_string(),
                filters: line_filters(line),
                what: line.key.clone(),
            },
            (KeyCode::Char('f'), KeysOf::Data { .. }) if line.span.is_some() => {
                Outcome::Say(format!(
                    " {} holds {} keys: Enter opens their rows in a tab ",
                    line.key,
                    scale::count(line.keys)
                ))
            }
            (KeyCode::Enter, KeysOf::Map) => Outcome::ChartKey {
                map: map.to_string(),
                key: line.key.clone(),
            },
            (KeyCode::Char('f'), _) => Outcome::KeepKey {
                map: map.to_string(),
                key: line.key.clone(),
            },
            (KeyCode::Char('o'), _) => match line.first {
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
        let of = k.of;
        let lines = self.key_lines();
        if of == KeysOf::List {
            let header = vec![
                format!("element of {map}"),
                "rows".to_string(),
                "share of rows".to_string(),
            ];
            let table = lines
                .iter()
                .map(|l| {
                    vec![
                        l.key.clone(),
                        scale::count(l.rows),
                        scale::share(l.rows, total),
                    ]
                })
                .collect();
            let n = lines.len();
            let named = format!(
                "{} {}",
                scale::count(n),
                if n == 1 { "element" } else { "elements" }
            );
            return Ok((header, vec![false, true, true], table, named));
        }
        let named = |n: usize| {
            format!(
                "{} {}",
                scale::count(n),
                if n == 1 { "key" } else { "keys" }
            )
        };
        if self.on(SUMS) {
            // Shares only of a total no sum below zero takes from.
            let whole = self.sum_total(&lines);
            let mut header = vec![format!("key of {map}"), "sum".to_string()];
            if whole.is_some() {
                header.push("share of the sum".to_string());
            }
            header.push("rows".to_string());
            let table = lines
                .iter()
                .map(|l| {
                    let mut line = vec![crate::maps::key_shown(&l.key).into_owned(), sum_text(l)];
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
                    crate::maps::key_shown(&l.key).into_owned(),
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
        match k.of {
            KeysOf::List => {
                let n = k.keys.len();
                return vec![
                    format!("elements of {}", k.map),
                    "rows holding each".to_string(),
                    rows(k.rows),
                    format!(
                        "{} {}",
                        scale::count(n),
                        if n == 1 { "element" } else { "elements" }
                    ),
                ];
            }
            KeysOf::Data { numbers, .. } => {
                let sums = self.on(SUMS);
                let head = match sums {
                    true => format!("sums per key of {}", k.map),
                    false => format!("rows with each key of {}", k.map),
                };
                let lines = self.key_lines();
                let summed = k.keys.iter().filter(|b| b.sum.is_some()).count();
                let all = if sums { summed } else { k.keys.len() };
                let out = k.keys.len() - all;
                let which = match (numbers, lines.len() < all) {
                    (true, false) => format!("all {} in key order", keys(all)),
                    (true, true) => format!(
                        "{} in key order, in {} ranges",
                        keys(all),
                        scale::count(lines.len())
                    ),
                    (false, false) => keys(all),
                    (false, true) => format!(
                        "{} {} of {}",
                        scale::count(lines.len()),
                        if sums { "largest" } else { "most common" },
                        keys(all)
                    ),
                };
                let mut parts = vec![head, which];
                if out > 0 {
                    parts.push(format!("{} left out: not numbers", scale::count(out)));
                }
                parts.push(rows(k.rows));
                return parts;
            }
            KeysOf::Map => {}
        }
        let in_order = number_keys(&k.keys);
        if !self.on(SUMS) {
            let mut parts = vec![
                format!("keys of {}", k.map),
                "share of rows with each".to_string(),
                rows(k.rows),
                keys(k.keys.len()),
            ];
            if in_order {
                parts.push("in key order".to_string());
            }
            return parts;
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
        let order = if in_order { " in key order" } else { "" };
        let head = |map: &str| format!("sums of {} of {map}{order}", keys(numbers));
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
        let of = self.keys_of();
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
        let whole = self.sum_total(&lines);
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
        let name_w = widest(
            &mut lines
                .iter()
                .map(|l| draw::width(&shown_key(l, of)) as usize),
        )
        .min((inner.width / 3).max(10));
        let kind_w = widest(&mut lines.iter().map(|l| kind_word(l).len()));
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
            draw::put(
                buf,
                inner,
                x0,
                y,
                &super::cut(&shown_key(line, of), name_w),
                name,
            );
            draw::put(buf, inner, kind_x, y, &kind_word(line), dim);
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
                "   {} · {} of rows {} · {}",
                rows(line.rows),
                scale::share(line.rows, total),
                match self.keys_of() {
                    KeysOf::List => "hold it",
                    _ if line.keys > 1 || line.span.is_some() => "have one of them",
                    _ => "have it",
                },
                kind_word(line)
            ),
        };
        let y = inner.bottom() - 1;
        let accent = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);
        let x = draw::put(buf, inner, x0, y, &shown_key(line, of), accent);
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }
}

/// A key or an element as drawn: an empty element (`[, x]`) said in words, an empty
/// key `""`, as everywhere a key is drawn.
fn shown_key(line: &KeyBar, of: KeysOf) -> String {
    match (line.key.is_empty(), of) {
        (true, KeysOf::List) => "(empty)".to_string(),
        (true, _) => crate::maps::key_shown("").into_owned(),
        (false, _) => line.key.clone(),
    }
}

/// The word in the type column: the values' type, or how many keys a range holds.
fn kind_word(line: &KeyBar) -> String {
    match line.span {
        Some(_) => format!(
            "{} {}",
            scale::count(line.keys),
            if line.keys == 1 { "key" } else { "keys" }
        ),
        None => line.kind.word().to_string(),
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
