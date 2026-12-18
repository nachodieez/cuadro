//! Bins for a histogram, what one bin holds, and the filters that keep its rows.
//!
//! How many bins: Freedman–Diaconis (bin width `2 · IQR / n^⅓`) measured in symmetric
//! log space, so a skewed column (a few huge values, most small) gets a count that
//! suits the bulk of it, kept between 10 and 120 and never more than the pane has
//! cells for. When most values are equal the IQR is zero and the count is `√n`.
//!
//! Where the edges go: on a linear axis, every bin is one step of the ladder 1, 2, 2.5,
//! 5 × 10^k wide, so edges are round numbers (whole numbers for a whole-number column).
//! On a log axis the bins are equal in log space and each edge is rounded to two
//! significant digits. A bin holds `lo <= v < hi`; the last bin of a column of
//! fractions also holds its top edge. A whole-number column's last edge is one past
//! its largest value, so its bins are all half open.
//!
//! Zero apart: on a log axis a column of zeros and values above zero gets a bin for
//! zero alone at the left, and the log bins start at the smallest value above zero, so
//! the zeros never hide the small values in one first bin.

use super::data::Sample;
use super::scale::{self, Scale, Step};

pub const MIN_BINS: usize = 10;
pub const MAX_BINS: usize = 120;
/// How much `+` and `-` change the number of bins on a log axis.
const LOG_ZOOM: f64 = 1.4;

/// How the bins are asked for: the axis, the steps of `+` (positive) and `-` from the
/// automatic count, and the cells there are for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub log: bool,
    pub zoom: i32,
    pub room: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bins {
    /// One more than the bins.
    pub edges: Vec<f64>,
    pub counts: Vec<usize>,
    pub integer: bool,
    /// The last bin holds its top edge too.
    pub closed_last: bool,
    /// Values counted.
    pub total: usize,
    /// Rows without a value, left out of `total`: the shares then say they are of the
    /// rows with a value.
    pub empty: usize,
    pub scale: Scale,
    /// `+` cannot make the bins any narrower (whole numbers one wide, or no room).
    pub finest: bool,
    /// The first bin holds zero alone (a log axis over zeros and values above zero).
    pub zero: bool,
}

/// The value at quantile `q`, interpolated between the two nearest values.
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let at = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let (i, f) = (at.floor() as usize, at.fract());
    match sorted.get(i + 1) {
        Some(next) => sorted[i] + (next - sorted[i]) * f,
        None => sorted[i],
    }
}

/// The value at percentile `p` (0 to 100), by nearest rank: always a value of the data.
pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    crate::app::nearest_rank(sorted.len(), p / 100.0).map_or(f64::NAN, |i| sorted[i])
}

/// The automatic number of bins (see the module notes).
pub fn auto_count(sorted: &[f64], c: f64) -> usize {
    let n = sorted.len();
    if n < 2 {
        return 1;
    }
    let t = |v: f64| scale::symlog(v, c);
    let (lo, hi) = (t(sorted[0]), t(sorted[n - 1]));
    if hi <= lo {
        return 1;
    }
    // The transform is monotone, so the quartiles map across.
    let iqr = t(quantile(sorted, 0.75)) - t(quantile(sorted, 0.25));
    let k = if iqr > 0.0 {
        let width = 2.0 * iqr / (n as f64).cbrt();
        ((hi - lo) / width).ceil()
    } else {
        (n as f64).sqrt().ceil()
    };
    (k as usize).clamp(MIN_BINS, MAX_BINS)
}

/// The bins for `sample` (which must hold at least one number).
pub fn build(sample: &Sample, spec: Spec) -> Bins {
    Bins {
        empty: sample.empty,
        ..build_bins(sample, spec)
    }
}

fn build_bins(sample: &Sample, spec: Spec) -> Bins {
    let sorted = &sample.sorted;
    let integer = sample.integer;
    let c = scale::log_constant(sorted, integer);
    let scale = Scale { log: spec.log, c };
    let room = spec.room.max(1);
    let (lo, hi) = (sorted[0], sorted[sorted.len() - 1]);
    if lo == hi {
        let edges = if integer {
            vec![lo, lo + 1.0]
        } else {
            vec![lo, hi]
        };
        return finish(sorted, edges, integer, scale, true);
    }
    let auto = auto_count(sorted, c).min(room);
    if spec.log {
        // Zero apart: its own bin, and the log bins from the smallest value above it.
        let zero = lo == 0.0;
        let from = if zero {
            sorted[sorted.partition_point(|v| *v <= 0.0)]
        } else {
            lo
        };
        let room = if zero {
            room.saturating_sub(1).max(1)
        } else {
            room
        };
        let edges_of = |k: usize| {
            let mut edges = log_edges(from, hi, k, integer, scale);
            if zero {
                edges.insert(0, 0.0);
            }
            edges
        };
        let wanted = (auto as f64 * LOG_ZOOM.powi(spec.zoom)).round().max(1.0) as usize;
        let mut k = wanted.min(room);
        let mut edges = edges_of(k);
        while edges.len() - 1 > room + usize::from(zero) && k > 1 {
            k -= 1;
            edges = edges_of(k);
        }
        let finest = wanted >= room || edges_of(k + 1) == edges;
        let mut bins = finish(sorted, edges, integer, scale, finest);
        bins.zero = zero;
        return bins;
    }
    let mut step = Step::near((hi - lo) / auto as f64, integer);
    for _ in 0..spec.zoom.max(0) {
        if integer && !step.finer().is_whole() {
            break;
        }
        step = step.finer();
    }
    for _ in 0..(-spec.zoom).max(0) {
        step = step.coarser();
    }
    let mut edges = linear_edges(lo, hi, step, integer);
    while edges.len() - 1 > room {
        step = step.coarser();
        edges = linear_edges(lo, hi, step, integer);
    }
    let finer = step.finer();
    let finest =
        (integer && !finer.is_whole()) || linear_edges(lo, hi, finer, integer).len() - 1 > room;
    finish(sorted, edges, integer, scale, finest)
}

pub(super) fn linear_edges(lo: f64, hi: f64, step: Step, integer: bool) -> Vec<f64> {
    let first = step.floor_index(lo);
    let mut edges = vec![step.multiple(first)];
    let mut k = first;
    loop {
        k += 1;
        let e = step.multiple(k);
        edges.push(e);
        if (integer && e > hi) || (!integer && e >= hi) {
            return edges;
        }
    }
}

fn log_edges(lo: f64, hi: f64, k: usize, integer: bool, scale: Scale) -> Vec<f64> {
    let (t0, t1) = (scale.fwd(lo), scale.fwd(hi));
    let last = if integer {
        hi + 1.0
    } else {
        scale::round_sig(hi, 1)
    };
    let mut edges = vec![if integer {
        lo
    } else {
        scale::round_sig(lo, -1)
    }];
    for i in 1..k {
        let v = scale.inv(t0 + (t1 - t0) * i as f64 / k as f64);
        let e = if integer {
            v.round()
        } else {
            scale::round_sig(v, 0)
        };
        if e > edges[edges.len() - 1] && e < last {
            edges.push(e);
        }
    }
    edges.push(last);
    edges
}

fn finish(sorted: &[f64], edges: Vec<f64>, integer: bool, scale: Scale, finest: bool) -> Bins {
    let closed_last = !integer;
    let n = edges.len() - 1;
    let starts: Vec<usize> = edges[..n]
        .iter()
        .map(|e| sorted.partition_point(|v| v < e))
        .collect();
    let end = if closed_last {
        sorted.partition_point(|v| *v <= edges[n])
    } else {
        sorted.partition_point(|v| *v < edges[n])
    };
    let counts = (0..n)
        .map(|i| starts.get(i + 1).copied().unwrap_or(end) - starts[i])
        .collect();
    Bins {
        edges,
        counts,
        integer,
        closed_last,
        total: sorted.len(),
        empty: 0,
        scale,
        finest,
        zero: false,
    }
}

/// What the readout says about one bin.
#[derive(Debug, Clone, PartialEq)]
pub struct Readout {
    pub range: String,
    pub count: usize,
    pub share: String,
    /// Values at or above the bin's start.
    pub from: String,
    pub above: usize,
    pub above_share: String,
    /// What the shares are of: `rows`, or `rows with a value`.
    pub base: &'static str,
    /// Where the bin sits among the rows: the percentiles at its start and its end.
    pub ranks: (String, String),
    /// The share of all rows in the bin, while a filter is on, after their name:
    /// `all rows 12.1%`.
    pub all_share: Option<String>,
    /// The share of the sum the rows at or above the bin's start hold.
    pub held: Option<String>,
}

impl Readout {
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.fit(usize::MAX)
    }

    /// The readout in `room` cells at most: `at or above` is written `≥` first, then
    /// what is least needed goes, the share of the sum, then the percentiles, then the
    /// share of all rows, then what is at or above; the bin itself always stays.
    #[cfg(test)]
    pub fn fit(&self, room: usize) -> String {
        self.at_level(self.level_for(room))
    }

    /// How short the readout must be to fit `room` cells: 0 is whole, [`LEVELS`] - 1
    /// the bin alone. A chart reads every bin at the shortest level any of them needs,
    /// so the wording does not change from one bin to the next.
    pub fn level_for(&self, room: usize) -> usize {
        (0..LEVELS)
            .find(|l| self.at_level(*l).chars().count() <= room)
            .unwrap_or(LEVELS - 1)
    }

    /// The readout at `level` (see [`Readout::level_for`]).
    pub fn at_level(&self, level: usize) -> String {
        let bin = format!(
            "{}   {} {} · {} of {}",
            self.range,
            scale::count(self.count),
            if self.count == 1 { "row" } else { "rows" },
            self.share,
            self.base,
        );
        let all = self
            .all_share
            .as_ref()
            .map(|s| format!(" · {s}"))
            .unwrap_or_default();
        let ranks = if self.ranks.0 == self.ranks.1 {
            format!(" · at {}", self.ranks.0)
        } else {
            format!(" · from {} to {}", self.ranks.0, self.ranks.1)
        };
        let above = format!(
            "   at or above {}: {} · {}",
            self.from,
            scale::count(self.above),
            self.above_share
        );
        let short = format!(
            "   ≥ {}: {} · {}",
            self.from,
            scale::count(self.above),
            self.above_share
        );
        let held = self
            .held
            .as_ref()
            .map(|h| format!(" · hold {h} of the sum"))
            .unwrap_or_default();
        let none = String::new();
        let parts = match level {
            0 => [&all, &ranks, &above, &held],
            1 => [&all, &ranks, &short, &held],
            2 => [&all, &ranks, &short, &none],
            3 => [&all, &none, &short, &none],
            4 => [&none, &none, &short, &none],
            _ => return bin,
        };
        format!("{bin}{}{}{}{}", parts[0], parts[1], parts[2], parts[3])
    }
}

/// The levels of [`Readout::at_level`], the bin alone the last.
pub const LEVELS: usize = 6;

impl Bins {
    pub fn len(&self) -> usize {
        self.counts.len()
    }

    fn is_last(&self, i: usize) -> bool {
        i + 1 == self.len()
    }

    /// The bin `v` falls in, kept inside the bins.
    pub fn bin_of(&self, v: f64) -> usize {
        let i = self.edges.partition_point(|e| *e <= v);
        i.saturating_sub(1).min(self.len() - 1)
    }

    /// The bin as it reads: `7` or `7 to 9` for whole numbers, `[1.5, 2)` otherwise.
    pub fn range_label(&self, i: usize) -> String {
        let (lo, hi) = (self.edges[i], self.edges[i + 1]);
        let g = scale::exact_grouped;
        if self.zero && i == 0 {
            return "0".to_string();
        }
        if self.integer {
            let top = hi - 1.0;
            return if top <= lo {
                g(lo)
            } else {
                format!("{} to {}", g(lo), g(top))
            };
        }
        if lo == hi {
            return g(lo);
        }
        let close = if self.closed_last && self.is_last(i) {
            ']'
        } else {
            ')'
        };
        format!("[{}, {}{}", g(lo), g(hi), close)
    }

    pub fn readout(&self, i: usize) -> Readout {
        let count = self.counts[i];
        let above: usize = self.counts[i..].iter().sum();
        let below = self.total - above;
        Readout {
            range: self.range_label(i),
            count,
            share: scale::share(count, self.total),
            from: scale::exact_grouped(self.edges[i]),
            above,
            above_share: scale::share(above, self.total),
            base: scale::rows_base(self.empty),
            ranks: (
                super::ladder::rank_label(below, self.total),
                super::ladder::rank_label(below + count, self.total),
            ),
            all_share: None,
            held: None,
        }
    }

    /// The rows of bin `i` and of every bin below it.
    pub fn up_to(&self, i: usize) -> usize {
        self.counts[..=i].iter().sum()
    }

    /// What the rows up to bin `i` are, as true as the bins are: `at or below 49` for
    /// whole numbers, `below 50` for a half-open bin, `at or below 50` for a closed one.
    pub fn below_text(&self, i: usize) -> String {
        let (lo, hi) = (self.edges[i], self.edges[i + 1]);
        let g = scale::exact_grouped;
        if self.zero && i == 0 {
            return "at or below 0".to_string();
        }
        if self.integer {
            return format!("at or below {}", g((hi - 1.0).max(lo)));
        }
        if lo == hi || (self.closed_last && self.is_last(i)) {
            return format!("at or below {}", g(hi));
        }
        format!("below {}", g(hi))
    }

    /// The running total's bottom line: `92.0% of rows (11,408) are at or below 50`,
    /// or `of the rows with a value` when some rows have none.
    pub fn running(&self, i: usize) -> String {
        let n = self.up_to(i);
        format!(
            "{} of {} ({}) are {}",
            scale::share(n, self.total),
            match self.empty {
                0 => "rows",
                _ => "the rows with a value",
            },
            scale::count(n),
            self.below_text(i)
        )
    }

    /// Whether bin `i` holds `v`, as its filters keep it.
    pub fn holds(&self, i: usize, v: f64) -> bool {
        let (lo, hi) = (self.edges[i], self.edges[i + 1]);
        if lo == hi || (self.zero && i == 0) {
            return v == lo;
        }
        v >= lo && (v < hi || (self.closed_last && self.is_last(i) && v <= hi))
    }

    /// The filters that leave exactly the rows of bin `i`: one per bound, as the filter
    /// prompt takes one operator per filter.
    pub fn bin_filters(&self, i: usize) -> Vec<String> {
        let (lo, hi) = (self.edges[i], self.edges[i + 1]);
        if lo == hi || (self.zero && i == 0) {
            return vec![format!("= {}", scale::exact(lo))];
        }
        vec![self.above_filter(i), self.below_filter(i)]
    }

    /// The rows at or above the start of bin `i`.
    pub fn above_filter(&self, i: usize) -> String {
        format!(">= {}", scale::exact(self.edges[i]))
    }

    /// The rows below the end of bin `i`, the bin included.
    pub fn below_filter(&self, i: usize) -> String {
        if self.zero && i == 0 {
            return "<= 0".to_string();
        }
        let op = if self.closed_last && self.is_last(i) {
            "<="
        } else {
            "<"
        };
        format!("{} {}", op, scale::exact(self.edges[i + 1]))
    }

    /// Where `v` lies along the bins, in bins from the left edge of the first: the bin
    /// it falls in plus how far into that bin. Marks and bars use the same measure.
    pub fn position(&self, v: f64) -> f64 {
        let i = self.bin_of(v);
        let (lo, hi) = (self.edges[i], self.edges[i + 1]);
        // A value between 0 and the first bin above zero (a mean) is at the zero bar's
        // right edge, inside it; 0 itself at its middle.
        if self.zero && i == 0 && v > 0.0 {
            return 1.0 - 1e-9;
        }
        if hi <= lo || (self.zero && i == 0) {
            return i as f64 + 0.5;
        }
        let f = if self.integer {
            (v - lo + 0.5) / (hi - lo)
        } else {
            let (a, b) = (self.scale.fwd(lo), self.scale.fwd(hi));
            (self.scale.fwd(v) - a) / (b - a)
        };
        i as f64 + f.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_of(values: &[f64], integer: bool) -> Sample {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        Sample {
            rows: sorted.len(),
            empty: 0,
            zeros: sorted.iter().filter(|v| **v == 0.0).count(),
            sorted,
            integer,
        }
    }

    fn spec(log: bool) -> Spec {
        Spec {
            log,
            zoom: 0,
            room: 100,
        }
    }

    /// Every value is in exactly one bin, and the bin found by `bin_of` holds it.
    fn check_counts(s: &Sample, b: &Bins) {
        assert_eq!(b.counts.iter().sum::<usize>(), s.sorted.len(), "{b:?}");
        assert!(b.edges.windows(2).all(|w| w[0] < w[1]) || b.edges.len() == 2);
        assert!(b.edges[0] <= s.sorted[0]);
        let last = b.edges[b.len()];
        assert!(last >= s.sorted[s.sorted.len() - 1]);
        for v in &s.sorted {
            let i = b.bin_of(*v);
            assert!(b.edges[i] <= *v, "{v} below bin {i}");
            assert!(*v < b.edges[i + 1] || (b.closed_last && i + 1 == b.len()));
        }
    }

    /// Lognormal-like: many small values and a long tail of large ones.
    fn skewed() -> Vec<f64> {
        (0..1000)
            .map(|i| {
                let u = (i as f64 + 0.5) / 1000.0;
                (u * 14.0).exp() * 0.37
            })
            .collect()
    }

    #[test]
    fn skewed_data_gets_a_moderate_count_in_log_space() {
        let s = sample_of(&skewed(), false);
        let c = scale::log_constant(&s.sorted, false);
        let k = auto_count(&s.sorted, c);
        assert!((MIN_BINS..=MAX_BINS).contains(&k), "{k}");
        // Plain Freedman–Diaconis on the raw values would ask for far more.
        let iqr = quantile(&s.sorted, 0.75) - quantile(&s.sorted, 0.25);
        let raw = (s.sorted[999] - s.sorted[0]) / (2.0 * iqr / 1000f64.cbrt());
        assert!(raw > 120.0 && k < 60, "raw {raw}, log space {k}");
        for log in [false, true] {
            let b = build(&s, spec(log));
            check_counts(&s, &b);
            assert!(b.len() <= 100);
        }
        // On a log axis the bulk is spread over many bins, not piled into the first.
        let b = build(&s, spec(true));
        assert!(
            b.counts.iter().max().unwrap() * 4 < s.sorted.len(),
            "{:?}",
            b.counts
        );
    }

    #[test]
    fn the_running_total_reads_what_the_bins_hold() {
        // Whole numbers in bins 0 to 9, 10 to 49, 50 to 99: 6, 3 and 1 rows.
        let whole = Bins {
            edges: vec![0.0, 10.0, 50.0, 100.0],
            counts: vec![6, 3, 1],
            integer: true,
            closed_last: false,
            total: 10,
            empty: 0,
            scale: Scale::linear(),
            finest: false,
            zero: false,
        };
        assert_eq!(whole.running(0), "60.0% of rows (6) are at or below 9");
        assert_eq!(whole.running(1), "90.0% of rows (9) are at or below 49");
        assert_eq!(whole.running(2), "100% of rows (10) are at or below 99");
        // Fractions: half-open bins read "below", the closed last one "at or below".
        let fractions = Bins {
            integer: false,
            closed_last: true,
            ..whole
        };
        assert_eq!(fractions.running(1), "90.0% of rows (9) are below 50");
        assert_eq!(
            fractions.running(2),
            "100% of rows (10) are at or below 100"
        );
        // Two more rows without a value: the shares stay of the ten with one, and say so.
        let with_empty = Bins {
            empty: 2,
            ..fractions.clone()
        };
        assert_eq!(
            with_empty.running(1),
            "90.0% of the rows with a value (9) are below 50"
        );
        assert!(with_empty
            .readout(0)
            .text()
            .contains("6 rows · 60.0% of rows with a value"));
        assert!(fractions
            .readout(0)
            .text()
            .contains("6 rows · 60.0% of rows · from p0 to p60   "));
    }

    #[test]
    fn linear_edges_are_round_numbers() {
        let s = sample_of(&[0.3, 1.7, 2.2, 4.9, 7.25, 9.99], false);
        let b = build(&s, spec(false));
        check_counts(&s, &b);
        for e in &b.edges {
            assert!(scale::exact(*e).len() <= 4, "edge {e}");
        }
    }

    #[test]
    fn whole_numbers_get_whole_edges() {
        let values: Vec<f64> = (0..500).map(|i| ((i * 37) % 23) as f64).collect();
        let s = sample_of(&values, true);
        for log in [false, true] {
            let b = build(&s, spec(log));
            check_counts(&s, &b);
            assert!(b.edges.iter().all(|e| e.fract() == 0.0), "{:?}", b.edges);
            assert!(!b.closed_last);
            assert!(b.edges[b.len()] > 22.0, "past the largest value");
        }
        // 23 values, one per bin: no bin is narrower than one.
        let b = build(
            &s,
            Spec {
                zoom: 10,
                ..spec(false)
            },
        );
        assert_eq!(b.len(), 23);
        assert!(b.finest);
        assert_eq!(b.range_label(4), "4");
    }

    #[test]
    fn mostly_equal_values_use_the_square_root() {
        let mut values = vec![0.0; 900];
        values.extend((1..=100).map(|i| i as f64));
        let s = sample_of(&values, true);
        assert_eq!(auto_count(&s.sorted, 1.0), 32, "√1000 rounded up");
        let b = build(&s, spec(false));
        check_counts(&s, &b);
        let below = (1..=100).filter(|v| (*v as f64) < b.edges[1]).count();
        assert_eq!(b.counts[0], 900 + below, "the zeros and the small ones");
    }

    #[test]
    fn all_equal_values_make_one_bin() {
        let s = sample_of(&[5.0, 5.0, 5.0], false);
        let b = build(&s, spec(false));
        assert_eq!(b.counts, vec![3]);
        assert_eq!(b.range_label(0), "5");
        assert_eq!(b.bin_filters(0), vec!["= 5"]);
        let s = sample_of(&[7.0; 4], true);
        let b = build(&s, spec(true));
        assert_eq!(
            (b.counts.clone(), b.range_label(0)),
            (vec![4], "7".to_string())
        );
    }

    #[test]
    fn zoom_makes_more_or_fewer_bins_and_room_caps_them() {
        let s = sample_of(&skewed(), false);
        for log in [false, true] {
            let base = build(&s, spec(log)).len();
            let more = build(
                &s,
                Spec {
                    zoom: 1,
                    ..spec(log)
                },
            )
            .len();
            let fewer = build(
                &s,
                Spec {
                    zoom: -1,
                    ..spec(log)
                },
            )
            .len();
            assert!(more > base && fewer < base, "{log}: {fewer} {base} {more}");
            let tight = build(
                &s,
                Spec {
                    room: 7,
                    zoom: 5,
                    log,
                },
            );
            assert!(tight.len() <= 7 && tight.finest);
        }
    }

    #[test]
    fn readout_counts_the_bin_and_what_is_above_it() {
        let s = sample_of(&[1.0, 2.0, 2.0, 3.0, 9.0], true);
        let b = build(&s, spec(false));
        let i = b.bin_of(2.0);
        let r = b.readout(i);
        assert_eq!(r.range, "2");
        assert_eq!((r.count, r.share.as_str()), (2, "40.0%"));
        assert_eq!((r.above, r.above_share.as_str()), (4, "80.0%"));
        // One row of five is below 2, three are up to the bin's end: p20 to p60.
        assert_eq!(
            r.text(),
            "2   2 rows · 40.0% of rows · from p20 to p60   at or above 2: 4 · 80.0%"
        );
        // With all rows and the share of the sum, in less room: `≥` first, then the
        // share of the sum goes, then the percentiles, then all rows.
        let r = Readout {
            all_share: Some("all rows 10.0%".into()),
            held: Some("97.0%".into()),
            ..r
        };
        let full = "2   2 rows · 40.0% of rows · all rows 10.0% · from p20 to p60   \
                    at or above 2: 4 · 80.0% · hold 97.0% of the sum";
        assert_eq!(r.fit(200), full);
        assert_eq!(
            r.fit(80),
            "2   2 rows · 40.0% of rows · all rows 10.0% · from p20 to p60   ≥ 2: 4 · 80.0%"
        );
        assert_eq!(
            r.fit(60),
            "2   2 rows · 40.0% of rows · all rows 10.0%   ≥ 2: 4 · 80.0%"
        );
        assert_eq!(r.fit(10), "2   2 rows · 40.0% of rows");
        let f = build(&sample_of(&[0.5, 1.2, 2.6, 3.9], false), spec(false));
        let last = f.len() - 1;
        assert!(f.range_label(last).ends_with(']'));
        assert!(f.range_label(0).starts_with('[') && f.range_label(0).ends_with(')'));
    }

    #[test]
    fn filters_name_both_ends_of_a_bin() {
        let s = sample_of(&[0.5, 1.2, 2.6, 3.9], false);
        let b = build(&s, spec(false));
        let last = b.len() - 1;
        let f = b.bin_filters(0);
        assert!(f[0].starts_with(">= ") && f[1].starts_with("< "), "{f:?}");
        assert!(b.bin_filters(last)[1].starts_with("<= "));
        assert!(b.below_filter(last).starts_with("<= "));
        assert!(b.above_filter(last).starts_with(">= "));
    }

    #[test]
    fn on_a_log_axis_zero_is_a_bin_of_its_own() {
        // 40 zeros, then 0.3 to 300: zero alone at the left, the log bins from 0.3.
        let mut values = vec![0.0; 40];
        values.extend((1..=60).map(|i| 0.3 * 1.12f64.powi(i)));
        let s = sample_of(&values, false);
        let b = build(&s, spec(true));
        check_counts(&s, &b);
        assert!(b.zero);
        assert_eq!(b.counts[0], 40);
        assert_eq!(b.range_label(0), "0");
        assert_eq!(b.bin_filters(0), vec!["= 0"]);
        assert_eq!(b.below_filter(0), "<= 0");
        assert_eq!(b.below_text(0), "at or below 0");
        assert!(b.edges[1] > 0.0 && b.edges[1] <= s.sorted[40]);
        assert!(b.holds(0, 0.0) && !b.holds(0, 0.1));
        // 0 sits in the middle of its bar; a value between 0 and the first bin above
        // zero (a mean, a cutoff) at the bar's right edge, not on top of 0.
        assert_eq!(b.position(0.0), 0.5);
        let edge = b.position(b.edges[1] / 2.0);
        assert!(edge > 0.99 && edge < 1.0, "{edge}");
        assert!(b.position(b.edges[1]) >= 1.0);
        // Whole numbers too; and never on a linear axis or with a value below zero.
        let mut whole = vec![0.0; 10];
        whole.extend((3..200).map(f64::from));
        let w = build(&sample_of(&whole, true), spec(true));
        assert!(w.zero && w.counts[0] == 10 && w.range_label(0) == "0");
        assert!(!build(&s, spec(false)).zero);
        values.push(-5.0);
        assert!(!build(&sample_of(&values, false), spec(true)).zero);
    }

    #[test]
    fn percentiles_are_values_of_the_data() {
        let v: Vec<f64> = (1..=100).map(|i| i as f64).collect();
        assert_eq!(percentile(&v, 50.0), 50.0);
        assert_eq!(percentile(&v, 90.0), 90.0);
        assert_eq!(percentile(&v, 99.0), 99.0);
        assert_eq!(percentile(&[4.0], 99.0), 4.0);
        assert_eq!(quantile(&[0.0, 10.0], 0.25), 2.5);
    }

    #[test]
    fn positions_run_along_the_bins() {
        let s = sample_of(&[0.0, 10.0, 20.0, 30.0, 40.0], false);
        let b = build(&s, spec(false));
        assert_eq!(b.position(0.0), 0.0);
        let end = b.position(40.0);
        assert!((end - b.len() as f64).abs() < 1e-9 || end <= b.len() as f64);
        assert!(b.position(10.0) < b.position(20.0));
    }
}
