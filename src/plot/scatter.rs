//! A scatter of two number columns in Braille dots: each text cell holds two by four
//! dots, so a pane of 90 by 18 cells has 180 by 72 places for a point. A cell's colour
//! says how many points fell in it, so a crowd reads as a crowd. The crosshair moves
//! from point to point, at least one cell at a time.

use super::data::{Points, Sample};
use super::hist;
use super::scale::{self, Axis, Scale};
use polars::prelude::*;
use std::collections::HashMap;

/// The points laid over a plot of `w` by `h` cells.
#[derive(Debug, Clone)]
pub struct Raster {
    pub w: u16,
    pub h: u16,
    pub log_x: bool,
    pub log_y: bool,
    pub x_axis: Axis,
    pub y_axis: Axis,
    pub x_range: (f64, f64),
    /// Each point's dot: column from the left, row from the top.
    pub dots: Vec<(u32, u32)>,
    /// Each cell's dots and how many points fell in it, row by row.
    pub cells: Vec<(u8, u32)>,
    /// Points in the fullest cell.
    pub max: u32,
}

fn range(values: &[f64]) -> (f64, f64) {
    values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        })
}

pub fn raster(p: &Points, w: u16, h: u16, log_x: bool, log_y: bool) -> Raster {
    let (w, h) = (w.max(1), h.max(1));
    let x_range = range(&p.x);
    let y_range = range(&p.y);
    let sx = Scale {
        log: log_x,
        c: scale::log_constant(&p.x, p.x_integer),
    };
    let sy = Scale {
        log: log_y,
        c: scale::log_constant(&p.y, p.y_integer),
    };
    let x_axis = Axis::new(sx, x_range.0, x_range.1);
    let y_axis = Axis::new(sy, y_range.0, y_range.1);
    let (dw, dh) = (2 * w as u32, 4 * h as u32);
    let mut cells = vec![(0u8, 0u32); w as usize * h as usize];
    let dots: Vec<(u32, u32)> =
        p.x.iter()
            .zip(&p.y)
            .map(|(x, y)| {
                let dx = (x_axis.frac(*x) * (dw - 1) as f64).round() as u32;
                let dy = ((1.0 - y_axis.frac(*y)) * (dh - 1) as f64).round() as u32;
                (dx.min(dw - 1), dy.min(dh - 1))
            })
            .collect();
    for &(dx, dy) in &dots {
        let cell = &mut cells[(dy / 4) as usize * w as usize + (dx / 2) as usize];
        cell.0 |= super::draw::dot_bit(dx % 2, dy % 4);
        cell.1 += 1;
    }
    let max = cells.iter().map(|c| c.1).max().unwrap_or(0);
    Raster {
        w,
        h,
        log_x,
        log_y,
        x_axis,
        y_axis,
        x_range,
        dots,
        cells,
        max,
    }
}

impl Raster {
    /// The cell of a dot.
    pub fn cell_of(dot: (u32, u32)) -> (u16, u16) {
        ((dot.0 / 2) as u16, (dot.1 / 4) as u16)
    }

    /// The dot column of `x` and the dot row of `y`, as the points are placed.
    pub fn dot_x(&self, x: f64) -> u32 {
        (self.x_axis.frac(x) * (2 * self.w as u32 - 1) as f64).round() as u32
    }

    pub fn dot_y(&self, y: f64) -> u32 {
        ((1.0 - self.y_axis.frac(y)) * (4 * self.h as u32 - 1) as f64).round() as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// The point whose dot is nearest to `at`; the first one on a tie.
pub fn nearest(dots: &[(u32, u32)], at: (u32, u32)) -> Option<usize> {
    let d2 = |d: &(u32, u32)| {
        let dx = d.0 as i64 - at.0 as i64;
        let dy = d.1 as i64 - at.1 as i64;
        dx * dx + dy * dy
    };
    (0..dots.len()).min_by_key(|&i| (d2(&dots[i]), i))
}

/// The next point from point `from` towards `dir`: one in another cell that way, the
/// nearest by the distance along `dir` plus twice the distance across it. A Braille
/// dot is about as wide as it is tall, so distances in dots look like distances.
pub fn step(dots: &[(u32, u32)], from: usize, dir: Dir) -> Option<usize> {
    let at = *dots.get(from)?;
    let here = Raster::cell_of(at);
    let mut best: Option<(i64, usize)> = None;
    for (i, d) in dots.iter().enumerate() {
        let cell = Raster::cell_of(*d);
        let (along, across, ahead) = match dir {
            Dir::Right => (
                d.0 as i64 - at.0 as i64,
                d.1 as i64 - at.1 as i64,
                cell.0 > here.0,
            ),
            Dir::Left => (
                at.0 as i64 - d.0 as i64,
                d.1 as i64 - at.1 as i64,
                cell.0 < here.0,
            ),
            Dir::Down => (
                d.1 as i64 - at.1 as i64,
                d.0 as i64 - at.0 as i64,
                cell.1 > here.1,
            ),
            Dir::Up => (
                at.1 as i64 - d.1 as i64,
                d.0 as i64 - at.0 as i64,
                cell.1 < here.1,
            ),
        };
        if !ahead {
            continue;
        }
        let cost = along + 2 * across.abs();
        if !matches!(best, Some((c, _)) if c <= cost) {
            best = Some((cost, i));
        }
    }
    best.map(|(_, i)| i)
}

/// The values of a text column for the points, for their colours: the
/// [`MAX_COLOURS`] with the most points each get a colour, the rest are `other`.
#[derive(Debug, Clone, PartialEq)]
pub struct Colours {
    pub column: String,
    /// The coloured values, the most points first, as they read.
    pub names: Vec<String>,
    /// Each point's colour: an index into `names`, or `names.len()` for `other`.
    pub group: Vec<u8>,
    /// Each point's value, as it reads.
    pub value: Vec<String>,
    /// Values that went into `other`.
    pub other_values: usize,
}

/// The most values coloured; one colour each from the theme's series.
pub const MAX_COLOURS: usize = 6;

pub fn colours(view: &DataFrame, points: &Points, column: &str) -> Result<Colours, String> {
    let text = view
        .column(column)
        .map_err(|_| format!("{column} is not in these rows"))?
        .as_materialized_series()
        .cast(&DataType::String)
        .map_err(|e| e.to_string())?;
    let ca = text.str().map_err(|e| e.to_string())?;
    let all: Vec<Option<&str>> = ca.into_iter().collect();
    let value: Vec<String> = points
        .row
        .iter()
        .map(|r| all[*r].map_or("(empty)", |v| v).to_string())
        .collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for v in &value {
        *counts.entry(v.as_str()).or_insert(0) += 1;
    }
    let mut ranked: Vec<(&str, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let names: Vec<String> = ranked
        .iter()
        .take(MAX_COLOURS)
        .map(|(v, _)| v.to_string())
        .collect();
    let group = value
        .iter()
        .map(|v| names.iter().position(|n| n == v).unwrap_or(names.len()) as u8)
        .collect();
    Ok(Colours {
        column: column.to_string(),
        other_values: ranked.len().saturating_sub(names.len()),
        names,
        group,
        value,
    })
}

/// The colour of each cell of `raster`: the group with the most points in it (on a
/// tie, the one with the most points overall), or `None` for an empty cell.
pub fn cell_groups(raster: &Raster, group: &[u8]) -> Vec<Option<u8>> {
    let mut counts: HashMap<usize, [u32; MAX_COLOURS + 1]> = HashMap::new();
    for (dot, g) in raster.dots.iter().zip(group) {
        let (cx, cy) = Raster::cell_of(*dot);
        let i = cy as usize * raster.w as usize + cx as usize;
        counts.entry(i).or_insert([0; MAX_COLOURS + 1])[*g as usize] += 1;
    }
    let mut out = vec![None; raster.w as usize * raster.h as usize];
    for (i, c) in counts {
        let best = (0..c.len()).max_by_key(|g| (c[*g], std::cmp::Reverse(*g)));
        out[i] = best.map(|g| g as u8);
    }
    out
}

/// One range of the first number, for the median of the second in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    pub lo: f64,
    pub hi: f64,
    /// It holds its top edge too (the last range of a column of fractions).
    pub closed: bool,
    pub integer: bool,
    /// Points in it.
    pub rows: usize,
    pub p25: f64,
    pub median: f64,
    pub p75: f64,
}

impl Range {
    /// Whether `v` falls in it.
    pub fn holds(&self, v: f64) -> bool {
        if self.lo == self.hi {
            return v == self.lo;
        }
        v >= self.lo && (v < self.hi || (self.closed && v <= self.hi))
    }

    /// As it reads: `7 to 9` for whole numbers, `[1.5, 2)` otherwise.
    pub fn label(&self) -> String {
        let g = scale::exact_grouped;
        if self.integer {
            let top = self.hi - 1.0;
            return if top <= self.lo {
                g(self.lo)
            } else {
                format!("{} to {}", g(self.lo), g(top))
            };
        }
        if self.lo == self.hi {
            return g(self.lo);
        }
        format!(
            "[{}, {}{}",
            g(self.lo),
            g(self.hi),
            if self.closed { ']' } else { ')' }
        )
    }

    /// The filters that keep exactly its rows, one per bound.
    pub fn filters(&self) -> Vec<String> {
        if self.lo == self.hi {
            return vec![format!("= {}", scale::exact(self.lo))];
        }
        vec![
            format!(">= {}", scale::exact(self.lo)),
            format!(
                "{} {}",
                if self.closed { "<=" } else { "<" },
                scale::exact(self.hi)
            ),
        ]
    }
}

/// The fewest points a range holds: 10, or one in fifty points when there are more
/// than 500, so a median is of enough rows to mean something.
pub fn min_range_rows(n: usize) -> usize {
    (n / 50).max(10)
}

/// Ranges of the first number with the median, p25 and p75 of the second in each. The
/// ranges are the histogram's bins of the first number for `room` cells (round edges,
/// the same log scale), with neighbours joined from the left until each holds at
/// least [`min_range_rows`] points; a short last one joins the one before it.
pub fn ranges(p: &Points, log: bool, room: usize) -> Vec<Range> {
    let mut sorted = p.x.clone();
    sorted.sort_by(f64::total_cmp);
    if sorted.is_empty() {
        return Vec::new();
    }
    let sample = Sample {
        rows: sorted.len(),
        empty: 0,
        zeros: sorted.iter().filter(|v| **v == 0.0).count(),
        sorted,
        integer: p.x_integer,
    };
    let bins = hist::build(
        &sample,
        hist::Spec {
            log,
            zoom: 0,
            room: room.max(1),
        },
    );
    let least = min_range_rows(p.x.len());
    // Each range as the bins it covers: [first, last].
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    let mut start = 0;
    let mut held = 0;
    for (i, n) in bins.counts.iter().enumerate() {
        held += n;
        if held >= least {
            spans.push((start, i, held));
            start = i + 1;
            held = 0;
        }
    }
    if start < bins.len() {
        match spans.last_mut() {
            Some(last) if held < least => {
                last.1 = bins.len() - 1;
                last.2 += held;
            }
            _ => spans.push((start, bins.len() - 1, held)),
        }
    }
    let mut ys: Vec<Vec<f64>> = vec![Vec::new(); spans.len()];
    let range_of: Vec<usize> = (0..bins.len())
        .map(|b| spans.iter().position(|s| s.0 <= b && b <= s.1).unwrap_or(0))
        .collect();
    for (x, y) in p.x.iter().zip(&p.y) {
        ys[range_of[bins.bin_of(*x)]].push(*y);
    }
    spans
        .iter()
        .zip(ys.iter_mut())
        .map(|(&(a, b, _), ys)| {
            ys.sort_by(f64::total_cmp);
            Range {
                lo: bins.edges[a],
                hi: bins.edges[b + 1],
                closed: bins.closed_last && b + 1 == bins.len(),
                integer: bins.integer,
                rows: ys.len(),
                p25: hist::percentile(ys, 25.0),
                median: hist::percentile(ys, 50.0),
                p75: hist::percentile(ys, 75.0),
            }
        })
        .collect()
}

/// The rank of each value, from 1, tied values sharing the mean of their ranks.
pub fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
    let mut out = vec![0.0; values.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && values[order[j + 1]] == values[order[i]] {
            j += 1;
        }
        // Positions i..=j hold one value: each gets the mean of ranks i+1..=j+1.
        let rank = (i + j) as f64 / 2.0 + 1.0;
        for k in i..=j {
            out[order[k]] = rank;
        }
        i = j + 1;
    }
    out
}

/// Spearman's rank correlation of two columns: the correlation of their ranks, ties
/// averaged. `None` with fewer than three points or when one column has one value.
pub fn rank_correlation(x: &[f64], y: &[f64]) -> Option<f64> {
    let n = x.len();
    if n < 3 || y.len() != n {
        return None;
    }
    let (rx, ry) = (ranks(x), ranks(y));
    let mean = (n as f64 + 1.0) / 2.0;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in rx.iter().zip(&ry) {
        let (dx, dy) = (a - mean, b - mean);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    (sxx > 0.0 && syy > 0.0).then(|| sxy / (sxx * syy).sqrt())
}

/// The points whose cells lie in the box from cell `a` to cell `b` (corners included).
pub fn in_box(raster: &Raster, a: (u16, u16), b: (u16, u16)) -> Vec<usize> {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    raster
        .dots
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            let (cx, cy) = Raster::cell_of(**d);
            (x0..=x1).contains(&cx) && (y0..=y1).contains(&cy)
        })
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(xy: &[(f64, f64)]) -> Points {
        Points {
            x: xy.iter().map(|p| p.0).collect(),
            y: xy.iter().map(|p| p.1).collect(),
            row: (0..xy.len()).collect(),
            ..Points::default()
        }
    }

    #[test]
    fn corners_land_in_the_corner_dots() {
        let p = points(&[(0.0, 0.0), (10.0, 100.0), (5.0, 50.0)]);
        let r = raster(&p, 10, 5, false, false);
        assert_eq!(r.dots[0], (0, 19), "lowest left: bottom row");
        assert_eq!(r.dots[1], (19, 0), "highest right: top row");
        assert_eq!(r.cells.iter().map(|c| c.1).sum::<u32>(), 3);
        assert_eq!(r.max, 1);
        assert_eq!(Raster::cell_of(r.dots[1]), (9, 0));
    }

    #[test]
    fn points_in_one_cell_are_counted_together() {
        let p = points(&[(0.0, 0.0), (0.0, 0.0), (0.01, 0.0), (10.0, 10.0)]);
        let r = raster(&p, 10, 5, false, false);
        assert_eq!(r.max, 3);
    }

    #[test]
    fn nearest_point_wins_and_ties_go_to_the_first() {
        let dots = [(0, 0), (10, 10), (4, 4), (4, 4)];
        assert_eq!(nearest(&dots, (5, 5)), Some(2));
        assert_eq!(nearest(&dots, (9, 9)), Some(1));
        assert_eq!(nearest(&[], (0, 0)), None);
    }

    #[test]
    fn a_step_moves_at_least_one_cell_towards_the_key() {
        // Dots 0 and 1 share a cell; 2 is to the right; 3 is far right but level.
        let dots = [(0, 8), (1, 9), (6, 0), (12, 8)];
        assert_eq!(
            step(&dots, 0, Dir::Right),
            Some(3),
            "level beats near but high"
        );
        assert_eq!(step(&dots, 3, Dir::Left), Some(0));
        assert_eq!(step(&dots, 0, Dir::Up), Some(2));
        assert_eq!(step(&dots, 2, Dir::Down), Some(1));
        assert_eq!(step(&dots, 0, Dir::Left), None, "nothing further left");
    }

    #[test]
    fn the_rank_correlation_averages_ties() {
        // d = -1 1 -1 1 0, so 1 - 6 · 4 / (5 · 24) = 0.8.
        let r = rank_correlation(&[1.0, 2.0, 3.0, 4.0, 5.0], &[2.0, 1.0, 4.0, 3.0, 5.0]);
        assert!((r.unwrap() - 0.8).abs() < 1e-12, "{r:?}");
        // Ties: x ranks 1 2.5 2.5 4, y ranks 1 3 2 4; around 2.5 the sums are
        // xy 4.5, xx 4.5, yy 5: 4.5 / √22.5 = 0.948683.
        assert_eq!(ranks(&[1.0, 2.0, 2.0, 3.0]), vec![1.0, 2.5, 2.5, 4.0]);
        let r = rank_correlation(&[1.0, 2.0, 2.0, 3.0], &[1.0, 3.0, 2.0, 4.0]).unwrap();
        assert!((r - 0.948_683_298).abs() < 1e-8, "{r}");
        // Falling together reads -1; one value has none.
        let r = rank_correlation(&[1.0, 2.0, 3.0], &[30.0, 20.0, 10.0]).unwrap();
        assert!((r + 1.0).abs() < 1e-12);
        assert_eq!(rank_correlation(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]), None);
        assert_eq!(rank_correlation(&[1.0, 2.0], &[1.0, 2.0]), None);
    }

    #[test]
    fn ranges_hold_enough_points_and_read_their_medians() {
        // 0 to 99, y = 2x: ranges of at least 10 points.
        let xy: Vec<(f64, f64)> = (0..100).map(|i| (i as f64, 2.0 * i as f64)).collect();
        let mut p = points(&xy);
        p.x_integer = true;
        let r = ranges(&p, false, 80);
        assert!(r.iter().all(|r| r.rows >= 10), "{r:?}");
        assert_eq!(r.iter().map(|r| r.rows).sum::<usize>(), 100);
        assert_eq!(r[0].lo, 0.0);
        // Ranges meet: each starts where the one before ends.
        assert!(r.windows(2).all(|w| w[0].hi == w[1].lo));
        // The first range, 0 to 9: y 0 2 … 18; by nearest rank p25 is the 3rd (4),
        // the median the 5th (8), p75 the 8th (14).
        assert_eq!(r[0].label(), "0 to 9");
        assert_eq!((r[0].p25, r[0].median, r[0].p75), (4.0, 8.0, 14.0));
        assert_eq!(r[0].filters(), vec![">= 0", "< 10"]);
        // A short tail joins the range before it.
        let mut xy: Vec<(f64, f64)> = (0..30).map(|i| (1.0 + i as f64 / 100.0, 1.0)).collect();
        xy.push((50.0, 9.0));
        let r = ranges(&points(&xy), false, 80);
        assert!(r.iter().all(|r| r.rows >= 10), "{r:?}");
        assert!(r.last().unwrap().closed && r.last().unwrap().holds(50.0));
        assert_eq!(min_range_rows(2_000), 40);
    }

    #[test]
    fn colours_go_to_the_six_values_with_the_most_points() {
        let n = 30;
        let df = df! {
            "a" => (0..n).map(|i| i as f64).collect::<Vec<_>>(),
            "k" => (0..n).map(|i| if i < 8 { None } else { Some(format!("v{}", i % 8)) }).collect::<Vec<_>>(),
        }
        .unwrap();
        let p = crate::plot::data::points(&df, "a", "a").unwrap();
        let c = colours(&df, &p, "k").unwrap();
        // (empty) has 8 points; v0 to v5 hold 3 each, v6 and v7 2 each.
        assert_eq!(c.names, vec!["(empty)", "v0", "v1", "v2", "v3", "v4"]);
        assert_eq!(c.other_values, 3);
        assert_eq!(c.group[0], 0);
        assert_eq!(c.group[29], 6, "v5 is the seventh value: other");
        assert_eq!(c.value[29], "v5");
    }

    #[test]
    fn a_box_holds_the_points_of_its_cells() {
        let p = points(&[(0.0, 0.0), (10.0, 100.0), (5.0, 50.0), (6.0, 52.0)]);
        let r = raster(&p, 10, 5, false, false);
        // 5,50 and 6,52 share a cell of 10 by 5: a box of that cell holds both.
        let mid = Raster::cell_of(r.dots[2]);
        assert_eq!(in_box(&r, mid, mid), vec![2, 3]);
        assert_eq!(in_box(&r, (0, 4), (0, 4)), vec![0]);
        let wide = in_box(&r, (0, 0), (9, 4));
        assert_eq!(wide, vec![0, 1, 2, 3]);
        // Corners in any order.
        assert_eq!(in_box(&r, (9, 4), mid), in_box(&r, mid, (9, 4)));
    }
}
