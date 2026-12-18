//! A box per value: a number compared between the values of a text column, every line
//! on one shared scale.
//!
//! The box runs from p25 to p75 with the median marked, the whiskers end at p5 and p95,
//! and each row beyond them is a dot (one per cell). Percentiles are values of the column
//! by nearest rank, as the stats box gives them. `Tab` draws a small histogram per value
//! instead: the same cells as bins, each line as tall as its own fullest bin.

use super::data::Group;
use super::scale::{self, Axis, Scale};

/// The numbers the readout gives for one value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub min: f64,
    pub p5: f64,
    pub p25: f64,
    pub median: f64,
    pub p75: f64,
    pub p95: f64,
    pub max: f64,
}

/// The value at quantile `q` of `sorted`, by nearest rank (as `App`'s stats box).
fn at(sorted: &[f64], q: f64) -> f64 {
    crate::app::nearest_rank(sorted.len(), q).map_or(f64::NAN, |i| sorted[i])
}

pub fn stats(sorted: &[f64]) -> Stats {
    Stats {
        min: sorted.first().copied().unwrap_or(f64::NAN),
        p5: at(sorted, 0.05),
        p25: at(sorted, 0.25),
        median: at(sorted, 0.5),
        p75: at(sorted, 0.75),
        p95: at(sorted, 0.95),
        max: sorted.last().copied().unwrap_or(f64::NAN),
    }
}

/// The scale every line shares: from the smallest to the largest number drawn.
pub fn axis(groups: &[Group], log: bool, integer: bool) -> (Axis, (f64, f64), f64) {
    let mut all: Vec<f64> = groups
        .iter()
        .flat_map(|g| g.sorted.iter().copied())
        .collect();
    all.sort_by(f64::total_cmp);
    let lo = all.first().copied().unwrap_or(0.0);
    let hi = all.last().copied().unwrap_or(0.0);
    let c = scale::log_constant(&all, integer);
    (Axis::new(Scale { log, c }, lo, hi), (lo, hi), c)
}

/// The cell of `w` that `v` falls in.
pub fn cell(axis: &Axis, v: f64, w: u16) -> u16 {
    let w = w.max(1);
    ((axis.frac(v) * w as f64).floor() as u16).min(w - 1)
}

/// What each of `w` cells of one line shows for a box (a space where nothing is).
pub fn box_cells(sorted: &[f64], axis: &Axis, w: u16) -> Vec<char> {
    let mut cells = vec![' '; w as usize];
    if sorted.is_empty() || w == 0 {
        return cells;
    }
    let s = stats(sorted);
    let at = |v: f64| cell(axis, v, w) as usize;
    // Rows beyond the whiskers, one dot per cell.
    for v in sorted.iter().filter(|v| **v < s.p5 || **v > s.p95) {
        cells[at(*v)] = '·';
    }
    let (a, b) = (at(s.p5), at(s.p95));
    for c in cells.iter_mut().take(b + 1).skip(a) {
        *c = '─';
    }
    cells[a] = '├';
    cells[b] = '┤';
    let (lo, hi) = (at(s.p25), at(s.p75));
    for c in cells.iter_mut().take(hi + 1).skip(lo) {
        *c = '▒';
    }
    if hi > lo {
        cells[lo] = '[';
        cells[hi] = ']';
    }
    cells[at(s.median)] = '│';
    cells
}

/// The rows of one line in each of `w` cells, the cells taken as bins.
pub fn shape(sorted: &[f64], axis: &Axis, w: u16) -> Vec<usize> {
    let mut counts = vec![0; w as usize];
    if w == 0 {
        return counts;
    }
    for v in sorted {
        counts[cell(axis, *v, w) as usize] += 1;
    }
    counts
}

/// The bottom line for one value: its rows, then the median, p25, p75, p95 and max.
pub fn readout(sorted: &[f64]) -> String {
    let s = stats(sorted);
    let g = scale::exact_grouped;
    format!(
        "{} {} · median {} · p25 {} · p75 {} · p95 {} · max {}",
        scale::count(sorted.len()),
        if sorted.len() == 1 { "row" } else { "rows" },
        g(s.median),
        g(s.p25),
        g(s.p75),
        g(s.p95),
        g(s.max)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(values: &[f64]) -> Group {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        Group {
            key: "k".into(),
            sorted,
            first_row: 0,
        }
    }

    #[test]
    fn percentiles_are_values_of_the_column() {
        // 1 to 20: nearest rank p5 is the 1st, p25 the 5th, the median the 10th, p75
        // the 15th, p95 the 19th.
        let v: Vec<f64> = (1..=20).map(f64::from).collect();
        let s = stats(&v);
        assert_eq!(
            (s.p5, s.p25, s.median, s.p75, s.p95, s.max),
            (1.0, 5.0, 10.0, 15.0, 19.0, 20.0)
        );
        assert_eq!(
            readout(&v),
            "20 rows · median 10 · p25 5 · p75 15 · p95 19 · max 20"
        );
        assert_eq!(stats(&[4.0]).median, 4.0);
    }

    #[test]
    fn a_box_marks_its_parts_in_their_cells() {
        // 0 to 100 over 101 cells: each value has its own cell.
        let v: Vec<f64> = (0..=100).map(f64::from).collect();
        let g = group(&v);
        let (axis, range, _) = axis(std::slice::from_ref(&g), false, true);
        assert_eq!(range, (0.0, 100.0));
        let cells = box_cells(&g.sorted, &axis, 101);
        let s = stats(&g.sorted);
        assert_eq!(
            (s.p5, s.p25, s.median, s.p75, s.p95),
            (5.0, 25.0, 50.0, 75.0, 95.0)
        );
        assert_eq!(cells[5], '├');
        assert_eq!(cells[25], '[');
        assert_eq!(cells[40], '▒');
        assert_eq!(cells[50], '│');
        assert_eq!(cells[75], ']');
        assert_eq!(cells[95], '┤');
        assert_eq!(cells[10], '─');
        assert_eq!(cells[0], '·', "a row below p5");
        assert_eq!(cells[100], '·', "a row above p95");
    }

    #[test]
    fn small_histograms_share_the_bins() {
        let a = group(&[0.0, 0.0, 1.0, 9.0]);
        let b = group(&[5.0, 10.0]);
        let (axis, _, _) = axis(&[a.clone(), b.clone()], false, false);
        // Ten cells over 0..10: a cell per one, the top value in the last cell.
        assert_eq!(
            shape(&a.sorted, &axis, 10),
            vec![2, 1, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(
            shape(&b.sorted, &axis, 10),
            vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 1]
        );
        assert_eq!(shape(&a.sorted, &axis, 10).iter().sum::<usize>(), 4);
    }

    #[test]
    fn a_log_scale_spreads_small_values() {
        let g = group(&[0.0, 1.0, 10.0, 100.0, 1000.0]);
        let (lin, _, _) = axis(std::slice::from_ref(&g), false, true);
        let (log, _, _) = axis(&[g], true, true);
        assert_eq!(cell(&lin, 10.0, 100), 1);
        assert!(cell(&log, 10.0, 100) > 20, "{}", cell(&log, 10.0, 100));
    }
}
