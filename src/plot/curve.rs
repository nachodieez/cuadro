//! The share curve of a number column: the rows sorted from the largest value down,
//! along the bottom the share of rows, up the side the share of the sum. It answers
//! "how much of the total do the top rows hold".
//!
//! The cursor is a value, the cut: the sentence counts the rows that are really at or
//! above it, ties included, and gives their real share of the sum. A share of rows
//! asked for (a column of the chart, a digit key) becomes the value of the last row
//! inside that share, so a cut never splits rows of the same value.

use super::bars::share_of;
use super::scale;

/// The shares of rows the digit keys `1` to `9` jump to.
pub const LADDER: [f64; 9] = [0.001, 0.005, 0.01, 0.02, 0.05, 0.10, 0.20, 0.25, 0.50];

/// The numbers of a column from the largest down, with their running sums.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// The values, largest first.
    pub desc: Vec<f64>,
    /// `sums[k]` is the sum of the first `k` values; `sums[n]` the whole sum.
    sums: Vec<f64>,
    /// Rows without a value, left out: the shares of rows say they are of the others.
    pub empty: usize,
}

/// The curve of `sorted` (ascending, as a histogram's sample holds them). Says why not
/// when a value is below zero or the sum is not above zero: a share of the sum would
/// not read as one.
pub fn curve(sorted: &[f64]) -> Result<Curve, String> {
    let below = sorted.iter().filter(|v| **v < 0.0).count();
    if below > 0 {
        return Err(format!(
            "The share curve needs no value below zero: {} {} below zero",
            scale::count(below),
            if below == 1 { "is" } else { "are" }
        ));
    }
    let desc: Vec<f64> = sorted.iter().rev().copied().collect();
    let mut sums = Vec::with_capacity(desc.len() + 1);
    let mut sum = 0.0;
    sums.push(0.0);
    for v in &desc {
        sum += v;
        sums.push(sum);
    }
    if sum <= 0.0 {
        return Err("The share curve needs a sum above zero: every value is zero".to_string());
    }
    Ok(Curve {
        desc,
        sums,
        empty: 0,
    })
}

impl Curve {
    pub fn len(&self) -> usize {
        self.desc.len()
    }

    pub fn total(&self) -> f64 {
        self.sums[self.len()]
    }

    /// The rows at or above `v`.
    pub fn at_or_above(&self, v: f64) -> usize {
        self.desc.partition_point(|x| *x >= v)
    }

    /// The sum of the rows at or above `v`.
    pub fn sum_at_or_above(&self, v: f64) -> f64 {
        self.sums[self.at_or_above(v)]
    }

    /// The share of the sum the top `k` rows hold, from 0 to 1.
    pub fn sum_share(&self, k: usize) -> f64 {
        self.sums[k.min(self.len())] / self.total()
    }

    /// The cut for a share of rows: the value of the last row inside it (at least one).
    pub fn cut(&self, share: f64) -> f64 {
        // A hair under, so 30% of 10 rows is 3 rows however the product rounds.
        let k = (share * self.len() as f64 - 1e-9).ceil() as usize;
        self.desc[k.clamp(1, self.len()) - 1]
    }

    /// The rows up to the end of column `c` of `w`.
    pub fn rows_to(&self, c: usize, w: usize) -> usize {
        ((c + 1) * self.len()).div_ceil(w.max(1)).max(1)
    }

    /// The column of `w` that the top `k` rows end in.
    pub fn column_of(&self, k: usize, w: usize) -> usize {
        (k * w.max(1)).div_ceil(self.len()).clamp(1, w.max(1)) - 1
    }

    /// The cut one column to the left (`-1`) or right (`+1`) of the cut `v` on a curve
    /// `w` columns wide: the next column whose last row has another value. `None` at
    /// the end.
    pub fn step(&self, v: f64, w: usize, dir: isize) -> Option<f64> {
        let mut c = self.column_of(self.at_or_above(v), w) as isize;
        loop {
            c += dir;
            if c < 0 || c >= w as isize {
                return None;
            }
            let next = self.desc[self.rows_to(c as usize, w) - 1];
            if (dir < 0 && next > v) || (dir > 0 && next < v) {
                return Some(next);
            }
        }
    }

    /// The bottom line: "the top 1.0% of rows (124) hold 5.7% of the sum · they are
    /// ≥ 340", every number about the rows really at or above `v`.
    pub fn sentence(&self, v: f64) -> String {
        let k = self.at_or_above(v);
        format!(
            "the top {} of {} ({}) hold {} of the sum · they are ≥ {}",
            scale::share(k, self.len()),
            scale::rows_base(self.empty),
            scale::count(k),
            share_of(self.sums[k], self.total()),
            scale::exact_grouped(v)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten rows: 100, 50, 20, 10, 10, 5, 5, 0, 0, 0 (sum 200).
    fn ten() -> Curve {
        let mut v = vec![100.0, 50.0, 20.0, 10.0, 10.0, 5.0, 5.0, 0.0, 0.0, 0.0];
        v.sort_by(f64::total_cmp);
        curve(&v).unwrap()
    }

    #[test]
    fn the_sentence_counts_the_rows_really_at_or_above_the_cut() {
        let c = ten();
        assert_eq!(c.total(), 200.0);
        // The top row: 100 of 200.
        assert_eq!(
            c.sentence(100.0),
            "the top 10.0% of rows (1) hold 50.0% of the sum · they are ≥ 100"
        );
        // 40% of rows asked for ends on a 10, and the other 10 is at or above it too:
        // 5 rows, 100 + 50 + 20 + 10 + 10 = 190 of 200.
        assert_eq!(c.cut(0.30), 20.0, "3 rows: 100, 50, 20");
        let cut = c.cut(0.40);
        assert_eq!(cut, 10.0);
        assert_eq!(
            c.sentence(cut),
            "the top 50.0% of rows (5) hold 95.0% of the sum · they are ≥ 10"
        );
        // A cut between values: the rows at or above 15 are 100, 50, 20.
        assert_eq!(
            c.sentence(15.0),
            "the top 30.0% of rows (3) hold 85.0% of the sum · they are ≥ 15"
        );
        // Zero: every row.
        assert_eq!(
            c.sentence(0.0),
            "the top 100% of rows (10) hold 100% of the sum · they are ≥ 0"
        );
        // With rows that have no value, the shares are of the ten that have one.
        let c = Curve { empty: 3, ..c };
        assert_eq!(
            c.sentence(100.0),
            "the top 10.0% of rows with a value (1) hold 50.0% of the sum · they are ≥ 100"
        );
    }

    #[test]
    fn the_ladder_asks_for_at_least_one_row() {
        let c = ten();
        // 0.1% of 10 rows is less than one: the top row.
        assert_eq!(c.cut(LADDER[0]), 100.0);
        assert_eq!(c.cut(0.25), 20.0, "3 rows: 100, 50, 20");
        assert_eq!(c.cut(0.50), 10.0);
    }

    #[test]
    fn columns_step_over_ties() {
        let c = ten();
        // Five columns of two rows each, whose last rows are 50, 10, 5, 0, 0.
        let w = 5;
        assert_eq!(c.rows_to(0, w), 2);
        assert_eq!(c.column_of(1, w), 0);
        assert_eq!(c.column_of(5, w), 2);
        assert_eq!(c.step(50.0, w, 1), Some(10.0));
        // At 10 the cursor is on 5 rows (both 10s), the end of column 2. Column 3 ends
        // on a 0, and every 0 is at or above it: the cursor goes to the last column.
        assert_eq!(c.step(10.0, w, 1), Some(0.0));
        assert_eq!(c.step(5.0, w, 1), Some(0.0));
        assert_eq!(c.step(0.0, w, 1), None);
        // Left from the 10s: column 1 ends on a 10 too, so the step goes on to 50.
        assert_eq!(c.step(10.0, w, -1), Some(50.0));
        assert_eq!(c.step(50.0, w, -1), None);
        // More columns than rows: every row has a column of its own.
        assert_eq!(c.step(100.0, 40, 1), Some(50.0));
    }

    #[test]
    fn a_value_below_zero_or_a_zero_sum_says_why() {
        let why = curve(&[-2.0, 1.0, 3.0]).unwrap_err();
        assert_eq!(
            why,
            "The share curve needs no value below zero: 1 is below zero"
        );
        let why = curve(&[0.0, 0.0]).unwrap_err();
        assert!(why.contains("sum above zero"), "{why}");
    }
}
