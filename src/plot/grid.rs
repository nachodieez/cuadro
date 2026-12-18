//! A grid of counts: two text columns crossed. One line per value of the first column,
//! one column per value of the second, each cell the rows that hold both, with a
//! `total` line and a `total` column at the edges.
//!
//! Up to [`MAX_VALUES`] values each way are drawn, the ones with the most rows; the rest
//! are one `other` line or column. A cell can measure rows, or the sum, mean or median
//! of a number column over its rows ([`Measure`]), and be read as it is or as a share of
//! its line, of its column or of all ([`Show`]).

use super::bars::{self, Measure};
use super::data::{self, EMPTY_KEY};
use super::scale;
use polars::prelude::*;
use std::collections::HashMap;

/// The most values drawn each way; the rest are one `other`.
pub const MAX_VALUES: usize = 12;

/// The key of a line or column of totals (no cell holds it).
pub const TOTAL_KEY: &str = "\u{1f}total";

/// One line or column of the grid: a value, or the values that did not fit.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    /// The value's key as the value list keys it, or [`bars::OTHER_KEY`].
    pub key: String,
    /// As it reads: `closed`, `(empty)`, `other`.
    pub label: String,
    /// Rows in it.
    pub rows: usize,
    /// The keys it covers: one, or every value that went into `other`.
    pub keys: Vec<String>,
}

/// Two text columns crossed.
#[derive(Debug, Clone)]
pub struct Cross {
    pub rows: Vec<Head>,
    pub cols: Vec<Head>,
    /// Different values each way, drawn or not.
    pub row_values: usize,
    pub col_values: usize,
    /// Rows per cell: one more line and column than the heads, the totals.
    pub n: Vec<Vec<usize>>,
    /// The cell of each row of the view.
    pub at: Vec<(usize, usize)>,
}

/// The heads of one column: its values with the most rows first, at most
/// [`MAX_VALUES`], and `other` for the rest; with each key's index.
fn heads(counts: &[(String, usize)]) -> (Vec<Head>, HashMap<String, usize>) {
    let shown = counts.len().min(MAX_VALUES);
    let mut heads: Vec<Head> = counts[..shown]
        .iter()
        .map(|(k, n)| Head {
            key: k.clone(),
            label: data::shown(k).to_string(),
            rows: *n,
            keys: vec![k.clone()],
        })
        .collect();
    let mut index: HashMap<String, usize> = counts[..shown]
        .iter()
        .enumerate()
        .map(|(i, (k, _))| (k.clone(), i))
        .collect();
    if counts.len() > shown {
        let rest = &counts[shown..];
        for (k, _) in rest {
            index.insert(k.clone(), shown);
        }
        heads.push(Head {
            key: bars::OTHER_KEY.to_string(),
            label: "other".to_string(),
            rows: rest.iter().map(|(_, n)| n).sum(),
            keys: rest.iter().map(|(k, _)| k.clone()).collect(),
        });
    }
    (heads, index)
}

/// Each row's value of `name` as text, keyed as the value list keys it.
fn keys_of(view: &DataFrame, name: &str) -> Result<Vec<String>, String> {
    let column = view
        .column(name)
        .map_err(|_| format!("{name} is not in these rows"))?;
    let text = column
        .as_materialized_series()
        .cast(&DataType::String)
        .map_err(|e| e.to_string())?;
    let ca = text.str().map_err(|e| e.to_string())?;
    Ok(ca
        .into_iter()
        .map(|v| v.unwrap_or(EMPTY_KEY).to_string())
        .collect())
}

pub fn cross(view: &DataFrame, first: &str, second: &str) -> Result<Cross, String> {
    let (a, b) = (keys_of(view, first)?, keys_of(view, second)?);
    let (rows, row_index) = heads(&crate::app::every_value_count(view, first));
    let (cols, col_index) = heads(&crate::app::every_value_count(view, second));
    let (nr, nc) = (rows.len(), cols.len());
    let mut n = vec![vec![0usize; nc + 1]; nr + 1];
    let mut at = Vec::with_capacity(a.len());
    for (ka, kb) in a.iter().zip(&b) {
        let (r, c) = (row_index[ka], col_index[kb]);
        n[r][c] += 1;
        n[r][nc] += 1;
        n[nr][c] += 1;
        n[nr][nc] += 1;
        at.push((r, c));
    }
    Ok(Cross {
        row_values: crate::app::every_value_count(view, first).len(),
        col_values: crate::app::every_value_count(view, second).len(),
        rows,
        cols,
        n,
        at,
    })
}

impl Cross {
    /// The line of totals.
    pub fn total_row(&self) -> usize {
        self.rows.len()
    }

    /// The column of totals.
    pub fn total_col(&self) -> usize {
        self.cols.len()
    }

    /// The first row of the view in cell `(r, c)` (a total takes the whole line or column).
    pub fn first_row(&self, r: usize, c: usize) -> Option<usize> {
        let (tr, tc) = (self.total_row(), self.total_col());
        self.at
            .iter()
            .position(|&(ar, ac)| (r == tr || ar == r) && (c == tc || ac == c))
    }

    /// The line and column a cursor kept as keys is on now: the same values, or
    /// `other` when a value went into it.
    pub fn find(&self, keys: &(String, String)) -> (usize, usize) {
        let place = |heads: &[Head], key: &str| -> usize {
            if key == TOTAL_KEY {
                return heads.len();
            }
            heads
                .iter()
                .position(|h| h.key == key)
                .or_else(|| heads.iter().position(|h| h.keys.iter().any(|k| k == key)))
                .unwrap_or(0)
        };
        (place(&self.rows, &keys.0), place(&self.cols, &keys.1))
    }

    /// The keys of cell `(r, c)`, as a cursor is kept.
    pub fn keys(&self, r: usize, c: usize) -> (String, String) {
        let key = |heads: &[Head], i: usize| {
            heads
                .get(i)
                .map_or(TOTAL_KEY.to_string(), |h| h.key.clone())
        };
        (key(&self.rows, r), key(&self.cols, c))
    }

    /// How line `r` (or column) reads: its value, `other`, `total`.
    pub fn row_label(&self, r: usize) -> &str {
        self.rows.get(r).map_or("total", |h| h.label.as_str())
    }

    pub fn col_label(&self, c: usize) -> &str {
        self.cols.get(c).map_or("total", |h| h.label.as_str())
    }
}

/// The numbers of a column for each cell of the grid, totals included, sorted.
#[derive(Debug, Clone)]
pub struct Numbers {
    pub column: String,
    pub cells: Vec<Vec<Vec<f64>>>,
}

pub fn numbers(view: &DataFrame, cross: &Cross, column: &str) -> Numbers {
    let (nr, nc) = (cross.rows.len(), cross.cols.len());
    let mut cells = vec![vec![Vec::new(); nc + 1]; nr + 1];
    let values = data::values(view, column).unwrap_or_default();
    for (&(r, c), v) in cross.at.iter().zip(values) {
        let Some(v) = v else { continue };
        for (r, c) in [(r, c), (r, nc), (nr, c), (nr, nc)] {
            cells[r][c].push(v);
        }
    }
    for line in cells.iter_mut() {
        for cell in line.iter_mut() {
            cell.sort_by(f64::total_cmp);
        }
    }
    Numbers {
        column: column.to_string(),
        cells,
    }
}

/// What the cells show: the measure, or its share of the cell's line, column or all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Show {
    Value,
    OfRow,
    OfColumn,
    OfAll,
}

impl Show {
    /// The view `Tab` is on: an index into the grid's views.
    pub fn of_view(view: usize) -> Show {
        match view {
            1 => Show::OfRow,
            2 => Show::OfColumn,
            3 => Show::OfAll,
            _ => Show::Value,
        }
    }
}

/// The measure over cell `(r, c)`: its rows, or the sum, mean or median of its numbers
/// (`None` when it has none).
pub fn amount(
    measure: &Measure,
    cross: &Cross,
    numbers: Option<&Numbers>,
    r: usize,
    c: usize,
) -> Option<f64> {
    if *measure == Measure::Rows {
        return Some(cross.n[r][c] as f64);
    }
    let cell = &numbers
        .filter(|m| measure.column() == Some(m.column.as_str()))?
        .cells[r][c];
    if cell.is_empty() {
        return None;
    }
    match measure {
        Measure::Rows => None,
        Measure::Sum(_) => Some(cell.iter().sum()),
        Measure::Mean(_) => Some(cell.iter().sum::<f64>() / cell.len() as f64),
        Measure::Median(_) => crate::app::nearest_rank(cell.len(), 0.5).map(|i| cell[i]),
    }
}

/// Why the shares cannot be read for this measure, if they cannot: a share of a mean
/// or a median means nothing, and a sum below zero is no whole to share.
pub fn no_shares(measure: &Measure, cross: &Cross, numbers: Option<&Numbers>) -> Option<String> {
    match measure {
        Measure::Rows => None,
        Measure::Mean(_) | Measure::Median(_) => Some(format!(
            "A share needs rows or a sum, not the {} · m changes the measure",
            measure.name()
        )),
        Measure::Sum(c) => {
            let below = (0..cross.rows.len())
                .flat_map(|r| (0..cross.cols.len()).map(move |c| (r, c)))
                .filter(|&(r, k)| amount(measure, cross, numbers, r, k).is_some_and(|v| v < 0.0))
                .count();
            (below > 0).then(|| {
                format!("A share of the sum of {c} needs no sum below zero: {below} cells are")
            })
        }
    }
}

/// The share of cell `(r, c)` of what `show` divides by, from 0 to 1. `None` when that
/// whole is zero or the cell has no amount.
pub fn share(
    show: Show,
    measure: &Measure,
    cross: &Cross,
    numbers: Option<&Numbers>,
    r: usize,
    c: usize,
) -> Option<f64> {
    let (tr, tc) = (cross.total_row(), cross.total_col());
    let whole = match show {
        Show::Value => return None,
        Show::OfRow => (r, tc),
        Show::OfColumn => (tr, c),
        Show::OfAll => (tr, tc),
    };
    let part = amount(measure, cross, numbers, r, c).unwrap_or(0.0);
    let whole = amount(measure, cross, numbers, whole.0, whole.1)?;
    (whole > 0.0).then_some(part / whole)
}

/// A share from 0 to 1 as it reads: `66.5%`, never `0%` or `100%` unless it is.
pub fn share_text(f: f64) -> String {
    bars::share_of(f, 1.0)
}

/// The texts of every cell, totals included, for what the cells show: counts grouped,
/// sums and means with one number of decimals for all, shares in percent.
pub fn texts(
    show: Show,
    measure: &Measure,
    cross: &Cross,
    numbers: Option<&Numbers>,
) -> Vec<Vec<String>> {
    let (nr, nc) = (cross.rows.len() + 1, cross.cols.len() + 1);
    if show != Show::Value {
        return (0..nr)
            .map(|r| {
                (0..nc)
                    .map(|c| {
                        share(show, measure, cross, numbers, r, c).map_or(String::new(), share_text)
                    })
                    .collect()
            })
            .collect();
    }
    let flat: Vec<Option<f64>> = (0..nr)
        .flat_map(|r| (0..nc).map(move |c| (r, c)))
        .map(|(r, c)| amount(measure, cross, numbers, r, c))
        .collect();
    let mut texts = bars::value_texts(measure, &flat).into_iter();
    (0..nr)
        .map(|_| {
            (0..nc)
                .map(|_| texts.next().unwrap_or_default())
                .map(|t| if t == "none" { String::new() } else { t })
                .collect()
        })
        .collect()
}

/// The shade of a value against the fullest cell: 0 for nothing, then quarters 1 to 4.
pub fn level(v: f64, max: f64) -> usize {
    if v <= 0.0 || max <= 0.0 {
        return 0;
    }
    ((v * 4.0 / max).ceil() as usize).clamp(1, 4)
}

/// The bottom line for cell `(r, c)`: its name (`free and closed`) and what it holds
/// (`412 rows · 66.5% of free · 58.7% of closed · 33.7% of all`).
pub fn readout(
    measure: &Measure,
    cross: &Cross,
    numbers: Option<&Numbers>,
    r: usize,
    c: usize,
) -> (String, String) {
    let (tr, tc) = (cross.total_row(), cross.total_col());
    let (rl, cl) = (cross.row_label(r), cross.col_label(c));
    let name = match (r == tr, c == tc) {
        (true, true) => "all".to_string(),
        (true, false) => cl.to_string(),
        (false, true) => rl.to_string(),
        (false, false) => format!("{rl} and {cl}"),
    };
    let rows = cross.n[r][c];
    let rows_text = format!(
        "{} {}",
        scale::count(rows),
        if rows == 1 { "row" } else { "rows" }
    );
    let mut parts = Vec::new();
    match measure {
        Measure::Rows => parts.push(rows_text.clone()),
        m => parts.push(match amount(m, cross, numbers, r, c) {
            Some(v) => format!("{} {}", m.name(), bars::value_text(m, Some(v))),
            None => format!("no {} in these rows", m.column().unwrap_or_default()),
        }),
    }
    if no_shares(measure, cross, numbers).is_none() {
        let of = |show: Show, whole: &str| {
            share(show, measure, cross, numbers, r, c)
                .map(|f| format!("{} of {whole}", share_text(f)))
        };
        if r != tr && c != tc {
            parts.extend(of(Show::OfRow, rl));
            parts.extend(of(Show::OfColumn, cl));
        }
        if (r, c) != (tr, tc) {
            parts.extend(of(Show::OfAll, "all"));
        }
    }
    if *measure != Measure::Rows {
        parts.push(rows_text);
    }
    (name, parts.join(" · "))
}

/// The filters that keep the rows of one line or column: `= free`, or for `other`
/// every value but the ones drawn.
pub fn keep(heads: &[Head], i: usize) -> String {
    let head = &heads[i];
    if head.key != bars::OTHER_KEY {
        return bars::keep_query(&head.key);
    }
    let drawn: Vec<&str> = heads
        .iter()
        .filter(|h| h.key != bars::OTHER_KEY)
        .map(|h| h.key.as_str())
        .collect();
    bars::other_query(&drawn)
}

/// The first of `cols` columns (after the fixed first one) to draw so that column
/// `cursor` is seen, starting from `from` and moving as little as it can; and the
/// columns that fit from there. `widths` are each column's cells, its gap included.
pub fn window(widths: &[u16], room: u16, from: usize, cursor: usize) -> (usize, usize) {
    let fit = |start: usize| -> usize {
        let mut used = 0u16;
        let mut n = 0;
        for w in &widths[start..] {
            if used + w > room {
                break;
            }
            used += w;
            n += 1;
        }
        n.max(1)
    };
    let mut start = from.min(cursor).min(widths.len().saturating_sub(1));
    while cursor >= start + fit(start) {
        start += 1;
    }
    // Room at the end is used for the columns before, so nothing is hidden for nothing.
    while start > 0 && start - 1 + fit(start - 1) >= widths.len() {
        start -= 1;
    }
    (start, fit(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten orders by plan and status.
    ///
    /// | plan \ status | closed | active | paused | total |
    /// |---|---|---|---|---|
    /// | free | 3 (10 20 30) | 1 (5) | 1 (empty) | 5 |
    /// | pro | 1 (100) | 2 (40 60) | 0 | 3 |
    /// | team | 1 (8) | 0 | 1 (2) | 2 |
    /// | total | 5 | 3 | 2 | 10 |
    fn orders() -> DataFrame {
        df! {
            "plan" => ["free", "free", "free", "free", "free", "pro", "pro", "pro", "team", "team"],
            "status" => ["closed", "closed", "closed", "active", "paused", "closed", "active", "active", "closed", "paused"],
            "amount" => [Some(10.0f64), Some(20.0), Some(30.0), Some(5.0), None, Some(100.0), Some(40.0), Some(60.0), Some(8.0), Some(2.0)],
        }
        .unwrap()
    }

    #[test]
    fn cells_count_the_rows_of_both_values_with_totals_at_the_edges() {
        let x = cross(&orders(), "plan", "status").unwrap();
        let labels: Vec<&str> = x.rows.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(labels, vec!["free", "pro", "team"]);
        let labels: Vec<&str> = x.cols.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(labels, vec!["closed", "active", "paused"]);
        assert_eq!(
            x.n,
            vec![
                vec![3, 1, 1, 5],
                vec![1, 2, 0, 3],
                vec![1, 0, 1, 2],
                vec![5, 3, 2, 10]
            ]
        );
        assert_eq!(x.first_row(1, 1), Some(6), "pro and active");
        assert_eq!(x.first_row(3, 2), Some(4), "the paused total");
        assert_eq!(x.first_row(1, 2), None, "pro and paused is empty");
    }

    #[test]
    fn shares_of_the_row_the_column_and_all() {
        let x = cross(&orders(), "plan", "status").unwrap();
        let rows = Measure::Rows;
        let s = |show, r, c| share(show, &rows, &x, None, r, c).map(share_text);
        // free and closed: 3 of free's 5, of closed's 5, of all 10.
        assert_eq!(s(Show::OfRow, 0, 0).as_deref(), Some("60.0%"));
        assert_eq!(s(Show::OfColumn, 0, 0).as_deref(), Some("60.0%"));
        assert_eq!(s(Show::OfAll, 0, 0).as_deref(), Some("30.0%"));
        // pro and active: 2 of 3, 2 of 3, 2 of 10.
        assert_eq!(s(Show::OfRow, 1, 1).as_deref(), Some("66.7%"));
        assert_eq!(s(Show::OfAll, 1, 1).as_deref(), Some("20.0%"));
        // The totals: a line's total is all of the line, a share of all of the column.
        assert_eq!(s(Show::OfRow, 0, 3).as_deref(), Some("100%"));
        assert_eq!(s(Show::OfColumn, 0, 3).as_deref(), Some("50.0%"));
        assert_eq!(s(Show::OfRow, 3, 0).as_deref(), Some("50.0%"));
        assert_eq!(s(Show::OfRow, 1, 2).as_deref(), Some("0%"));
        let (name, rest) = readout(&rows, &x, None, 0, 0);
        assert_eq!(name, "free and closed");
        assert_eq!(
            rest,
            "3 rows · 60.0% of free · 60.0% of closed · 30.0% of all"
        );
        let (name, rest) = readout(&rows, &x, None, 2, 3);
        assert_eq!(
            (name.as_str(), rest.as_str()),
            ("team", "2 rows · 20.0% of all")
        );
        let (name, rest) = readout(&rows, &x, None, 3, 3);
        assert_eq!((name.as_str(), rest.as_str()), ("all", "10 rows"));
    }

    #[test]
    fn a_cell_measures_the_sum_mean_or_median_of_a_number() {
        let df = orders();
        let x = cross(&df, "plan", "status").unwrap();
        let m = numbers(&df, &x, "amount");
        let a = "amount".to_string();
        let v = |measure: &Measure, r, c| amount(measure, &x, Some(&m), r, c);
        // free and closed: 10 + 20 + 30.
        assert_eq!(v(&Measure::Sum(a.clone()), 0, 0), Some(60.0));
        assert_eq!(v(&Measure::Mean(a.clone()), 0, 0), Some(20.0));
        assert_eq!(v(&Measure::Median(a.clone()), 0, 0), Some(20.0));
        // free and paused holds one row, without an amount.
        assert_eq!(v(&Measure::Sum(a.clone()), 0, 2), None);
        // free's total: 10 20 30 5 → 65; all: 275.
        assert_eq!(v(&Measure::Sum(a.clone()), 0, 3), Some(65.0));
        assert_eq!(v(&Measure::Sum(a.clone()), 3, 3), Some(275.0));
        // The median of active (5 40 60) by nearest rank is 40.
        assert_eq!(v(&Measure::Median(a.clone()), 3, 1), Some(40.0));
        let sum = Measure::Sum(a.clone());
        // pro and closed: 100 of pro's 200, of closed's 168, of all 275.
        let s = |show| share(show, &sum, &x, Some(&m), 1, 0).map(share_text);
        assert_eq!(s(Show::OfRow).as_deref(), Some("50.0%"));
        assert_eq!(s(Show::OfColumn).as_deref(), Some("59.5%"));
        assert_eq!(s(Show::OfAll).as_deref(), Some("36.4%"));
        let (_, rest) = readout(&sum, &x, Some(&m), 1, 0);
        assert_eq!(
            rest,
            "sum of amount 100 · 50.0% of pro · 59.5% of closed · 36.4% of all · 1 row"
        );
        let mean = Measure::Mean(a);
        assert!(no_shares(&mean, &x, Some(&m)).is_some());
        let (_, rest) = readout(&mean, &x, Some(&m), 0, 0);
        assert_eq!(rest, "mean of amount 20 · 3 rows");
    }

    #[test]
    fn values_past_twelve_go_into_other() {
        let n = 20;
        let df = df! {
            "k" => (0..n).map(|i| format!("v{i:02}")).collect::<Vec<_>>(),
            "s" => (0..n).map(|i| ["a", "b"][i % 2]).collect::<Vec<_>>(),
        }
        .unwrap();
        let x = cross(&df, "k", "s").unwrap();
        assert_eq!(x.rows.len(), 13);
        assert_eq!(x.row_values, 20);
        assert_eq!(x.rows[12].label, "other");
        assert_eq!(x.rows[12].keys.len(), 8);
        assert_eq!(x.n[12][2], 8, "eight values of one row each");
        assert_eq!(keep(&x.cols, 0), "= a");
        assert!(keep(&x.rows, 12).starts_with("not in [\"v00\""));
        // A cursor kept on a value that went into other lands on other.
        assert_eq!(x.find(&("v15".to_string(), "b".to_string())), (12, 1));
        assert_eq!(x.find(&(TOTAL_KEY.to_string(), "a".to_string())), (13, 0));
    }

    #[test]
    fn shades_are_quarters_of_the_fullest_cell() {
        assert_eq!(level(0.0, 40.0), 0);
        assert_eq!(level(1.0, 40.0), 1);
        assert_eq!(level(10.0, 40.0), 1);
        assert_eq!(level(11.0, 40.0), 2);
        assert_eq!(level(40.0, 40.0), 4);
    }

    #[test]
    fn the_window_keeps_the_cursor_seen_and_moves_little() {
        let widths = [10, 10, 10, 10, 10];
        assert_eq!(window(&widths, 30, 0, 0), (0, 3));
        assert_eq!(window(&widths, 30, 0, 3), (1, 3));
        assert_eq!(window(&widths, 30, 1, 2), (1, 3), "already seen: stays");
        assert_eq!(window(&widths, 30, 2, 0), (0, 3));
        assert_eq!(window(&widths, 100, 0, 4), (0, 5));
        // A column wider than the room is drawn alone.
        assert_eq!(window(&[50, 10], 30, 0, 0), (0, 1));
    }
}
