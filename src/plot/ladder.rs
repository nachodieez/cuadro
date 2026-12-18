//! The percentile ladder of a number column: which percentiles its rows can support,
//! and where a value sits among the rows. The info box, the column list, the
//! histogram's strip, its table of percentiles and its cutoffs all read percentiles
//! here, by nearest rank ([`crate::app::nearest_rank`]): a percentile is always a
//! value of the column, and the same value wherever it is shown.
//!
//! The ten-rows rule: a percentile at a tail is shown only when at least ten rows lie
//! beyond it, so p1 and p99 from 1,000 rows and p0.1 and p99.9 from 10,000. Below that
//! it is the smallest or the largest value under another name, and the lists of the
//! smallest and largest values say it better. p10 and p90 are shown from ten rows, the
//! quartiles and the median always.

use super::scale;

/// The rungs of the ladder, from the smallest value to the largest.
pub const RUNGS: [(&str, f64); 13] = [
    ("min", 0.0),
    ("p0.1", 0.001),
    ("p1", 0.01),
    ("p5", 0.05),
    ("p10", 0.1),
    ("p25", 0.25),
    ("p50", 0.5),
    ("p75", 0.75),
    ("p90", 0.9),
    ("p95", 0.95),
    ("p99", 0.99),
    ("p99.9", 0.999),
    ("max", 1.0),
];

/// Rows that must lie beyond a percentile of a tail for it to be shown.
pub const LEAST_BEYOND: f64 = 10.0;

/// Whether the percentile `q` (0 to 1) of `n` values is shown (see the module notes).
pub fn supported(n: usize, q: f64) -> bool {
    if n == 0 {
        return false;
    }
    if q <= 0.0 || q >= 1.0 || (0.25..=0.75).contains(&q) {
        return true;
    }
    if (q - 0.1).abs() < 1e-12 || (q - 0.9).abs() < 1e-12 {
        return n >= 10;
    }
    n as f64 * q.min(1.0 - q) >= LEAST_BEYOND - 1e-9
}

/// The value at quantile `q` of `sorted` (ascending), by nearest rank.
pub fn value(sorted: &[f64], q: f64) -> Option<f64> {
    crate::app::nearest_rank(sorted.len(), q).map(|i| sorted[i])
}

/// A value of the column as every screen of a measure writes it (the info box, the
/// column list, the chart's status line, its tables): thousands grouped, a whole number
/// without `.0`.
pub fn spell(v: f64) -> String {
    scale::exact_grouped(v)
}

/// A value as the table writes it, without the `.0` of a whole number: `100.0` is
/// `100`, as [`spell`] writes it. Read from the text, so a large integer keeps every
/// digit.
pub fn plain(text: &str) -> &str {
    match text.strip_suffix(".0").unwrap_or(text) {
        // As the chart writes it: 0, never -0.
        "-0" => "0",
        t => t,
    }
}

/// The mean of `values` as every screen of a measure writes it: the decimals the
/// values have (none for whole numbers, at most four), or more for three significant
/// digits, two at most (`61.4` of whole numbers, `0.57`), thousands grouped: `48,213`,
/// `46.05`.
pub fn mean_text(mean: f64, values: &[f64]) -> String {
    if !mean.is_finite() {
        return scale::exact(mean);
    }
    let whole_at = |d: i32| {
        let k = 10f64.powi(d);
        values.iter().all(|v| {
            let x = v * k;
            (x - x.round()).abs() <= 1e-6 * x.abs().max(1.0)
        })
    };
    let own = (0..=4).find(|d| whole_at(*d)).unwrap_or(0);
    let significant = if mean == 0.0 {
        0
    } else {
        (2 - mean.abs().log10().floor() as i32).clamp(0, 2)
    };
    let text = format!("{mean:.*}", own.max(significant) as usize);
    let text = match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => &text,
    };
    crate::app::group_digits(text)
}

/// The running sums of `sorted` (ascending): `sums[i]` is the sum of the first `i`
/// values. `None` when a value is below zero or the sum is not above zero: a share of
/// the sum would not read as one.
pub fn sums(sorted: &[f64]) -> Option<Vec<f64>> {
    if sorted.first().is_some_and(|v| *v < 0.0) {
        return None;
    }
    let mut out = Vec::with_capacity(sorted.len() + 1);
    let mut sum = 0.0;
    out.push(0.0);
    for v in sorted {
        sum += v;
        out.push(sum);
    }
    (sum > 0.0).then_some(out)
}

/// Where a value sits among the rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// Rows with a value.
    pub n: usize,
    /// Rows below the value.
    pub below: usize,
    /// Rows at or above it.
    pub above: usize,
    /// The share of the sum the rows at or above it hold, from 0 to 1.
    pub held: Option<f64>,
}

/// Where `v` sits among `sorted` (ascending), with the running sums of [`sums`].
pub fn read(sorted: &[f64], sums: Option<&[f64]>, v: f64) -> Reading {
    let below = sorted.partition_point(|x| *x < v);
    let n = sorted.len();
    let held = sums.map(|s| {
        let total = s[n];
        (total - s[below]) / total
    });
    Reading {
        n,
        below,
        above: n - below,
        held,
    }
}

impl Reading {
    /// The share of rows at or above, as the charts write a share.
    pub fn share(&self) -> String {
        scale::share(self.above, self.n)
    }

    /// The share of the sum the rows at or above hold, or nothing without one.
    pub fn held_text(&self) -> Option<String> {
        self.held.map(|h| {
            let t = h * 100.0;
            match t {
                _ if h <= 0.0 => "0%".to_string(),
                _ if h >= 1.0 => "100%".to_string(),
                t if t < 0.1 => "<0.1%".to_string(),
                t if t > 99.9 => ">99.9%".to_string(),
                t => format!("{t:.1}%"),
            }
        })
    }

    /// The percentile the value sits at: the share of rows below it (`p98.4`).
    pub fn rank(&self) -> String {
        rank_label(self.below, self.n)
    }
}

/// The share of `n` rows that `below` is, as a percentile: whole in the middle
/// (`p86`), with a decimal in the tails (`p98.4`, `p3.5`). Never `p0` when some rows
/// are below, nor `p100` when some are not.
pub fn rank_label(below: usize, n: usize) -> String {
    if n == 0 || below == 0 {
        return "p0".to_string();
    }
    if below >= n {
        return "p100".to_string();
    }
    let p = below as f64 * 100.0 / n as f64;
    let text = if (10.0..=90.0).contains(&p) {
        format!("{:.0}", p.round().clamp(1.0, 99.0))
    } else {
        // Down in the top tail and up in the bottom one, so the ends stay apart.
        let tenths = if p > 50.0 {
            (p * 10.0).floor().min(999.0)
        } else {
            (p * 10.0).ceil().max(1.0)
        };
        let t = format!("{:.1}", tenths / 10.0);
        t.trim_end_matches(".0").to_string()
    };
    format!("p{text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tails_need_ten_rows_beyond_them() {
        // p1 and p99 from 1,000 rows, p0.1 and p99.9 from 10,000, p5 and p95 from 200.
        assert!(!supported(999, 0.01) && supported(1_000, 0.01));
        assert!(!supported(999, 0.99) && supported(1_000, 0.99));
        assert!(!supported(9_999, 0.001) && supported(10_000, 0.001));
        assert!(!supported(9_999, 0.999) && supported(10_000, 0.999));
        assert!(!supported(199, 0.05) && supported(200, 0.95));
        // p10 and p90 from ten rows; the quartiles, the median and the ends always.
        assert!(!supported(9, 0.1) && supported(10, 0.1) && supported(10, 0.9));
        for q in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert!(supported(1, q), "{q}");
        }
        assert!(!supported(0, 0.5));
    }

    #[test]
    fn values_are_by_nearest_rank_even_where_floats_round_up() {
        // 12,000 values 1 to 12,000: p99.9 is the 11,988th (0.999 × 12,000 exactly),
        // though 0.999 × 12,000 is 11,988.000000000002 as a float.
        let v: Vec<f64> = (1..=12_000).map(f64::from).collect();
        assert_eq!(value(&v, 0.999), Some(11_988.0));
        assert_eq!(value(&v, 0.001), Some(12.0));
        assert_eq!(value(&v, 0.01), Some(120.0));
        assert_eq!(value(&v, 0.0), Some(1.0));
        assert_eq!(value(&v, 1.0), Some(12_000.0));
        assert_eq!(value(&[], 0.5), None);
    }

    #[test]
    fn a_reading_counts_the_rows_at_or_above_and_their_share_of_the_sum() {
        // 0, 0, 1, 2, 3, 4, 10: sum 20.
        let v = [0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 10.0];
        let s = sums(&v);
        let r = read(&v, s.as_deref(), 3.0);
        assert_eq!((r.below, r.above, r.n), (4, 3, 7));
        // 3 + 4 + 10 = 17 of 20.
        assert_eq!(r.held_text().as_deref(), Some("85.0%"));
        assert_eq!(r.share(), "42.9%");
        assert_eq!(r.rank(), "p57");
        // Below zero, or nothing to sum: no share of the sum.
        assert!(sums(&[-1.0, 2.0]).is_none());
        assert!(sums(&[0.0, 0.0]).is_none());
        assert_eq!(read(&[-1.0, 2.0], None, 0.0).held_text(), None);
    }

    #[test]
    fn a_value_is_spelled_one_way_whole_numbers_without_a_decimal() {
        assert_eq!(spell(100.0), "100");
        assert_eq!(spell(0.0), "0");
        assert_eq!(spell(116.08), "116.08");
        assert_eq!(spell(48_213.0), "48,213");
        assert_eq!(spell(-2_500.5), "-2,500.5");
        // From the table's text: the `.0` goes, every digit of an integer stays.
        assert_eq!(plain("100.0"), "100");
        assert_eq!(plain("116.08"), "116.08");
        assert_eq!(plain("9007199254740993"), "9007199254740993");
        assert_eq!(plain("-0.0"), "0");
    }

    #[test]
    fn the_mean_has_the_decimals_the_column_needs() {
        // Whole numbers: none from 100 up, else three significant digits.
        let whole = [480.0, 476.0, 41.0];
        assert_eq!(mean_text(48_213.4, &whole), "48,213");
        assert_eq!(mean_text(488.4, &whole), "488");
        assert_eq!(mean_text(61.44, &whole), "61.4");
        assert_eq!(mean_text(5.104, &whole), "5.1");
        assert_eq!(mean_text(0.5714, &whole), "0.57");
        // For the significant digits, two decimals at most.
        assert_eq!(mean_text(0.0938, &[6.1, -19.5]), "0.09");
        // Amounts in cents keep both decimals, however large the mean.
        let cents = [12.5, 0.07, 3.0];
        assert_eq!(mean_text(1_234.567, &cents), "1,234.57");
        assert_eq!(mean_text(46.05, &cents), "46.05");
        // Trailing zeros go, as in the values.
        assert_eq!(mean_text(46.1, &cents), "46.1");
        assert_eq!(mean_text(0.0, &whole), "0");
        assert_eq!(mean_text(f64::NAN, &whole), "NaN");
    }

    #[test]
    fn ranks_are_whole_in_the_middle_and_have_a_decimal_in_the_tails() {
        assert_eq!(rank_label(862, 1_000), "p86");
        assert_eq!(rank_label(984, 1_000), "p98.4");
        assert_eq!(rank_label(35, 1_000), "p3.5");
        assert_eq!(rank_label(0, 1_000), "p0");
        assert_eq!(rank_label(1_000, 1_000), "p100");
        // One row of 100,000 below is not nothing; one above is not everything.
        assert_eq!(rank_label(1, 100_000), "p0.1");
        assert_eq!(rank_label(99_999, 100_000), "p99.9");
        assert_eq!(rank_label(500, 1_000), "p50");
        assert_eq!(rank_label(950, 1_000), "p95");
    }
}
