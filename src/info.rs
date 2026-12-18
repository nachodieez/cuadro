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
const THESE: &str = "these rows";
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
        }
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

/// A number computed, not read from the table (a mean, a ratio): two decimals at most.
fn decimal(x: f64) -> String {
    let text = format!("{x:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    group_digits(text)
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

    let sorted = series
        .drop_nulls()
        .sort(SortOptions::default())
        .unwrap_or_else(|_| series.clear());
    let sorted_text = sorted.cast(&DataType::String).ok();
    let sorted_text = sorted_text.as_ref().and_then(|s| s.str().ok());
    let mut numbers: Vec<f64> = floats.iter().flatten().copied().collect();
    numbers.sort_by(f64::total_cmp);
    let n = numbers.len();
    // The value at a rank as the table writes it, digits grouped.
    let at = |i: usize| -> String {
        sorted_text
            .and_then(|t| t.get(i))
            .unwrap_or_default()
            .to_string()
    };
    let row_of = |target: f64| floats.iter().position(|v| *v == Some(target));
    if n > 0 {
        lines.push(Fact::gap());
        let ends = |label: &str, i: usize| {
            let raw = at(i);
            let mut fact = Fact::new(label, group_digits(&raw));
            fact.copy = raw;
            if let Some(row) = row_of(numbers[i]) {
                fact.note = format!("row {}", count(row + 1));
                fact.action = Action::GoToRow(row);
            }
            fact
        };
        lines.push(ends("Min", 0));
        for (label, q) in [
            ("p25", 0.25),
            ("Median", 0.5),
            ("p75", 0.75),
            ("p90", 0.9),
            ("p99", 0.99),
        ] {
            let Some(i) = nearest_rank(n, q) else {
                continue;
            };
            let raw = at(i);
            let mut fact = Fact::new(label, group_digits(&raw));
            fact.action = Action::Filter(format!(">= {raw}"));
            fact.copy = raw;
            lines.push(fact);
        }
        lines.push(ends("Max", n - 1));

        lines.push(Fact::gap());
        let sum: f64 = numbers.iter().sum();
        let mean = sum / n as f64;
        let median = numbers[nearest_rank(n, 0.5).unwrap_or(0)];
        let mut fact = Fact::new("Mean", decimal(mean));
        fact.copy = mean.to_string();
        if median > 0.0 && mean.is_finite() {
            fact.note = format!("{:.1} × the median", mean / median);
        }
        lines.push(fact);
        if numbers[0] >= 0.0 && sum > 0.0 {
            for (label, p) in [("Top 1% of rows hold", 0.01), ("Top 10% of rows hold", 0.1)] {
                let k = ((n as f64 * p).ceil() as usize).clamp(1, n);
                let top: f64 = numbers[n - k..].iter().sum();
                let held = top * 100.0 / sum;
                let mut fact = Fact::new(label, share(held)).note("of the sum".to_string());
                fact.unit = "of the sum";
                fact.copy = format!("{held:.1}");
                lines.push(fact);
            }
        }
        // The most common value, and the most common other than 0: when 0 is the most
        // common, the Zero line says it already, so the last line gives the other.
        let counts = value_counts(series);
        let is_zero = |v: &str| v.parse::<f64>().is_ok_and(|x| x == 0.0);
        let line = |label: &str, zero: bool| {
            let (value, most) = counts
                .iter()
                .find(|(v, _)| v.as_deref().is_some_and(|v| zero || !is_zero(v)))
                .cloned()?;
            let value = value?;
            (most > 1).then(|| {
                let mut fact = Fact::new(label, group_digits(&value));
                fact.pct = Some(pct(most, rows));
                fact.unit = "of rows";
                fact.copy = value.clone();
                fact.action = Action::Filter(keep_value(Some(&value)));
                fact
            })
        };
        let (any, not_zero) = (line("Most common", true), line("Most common, not 0", false));
        if any.as_ref().is_some_and(|f| is_zero(&f.copy)) {
            lines.extend(not_zero);
            spare.extend(any);
        } else {
            lines.extend(any);
            spare.extend(not_zero);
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
    let listing = !these.shares.is_empty() || these.lines.iter().any(|f| f.key == "more");
    if listing {
        lines.push(BoxLine {
            fact: Fact::new("Different values", count(these.distinct)),
            all: Some(count(all.distinct)),
        });
    }
    for fact in &these.lines {
        let other = if fact.is_gap() || fact.key == "more" {
            String::new()
        } else if let Some(p) = all.shares.get(&fact.key) {
            share(*p)
        } else if fact.key.starts_with('=') {
            share(0.0)
        } else {
            // Not given over all rows (no share of the sum with values below zero).
            all.lines
                .iter()
                .chain(&all.spare)
                .find(|f| f.key == fact.key)
                .map_or_else(|| "—".to_string(), Fact::compared)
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
    /// (column name, kind) → its facts over every row of the table.
    all_rows: HashMap<(String, Kind), Facts>,
}

/// The box on screen.
pub struct InfoBox {
    pub col: usize,
    pub name: String,
    pub kind: Kind,
    /// Rows of the view.
    pub rows: usize,
    /// Rows of the whole table, when the box compares.
    pub all_rows: Option<usize>,
    /// The sender cut the result: the whole table is its first rows only.
    pub partial: bool,
    pub distinct: usize,
    pub lines: Vec<BoxLine>,
    pub cursor: usize,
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
            (true, Some(n)) => format!("first {} rows", count(n)),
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
        self.cursor = at;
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
                        "" => clean(&fact.label),
                        unit => format!("{} ({unit})", clean(&fact.label)),
                    };
                    out.push(format!(
                        "| {label} | {} | {} |",
                        clean(&fact.compared()),
                        clean(all)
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

    /// Draw the box over `area`, sized to what it holds, numbers at the right.
    pub fn render(&mut self, frame: &mut Frame, theme: &Theme, area: Rect) {
        let compare = self.all_rows.is_some();
        let labels: Vec<String> = self
            .lines
            .iter()
            .map(|l| cut(&l.fact.label, MAX_LABEL))
            .collect();
        let label_w = labels.iter().map(|l| width(l)).max().unwrap_or(0);
        // Single: label, value, then a share (right-aligned) and its unit, or a note.
        // Compare: label, these rows, all rows, unit.
        let (cells, header): (Vec<[String; 3]>, Option<[String; 3]>) = if compare {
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
        let (w0, w1, w2) = (col_w(0), col_w(1), col_w(2));
        let gap = |w: usize| if w > 0 { w + 2 } else { 0 };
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
    let mut keys = vec![
        ("j / k", "Move", 9),
        ("h / l", "Column", 6),
        ("y", "Copy", 7),
        ("M", "Copy box", 5),
        ("t", "Kind", 8),
        ("Esc", "Close", 10),
    ];
    let enter = match info.and_then(InfoBox::current).map(|f| &f.action) {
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

    pub fn column_kind(&mut self, col: usize) -> Kind {
        let Some(name) = self.headers.get(col).cloned() else {
            return Kind::Other;
        };
        let Ok(column) = self.view.column(&name) else {
            return Kind::Other;
        };
        let series = column.as_materialized_series();
        if let Some(kind) = self.info.chosen.get(&name) {
            if self.kinds_allowed(series).contains(kind) {
                return *kind;
            }
        }
        if let Some((version, kind)) = self.info.guessed.get(&col) {
            if *version == self.view_version {
                return *kind;
            }
        }
        let map = !self.groupby.active && crate::maps::is_map_column(column);
        let kind = kind::guess(series, &name, map);
        self.info.guessed.insert(col, (self.view_version, kind));
        kind
    }

    fn kinds_allowed(&self, series: &Series) -> Vec<Kind> {
        let shape = kind::Shape {
            map: !self.groupby.active && crate::maps::is_map_column(&series.clone().into()),
            two: distinct(series) <= 2,
            dated: kind::text_dates(series),
        };
        kind::allowed(kind::type_of(series.dtype()), shape)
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
        let these = facts(&series, kind);
        let rows = self.view.height();
        // These rows against all rows, while a filter leaves fewer rows than the table
        // has. A grouped table is described as it is: its rows are groups.
        let compare = !self.groupby.active && rows < self.df.height();
        let all_rows = self.df.height();
        let all = match self.df.column(&name) {
            Ok(column) if compare => {
                let key = (name.clone(), kind);
                if !self.info.all_rows.contains_key(&key) {
                    let all = facts(column.as_materialized_series(), kind);
                    self.info.all_rows.insert(key.clone(), all);
                }
                self.info.all_rows.get(&key)
            }
            _ => None,
        };
        let lines = compose(&these, rows, all.map(|a| (a, all_rows)));
        Some(InfoBox {
            col,
            name,
            kind,
            rows,
            all_rows: all.map(|_| all_rows),
            partial: self.partial,
            distinct: these.distinct,
            lines,
            cursor: 0,
            scroll: 0,
            version: self.view_version,
            popup: Rect::default(),
            list: Rect::default(),
            from_list: false,
        })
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
        match self.build_info(col) {
            Some(mut info) => {
                info.cursor = key
                    .and_then(|k| info.lines.iter().position(|l| l.fact.key == k))
                    .unwrap_or(0);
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

    /// `t`: the next kind the column's type allows, kept for this column.
    fn cycle_kind(&mut self) {
        let Some(info) = &self.info.open else {
            return;
        };
        let (col, kind, name) = (info.col, info.kind, info.name.clone());
        let Ok(column) = self.view.column(&name) else {
            return;
        };
        let allowed = self.kinds_allowed(column.as_materialized_series());
        let next = kind::next(kind, &allowed);
        if next == kind {
            self.status = Some(format!(" {name} can only be read as a {} ", kind.label()));
            return;
        }
        self.info.chosen.insert(name, next);
        self.rebuild_info(col);
        if let Some(info) = self.info.open.as_mut() {
            info.cursor = 0;
            info.scroll = 0;
        }
    }

    /// `Enter`: what the line under the cursor is about.
    fn act_on_line(&mut self) {
        let Some(info) = &self.info.open else {
            return;
        };
        let (col, name) = (info.col, info.name.clone());
        let Some(action) = info.current().map(|f| f.action.clone()) else {
            return;
        };
        match action {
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
        let Some(fact) = self.info.open.as_ref().and_then(InfoBox::current) else {
            return;
        };
        if fact.copy.is_empty() {
            return;
        }
        let text = fact.copy.clone();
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
            let Some(last) = cv.filtered.len().checked_sub(1) else {
                return;
            };
            let at = cv.state.selected().unwrap_or(0).min(last);
            let next = if forward {
                (at + 1).min(last)
            } else {
                at.saturating_sub(1)
            };
            cv.state.select(Some(next));
            let col = cv.filtered[next];
            self.rebuild_info(col);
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
