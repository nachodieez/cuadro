//! The info box (`e`): the facts of one column that answer the questions of its kind.
//!
//! An id says whether the rows have one row per value and who repeats; a measure where
//! its values sit and how skewed they are; a category or a flag its mix; a date its
//! span, its pace and its holes ([`crate::kind`] decides which). The box has a cursor:
//! `Enter` on a line does what the line is about (go to the row of the largest value,
//! keep the rows at or above a percentile, keep a value's rows), always through
//! [`App::add_filter`], so the filter is an ordinary one. `y` copies a line's value, `M`
//! the whole box as a Markdown table, `t` switches the kind.
//!
//! When a filter is on, each line is given for these rows and for every row of the
//! table side by side, shares as shares so they can be compared.

use crate::app::{group_digits, nearest_rank, value_list_query, App, Mode};
use crate::kind::{self, Kind, LIST_LINES};
use crate::plot::ladder;
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use polars::prelude::*;
use ratatui::{
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};
use std::collections::HashMap;

/// Values that repeat beyond this many are too many for one `in [...]` filter.
pub const MAX_LIST: usize = 1_000;
/// A value longer than this is cut in the box (copied whole with `y`).
const MAX_LABEL: usize = 32;
/// The narrowest the labels are cut to when the box is too wide for the pane.
const LABEL_MIN: usize = 12;
/// Values listed at each end of a measure (Smallest, Largest).
const VALUES_AT_AN_END: usize = 5;
/// Values of a list (Smallest, Largest, Most common) set beside all rows: two, so the
/// box of a comparison fits a pane of 100 columns.
const COMPARED: usize = 2;
const THESE: &str = "these rows";
/// The lines of a measure's ends: they need 1,000 rows, so a filter can leave them to
/// all rows alone.
const ENDS: [&str; 2] = ["Low end", "High end"];
const ALL: &str = "all rows";

/// What `Enter` on a line does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Nothing: the line only says something.
    None,
    /// Put the cursor on this row of the view.
    GoToRow(usize),
    /// Add this filter on the column.
    Filter(String),
    /// Add these filters on the column (a day of times: `>=` it and `<` the next).
    Filters(Vec<String>),
    /// Say this in the bottom line instead (a filter that would be too long).
    Say(String),
    /// Open the value list (`u`), or the key list of a map.
    OpenValues,
    /// Keep the rows whose map has this key: its column shown beside the map, with
    /// the filter `has`.
    KeepKey(String),
}

/// What a line shows in the column of all rows, beside these rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Compare {
    /// The value, as for these rows.
    Value,
    /// The share: counts of two sets of rows are not comparable, shares are.
    Share,
}

/// One line of the box.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    /// What the line is, to find the same line among all rows: the label, or `=value`
    /// for a value of a category.
    pub key: String,
    pub label: String,
    pub value: String,
    /// A share in percent, shown after the value, of `unit`.
    pub pct: Option<f64>,
    pub unit: &'static str,
    /// Text after the value when there is no share: `row 7,312`, `5.1 × the median`.
    pub note: String,
    pub compare: Compare,
    pub action: Action,
    /// What `y` copies: the value as the table writes it.
    pub copy: String,
    /// A count of none: its share (0%) is left out, but for comparing.
    none: bool,
    /// The values of a line that holds several (`Median 12  p10 0 · p90 120`), each
    /// with its own `Enter` and `y`; `h` and `l` pick one. Empty for a line of one.
    pub parts: Vec<Part>,
    /// The label beside all rows, where the parts are named (`Median · p10 · p90`).
    pub compare_label: String,
    /// How many parts are compared with all rows.
    compare_parts: usize,
}

/// One value of a line that holds several.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Finds the same part among all rows (`p10`, or the place in a list).
    pub key: String,
    /// Written before the value (`p10`), or nothing.
    pub name: String,
    pub value: String,
    /// Written after it: `(20,130 rows)`, `33.0%`.
    pub after: String,
    pub copy: String,
    pub action: Action,
}

impl Part {
    fn new(key: &str, name: &str, value: String, copy: String, action: Action) -> Self {
        Part {
            key: key.to_string(),
            name: name.to_string(),
            value,
            after: String::new(),
            copy,
            action,
        }
    }

    fn after(mut self, after: String) -> Self {
        self.after = after;
        self
    }

    /// The part as the line writes it: `p10 0`, `1 (85 rows)`.
    fn text(&self) -> String {
        [self.name.as_str(), self.value.as_str(), self.after.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The part beside all rows: the value, with its share when it has one.
    fn compared(&self) -> String {
        match self.after.split(' ').next() {
            Some(share) if share.ends_with('%') => format!("{} {share}", self.value),
            _ => self.value.clone(),
        }
    }
}

impl Fact {
    fn new(label: &str, value: String) -> Self {
        Fact {
            key: label.to_string(),
            label: label.to_string(),
            copy: value.replace(',', ""),
            value,
            pct: None,
            unit: "",
            note: String::new(),
            compare: Compare::Value,
            action: Action::None,
            none: false,
            parts: Vec::new(),
            compare_label: String::new(),
            compare_parts: 0,
        }
    }

    /// A line of several values: the first in the column of values, the others after
    /// it. `compared` of them are set beside all rows, under `compare_label`.
    fn of_parts(label: &str, parts: Vec<Part>, compare_label: String, compared: usize) -> Self {
        let first = &parts[0];
        let value = [first.name.as_str(), first.value.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let mut fact = Fact {
            copy: first.copy.clone(),
            action: first.action.clone(),
            compare_label,
            compare_parts: compared.min(parts.len()),
            parts,
            ..Fact::new(label, value)
        };
        fact.note = fact.note_of(fact.parts.len());
        fact
    }

    /// The note of a line of several values with its first `k` values: what follows
    /// the first, then the others.
    fn note_of(&self, k: usize) -> String {
        let Some(first) = self.parts.first() else {
            return self.note.clone();
        };
        std::iter::once(first.after.clone())
            .chain(self.parts[1..k.max(1)].iter().map(Part::text))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// The parts `h` and `l` pick from, of the first `shown`: a line of one value has
    /// none to pick.
    pub fn picks(&self, compare: bool, shown: usize) -> usize {
        let n = if compare {
            self.compare_parts
        } else {
            self.parts.len()
        }
        .min(shown);
        if self.parts[..n]
            .iter()
            .filter(|p| p.action != Action::None)
            .count()
            >= 2
        {
            n
        } else {
            0
        }
    }

    /// The label of the line, beside all rows or alone.
    fn shown_label(&self, compare: bool) -> &str {
        if compare && !self.compare_label.is_empty() {
            &self.compare_label
        } else {
            &self.label
        }
    }

    /// The compared parts of this line, each read from `from` by its key (`—` where
    /// it has none).
    fn compared_parts(&self, from: &Fact) -> Vec<String> {
        self.parts[..self.compare_parts]
            .iter()
            .map(|p| {
                from.parts
                    .iter()
                    .find(|q| q.key == p.key)
                    .map_or_else(|| "—".to_string(), Part::compared)
            })
            .collect()
    }

    /// A blank line between groups.
    fn gap() -> Self {
        Fact::new("", String::new())
    }

    fn is_gap(&self) -> bool {
        self.label.is_empty()
    }

    /// A count with its share of the rows.
    fn count(label: &str, n: usize, rows: usize) -> Self {
        Fact {
            pct: Some(pct(n, rows)),
            unit: "of rows",
            compare: Compare::Share,
            none: n == 0,
            ..Fact::new(label, count(n))
        }
    }

    fn note(mut self, note: String) -> Self {
        self.note = note;
        self
    }

    fn act(mut self, action: Action) -> Self {
        self.action = action;
        self
    }

    /// The share shown after the value, for these rows alone: not for a count of 0,
    /// and not when the line has a note of its own (`Appear again 330  780 rows`).
    fn shown_pct(&self) -> Option<f64> {
        self.pct.filter(|_| !self.none && self.note.is_empty())
    }

    /// The text of this line in a column of the comparison.
    fn compared(&self) -> String {
        if !self.parts.is_empty() {
            return self.compared_parts(self).join(" · ");
        }
        match (self.compare, self.pct) {
            (Compare::Share, Some(p)) => share(p),
            _ => self.value.clone(),
        }
    }

    /// What the compared numbers are a share of, or nothing for plain values.
    fn compared_unit(&self) -> &'static str {
        match (self.compare, self.pct) {
            (Compare::Share, Some(_)) => self.unit,
            // `Top 1% of rows hold` is a share in itself.
            _ if self.value.ends_with('%') => self.unit,
            _ => "",
        }
    }
}

/// The facts of one column over one set of rows.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub lines: Vec<Fact>,
    /// Different values, the empty cell left out.
    pub distinct: usize,
    /// For a category or a flag: each value's share of the rows, by its key.
    pub shares: HashMap<String, f64>,
    /// Lines not shown, for the other column of a comparison to say the same line
    /// (a measure's "Most common" and "Most common, not 0").
    pub spare: Vec<Fact>,
}

fn count(n: usize) -> String {
    group_digits(&n.to_string())
}

fn pct(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

fn share(p: f64) -> String {
    format!("{p:.1}%")
}

/// The filter that keeps the rows holding `value` (`None` for the empty cell).
fn keep_value(value: Option<&str>) -> String {
    match value {
        None => "= (null)".to_string(),
        // Said as a list when `= value` would not survive: spaces at either end, or the
        // word that means an empty cell.
        Some(v) if v.trim() != v || v.is_empty() || v == "(null)" => {
            value_list_query(&[Some(v)], false)
        }
        Some(v) => format!("= {v}"),
    }
}

/// Every value of `series` with its rows, the most rows first (then by text). The
/// empty cell is `None`.
pub(crate) fn value_counts(series: &Series) -> Vec<(Option<String>, usize)> {
    let Ok(cast) = series.cast(&DataType::String) else {
        return Vec::new();
    };
    let Ok(text) = cast.str() else {
        return Vec::new();
    };
    let mut map: HashMap<Option<&str>, usize> = HashMap::new();
    for value in text.into_iter() {
        *map.entry(value).or_insert(0) += 1;
    }
    let mut pairs: Vec<(Option<String>, usize)> = map
        .into_iter()
        .map(|(v, n)| (v.map(str::to_string), n))
        .collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pairs
}

/// The facts of `series` read as a column of `kind`.
pub fn facts(series: &Series, kind: Kind) -> Facts {
    match kind {
        Kind::Id => id_facts(series),
        Kind::Measure => measure_facts(series),
        Kind::Category | Kind::Flag => category_facts(series),
        Kind::Date => date_facts(series),
        Kind::Map | Kind::Other => plain_facts(series, kind == Kind::Map),
        Kind::List => {
            let form = crate::maps::list::ListForm::Brackets;
            list_facts(series, &crate::maps::list::count(series, &form), &form)
        }
    }
}

pub(crate) fn distinct(series: &Series) -> usize {
    series.n_unique().unwrap_or(0) - usize::from(series.null_count() > 0)
}

fn empty_fact(series: &Series) -> Fact {
    let empty = series.null_count();
    let fact = Fact::count("Empty", empty, series.len());
    if empty > 0 {
        fact.act(Action::Filter(keep_value(None)))
    } else {
        fact
    }
}

/// Is this the grain, and who repeats.
fn id_facts(series: &Series) -> Facts {
    let rows = series.len();
    let counts: Vec<(String, usize)> = value_counts(series)
        .into_iter()
        .filter_map(|(v, n)| Some((v?, n)))
        .collect();
    let distinct = counts.len();
    let once = counts.iter().filter(|(_, n)| *n == 1).count();
    let again: Vec<&(String, usize)> = counts.iter().filter(|(_, n)| *n > 1).collect();
    let again_rows: usize = again.iter().map(|(_, n)| n).sum();
    let mut lines = vec![
        empty_fact(series),
        Fact::new("Different values", count(distinct)),
        Fact {
            pct: Some(pct(once, distinct)),
            unit: "of values",
            compare: Compare::Share,
            none: once == 0,
            ..Fact::new("Appear once", count(once))
        },
    ];
    let mut repeat = Fact {
        pct: Some(pct(again_rows, rows)),
        unit: "of rows",
        compare: Compare::Share,
        none: again.is_empty(),
        ..Fact::new("Appear again", count(again.len()))
    };
    if !again.is_empty() {
        repeat.note = format!("{} rows", count(again_rows));
    }
    if again.len() > MAX_LIST {
        repeat.action = Action::Say(format!(
            " {} values appear again: too many for one filter · u lists them, the most rows first ",
            count(again.len())
        ));
    } else if !again.is_empty() {
        let values: Vec<Option<&str>> = again.iter().map(|(v, _)| Some(v.as_str())).collect();
        repeat.action = Action::Filter(value_list_query(&values, false));
    }
    lines.push(repeat);
    if let Some((value, most)) = counts.first() {
        let mut fact = Fact::new("Most rows for one", count(*most));
        if *most > 1 {
            fact.note = value.clone();
            fact.copy = value.clone();
            fact.action = Action::Filter(keep_value(Some(value)));
        }
        lines.push(fact);
    }
    Facts {
        lines,
        distinct,
        shares: HashMap::new(),
        spare: Vec::new(),
    }
}

/// Where the values sit, and how skewed they are.
fn measure_facts(series: &Series) -> Facts {
    let rows = series.len();
    let floats: Vec<Option<f64>> = series
        .cast(&DataType::Float64)
        .ok()
        .and_then(|s| s.f64().ok().map(|ca| ca.into_iter().collect()))
        .unwrap_or_default();
    let zero = floats.iter().filter(|v| **v == Some(0.0)).count();
    let negative = floats.iter().filter(|v| v.is_some_and(|v| v < 0.0)).count();
    // NaN and infinities are not drawn by the chart, so they are not read here either.
    let odd = floats
        .iter()
        .filter(|v| v.is_some_and(|v| !v.is_finite()))
        .count();
    let distinct = distinct(series);
    let with_action = |fact: Fact, n: usize, query: &str| {
        if n > 0 {
            fact.act(Action::Filter(query.to_string()))
        } else {
            fact
        }
    };
    let mut spare = Vec::new();
    let mut lines = vec![
        empty_fact(series),
        with_action(Fact::count("Zero", zero, rows), zero, "= 0"),
        with_action(Fact::count("Negative", negative, rows), negative, "< 0"),
        Fact::new("Different values", count(distinct)),
    ];
    if odd > 0 {
        lines.insert(3, Fact::count("NaN or infinite", odd, rows));
    }

    let sorted = series
        .drop_nulls()
        .sort(SortOptions::default())
        .unwrap_or_else(|_| series.clear());
    let sorted_text = sorted.cast(&DataType::String).ok();
    let sorted_text = sorted_text.as_ref().and_then(|s| s.str().ok());
    let mut numbers: Vec<f64> = floats
        .iter()
        .flatten()
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    numbers.sort_by(f64::total_cmp);
    let n = numbers.len();
    // The value at a rank as the table writes it, without the `.0` of a whole number
    // (as the chart writes it); with NaN or infinities among the values, from the number.
    let at = |i: usize| -> String {
        match sorted_text.filter(|_| odd == 0) {
            Some(t) => ladder::plain(t.get(i).unwrap_or_default()).to_string(),
            None => crate::plot::scale::exact(numbers[i]),
        }
    };
    let row_of = |target: f64| floats.iter().position(|v| *v == Some(target));
    if n > 0 {
        lines.push(Fact::gap());
        // A percentile as a part of a line: its value as the table writes it, and the
        // rows `Enter` keeps: at or above it, or at or below it under the median; of a
        // line without zeros, the rows other than 0 too.
        let part = |key: &str, name: &str, i: usize, below: bool, not_zero: bool| {
            let raw = at(i);
            let query = format!("{} {raw}", if below { "<=" } else { ">=" });
            let action = if not_zero {
                Action::Filters(vec!["!= 0".to_string(), query])
            } else {
                Action::Filter(query)
            };
            Part::new(key, name, group_digits(&raw), raw, action)
        };
        let keys = |parts: &[Part]| {
            parts
                .iter()
                .map(|p| p.key.as_str())
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let rank = |q: f64| nearest_rank(n, q).unwrap_or(0);
        let shown = |q: f64| ladder::supported(n, q);

        // The middle, with its usual range: p10 to p90.
        let mut middle = vec![part("Median", "", rank(0.5), false, false)];
        if shown(0.1) {
            middle.push(part("p10", "p10", rank(0.1), true, false));
            middle.push(part("p90", "p90", rank(0.9), false, false));
        }
        let label = keys(&middle);
        lines.push(Fact::of_parts("Median", middle, label, 3));

        let sum: f64 = numbers.iter().sum();
        let mean = sum / n as f64;
        let median = numbers[rank(0.5)];
        let mut fact = Fact::new("Mean", ladder::mean_text(mean, &numbers));
        fact.copy = mean.to_string();
        if median > 0.0 && mean.is_finite() {
            fact.note = format!("{:.1} × the median", mean / median);
        }
        lines.push(fact);

        // Each end, from the middle out, as far as the rows support it.
        for (label, rungs, below) in [
            ("Low end", [("p1", 0.01), ("p0.1", 0.001)], true),
            ("High end", [("p99", 0.99), ("p99.9", 0.999)], false),
        ] {
            let parts: Vec<Part> = rungs
                .iter()
                .filter(|(_, q)| shown(*q))
                .map(|(name, q)| part(name, name, rank(*q), below, false))
                .collect();
            if !parts.is_empty() {
                let compare_label = keys(&parts);
                lines.push(Fact::of_parts(label, parts, compare_label, 2));
            }
        }

        // The middle of the rows that are not 0, when zeros are many.
        let not_zero: Vec<usize> = (0..n).filter(|i| numbers[*i] != 0.0).collect();
        let m = not_zero.len();
        if m > 0 && zero > 0 {
            let r = |q: f64| not_zero[nearest_rank(m, q).unwrap_or(0)];
            let mut parts = vec![part("median", "", r(0.5), false, true)];
            if ladder::supported(m, 0.1) {
                parts.push(part("p10", "p10", r(0.1), true, true));
                parts.push(part("p90", "p90", r(0.9), false, true));
            }
            let compared = parts.len();
            let compare_label = format!("Not 0: {}", keys(&parts));
            parts.push(
                Part::new(
                    "rows",
                    "",
                    count(m),
                    m.to_string(),
                    Action::Filter("!= 0".to_string()),
                )
                .after(if m == 1 { "row" } else { "rows" }.to_string()),
            );
            let fact = Fact::of_parts("Without zeros", parts, compare_label, compared);
            if zero * 5 >= rows {
                lines.push(fact);
            } else {
                spare.push(fact);
            }
        }

        // The values themselves at each end, each with its rows when it has several.
        lines.push(Fact::gap());
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for i in 0..n {
            match runs.last_mut() {
                Some((_, k)) if numbers[i] == numbers[i - 1] => *k += 1,
                _ => runs.push((i, 1)),
            }
        }
        let value_part = |place: usize, &(i, k): &(usize, usize)| {
            let raw = at(i);
            let action = row_of(numbers[i]).map_or(Action::None, Action::GoToRow);
            let part = Part::new(&place.to_string(), "", group_digits(&raw), raw, action);
            if k > 1 {
                part.after(format!("({})", count(k)))
            } else {
                part
            }
        };
        // The first count of a line says what it counts: `0 (1,488 rows) · 1 (1,713)`.
        let say_rows = |mut parts: Vec<Part>| {
            if let Some(p) = parts.iter_mut().find(|p| !p.after.is_empty()) {
                p.after = p.after.replace(')', " rows)");
            }
            parts
        };
        if n < 10 || runs.len() <= VALUES_AT_AN_END {
            let parts = say_rows(
                runs.iter()
                    .enumerate()
                    .map(|(k, r)| value_part(k, r))
                    .collect(),
            );
            lines.push(Fact::of_parts(
                "Values",
                parts,
                "Values".to_string(),
                COMPARED,
            ));
        } else {
            for (label, ends) in [
                (
                    "Smallest",
                    runs.iter().take(VALUES_AT_AN_END).collect::<Vec<_>>(),
                ),
                (
                    "Largest",
                    runs.iter().rev().take(VALUES_AT_AN_END).collect(),
                ),
            ] {
                let parts = say_rows(
                    ends.iter()
                        .enumerate()
                        .map(|(k, r)| value_part(k, r))
                        .collect(),
                );
                lines.push(Fact::of_parts(label, parts, label.to_string(), COMPARED));
            }
        }

        // Spikes at exact values: the values that repeat most, 0 left to its own line.
        let is_zero = |v: &str| v.parse::<f64>().is_ok_and(|x| x == 0.0);
        let common: Vec<Part> = value_counts(series)
            .into_iter()
            .filter_map(|(v, k)| Some((v?, k)))
            .filter(|(v, k)| *k > 1 && !is_zero(v) && v.parse::<f64>().is_ok_and(f64::is_finite))
            .take(3)
            .enumerate()
            .map(|(i, (v, k))| {
                let unit = if i == 0 { " of rows" } else { "" };
                Part::new(
                    &i.to_string(),
                    "",
                    group_digits(ladder::plain(&v)),
                    ladder::plain(&v).to_string(),
                    Action::Filter(keep_value(Some(&v))),
                )
                .after(format!("{}{unit}", share(pct(k, rows))))
            })
            .collect();
        if !common.is_empty() {
            let label = if zero > 0 {
                "Most common, not 0"
            } else {
                "Most common"
            };
            let mut fact = Fact::of_parts(label, common, label.to_string(), COMPARED);
            fact.key = "Most common".to_string();
            lines.push(fact);
        }

        // Whether a few rows hold most of the total: the top 1% from 100 rows, the top
        // 10% from ten (each then at least one row), else the largest row.
        if numbers[0] >= 0.0 && sum > 0.0 && n >= 2 {
            let held = |k: usize| numbers[n - k..].iter().sum::<f64>() * 100.0 / sum;
            let top = |p: f64| ((n as f64 * p).ceil() as usize).clamp(1, n);
            let part = |key: &str, name: &str, h: f64| {
                Part::new(key, name, share(h), format!("{h:.1}"), Action::None)
            };
            // Beside all rows the label says what the shares are of.
            let (label, compare_label, mut parts) = if n >= 100 {
                (
                    "Top 1% of rows hold",
                    "Sum held by top 1% · 10%",
                    vec![
                        part("1%", "", held(top(0.01))),
                        part("10%", "top 10% hold", held(top(0.1))),
                    ],
                )
            } else if n >= 10 {
                let p = vec![part("10%", "", held(top(0.1)))];
                ("Top 10% of rows hold", "Sum held by top 10%", p)
            } else {
                let p = vec![part("largest", "", held(1))];
                ("Largest row holds", "Sum held by largest row", p)
            };
            parts[0].after = "of the sum".to_string();
            let compared = parts.len();
            let mut fact = Fact::of_parts(label, parts, compare_label.to_string(), compared);
            fact.key = "Top".to_string();
            lines.push(fact);
        }
    }
    Facts {
        lines,
        distinct,
        shares: HashMap::new(),
        spare,
    }
}

/// The mix: every value with its rows, as many as fit.
fn category_facts(series: &Series) -> Facts {
    let rows = series.len();
    let counts = value_counts(series);
    let distinct = counts.iter().filter(|(v, _)| v.is_some()).count();
    let shares = counts
        .iter()
        .map(|(v, n)| (value_key(v.as_deref()), pct(*n, rows)))
        .collect();
    let fits = counts.len() <= LIST_LINES;
    let shown = if fits { counts.len() } else { LIST_LINES - 1 };
    let mut lines: Vec<Fact> = counts
        .iter()
        .take(shown)
        .map(|(v, n)| {
            let label = v.as_deref().unwrap_or("(empty)");
            let mut fact = Fact::count(label, *n, rows);
            fact.key = value_key(v.as_deref());
            fact.copy = v.clone().unwrap_or_default();
            fact.action = Action::Filter(keep_value(v.as_deref()));
            fact
        })
        .collect();
    if !fits {
        let more = counts.len() - shown;
        let mut fact = Fact::new(&format!("{} more values", count(more)), String::new());
        fact.key = "more".to_string();
        fact.note = "u lists them".to_string();
        fact.action = Action::OpenValues;
        lines.push(fact);
    }
    Facts {
        lines,
        distinct,
        shares,
        spare: Vec::new(),
    }
}

fn value_key(value: Option<&str>) -> String {
    format!("={}", value.unwrap_or("\u{0}"))
}

/// Days since 1970-01-01 as `(year, month, day)` (proleptic Gregorian calendar).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

pub(crate) fn day_text(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Every value of a date column as seconds since 1970, whatever it is stored as (a
/// date, a date with a time, or text); whether the values carry a time, and whether
/// they are plain dates (a filter then says `= day`).
pub(crate) fn date_seconds(series: &Series) -> (Vec<Option<i64>>, bool, bool) {
    let per_day = 86_400i64;
    let physical = || -> Vec<Option<i64>> {
        series
            .to_physical_repr()
            .cast(&DataType::Int64)
            .ok()
            .and_then(|s| s.i64().ok().map(|ca| ca.into_iter().collect()))
            .unwrap_or_default()
    };
    match series.dtype() {
        DataType::Date => (
            physical().into_iter().map(|v| Some(v? * per_day)).collect(),
            false,
            true,
        ),
        DataType::Datetime(unit, _) => {
            let per_second = match unit {
                TimeUnit::Nanoseconds => 1_000_000_000i64,
                TimeUnit::Microseconds => 1_000_000,
                TimeUnit::Milliseconds => 1_000,
            };
            let seconds = physical()
                .into_iter()
                .map(|v| Some(v?.div_euclid(per_second)))
                .collect();
            (seconds, true, false)
        }
        _ => {
            let stamps: Vec<Option<(i64, Option<i64>)>> = series
                .str()
                .map(|t| t.into_iter().map(|v| kind::parse_stamp(v?)).collect())
                .unwrap_or_default();
            let timed = stamps.iter().flatten().any(|(_, t)| t.is_some());
            let seconds = stamps
                .into_iter()
                .map(|v| v.map(|(d, t)| d * per_day + t.unwrap_or(0)))
                .collect();
            (seconds, timed, false)
        }
    }
}

/// The span, the pace and the holes.
fn date_facts(series: &Series) -> Facts {
    let per_day = 86_400i64;
    let (raw, timed, exact_day) = date_seconds(series);
    let distinct = distinct(series);
    let mut lines = vec![empty_fact(series)];
    let text = series.cast(&DataType::String).ok();
    let text = text.as_ref().and_then(|s| s.str().ok());
    let filled: Vec<(usize, i64)> = raw
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((i, (*v)?)))
        .collect();
    let first = filled.iter().min_by_key(|(_, v)| *v).copied();
    // The first row holding the latest value.
    let last = filled
        .iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .copied();
    let (Some((first_row, first)), Some((last_row, last))) = (first, last) else {
        return Facts {
            lines,
            distinct,
            shares: HashMap::new(),
            spare: Vec::new(),
        };
    };
    let shown = |row: usize| {
        text.and_then(|t| t.get(row))
            .unwrap_or_default()
            .to_string()
    };
    lines.push(Fact::gap());
    for (label, row) in [("First", first_row), ("Last", last_row)] {
        let value = shown(row);
        let mut fact = Fact::new(label, value.clone());
        fact.copy = value;
        fact.note = format!("row {}", count(row + 1));
        fact.action = Action::GoToRow(row);
        lines.push(fact);
    }
    let day = |v: i64| v.div_euclid(per_day);
    let span = day(last) - day(first) + 1;
    lines.push(Fact::new(
        "Span",
        format!(
            "{} day{}",
            count(span as usize),
            if span == 1 { "" } else { "s" }
        ),
    ));
    let mut per: HashMap<i64, usize> = HashMap::new();
    for (_, v) in &filled {
        *per.entry(day(*v)).or_insert(0) += 1;
    }
    let with = per.len();
    let mut days = Fact::new("Days with rows", count(with));
    days.note = format!("{} without", count(span as usize - with));
    lines.push(days);
    let mut sizes: Vec<usize> = per.values().copied().collect();
    sizes.sort_unstable();
    let median = sizes[nearest_rank(sizes.len(), 0.5).unwrap_or(0)];
    lines.push(Fact::new("Rows per day", count(median)).note("median".to_string()));
    // The busiest day; on a tie the earliest.
    if let Some((&busiest, &most)) = per.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) {
        let date = day_text(busiest);
        // A date is equal to its day; times are kept from the day to the next one, as
        // the time series keeps a day; a text starts with it.
        let action = if exact_day {
            Action::Filter(format!("= {date}"))
        } else if matches!(series.dtype(), DataType::Datetime(_, _)) {
            Action::Filters(vec![
                format!(">= {date}"),
                format!("< {}", day_text(busiest + 1)),
            ])
        } else {
            Action::Filter(format!("^{date}"))
        };
        let mut fact = Fact::new("Busiest day", date.clone());
        fact.copy = date;
        fact.note = format!("{} rows", count(most));
        fact.action = action;
        lines.push(fact);
    }
    if timed && filled.iter().any(|(_, v)| v.rem_euclid(per_day) != 0) {
        let per_hour = per_day / 24;
        let mut hours = [0usize; 24];
        for (_, v) in &filled {
            hours[(v.rem_euclid(per_day) / per_hour) as usize] += 1;
        }
        let (hour, most) = hours
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
            .map(|(h, n)| (h, *n))
            .unwrap_or_default();
        lines.push(
            Fact::new("Busiest hour", format!("{hour:02}:00"))
                .note(format!("{} rows", count(most))),
        );
    }
    Facts {
        lines,
        distinct,
        shares: HashMap::new(),
        spare: Vec::new(),
    }
}

/// What is true of a map or of anything else: how full it is and how varied.
fn plain_facts(series: &Series, map: bool) -> Facts {
    let distinct = distinct(series);
    let mut lines = vec![
        empty_fact(series),
        Fact::new("Different values", count(distinct)),
    ];
    if map {
        let mut keys = Fact::new("Keys", String::new()).note("u lists them".to_string());
        keys.action = Action::OpenValues;
        lines.push(keys);
    }
    Facts {
        lines,
        distinct,
        shares: HashMap::new(),
        spare: Vec::new(),
    }
}

/// The keys of a map listed in its box; past them, a line says how many more.
pub const MAP_KEYS: usize = LIST_LINES;

/// What is true of a map over some rows: how full it is (an empty map, `{}`, counts as
/// empty), how many keys it has and how many each map holds (`per_map`: one count per
/// row with a map), then its keys with their type and their share of the rows, the
/// most common first, and how many more.
pub fn map_facts(series: &Series, summary: &crate::maps::Summary, per_map: &[usize]) -> Facts {
    let rows = series.len();
    let nulls = series.null_count();
    let empty = crate::maps::empty_maps(series);
    let mut empty_line = Fact::count("Empty", empty, rows);
    if empty > 0 {
        // The rows counted, every spelling of an empty map (`{}`, `{ }`) by its text.
        let mut spellings: Vec<&str> = series
            .str()
            .map(|t| {
                t.into_iter()
                    .flatten()
                    .filter(|v| crate::maps::is_empty_map(v))
                    .collect()
            })
            .unwrap_or_default();
        spellings.sort_unstable();
        spellings.dedup();
        let values: Vec<Option<&str>> = std::iter::once(None)
            .chain(spellings.into_iter().map(Some))
            .collect();
        empty_line.action = Action::Filter(if empty == nulls {
            keep_value(None)
        } else {
            value_list_query(&values, false)
        });
    }
    if empty > nulls {
        empty_line.label = "Empty or {}".to_string();
    }
    let distinct = distinct(series);
    let mut keys = Fact::new("Keys", count(summary.keys.len())).note("u lists them".to_string());
    keys.action = Action::OpenValues;
    let mut lines = vec![
        empty_line,
        Fact::new("Different values", count(distinct)),
        keys,
    ];
    let mut sorted = per_map.to_vec();
    sorted.sort_unstable();
    if let (Some(i), Some(most)) = (nearest_rank(sorted.len(), 0.5), sorted.last()) {
        lines.push(Fact::new(
            "Keys per map",
            format!("median {} · most {}", count(sorted[i]), count(*most)),
        ));
    }
    let listed: Vec<&crate::maps::KeySummary> =
        summary.keys.iter().filter(|k| k.rows > 0).collect();
    let fits = listed.len() <= MAP_KEYS;
    let shown = if fits { listed.len() } else { MAP_KEYS - 1 };
    let shares = listed
        .iter()
        .map(|k| (value_key(Some(&k.key)), pct(k.rows, rows)))
        .collect();
    if !listed.is_empty() {
        lines.push(Fact::gap());
    }
    for key in listed.iter().take(shown) {
        let mut fact = Fact {
            key: value_key(Some(&key.key)),
            pct: Some(pct(key.rows, rows)),
            unit: "of rows",
            compare: Compare::Share,
            action: Action::KeepKey(key.key.clone()),
            // Beside all rows the columns hold shares: the type goes with the name.
            compare_label: format!("{} · {}", crate::maps::key_shown(&key.key), key.kind.word()),
            ..Fact::new(
                &crate::maps::key_shown(&key.key),
                key.kind.word().to_string(),
            )
        };
        fact.copy = key.key.clone();
        lines.push(fact);
    }
    if !fits {
        let more = listed.len() - shown;
        let word = if more == 1 { "key" } else { "keys" };
        let mut fact = Fact::new(&format!("{} more {word}", count(more)), String::new());
        fact.key = "more".to_string();
        fact.note = "u lists them".to_string();
        fact.action = Action::OpenValues;
        lines.push(fact);
    }
    Facts {
        lines,
        distinct,
        shares,
        spare: Vec::new(),
    }
}

/// The facts of a list column, from its elements counted over its rows: the rows with
/// no item, the different elements, the items per list (median and most), then the
/// elements with the share of the rows that hold each, the most rows first, [`MAP_KEYS`]
/// lines at most. `Enter` on an element keeps the rows that hold it.
pub fn list_facts(
    series: &Series,
    elements: &crate::maps::list::Elements,
    form: &crate::maps::list::ListForm,
) -> Facts {
    use crate::maps::list::holds_query;
    let rows = series.len();
    let nulls = series.null_count();
    let mut empty = Fact::count("Empty", elements.empty, rows);
    if elements.empty > 0 {
        empty.action = Action::Filter(holds_query(&[None], form));
    }
    // An empty list reads `[]`; a cell that is not a list has no items either.
    if elements.empty > nulls + elements.empty_lists {
        empty.label = "Empty or no items".to_string();
    } else if elements.empty > nulls {
        empty.label = "Empty or []".to_string();
    }
    let distinct = elements.counts.len();
    let mut different =
        Fact::new("Different elements", count(distinct)).note("u lists them".to_string());
    different.action = Action::OpenValues;
    let mut lines = vec![empty, different];
    if let Some((median, most)) = elements.median_most() {
        lines.push(Fact::new(
            "Items per list",
            format!("median {} · most {}", count(median), count(most)),
        ));
    }
    let fits = elements.counts.len() <= MAP_KEYS;
    let shown = if fits {
        elements.counts.len()
    } else {
        MAP_KEYS - 1
    };
    if !elements.counts.is_empty() {
        lines.push(Fact::gap());
    }
    for (element, n) in elements.counts.iter().take(shown) {
        let label = if element.is_empty() {
            "(empty element)"
        } else {
            element.as_str()
        };
        let mut fact = Fact::count(label, *n, rows);
        fact.key = value_key(Some(element));
        fact.action = Action::Filter(holds_query(&[Some(element)], form));
        fact.copy = element.clone();
        lines.push(fact);
    }
    if !fits {
        let more = elements.counts.len() - shown;
        let word = if more == 1 { "element" } else { "elements" };
        let mut fact = Fact::new(&format!("{} more {word}", count(more)), String::new());
        fact.key = "more".to_string();
        fact.note = "u lists them".to_string();
        fact.action = Action::OpenValues;
        lines.push(fact);
    }
    let shares = elements
        .counts
        .iter()
        .map(|(e, n)| (value_key(Some(e)), pct(*n, rows)))
        .collect();
    Facts {
        lines,
        distinct,
        shares,
        spare: Vec::new(),
    }
}

/// One line of the box: the fact over these rows, and over all rows when comparing.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxLine {
    pub fact: Fact,
    pub all: Option<String>,
}

/// The lines of the box. With `all` (the facts over every row of the table, and how
/// many rows that is), each line gets the same fact over all rows beside it.
pub fn compose(these: &Facts, rows: usize, all: Option<(&Facts, usize)>) -> Vec<BoxLine> {
    let Some((all, all_rows)) = all else {
        return these
            .lines
            .iter()
            .map(|fact| BoxLine {
                fact: fact.clone(),
                all: None,
            })
            .collect();
    };
    let mut lines = vec![BoxLine {
        fact: Fact::new("Rows", count(rows)),
        all: Some(count(all_rows)),
    }];
    // A list of values (a category's) says how many there are; a box with a line of
    // its own for it (a map's) does not say it twice.
    let listing = !these.shares.is_empty() || these.lines.iter().any(|f| f.key == "more");
    let said = these.lines.iter().any(|f| f.key == "Different values");
    if listing && !said {
        lines.push(BoxLine {
            fact: Fact::new("Different values", count(these.distinct)),
            all: Some(count(all.distinct)),
        });
    }
    // A line all rows support and these rows do not (a measure's ends, from 1,000
    // rows) stays in its place, `—` for these rows: the two columns go line for line.
    let have = |key: &str| these.lines.iter().any(|f| f.key == key);
    let mut theirs = all.lines.iter().peekable();
    for fact in &these.lines {
        if ENDS.contains(&fact.key.as_str()) || !fact.parts.is_empty() || fact.is_gap() {
            while let Some(a) = theirs.next_if(|a| a.key != fact.key) {
                if ENDS.contains(&a.key.as_str()) && !have(&a.key) {
                    let mut missing = Fact::new(&a.label, "—".to_string());
                    missing.compare_label = a.compare_label.clone();
                    lines.push(BoxLine {
                        fact: missing,
                        all: Some(a.compared()),
                    });
                }
            }
        }
        let other = if fact.is_gap() || fact.key == "more" {
            String::new()
        } else if let Some(p) = all.shares.get(&fact.key) {
            share(*p)
        } else if fact.key.starts_with('=') {
            share(0.0)
        } else {
            // Not given over all rows (no share of the sum with values below zero).
            // The parts of a line of several are found by their names.
            all.lines
                .iter()
                .chain(&all.spare)
                .find(|f| f.key == fact.key)
                .map_or_else(
                    || "—".to_string(),
                    |a| match fact.parts.is_empty() {
                        true => a.compared(),
                        false => fact.compared_parts(a).join(" · "),
                    },
                )
        };
        lines.push(BoxLine {
            fact: fact.clone(),
            all: Some(other),
        });
    }
    lines
}

/// What the info box keeps between openings, for one table: the guessed kinds, the
/// kinds chosen with `t`, and the facts over all rows (the table does not change).
#[derive(Default)]
pub struct InfoState {
    /// The open box (`Mode::Info`).
    pub open: Option<InfoBox>,
    /// Column → the view version it was guessed at, and the kind.
    guessed: HashMap<usize, (u64, Kind)>,
    /// Column name → the kind chosen with `t`.
    pub chosen: HashMap<String, Kind>,
    /// Column name → the separator its list was split at, for a column `t` made a list
    /// of (a list in brackets needs none).
    pub separators: HashMap<String, String>,
    /// The separator being typed, after `t` chose `list` for a column whose cells are
    /// not lists by themselves.
    pub asking: Option<SeparatorPrompt>,
    /// The column whose separator prompt was left with `Esc`: the next `t` on it goes
    /// past `list`, so the kinds still go round.
    skip_list: Option<String>,
    /// (column name, kind) → its facts over every row of the table.
    all_rows: HashMap<(String, Kind), Facts>,
}

/// The one-line prompt for the separator of a list chosen with `t`.
#[derive(Debug, Clone, PartialEq)]
pub struct SeparatorPrompt {
    /// The column, by name, and its kind before `t`.
    pub name: String,
    pub before: Kind,
    /// The separator as typed, proposed at first.
    pub text: String,
}

/// The box on screen.
pub struct InfoBox {
    /// The column; for the box of a key that has no column, its map.
    pub col: usize,
    /// The key of the map `col`, for the box of a key that has no column yet (from a
    /// key line of the column list).
    pub key: Option<String>,
    pub name: String,
    pub kind: Kind,
    /// Rows of the view.
    pub rows: usize,
    /// Rows of the whole table, when the box compares.
    pub all_rows: Option<usize>,
    /// The sender cut the result at this many rows: the whole table is its first rows
    /// only (or, in a rows tab, made from them).
    pub partial: Option<usize>,
    pub distinct: usize,
    pub lines: Vec<BoxLine>,
    pub cursor: usize,
    /// Which value of a line of several `Enter` and `y` act on (`h` and `l`).
    pub part: usize,
    /// How many values of each line are drawn: in a narrow pane the last values of a
    /// line are left out whole, and `h` / `l` do not pick them. Empty before a draw.
    shown: Vec<usize>,
    scroll: usize,
    /// The view version the facts were read at.
    pub version: u64,
    /// Where the box and its first line were drawn, for the mouse.
    pub popup: Rect,
    list: Rect,
    /// Opened from the column list (`e` there): closing goes back to it, and `h`/`l`
    /// move along its lines.
    pub from_list: bool,
}

impl InfoBox {
    /// The heading of the column of all rows: `all rows`, or `first 1,000 rows` for a
    /// result that was cut.
    fn all_heading(&self) -> String {
        match (self.partial, self.all_rows) {
            (Some(n), Some(_)) => format!("first {} rows", count(n)),
            _ => ALL.to_string(),
        }
    }

    /// The line under the cursor.
    pub fn current(&self) -> Option<&Fact> {
        self.lines.get(self.cursor).map(|l| &l.fact)
    }

    /// Move the cursor by `step` lines, over the blank ones.
    fn move_by(&mut self, step: isize) {
        let last = self.lines.len().saturating_sub(1);
        let mut at = self.cursor.saturating_add_signed(step).min(last);
        let dir = if step < 0 { -1 } else { 1 };
        while self.lines.get(at).is_some_and(|l| l.fact.is_gap()) {
            match at.checked_add_signed(dir) {
                Some(next) if next <= last => at = next,
                _ => return,
            }
        }
        if at != self.cursor {
            self.part = 0;
        }
        self.cursor = at;
    }

    /// How many values of the line under the cursor `h` and `l` pick from (none on a
    /// line of one).
    pub fn picks(&self) -> usize {
        let shown = self.shown.get(self.cursor).copied().unwrap_or(usize::MAX);
        self.current()
            .map_or(0, |f| f.picks(self.all_rows.is_some(), shown))
    }

    /// What `Enter` does on the line, or on the value picked on a line of several.
    pub fn action(&self) -> Option<&Action> {
        let fact = self.current()?;
        Some(match self.picks() {
            0 => &fact.action,
            _ => &fact.parts[self.part].action,
        })
    }

    /// What `y` copies on the line, or on the value picked.
    pub fn copy(&self) -> Option<&str> {
        let fact = self.current()?;
        Some(match self.picks() {
            0 => &fact.copy,
            _ => &fact.parts[self.part].copy,
        })
    }

    /// `h` / `l` on a line of several values: the one before or after, never past the
    /// ends. Returns false on a line of one, where they move the box to another column.
    fn pick(&mut self, forward: bool) -> bool {
        let n = self.picks();
        if n == 0 {
            return false;
        }
        self.part = if forward {
            (self.part + 1).min(n - 1)
        } else {
            self.part.saturating_sub(1)
        };
        true
    }

    fn title(&self) -> String {
        let mut title = format!("{} · {}", self.name, self.kind.label());
        if self.all_rows.is_none() {
            title += &format!(" · {} rows", count(self.rows));
            if matches!(self.kind, Kind::Category | Kind::Flag) {
                let s = if self.distinct == 1 { "" } else { "s" };
                title += &format!(" · {} value{s}", count(self.distinct));
            }
        }
        title
    }

    /// The box as a Markdown table: the fact and its value (with all rows beside it
    /// when comparing).
    pub fn markdown(&self) -> String {
        let clean = |s: &str| s.replace(['\n', '\r', '\t'], " ").replace('|', "\\|");
        let mut out = Vec::new();
        match self.all_rows {
            Some(_) => {
                out.push(format!(
                    "| {} | {THESE} | {} |",
                    clean(&self.title()),
                    self.all_heading()
                ));
                out.push("| --- | ---: | ---: |".to_string());
            }
            None => {
                out.push(format!(
                    "| {} · {} | {} rows |",
                    clean(&self.name),
                    self.kind.label(),
                    count(self.rows)
                ));
                out.push("| --- | ---: |".to_string());
            }
        }
        for line in self.lines.iter().filter(|l| !l.fact.is_gap()) {
            let fact = &line.fact;
            match &line.all {
                Some(all) => {
                    let label = match fact.compared_unit() {
                        "" => clean(fact.shown_label(true)),
                        unit => format!("{} ({unit})", clean(fact.shown_label(true))),
                    };
                    out.push(format!(
                        "| {label} | {} | {} |",
                        clean(&fact.compared()),
                        clean(all)
                    ));
                }
                None if !fact.parts.is_empty() => {
                    let values: Vec<String> = fact.parts.iter().map(Part::text).collect();
                    out.push(format!(
                        "| {} | {} |",
                        clean(&fact.label),
                        clean(&values.join(" · "))
                    ));
                }
                None => {
                    let extra = match fact.shown_pct() {
                        Some(p) => format!("{} {}", share(p), fact.unit),
                        None => fact.note.clone(),
                    };
                    let value = [fact.value.as_str(), extra.as_str()]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    out.push(format!("| {} | {} |", clean(&fact.label), clean(&value)));
                }
            }
        }
        out.join("\n")
    }

    /// The cursor's line of several values, with the one `h` and `l` picked marked: the
    /// same text as the line drawn otherwise, so nothing moves.
    fn picked_spans(
        &self,
        label: &str,
        c: &[String; 3],
        (label_w, w0, w1, w2): (usize, usize, usize, usize),
        theme: &Theme,
    ) -> Vec<Span<'static>> {
        let dim = Style::default().fg(theme.fg_dim);
        let plain = Style::default().fg(theme.fg);
        let picked = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        let fact = &self.lines[self.cursor].fact;
        let segments =
            |spans: &mut Vec<Span<'static>>, segs: &[String], at: Option<usize>, base| {
                for (k, seg) in segs.iter().enumerate() {
                    if k > 0 {
                        spans.push(Span::styled(" · ", base));
                    }
                    let style = if Some(k) == at { picked } else { base };
                    spans.push(Span::styled(seg.clone(), style));
                }
            };
        let mut spans = vec![Span::styled(format!(" {label:<label_w$}  "), dim)];
        if self.all_rows.is_some() {
            let segs = fact.compared_parts(fact);
            let used = width(&segs.join(" · "));
            spans.push(Span::raw(" ".repeat(w0.saturating_sub(used))));
            segments(&mut spans, &segs, Some(self.part), plain);
            if w1 > 0 {
                spans.push(Span::styled(format!("  {:>w1$}", c[1]), plain));
            }
            if w2 > 0 {
                spans.push(Span::styled(format!("  {:<w2$}", c[2]), dim));
            }
            return spans;
        }
        let first = if self.part == 0 { picked } else { plain };
        spans.push(Span::raw(" ".repeat(w0.saturating_sub(width(&c[0])))));
        spans.push(Span::styled(c[0].clone(), first));
        // The rest as the note writes it: what follows the first value, then the others.
        let mut segs = Vec::new();
        let mut at = None;
        if !fact.parts[0].after.is_empty() {
            segs.push(fact.parts[0].after.clone());
        }
        let shown = self.shown.get(self.cursor).copied().unwrap_or(usize::MAX);
        for (k, part) in fact
            .parts
            .iter()
            .enumerate()
            .skip(1)
            .take(shown.saturating_sub(1))
        {
            if k == self.part {
                at = Some(segs.len());
            }
            segs.push(part.text());
        }
        if w2 > 0 {
            spans.push(Span::raw("  "));
            segments(&mut spans, &segs, at, dim);
        }
        spans
    }

    /// Draw the box over `area`, sized to what it holds, numbers at the right.
    pub fn render(&mut self, frame: &mut Frame, theme: &Theme, area: Rect) {
        let compare = self.all_rows.is_some();
        let mut labels: Vec<String> = self
            .lines
            .iter()
            .map(|l| cut(l.fact.shown_label(compare), MAX_LABEL))
            .collect();
        let mut label_w = labels.iter().map(|l| width(l)).max().unwrap_or(0);
        // Single: label, value, then a share (right-aligned) and its unit, or a note.
        // Compare: label, these rows, all rows, unit.
        let (mut cells, header): (Vec<[String; 3]>, Option<[String; 3]>) = if compare {
            let mut last_unit = "";
            let cells = self
                .lines
                .iter()
                .map(|l| {
                    let unit = l.fact.compared_unit();
                    // A unit said on the line above is not said again.
                    let said = unit == last_unit;
                    last_unit = unit;
                    [
                        if l.fact.is_gap() {
                            String::new()
                        } else {
                            l.fact.compared()
                        },
                        l.all.clone().unwrap_or_default(),
                        if said {
                            String::new()
                        } else {
                            unit.to_string()
                        },
                    ]
                })
                .collect();
            (
                cells,
                Some([THESE.to_string(), self.all_heading(), String::new()]),
            )
        } else {
            let pct_w = self
                .lines
                .iter()
                .filter_map(|l| l.fact.shown_pct())
                .map(|p| width(&share(p)))
                .max()
                .unwrap_or(0);
            let mut last_unit = "";
            let cells = self
                .lines
                .iter()
                .map(|l| {
                    let extra = match l.fact.shown_pct() {
                        Some(p) => {
                            let said = l.fact.unit == last_unit;
                            last_unit = l.fact.unit;
                            let unit = if said { "" } else { l.fact.unit };
                            format!("{:>pct_w$} {unit}", share(p))
                                .trim_end()
                                .to_string()
                        }
                        // `of the sum` under `of the sum` is not said again.
                        None if l.fact.note == l.fact.unit && l.fact.unit == last_unit => {
                            String::new()
                        }
                        None => {
                            last_unit = if l.fact.note == l.fact.unit {
                                l.fact.unit
                            } else {
                                ""
                            };
                            l.fact.note.clone()
                        }
                    };
                    [l.fact.value.clone(), String::new(), extra]
                })
                .collect();
            (cells, None)
        };
        let col_w = |i: usize| {
            cells
                .iter()
                .chain(header.iter())
                .map(|c| width(&c[i]))
                .max()
                .unwrap_or(0)
        };
        let (w0, w1, mut w2) = (col_w(0), col_w(1), col_w(2));
        let gap = |w: usize| if w > 0 { w + 2 } else { 0 };
        let over_by = |label_w: usize, w2: usize| {
            (1 + label_w + 2 + w0 + gap(w1) + gap(w2) + 1 + 2).saturating_sub(area.width as usize)
        };
        // Too wide for the pane, no number is cut. Alone, the last values of a line go
        // whole (other notes are cut). Beside all rows, the units go into the labels
        // (`Empty (of rows)`), then the labels are cut.
        self.shown = self
            .lines
            .iter()
            .map(|l| match compare {
                true => l.fact.compare_parts,
                false => l.fact.parts.len(),
            })
            .collect();
        let over = over_by(label_w, w2);
        if over > 0 && compare {
            for (label, c) in labels.iter_mut().zip(cells.iter_mut()) {
                if !c[2].is_empty() {
                    *label = format!("{label} ({})", c[2]);
                    c[2].clear();
                }
            }
            w2 = 0;
            label_w = labels.iter().map(|l| width(l)).max().unwrap_or(0);
            let over = over_by(label_w, w2);
            label_w = label_w.saturating_sub(over).max(LABEL_MIN.min(label_w));
        } else if over > 0 {
            let room = w2.saturating_sub(over).max(LABEL_MIN.min(w2));
            for (i, c) in cells.iter_mut().enumerate() {
                let fact = &self.lines[i].fact;
                if width(&c[2]) <= room {
                    continue;
                }
                if fact.parts.is_empty() {
                    c[2] = cut(&c[2], room);
                    continue;
                }
                let mut k = fact.parts.len();
                while k > 1 && width(&fact.note_of(k)) > room {
                    k -= 1;
                }
                let note = fact.note_of(k);
                c[2] = if width(&note) <= room {
                    note
                } else {
                    String::new()
                };
                self.shown[i] = k;
            }
            w2 = cells.iter().map(|c| width(&c[2])).max().unwrap_or(0);
        }
        // A value left out cannot stay picked.
        if let Some(last) = self.picks().checked_sub(1) {
            self.part = self.part.min(last);
        }
        let labels: Vec<String> = labels.iter().map(|l| cut(l, label_w)).collect();
        let inner = 1 + label_w + 2 + w0 + gap(w1) + gap(w2) + 1;
        let title = self.title();
        let width_needed = (inner.max(width(&title) + 4) + 2) as u16;
        let header_rows = u16::from(header.is_some());
        let height_needed = self.lines.len() as u16 + header_rows + 2;
        let w = width_needed.min(area.width);
        let h = height_needed.min(area.height);
        let popup = Rect {
            x: area.x + area.width.saturating_sub(w) / 2,
            y: area.y + area.height.saturating_sub(h) / 2,
            width: w,
            height: h,
        };
        let page = (h.saturating_sub(2 + header_rows) as usize).max(1);
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + page {
            self.scroll = self.cursor + 1 - page;
        }
        self.popup = popup;
        self.list = Rect {
            x: popup.x + 1,
            y: popup.y + 1 + header_rows,
            width: popup.width.saturating_sub(2),
            height: page as u16,
        };
        let inner_w = popup.width.saturating_sub(2) as usize;

        let dim = Style::default().fg(theme.fg_dim);
        let plain = Style::default().fg(theme.fg);
        let row = |label: &str, c: &[String; 3], label_style: Style, value_style: Style| {
            let mut spans = vec![Span::styled(format!(" {label:<label_w$}  "), label_style)];
            spans.push(Span::styled(format!("{:>w0$}", c[0]), value_style));
            if w1 > 0 {
                spans.push(Span::styled(format!("  {:>w1$}", c[1]), value_style));
            }
            if w2 > 0 {
                spans.push(Span::styled(format!("  {:<w2$}", c[2]), dim));
            }
            Line::from(spans)
        };
        let mut text: Vec<Line> = Vec::new();
        if let Some(h) = &header {
            let head = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);
            text.push(row("", h, dim, head));
        }
        for (i, (label, c)) in labels
            .iter()
            .zip(&cells)
            .enumerate()
            .skip(self.scroll)
            .take(page)
        {
            let mut line = row(label, c, dim, plain);
            if i == self.cursor && self.picks() > 0 {
                line = Line::from(self.picked_spans(label, c, (label_w, w0, w1, w2), theme));
            }
            if i == self.cursor {
                let used: usize = line.spans.iter().map(|s| width(&s.content)).sum();
                line.spans
                    .push(Span::raw(" ".repeat(inner_w.saturating_sub(used))));
                line = line.style(Style::default().bg(theme.bg_sel));
            }
            text.push(line);
        }
        frame.render_widget(Clear, popup);
        let block = Block::default()
            .title(format!(" {} ", cut(&title, inner_w.saturating_sub(2))))
            .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.info));
        frame.render_widget(
            Paragraph::new(text)
                .block(block)
                .style(Style::default().bg(theme.bg_alt).fg(theme.fg)),
            popup,
        );
    }
}

fn width(text: &str) -> usize {
    text.chars().count()
}

fn cut(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The keys of the open box, for the key bar: `Enter` comes last and says what it does
/// on the line under the cursor, so the others never move.
pub fn key_bar(info: Option<&InfoBox>) -> Vec<(&'static str, &'static str, u8)> {
    // On a line of several values, h and l pick one; Tab still moves the box.
    let picks = info.is_some_and(|i| i.picks() > 0);
    let mut keys = vec![
        ("j / k", "Move", 9),
        if picks {
            ("h / l", "Value", 6)
        } else {
            ("h / l", "Column", 6)
        },
        ("y", "Copy", 7),
        ("M", "Copy box", 5),
        ("t", "Kind", 8),
        ("Esc", "Close", 10),
    ];
    let enter = match info.and_then(InfoBox::action) {
        Some(Action::GoToRow(_)) => Some("Go to the row"),
        Some(Action::Filter(_) | Action::Filters(_) | Action::Say(_)) => Some("Keep these rows"),
        Some(Action::OpenValues) => Some("List them"),
        _ => None,
    };
    if let Some(enter) = enter {
        keys.push(("Enter", enter, 10));
    }
    keys
}

impl App {
    /// The kind of a column of the view: the one chosen with `t`, else the guess, made
    /// once per view.
    /// The names of the number columns whose kind is id.
    pub fn number_ids(&mut self) -> Vec<String> {
        let numbers: Vec<usize> = (0..self.headers.len())
            .filter(|&c| {
                self.view
                    .get_columns()
                    .get(c)
                    .is_some_and(|s| s.dtype().is_primitive_numeric())
            })
            .collect();
        let mut ids = Vec::new();
        for c in numbers {
            if self.column_kind(c) == Kind::Id {
                ids.push(self.headers[c].clone());
            }
        }
        ids
    }

    /// Gives the open chart every row of the table while a filter leaves fewer (not
    /// on a grouped table, whose rows are groups), and the columns filtered.
    pub fn chart_all_rows(&mut self) {
        let compare = !self.groupby.active && self.view.height() < self.df.height();
        let filtered: Vec<String> = self.filter.filters.iter().map(|(c, _)| c.clone()).collect();
        // A cut result's rows are its first rows, as the info box heads them.
        let name = match self.partial {
            true => format!("first {} rows", count(self.cut_rows())),
            false => ALL.to_string(),
        };
        if let Some(chart) = self.plot.chart.as_mut() {
            chart.set_all(compare.then_some(&self.df), &filtered, &name);
        }
    }

    pub fn column_kind(&mut self, col: usize) -> Kind {
        let Some(name) = self.headers.get(col).cloned() else {
            return Kind::Other;
        };
        let Ok(column) = self.view.column(&name) else {
            return Kind::Other;
        };
        let series = column.as_materialized_series();
        if let Some(kind) = self.info.chosen.get(&name) {
            if self
                .kinds_allowed(self.nested_of_view(col), series)
                .contains(kind)
            {
                return *kind;
            }
        }
        if let Some((version, kind)) = self.info.guessed.get(&col) {
            if *version == self.view_version {
                return *kind;
            }
        }
        let kind = kind::guess(series, &name, self.nested_of_view(col));
        self.info.guessed.insert(col, (self.view_version, kind));
        kind
    }

    /// Whether the column `col` is a map or a list as the kind guess reads it: decided
    /// over the loaded table, and neither on a grouped table.
    fn nested_of_view(&self, col: usize) -> crate::maps::Nested {
        match self.groupby.active {
            true => crate::maps::Nested::Plain,
            false => self.nested(col),
        }
    }

    fn kinds_allowed(&self, nested: crate::maps::Nested, series: &Series) -> Vec<Kind> {
        let shape = kind::Shape {
            map: nested == crate::maps::Nested::Map,
            two: distinct(series) <= 2,
            dated: kind::text_dates(series),
        };
        kind::allowed(kind::type_of(series.dtype()), shape)
    }

    /// The facts of the map column `col` over `rows` of the table (all of them for
    /// `None`), from what its reader keeps: `None` while it is not read, and for a map
    /// keyed by data, whose values are not kept.
    fn map_facts_of(&mut self, col: usize, rows: Option<&[IdxSize]>) -> Option<Facts> {
        let read = self.map_read(col, crate::maps::Then::List)?;
        let all: Vec<IdxSize>;
        let (series, ids) = match rows {
            Some(ids) => (self.view.get_columns().get(col)?, ids),
            None => {
                all = (0..read.rows as IdxSize).collect();
                (self.df.get_columns().get(col)?, &all[..])
            }
        };
        let summary = read.summary(rows)?;
        let per_map = read.keys_per_map(ids);
        Some(map_facts(
            series.as_materialized_series(),
            &summary,
            &per_map,
        ))
    }

    /// The box for column `col` of the view.
    fn build_info(&mut self, col: usize) -> Option<InfoBox> {
        let name = self.headers.get(col)?.clone();
        let kind = self.column_kind(col);
        let series = self
            .view
            .column(&name)
            .ok()?
            .as_materialized_series()
            .clone();
        // A map's box names its keys, from what its reader keeps.
        let map = kind == Kind::Map && !self.groupby.active;
        let ids = if map { self.view_row_ids() } else { None };
        // A list's box names its elements, split as the column's list is.
        let list = (kind == Kind::List).then(|| self.form_of(&name));
        let these = match (ids.as_deref(), &list) {
            (_, Some(form)) => Some(list_facts(
                &series,
                &crate::maps::list::count(&series, form),
                form,
            )),
            (Some(ids), None) => self.map_facts_of(col, Some(ids)),
            (None, None) => None,
        }
        .unwrap_or_else(|| facts(&series, kind));
        let rows = self.view.height();
        // These rows against all rows, while a filter leaves fewer rows than the table
        // has. A grouped table is described as it is: its rows are groups.
        let compare = !self.groupby.active && rows < self.df.height();
        let all_rows = self.df.height();
        let all = match self.df.column(&name).cloned() {
            Ok(column) if compare => {
                let key = (name.clone(), kind);
                if !self.info.all_rows.contains_key(&key) {
                    let series = column.as_materialized_series();
                    let all = match (map, &list) {
                        (_, Some(form)) => Some(list_facts(
                            series,
                            &crate::maps::list::count(series, form),
                            form,
                        )),
                        (true, None) => self.map_facts_of(col, None),
                        (false, None) => None,
                    }
                    .unwrap_or_else(|| facts(series, kind));
                    self.info.all_rows.insert(key.clone(), all);
                }
                self.info.all_rows.get(&key)
            }
            _ => None,
        };
        let lines = compose(&these, rows, all.map(|a| (a, all_rows)));
        Some(InfoBox {
            col,
            key: None,
            name,
            kind,
            rows,
            all_rows: all.map(|_| all_rows),
            partial: self.partial.then(|| self.cut_rows()),
            distinct: these.distinct,
            lines,
            cursor: 0,
            part: 0,
            shown: Vec::new(),
            scroll: 0,
            version: self.view_version,
            popup: Rect::default(),
            list: Rect::default(),
            from_list: false,
        })
    }

    /// The box of the key `key` of the map column `map`, from the column list: its
    /// column's box when it has one, else the same box read from what the map's reader
    /// keeps, the table as it is. Acting on one of its lines makes the key's column.
    fn build_key_info(&mut self, map: usize, key: &str) -> Option<InfoBox> {
        if let Some(col) = self.key_column_of(map, key) {
            return self.build_info(col);
        }
        let series = self.key_series(map, key)?;
        let name = series.name().to_string();
        let kind = match self.info.chosen.get(&name) {
            Some(kind) => *kind,
            None => {
                let nested = crate::maps::nested_of(&series.clone().into());
                kind::guess(&series, &name, nested)
            }
        };
        let these = facts(&series, kind);
        let rows = self.view.height();
        let compare = !self.groupby.active && rows < self.df.height();
        let all_rows = self.df.height();
        let all = match self.maps.reads.get(&self.headers[map]).cloned() {
            Some(read) if compare => {
                let cache = (name.clone(), kind);
                if !self.info.all_rows.contains_key(&cache) {
                    let column = read.column(key)?.as_materialized_series().clone();
                    self.info
                        .all_rows
                        .insert(cache.clone(), facts(&column, kind));
                }
                self.info.all_rows.get(&cache)
            }
            _ => None,
        };
        let lines = compose(&these, rows, all.map(|a| (a, all_rows)));
        Some(InfoBox {
            col: map,
            key: Some(key.to_string()),
            name,
            kind,
            rows,
            all_rows: all.map(|_| all_rows),
            partial: self.partial.then(|| self.cut_rows()),
            distinct: these.distinct,
            lines,
            cursor: 0,
            part: 0,
            shown: Vec::new(),
            scroll: 0,
            version: self.view_version,
            popup: Rect::default(),
            list: Rect::default(),
            from_list: true,
        })
    }

    /// `e` on a key line of the column list: the key's box, over the list.
    pub fn open_key_info_from_list(&mut self, map: usize, key: &str) {
        if let Some(mut info) = self.build_key_info(map, key) {
            info.from_list = true;
            self.info.open = Some(info);
            self.mode = Mode::Info;
        }
    }

    /// Opens the box on the cursor's column (`e`).
    pub fn open_info(&mut self) {
        if self.headers.is_empty() {
            return;
        }
        let col = self.state.selected_column().unwrap_or(0);
        if let Some(info) = self.build_info(col) {
            self.info.open = Some(info);
            self.mode = Mode::Info;
        }
    }

    /// `e` in the column list: the box of the column under its cursor, over the list.
    pub fn open_info_from_list(&mut self, col: usize) {
        if let Some(mut info) = self.build_info(col) {
            info.from_list = true;
            self.info.open = Some(info);
            self.mode = Mode::Info;
        }
    }

    /// Builds the box again for `col`, with the cursor on the same line when the new box
    /// has it (moving across measures keeps it on the median).
    fn rebuild_info(&mut self, col: usize) {
        let Some(old) = self.info.open.take() else {
            return;
        };
        let key = old.current().map(|f| f.key.clone());
        let built = match (&old.key, old.col == col) {
            (Some(k), true) => self.build_key_info(col, &k.clone()),
            _ => self.build_info(col),
        };
        match built {
            Some(mut info) => {
                info.cursor = key
                    .and_then(|k| info.lines.iter().position(|l| l.fact.key == k))
                    .unwrap_or(0);
                // On the same value of a line of several, when the new line has it.
                info.part = old.part.min(info.picks().saturating_sub(1));
                info.from_list = old.from_list;
                self.info.open = Some(info);
            }
            None => self.close_info(),
        }
    }

    /// The view changed under the open box (a request from `cuadro ctl`): read it again.
    pub fn refresh_info(&mut self) {
        if let Some(info) = &self.info.open {
            if info.version != self.view_version {
                let col = info.col;
                self.rebuild_info(col);
            }
        }
    }

    /// Closes the box: back to the table, or to the column list it was opened from, on
    /// the line it was left on.
    pub fn close_info(&mut self) {
        let from_list = self.info.open.take().is_some_and(|i| i.from_list);
        if self.mode == Mode::Info {
            self.mode = if from_list {
                Mode::ColumnsView
            } else {
                Mode::Normal
            };
        }
        if from_list {
            // `t` may have changed a kind: its line is read again.
            self.read_columns(crate::glance::OPEN_BUDGET);
        }
    }

    /// Closes the box for the table, on the box's column (shown again if it was hidden),
    /// for what `Enter` does there.
    fn leave_info(&mut self, col: usize) {
        self.info.open = None;
        self.mode = Mode::Normal;
        self.show_column(col);
        self.state.select_column(Some(col));
    }

    /// `t`: the next kind the column's type allows, kept for this column. `list` on a
    /// column whose cells are not lists by themselves asks first which separator to
    /// split them at ([`SeparatorPrompt`]).
    fn cycle_kind(&mut self) {
        let Some(info) = &self.info.open else {
            return;
        };
        let (col, kind, name) = (info.col, info.kind, info.name.clone());
        let series = match (&info.key, self.view.column(&name)) {
            (None, Ok(column)) => column.as_materialized_series().clone(),
            (Some(key), _) => match self.key_series(col, &key.clone()) {
                Some(series) => series,
                None => return,
            },
            (None, Err(_)) => return,
        };
        // A key's box reads the key's own values; a column's, what the table holds.
        let nested = match &info.key {
            Some(_) => crate::maps::nested_of(&series.clone().into()),
            None => self.nested_of_view(col),
        };
        let allowed = self.kinds_allowed(nested, &series);
        let mut next = kind::next(kind, &allowed);
        if next == Kind::List && self.info.skip_list.as_deref() == Some(name.as_str()) {
            next = kind::next(next, &allowed);
        }
        self.info.skip_list = None;
        if next == kind {
            self.status = Some(format!(" {name} can only be read as a {} ", kind.label()));
            return;
        }
        if next == Kind::List && nested != crate::maps::Nested::List {
            self.info.asking = Some(SeparatorPrompt {
                name,
                before: kind,
                text: crate::maps::list::propose_separator(&series),
            });
            return;
        }
        if next == Kind::List {
            self.info.separators.remove(&name);
        }
        self.choose_kind(col, name, next);
    }

    /// Keeps `kind` for the column `name` and builds the box again on it.
    fn choose_kind(&mut self, col: usize, name: String, kind: Kind) {
        // A list split another way counts other elements over all rows too.
        self.info.all_rows.retain(|(n, _), _| *n != name);
        self.info.chosen.insert(name, kind);
        self.rebuild_info(col);
        if let Some(info) = self.info.open.as_mut() {
            info.cursor = 0;
            info.scroll = 0;
        }
    }

    /// A key while the separator prompt is open: it takes every key. `Enter` makes the
    /// column a list split at what was typed; `Esc` leaves the kind as it was, and the
    /// next `t` goes past `list`.
    fn separator_key(&mut self, key: &KeyEvent) {
        let Some(ask) = self.info.asking.as_mut() else {
            return;
        };
        let control = key
            .modifiers
            .contains(crossterm::event::KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                let (name, before) = (ask.name.clone(), ask.before);
                self.info.asking = None;
                self.status = Some(format!(
                    " {name} stays a {}: t goes on past list ",
                    before.label()
                ));
                self.info.skip_list = Some(name);
            }
            KeyCode::Enter if ask.text.is_empty() => {
                self.status = Some(" ✗ Type the separator the elements are split at ".into());
            }
            KeyCode::Enter => {
                let ask = self.info.asking.take().expect("open");
                let Some(col) = self.info.open.as_ref().map(|i| i.col) else {
                    return;
                };
                self.info
                    .separators
                    .insert(ask.name.clone(), ask.text.clone());
                self.status = Some(format!(" ✓ {} is a list split at {} ", ask.name, ask.text));
                self.choose_kind(col, ask.name, Kind::List);
            }
            KeyCode::Backspace => {
                ask.text.pop();
            }
            KeyCode::Char('u') if control => ask.text.clear(),
            KeyCode::Char(c) if !control => ask.text.push(c),
            _ => {}
        }
    }

    /// `Enter`: what the line under the cursor is about.
    fn act_on_line(&mut self) {
        let Some(info) = &self.info.open else {
            return;
        };
        let (mut col, mut name) = (info.col, info.name.clone());
        let Some(action) = info.action().cloned() else {
            return;
        };
        // The box of a key with no column: what it does needs the column, beside the map.
        if let (Some(key), false) = (
            info.key.clone(),
            matches!(action, Action::None | Action::Say(_)),
        ) {
            let Some(made) = self.add_key_column(col, &key) else {
                return;
            };
            col = made;
            name = self.headers[made].clone();
        }
        match action {
            Action::KeepKey(key) => {
                self.leave_info(col);
                self.keep_rows_with_key(col, &key);
            }
            Action::None => {}
            Action::Say(message) => self.status = Some(message),
            Action::GoToRow(row) => {
                self.leave_info(col);
                self.state.select(Some(row));
            }
            Action::Filter(_) | Action::Filters(_) => {
                let queries = match action {
                    Action::Filter(query) => vec![query],
                    Action::Filters(queries) => queries,
                    _ => Vec::new(),
                };
                self.leave_info(col);
                let row = self.state.selected().unwrap_or(0);
                let before = self.view_row_ids();
                for query in &queries {
                    if let Err(e) = self.add_filter(&name, query) {
                        self.status = Some(format!(" ✗ {e} "));
                        return;
                    }
                }
                // The cursor stays on its row when it is kept, as with `*`; else it
                // goes to the first row.
                let kept = match (before, self.view_row_ids()) {
                    (Some(old), Some(new)) => {
                        old.get(row).and_then(|id| new.iter().position(|x| x == id))
                    }
                    _ => None,
                };
                self.state.select(Some(kept.unwrap_or(0)));
            }
            Action::OpenValues => {
                self.leave_info(col);
                if !self.groupby.active && self.is_map_column(col) {
                    self.open_map_keys(col);
                } else {
                    self.build_unique_values();
                    self.mode = Mode::UniqueValues;
                }
            }
        }
    }

    fn copy_info_line(&mut self) {
        let Some(copy) = self.info.open.as_ref().and_then(InfoBox::copy) else {
            return;
        };
        if copy.is_empty() {
            return;
        }
        let text = copy.to_string();
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(" ✓ Copied {} ", cut(&text, 40)),
            Err(e) => format!(" ✗ Clipboard copy failed: {e} "),
        });
    }

    fn copy_info_markdown(&mut self) {
        let Some(info) = &self.info.open else {
            return;
        };
        let text = info.markdown();
        let name = info.name.clone();
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(" ✓ Copied the facts of {name} as a Markdown table "),
            Err(e) => format!(" ✗ Clipboard copy failed: {e} "),
        });
    }

    /// The box moves to the next column on screen, or the one before; opened from the
    /// column list, to the next line of the list, which follows.
    fn info_column(&mut self, forward: bool) {
        if self.info.open.as_ref().is_some_and(|i| i.from_list) {
            let cv = &mut self.columns_view;
            let Some(last) = cv.lines.len().checked_sub(1) else {
                return;
            };
            let at = cv.state.selected().unwrap_or(0).min(last);
            let next = if forward {
                (at + 1).min(last)
            } else {
                at.saturating_sub(1)
            };
            cv.state.select(Some(next));
            match cv.lines[next].clone() {
                crate::glance::ListLine::Column(col) => {
                    if let Some(info) = self.info.open.as_mut() {
                        info.key = None;
                    }
                    self.rebuild_info(col);
                }
                crate::glance::ListLine::Key { map, key } => {
                    if let Some(info) = self.info.open.as_mut() {
                        info.key = Some(key);
                        info.col = map;
                    }
                    self.rebuild_info(map);
                }
            }
            return;
        }
        if forward {
            self.select_next_column();
        } else {
            self.select_previous_column();
        }
        if let Some(col) = self.state.selected_column() {
            self.rebuild_info(col);
        }
    }
}

/// The keys of the open box.
pub fn handle_key(app: &mut App, key: &KeyEvent) {
    if app.info.asking.is_some() {
        return app.separator_key(key);
    }
    let Some(info) = app.info.open.as_mut() else {
        app.mode = Mode::Normal;
        return;
    };
    let page = info.list.height.max(1) as isize;
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => info.move_by(1),
        KeyCode::Char('k') | KeyCode::Up => info.move_by(-1),
        KeyCode::PageDown => info.move_by(page),
        KeyCode::PageUp => info.move_by(-page),
        KeyCode::Char('g') | KeyCode::Home => {
            info.cursor = 0;
        }
        KeyCode::Char('G') | KeyCode::End => info.move_by(isize::MAX / 2),
        KeyCode::Char('h') | KeyCode::Left if info.pick(false) => {}
        KeyCode::Char('l') | KeyCode::Right if info.pick(true) => {}
        KeyCode::Char('h') | KeyCode::Left | KeyCode::BackTab => app.info_column(false),
        KeyCode::Char('l') | KeyCode::Right | KeyCode::Tab => app.info_column(true),
        KeyCode::Char('t') => app.cycle_kind(),
        KeyCode::Char('y') => app.copy_info_line(),
        KeyCode::Char('M') => app.copy_info_markdown(),
        KeyCode::Enter => app.act_on_line(),
        KeyCode::Esc | KeyCode::Char('e') | KeyCode::Char('q') => app.close_info(),
        _ => {}
    }
}

/// The wheel moves the cursor, a click puts it on a line, a click outside closes the box.
/// Returns whether anything changed.
pub fn handle_mouse(app: &mut App, mouse: &MouseEvent) -> bool {
    // The separator prompt takes every key and the box waits for it: a click must not
    // close the box or move it under the prompt.
    if app.info.asking.is_some() {
        return false;
    }
    let Some(info) = app.info.open.as_mut() else {
        return false;
    };
    let at = Position::new(mouse.column, mouse.row);
    match mouse.kind {
        MouseEventKind::ScrollDown => info.move_by(1),
        MouseEventKind::ScrollUp => info.move_by(-1),
        MouseEventKind::Down(MouseButton::Left) if !info.popup.contains(at) => app.close_info(),
        MouseEventKind::Down(MouseButton::Left) if info.list.contains(at) => {
            let line = info.scroll + (mouse.row - info.list.y) as usize;
            if info.lines.get(line).is_some_and(|l| !l.fact.is_gap()) {
                info.cursor = line;
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
#[path = "info_tests.rs"]
mod tests;
