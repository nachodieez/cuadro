//! Bars for a text or true/false column: one line per value, as long as its rows (or
//! the sum, mean or median of a number column over its rows).
//!
//! The rows are the value list's count (`App`'s `every_value_count`) and the sums its
//! sums (`value_sums`); the mean and the median come from the numbers of each value
//! ([`super::data::groups`]). The order is set when the chart opens (by rows) and when
//! `s` is pressed (by the measure), never by changing the measure.

use super::data::{self, EMPTY_KEY};
use super::scale;
use polars::prelude::DataFrame;
use std::collections::HashMap;

/// What a bar measures.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Measure {
    #[default]
    Rows,
    Sum(String),
    Mean(String),
    Median(String),
}

impl Measure {
    /// The number column measured, if any.
    pub fn column(&self) -> Option<&str> {
        match self {
            Measure::Rows => None,
            Measure::Sum(c) | Measure::Mean(c) | Measure::Median(c) => Some(c),
        }
    }

    /// `rows`, `sum of amount`.
    pub fn name(&self) -> String {
        match self {
            Measure::Rows => "rows".to_string(),
            Measure::Sum(c) => format!("sum of {c}"),
            Measure::Mean(c) => format!("mean of {c}"),
            Measure::Median(c) => format!("median of {c}"),
        }
    }

    /// The measure `m` turns this one into: sum, mean, median, then rows. From rows
    /// there is no next one without a column: `None`, and a column is asked for.
    pub fn next(&self) -> Option<Measure> {
        match self {
            Measure::Rows => None,
            Measure::Sum(c) => Some(Measure::Mean(c.clone())),
            Measure::Mean(c) => Some(Measure::Median(c.clone())),
            Measure::Median(_) => Some(Measure::Rows),
        }
    }
}

/// The numbers of one column for each value of the bars' column.
#[derive(Debug, Clone, Default)]
pub struct Measured {
    pub column: String,
    /// The value list's sums.
    pub sums: HashMap<String, f64>,
    /// Each value's numbers, sorted.
    pub numbers: HashMap<String, Vec<f64>>,
}

pub fn measured(view: &DataFrame, by: &str, column: &str) -> Measured {
    let (sums, _) = crate::app::value_sums(view, by, column);
    let numbers = data::groups(view, by, column)
        .unwrap_or_default()
        .into_iter()
        .map(|(k, (v, _))| (k, v))
        .collect();
    Measured {
        column: column.to_string(),
        sums,
        numbers,
    }
}

/// The value of `measure` over the rows of `keys`, which hold `rows` rows. `None` when
/// a number is asked for and none of those rows has one.
pub fn value_of(
    measure: &Measure,
    keys: &[&str],
    rows: usize,
    measured: Option<&Measured>,
) -> Option<f64> {
    let Some(m) = measured.filter(|m| measure.column() == Some(m.column.as_str())) else {
        return match measure {
            Measure::Rows => Some(rows as f64),
            _ => None,
        };
    };
    let any = keys
        .iter()
        .any(|k| m.numbers.get(*k).is_some_and(|v| !v.is_empty()));
    match measure {
        Measure::Rows => Some(rows as f64),
        _ if !any => None,
        Measure::Sum(_) => Some(keys.iter().filter_map(|k| m.sums.get(*k)).sum()),
        Measure::Mean(_) => {
            let (sum, n) = keys
                .iter()
                .filter_map(|k| m.numbers.get(*k))
                .fold((0.0, 0usize), |(s, n), v| {
                    (s + v.iter().sum::<f64>(), n + v.len())
                });
            Some(sum / n as f64)
        }
        Measure::Median(_) => {
            let mut all: Vec<f64> = keys
                .iter()
                .filter_map(|k| m.numbers.get(*k))
                .flatten()
                .copied()
                .collect();
            all.sort_by(f64::total_cmp);
            crate::app::nearest_rank(all.len(), 0.5).map(|i| all[i])
        }
    }
}

/// The order of `counts` by `measure`, largest first; a value without a number last.
/// Equal values keep the order of rows.
pub fn order(
    counts: &[(String, usize)],
    measure: &Measure,
    measured: Option<&Measured>,
) -> Vec<usize> {
    let mut order: Vec<usize> = (0..counts.len()).collect();
    if *measure == Measure::Rows {
        return order;
    }
    let value: Vec<Option<f64>> = counts
        .iter()
        .map(|(k, n)| value_of(measure, &[k.as_str()], *n, measured))
        .collect();
    order.sort_by(|a, b| match (value[*a], value[*b]) {
        (Some(x), Some(y)) => y.total_cmp(&x),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    order
}

/// The key of the line of the values that did not fit (no cell holds it).
pub const OTHER_KEY: &str = "\u{1f}other";

/// One line of the chart: a value, or the values that did not fit, together.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The value's key, or [`OTHER_KEY`].
    pub key: String,
    /// As it reads: `closed`, `(empty)`, `other (312 values)`.
    pub label: String,
    pub rows: usize,
    /// The keys it covers (one, or every value that did not fit).
    pub keys: Vec<String>,
}

/// The lines for `room` lines of screen: every value, or the first `room - 1` and one
/// line of the rest.
pub fn lines(counts: &[(String, usize)], order: &[usize], room: usize) -> Vec<Line> {
    let one = |i: usize| Line {
        key: counts[i].0.clone(),
        label: data::shown(&counts[i].0).to_string(),
        rows: counts[i].1,
        keys: vec![counts[i].0.clone()],
    };
    let room = room.max(1);
    if order.len() <= room {
        return order.iter().map(|i| one(*i)).collect();
    }
    let (first, rest) = order.split_at(room - 1);
    let mut out: Vec<Line> = first.iter().map(|i| one(*i)).collect();
    out.push(Line {
        key: OTHER_KEY.to_string(),
        label: format!("other ({} values)", scale::count(rest.len())),
        rows: rest.iter().map(|i| counts[*i].1).sum(),
        keys: rest.iter().map(|i| counts[*i].0.clone()).collect(),
    });
    out
}

/// The filter that keeps the rows of one value, as the value list writes it: `= closed`,
/// `= (null)` for an empty cell, a list when the text would read as something else.
pub fn keep_query(key: &str) -> String {
    if key == EMPTY_KEY {
        return "= (null)".to_string();
    }
    if !key.is_empty() && key.trim() == key && key.parse::<f64>().is_err() {
        return format!("= {key}");
    }
    crate::app::value_list_query(&[Some(key)], false)
}

/// The filter that keeps the rows of every value but `shown`.
pub fn other_query(shown: &[&str]) -> String {
    let cells: Vec<Option<&str>> = shown
        .iter()
        .map(|k| (*k != EMPTY_KEY).then_some(*k))
        .collect();
    crate::app::value_list_query(&cells, true)
}

/// A sum or a mean as it reads: grouped, two decimals at most.
pub fn amount(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return scale::exact_grouped(v);
    }
    let text = format!("{:.2}", v);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    crate::app::group_digits(text)
}

/// The value of a measure as a bar's line reads it.
pub fn value_text(measure: &Measure, v: Option<f64>) -> String {
    match (measure, v) {
        (_, None) => "none".to_string(),
        (Measure::Rows, Some(v)) => scale::count(v as usize),
        (Measure::Median(_), Some(v)) => scale::exact_grouped(v),
        (_, Some(v)) => amount(v),
    }
}

/// The values of a measure as the lines read them, with one number of decimals for
/// all, so the points line up: none for whole numbers, two for a sum or a mean, and
/// as many as the values have for a median (they are values of the column).
pub fn value_texts(measure: &Measure, values: &[Option<f64>]) -> Vec<String> {
    let decimals = |v: f64| -> usize {
        let text = scale::exact(v);
        text.split_once('.').map_or(0, |(_, d)| d.len()).min(6)
    };
    let d = match measure {
        Measure::Rows => 0,
        Measure::Median(_) => values
            .iter()
            .flatten()
            .map(|v| decimals(*v))
            .max()
            .unwrap_or(0),
        _ if values.iter().flatten().all(|v| v.fract() == 0.0) => 0,
        _ => 2,
    };
    values
        .iter()
        .map(|v| match v {
            None => "none".to_string(),
            Some(v) => crate::app::group_digits(&format!("{:.*}", d, v)),
        })
        .collect()
}

/// A share as a percentage, read as [`scale::share`] reads one.
pub fn share_of(part: f64, whole: f64) -> String {
    if whole <= 0.0 || part < 0.0 {
        return String::new();
    }
    let p = part * 100.0 / whole;
    match p {
        _ if part == 0.0 => "0%".to_string(),
        _ if part == whole => "100%".to_string(),
        p if p < 0.1 => "<0.1%".to_string(),
        p if p > 99.9 => ">99.9%".to_string(),
        p => format!("{:.1}%", p),
    }
}

/// One line of "values by rows": the values that have `lo` rows each (up to `hi`;
/// `None`: or more).
#[derive(Debug, Clone, PartialEq)]
pub struct Repeat {
    pub lo: usize,
    pub hi: Option<usize>,
    /// Values with that many rows, and the rows they hold together.
    pub values: usize,
    pub rows: usize,
}

impl Repeat {
    /// Whether a value with `n` rows is on this line.
    pub fn holds(&self, n: usize) -> bool {
        n >= self.lo && self.hi.map_or(true, |hi| n <= hi)
    }

    /// `1 row`, `2 rows`, `5 to 9 rows`, `100 or more rows`.
    pub fn label(&self) -> String {
        let c = scale::count;
        match self.hi {
            Some(1) if self.lo == 1 => "1 row".to_string(),
            Some(hi) if hi == self.lo => format!("{} rows", c(hi)),
            Some(hi) => format!("{} to {} rows", c(self.lo), c(hi)),
            None => format!("{} or more rows", c(self.lo)),
        }
    }
}

/// Where the lines of "values by rows" start when there are too many counts for a line
/// each: 1, 2, 3, 4, 5, then 10, 20, 50, 100, 200, 500 and so on.
fn ladder(i: usize) -> usize {
    match i {
        0..=4 => i + 1,
        _ => {
            let k = i - 5;
            [10, 20, 50][k % 3] * 10usize.pow((k / 3) as u32)
        }
    }
}

/// How many values have 1 row, 2 rows, 3 rows and so on, in at most `room` lines: a
/// line per count when they fit (12 at most), else lines of the ladder 1, 2, 3, 4,
/// 5 to 9, 10 to 19, 20 to 49 and on, the empty ones left out, and the last line
/// `N or more` when even those do not fit.
pub fn repeats(counts: &[(String, usize)], room: usize) -> Vec<Repeat> {
    let room = room.max(1);
    let mut by_count: std::collections::BTreeMap<usize, (usize, usize)> = Default::default();
    for (_, n) in counts {
        let e = by_count.entry(*n).or_insert((0, 0));
        e.0 += 1;
        e.1 += n;
    }
    if by_count.len() <= room.min(12) {
        return by_count
            .into_iter()
            .map(|(n, (values, rows))| Repeat {
                lo: n,
                hi: Some(n),
                values,
                rows,
            })
            .collect();
    }
    let mut lines: Vec<Repeat> = Vec::new();
    let mut i = 0;
    for (n, (values, rows)) in by_count {
        while ladder(i + 1) <= n {
            i += 1;
        }
        match lines.last_mut() {
            Some(last) if last.lo == ladder(i) => {
                last.values += values;
                last.rows += rows;
            }
            _ => lines.push(Repeat {
                lo: ladder(i),
                hi: Some(ladder(i + 1) - 1),
                values,
                rows,
            }),
        }
    }
    // The last line ends at the largest count there is.
    let top = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    if let Some(last) = lines.last_mut() {
        last.hi = last.hi.map(|hi| hi.min(top));
    }
    if lines.len() > room {
        let rest = lines.split_off(room - 1);
        lines.push(Repeat {
            lo: rest[0].lo,
            hi: None,
            values: rest.iter().map(|r| r.values).sum(),
            rows: rest.iter().map(|r| r.rows).sum(),
        });
    }
    lines
}

/// The share of values that have one row, from 0 to 1.
pub fn once_share(counts: &[(String, usize)]) -> f64 {
    if counts.is_empty() {
        return 0.0;
    }
    counts.iter().filter(|(_, n)| *n == 1).count() as f64 / counts.len() as f64
}

/// The most values a filter of "values by rows" lists.
pub const MAX_LISTED: usize = 1_000;

/// The filter that keeps the rows of the values with a count on `line`: an `in` list,
/// or a `not in` list of the others when that is the shorter one under the limit.
/// Says why not when both lists are longer than [`MAX_LISTED`].
pub fn repeat_query(counts: &[(String, usize)], line: &Repeat) -> Result<String, String> {
    fn cell(k: &str) -> Option<&str> {
        (k != EMPTY_KEY).then_some(k)
    }
    let (inside, outside): (Vec<_>, Vec<_>) = counts.iter().partition(|(_, n)| line.holds(*n));
    if inside.len() <= MAX_LISTED {
        let cells: Vec<Option<&str>> = inside.iter().map(|(k, _)| cell(k)).collect();
        return Ok(crate::app::value_list_query(&cells, false));
    }
    if outside.len() <= MAX_LISTED {
        let cells: Vec<Option<&str>> = outside.iter().map(|(k, _)| cell(k)).collect();
        return Ok(crate::app::value_list_query(&cells, true));
    }
    Err(format!(
        "{} values: too many to keep as one filter ({} at most)",
        scale::count(inside.len()),
        scale::count(MAX_LISTED)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use polars::prelude::*;

    /// Six orders: three closed (10, 20, 60), two active (5, empty), one with no status (7).
    fn orders() -> DataFrame {
        df! {
            "status" => [Some("closed"), Some("active"), Some("closed"), None, Some("active"), Some("closed")],
            "amount" => [Some(10.0f64), Some(5.0), Some(20.0), Some(7.0), None, Some(60.0)],
        }
        .unwrap()
    }

    #[test]
    fn rows_sum_mean_and_median_per_value() {
        let df = orders();
        let counts = crate::app::every_value_count(&df, "status");
        assert_eq!(
            counts,
            vec![
                ("closed".to_string(), 3),
                ("active".to_string(), 2),
                (EMPTY_KEY.to_string(), 1)
            ]
        );
        let m = measured(&df, "status", "amount");
        let v = |measure: &Measure, key: &str, rows| value_of(measure, &[key], rows, Some(&m));
        let a = "amount".to_string();
        assert_eq!(v(&Measure::Rows, "closed", 3), Some(3.0));
        assert_eq!(v(&Measure::Sum(a.clone()), "closed", 3), Some(90.0));
        assert_eq!(v(&Measure::Mean(a.clone()), "closed", 3), Some(30.0));
        assert_eq!(v(&Measure::Median(a.clone()), "closed", 3), Some(20.0));
        // An empty amount adds nothing and counts nowhere: active is 5 alone.
        assert_eq!(v(&Measure::Mean(a.clone()), "active", 2), Some(5.0));
        assert_eq!(v(&Measure::Sum(a.clone()), EMPTY_KEY, 1), Some(7.0));
        // Several values together, as the "other" line has them: 10 20 60 5 → median
        // by nearest rank is the 2nd of 4 sorted (5 10 20 60): 10.
        let both = value_of(
            &Measure::Median(a.clone()),
            &["closed", "active"],
            5,
            Some(&m),
        );
        assert_eq!(both, Some(10.0));
        let mean = value_of(&Measure::Mean(a), &["closed", "active"], 5, Some(&m));
        assert_eq!(mean, Some(95.0 / 4.0));
    }

    #[test]
    fn m_cycles_sum_mean_median_rows() {
        let a = "amount".to_string();
        assert_eq!(Measure::Rows.next(), None, "rows asks for a column");
        assert_eq!(
            Measure::Sum(a.clone()).next(),
            Some(Measure::Mean(a.clone()))
        );
        assert_eq!(
            Measure::Mean(a.clone()).next(),
            Some(Measure::Median(a.clone()))
        );
        assert_eq!(Measure::Median(a.clone()).next(), Some(Measure::Rows));
        assert_eq!(Measure::Sum(a).name(), "sum of amount");
    }

    #[test]
    fn sorting_by_a_measure_puts_the_largest_first() {
        let df = df! {
            "k" => ["a", "a", "a", "b", "c", "c"],
            "n" => [1.0f64, 1.0, 1.0, 50.0, 4.0, 4.0],
        }
        .unwrap();
        let counts = crate::app::every_value_count(&df, "k");
        let m = measured(&df, "k", "n");
        assert_eq!(order(&counts, &Measure::Rows, Some(&m)), vec![0, 1, 2]);
        // Sums: a 3, c 8, b 50.
        let by_sum = order(&counts, &Measure::Sum("n".into()), Some(&m));
        let keys: Vec<&str> = by_sum.iter().map(|i| counts[*i].0.as_str()).collect();
        assert_eq!(keys, vec!["b", "c", "a"]);
    }

    #[test]
    fn values_that_do_not_fit_are_one_line() {
        let counts: Vec<(String, usize)> = (0..10).map(|i| (format!("v{i}"), 10 - i)).collect();
        let order: Vec<usize> = (0..10).collect();
        assert_eq!(lines(&counts, &order, 10).len(), 10);
        let five = lines(&counts, &order, 5);
        assert_eq!(five.len(), 5);
        assert_eq!(five[4].label, "other (6 values)");
        // v4..v9 hold 6 + 5 + 4 + 3 + 2 + 1 rows.
        assert_eq!(five[4].rows, 21);
        assert_eq!(five[4].key, OTHER_KEY);
        assert_eq!(five[0].label, "v0");
    }

    #[test]
    fn filters_keep_one_value_or_the_rest() {
        assert_eq!(keep_query("closed"), "= closed");
        assert_eq!(keep_query(EMPTY_KEY), "= (null)");
        assert_eq!(
            keep_query("123"),
            "in [\"123\"]",
            "a number-like text is compared as text"
        );
        assert_eq!(keep_query(" a"), "in [\" a\"]");
        assert_eq!(other_query(&["a", EMPTY_KEY]), "not in [\"a\",null]");
    }

    #[test]
    fn amounts_and_shares_read_plainly() {
        assert_eq!(amount(12400.0), "12,400");
        assert_eq!(amount(24.456), "24.46");
        assert_eq!(amount(2.5), "2.5");
        assert_eq!(share_of(1.0, 4.0), "25.0%");
        assert_eq!(share_of(0.0, 4.0), "0%");
        assert_eq!(share_of(1.0, 0.0), "");
        assert_eq!(value_text(&Measure::Rows, Some(1240.0)), "1,240");
        assert_eq!(value_text(&Measure::Mean("a".into()), None), "none");
        // One number of decimals per chart, so the points line up.
        let sum = Measure::Sum("a".into());
        assert_eq!(
            value_texts(&sum, &[Some(35040.5), Some(30605.29), None]),
            vec!["35,040.50", "30,605.29", "none"]
        );
        assert_eq!(
            value_texts(&sum, &[Some(300.0), Some(20.0)]),
            vec!["300", "20"]
        );
        let median = Measure::Median("a".into());
        assert_eq!(
            value_texts(&median, &[Some(25.625), Some(5.0)]),
            vec!["25.625", "5.000"]
        );
    }

    fn counts_of(ns: &[usize]) -> Vec<(String, usize)> {
        ns.iter()
            .enumerate()
            .map(|(i, n)| (format!("v{i}"), *n))
            .collect()
    }

    #[test]
    fn values_by_rows_counts_how_many_values_have_each_count() {
        // Four values with one row, two with two, one with five.
        let counts = counts_of(&[5, 2, 2, 1, 1, 1, 1]);
        let r = repeats(&counts, 20);
        assert_eq!(
            r,
            vec![
                Repeat {
                    lo: 1,
                    hi: Some(1),
                    values: 4,
                    rows: 4
                },
                Repeat {
                    lo: 2,
                    hi: Some(2),
                    values: 2,
                    rows: 4
                },
                Repeat {
                    lo: 5,
                    hi: Some(5),
                    values: 1,
                    rows: 5
                },
            ]
        );
        assert_eq!(r[0].label(), "1 row");
        assert_eq!(r[2].label(), "5 rows");
        assert!((once_share(&counts) - 4.0 / 7.0).abs() < 1e-12);
    }

    #[test]
    fn a_long_tail_of_counts_is_folded_into_ranges() {
        // Counts 1 to 30 and one of 700: more than twelve counts.
        let mut ns: Vec<usize> = (1..=30).collect();
        ns.push(700);
        let counts = counts_of(&ns);
        let r = repeats(&counts, 20);
        let labels: Vec<String> = r.iter().map(Repeat::label).collect();
        assert_eq!(
            labels,
            vec![
                "1 row",
                "2 rows",
                "3 rows",
                "4 rows",
                "5 to 9 rows",
                "10 to 19 rows",
                "20 to 49 rows",
                "500 to 700 rows"
            ]
        );
        // 5 to 9: five values holding 35 rows; 20 to 49: 20..=30, eleven values.
        assert_eq!((r[4].values, r[4].rows), (5, 35));
        assert_eq!(r[6].values, 11);
        assert_eq!(r.iter().map(|l| l.values).sum::<usize>(), 31);
        // Five lines of room: the tail is one line, `5 or more`.
        let r = repeats(&counts, 5);
        assert_eq!(r.len(), 5);
        assert_eq!(r[4].label(), "5 or more rows");
        assert_eq!(r[4].values, 27);
        assert!(r[4].holds(700) && !r[4].holds(4));
    }

    #[test]
    fn a_line_of_values_is_kept_as_a_list_or_the_list_of_the_others() {
        let counts = counts_of(&[3, 1, 1]);
        let one = Repeat {
            lo: 1,
            hi: Some(1),
            values: 2,
            rows: 2,
        };
        assert_eq!(repeat_query(&counts, &one).unwrap(), "in [\"v1\",\"v2\"]");
        // 1,200 values of one row and one of three: the other one is listed instead.
        let mut many = counts_of(&vec![1; 1_200]);
        many.insert(0, (EMPTY_KEY.to_string(), 3));
        assert_eq!(repeat_query(&many, &one).unwrap(), "not in [null]");
        let mut both = counts_of(&vec![1; 1_200]);
        both.extend(
            counts_of(&vec![2; 1_100])
                .into_iter()
                .map(|(k, n)| (k + "b", n)),
        );
        let why = repeat_query(&both, &one).unwrap_err();
        assert_eq!(
            why,
            "1,200 values: too many to keep as one filter (1,000 at most)"
        );
    }
}
