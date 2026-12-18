//! Where a value lands on an axis, and how an axis value reads.
//!
//! A log axis is a symmetric log: `sign(v) · ln(1 + |v| / c)`. It reads like a log for
//! values well above `c`, goes straight through zero, and takes negative values too,
//! so a column with zeros or refunds can still be drawn on a log axis.
//!
//! Steps between axis values and between bin edges come from the ladder 1, 2, 2.5, 5
//! times a power of ten. A multiple of a step is built as an integer over a power of
//! ten, so `0.3` is the double nearest to 0.3 and not `0.30000000000000004`: the text
//! of a bin's edge, which becomes a filter, is the number the bin was counted with.

/// The symmetric log of `v` with the linear part `c` wide.
pub fn symlog(v: f64, c: f64) -> f64 {
    if v == 0.0 {
        return 0.0;
    }
    v.signum() * (v.abs() / c).ln_1p()
}

/// The inverse of [`symlog`].
pub fn symexp(t: f64, c: f64) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    t.signum() * c * t.abs().exp_m1()
}

/// Linear or symmetric log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub log: bool,
    /// The width of the linear part of the log scale.
    pub c: f64,
}

impl Scale {
    #[cfg(test)]
    pub fn linear() -> Self {
        Scale { log: false, c: 1.0 }
    }

    pub fn fwd(&self, v: f64) -> f64 {
        if self.log {
            symlog(v, self.c)
        } else {
            v
        }
    }

    pub fn inv(&self, t: f64) -> f64 {
        if self.log {
            symexp(t, self.c)
        } else {
            t
        }
    }
}

/// A range of values laid over a length on screen.
#[derive(Clone, Copy, Debug)]
pub struct Axis {
    pub scale: Scale,
    t0: f64,
    t1: f64,
}

impl Axis {
    pub fn new(scale: Scale, lo: f64, hi: f64) -> Self {
        Axis {
            scale,
            t0: scale.fwd(lo),
            t1: scale.fwd(hi),
        }
    }

    /// Where `v` lies between the two ends, from 0 to 1. A range of one value puts
    /// everything in the middle.
    pub fn frac(&self, v: f64) -> f64 {
        if self.t1 <= self.t0 {
            return 0.5;
        }
        ((self.scale.fwd(v) - self.t0) / (self.t1 - self.t0)).clamp(0.0, 1.0)
    }

    /// The value at `frac` of the way between the ends.
    #[cfg(test)]
    pub fn value_at(&self, frac: f64) -> f64 {
        self.scale.inv(self.t0 + (self.t1 - self.t0) * frac)
    }
}

/// The linear part of the log scale for these values: 1 for whole numbers, where the
/// smallest step is one; otherwise the 1st percentile of the values that are not zero,
/// so the small values still spread out.
pub fn log_constant(sorted: &[f64], integer: bool) -> f64 {
    if integer {
        return 1.0;
    }
    let mut abs: Vec<f64> = sorted
        .iter()
        .map(|v| v.abs())
        .filter(|v| *v > 0.0)
        .collect();
    if abs.is_empty() {
        return 1.0;
    }
    abs.sort_by(f64::total_cmp);
    abs[(abs.len() - 1) / 100]
}

/// `m · 10^e` as the double nearest to that decimal.
pub fn decimal(m: i64, e: i32) -> f64 {
    if e >= 0 {
        m as f64 * 10f64.powi(e)
    } else if e >= -22 {
        // 10^n is exact up to n = 22, so the division is correctly rounded.
        m as f64 / 10f64.powi(-e)
    } else {
        m as f64 * 10f64.powi(e)
    }
}

/// A step of the ladder: `mant / 10 · 10^exp`, with `mant` one of 10, 20, 25, 50.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    mant: i64,
    exp: i32,
}

const LADDER: [i64; 4] = [10, 20, 25, 50];

impl Step {
    /// The smallest step at least `w` wide. A `whole` step is a whole number, at least 1.
    pub fn at_least(w: f64, whole: bool) -> Step {
        let w = if w.is_finite() && w > 0.0 { w } else { 1.0 };
        let mut step = Step {
            mant: 10,
            exp: w.log10().floor() as i32 - 1,
        };
        while step.value() < w * (1.0 - 1e-12) || (whole && !step.is_whole()) {
            step = step.coarser();
        }
        step
    }

    /// The step nearest to `w` (by ratio). A `whole` step is a whole number, at least 1.
    pub fn near(w: f64, whole: bool) -> Step {
        let up = Step::at_least(w, whole);
        let down = up.finer();
        if (whole && !down.is_whole()) || w.is_nan() || w <= 0.0 {
            return up;
        }
        if up.value() / w <= w / down.value() {
            up
        } else {
            down
        }
    }

    pub fn value(self) -> f64 {
        decimal(self.mant, self.exp - 1)
    }

    /// A whole number of at least one.
    pub fn is_whole(self) -> bool {
        self.exp >= 1 || (self.exp == 0 && self.mant != 25)
    }

    pub fn coarser(self) -> Step {
        match LADDER.iter().position(|m| *m == self.mant) {
            Some(i) if i + 1 < LADDER.len() => Step {
                mant: LADDER[i + 1],
                exp: self.exp,
            },
            _ => Step {
                mant: 10,
                exp: self.exp + 1,
            },
        }
    }

    pub fn finer(self) -> Step {
        match LADDER.iter().position(|m| *m == self.mant) {
            Some(i) if i > 0 => Step {
                mant: LADDER[i - 1],
                exp: self.exp,
            },
            _ => Step {
                mant: 50,
                exp: self.exp - 1,
            },
        }
    }

    /// `k` times the step, as an exact decimal.
    pub fn multiple(self, k: i64) -> f64 {
        decimal(k.saturating_mul(self.mant), self.exp - 1)
    }

    /// How many multiples of the step fit below `v`, rounded down.
    pub fn floor_index(self, v: f64) -> i64 {
        let mut k = (v / self.value()).floor() as i64;
        while self.multiple(k) > v {
            k -= 1;
        }
        while self.multiple(k + 1) <= v {
            k += 1;
        }
        k
    }
}

/// `v` rounded to two significant digits, down, to the nearest or up (`dir` -1, 0, 1).
pub fn round_sig(v: f64, dir: i8) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let e = v.abs().log10().floor() as i32 - 1;
    let m = v / 10f64.powi(e);
    let m = match dir {
        d if d < 0 => m.floor(),
        d if d > 0 => m.ceil(),
        _ => m.round(),
    } as i64;
    let mut out = decimal(m, e);
    // The division can land one ulp on the wrong side of `v`.
    if dir < 0 && out > v {
        out = decimal(m - 1, e);
    } else if dir > 0 && out < v {
        out = decimal(m + 1, e);
    }
    out
}

/// Values for the marks of a linear axis from `lo` to `hi`, at most `max` of them, and
/// the step between them.
pub fn ticks(lo: f64, hi: f64, max: usize, whole: bool) -> (Vec<f64>, f64) {
    if hi.is_nan() || lo.is_nan() || hi <= lo || max == 0 {
        return (vec![lo], 1.0);
    }
    let mut step = Step::at_least((hi - lo) / max.max(1) as f64, whole);
    loop {
        let first = step.floor_index(lo) + i64::from(step.multiple(step.floor_index(lo)) < lo);
        let last = step.floor_index(hi);
        let values: Vec<f64> = (first..=last).map(|k| step.multiple(k)).collect();
        if values.len() <= max {
            return (values, step.value());
        }
        step = step.coarser();
    }
}

/// Values for the marks of a log axis from `lo` to `hi`: zero and the powers of ten
/// (of either sign) at least `c`; 2 and 5 times them too when the range spans less
/// than three powers; thinned to at most `max`.
pub fn log_ticks(lo: f64, hi: f64, c: f64, max: usize) -> Vec<f64> {
    let top = lo.abs().max(hi.abs());
    if top == 0.0 || !top.is_finite() {
        return vec![0.0];
    }
    let first = c.log10().floor() as i32;
    let last = top.log10().floor() as i32;
    let collect = |mults: &[i64]| {
        let mut values = Vec::new();
        for e in (first..=last).rev() {
            for m in mults.iter().rev() {
                values.push(-decimal(*m, e));
            }
        }
        values.push(0.0);
        for e in first..=last {
            for m in mults {
                values.push(decimal(*m, e));
            }
        }
        values.retain(|v| *v >= lo && *v <= hi && (*v == 0.0 || v.abs() >= c * 0.999));
        values
    };
    let mut values = collect(&[1]);
    if values.iter().filter(|v| **v != 0.0).count() < 3 {
        values = collect(&[1, 2, 5]);
    }
    if values.len() > max && max > 0 {
        let every = values.len().div_ceil(max);
        values = values.into_iter().step_by(every).collect();
    }
    values
}

/// Decimals needed to tell apart the multiples of `step`.
pub fn decimals_for(step: f64) -> usize {
    if !(step.is_finite() && step > 0.0) {
        return 0;
    }
    (0..=6)
        .find(|d| {
            let scaled = step * 10f64.powi(*d as i32);
            (scaled - scaled.round()).abs() < 1e-6 * scaled.max(1.0)
        })
        .unwrap_or(6)
}

/// A value exactly as it is held: the shortest text that reads back as the same
/// number. Used where the text becomes a filter.
pub fn exact(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    format!("{}", v)
}

/// A value exactly, with its thousands grouped, for reading.
pub fn exact_grouped(v: f64) -> String {
    crate::app::group_digits(&exact(v))
}

/// A value on an axis: thousands grouped, or `12k`, `3.5M` from ten thousand up;
/// as many decimals as `step` needs.
pub fn axis_text(v: f64, step: f64) -> String {
    axis_text_up_to(v, step, v.abs())
}

/// The values of one axis, all in the same unit (`6k 8k 10k`, not `8,000 10k`): the
/// largest of them picks it.
pub fn axis_labels(values: &[f64], step: f64) -> Vec<String> {
    let top = values.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    values
        .iter()
        .map(|v| axis_text_up_to(*v, step, top))
        .collect()
}

fn axis_text_up_to(v: f64, step: f64, top: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let a = top.max(v.abs());
    for (div, suffix) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if a >= div && (div > 1e3 || a >= 1e4) {
            let d = decimals_for(step / div).min(2);
            let text = format!("{:.*}", d, v / div);
            return format!("{}{}", trim_zeros(&text), suffix);
        }
    }
    let d = decimals_for(step).min(6);
    crate::app::group_digits(&format!("{:.*}", d, v))
}

/// A value on a log axis, where the step is not even: `0.01`, `1`, `100`, `10k`.
pub fn log_axis_text(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let step = decimal(1, v.abs().log10().floor() as i32);
    axis_text(v, step)
}

fn trim_zeros(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text.to_string()
    }
}

/// A count with its thousands grouped.
pub fn count(n: usize) -> String {
    crate::app::group_digits(&n.to_string())
}

/// A share as a percentage that never reads 0% or 100% unless it is.
/// What a share of a number column's rows is of: `rows`, or `rows with a value` when
/// some rows have none (they are left out of the count).
pub fn rows_base(empty: usize) -> &'static str {
    if empty > 0 {
        "rows with a value"
    } else {
        "rows"
    }
}

pub fn share(part: usize, whole: usize) -> String {
    if whole == 0 {
        return "0%".to_string();
    }
    let p = part as f64 * 100.0 / whole as f64;
    match p {
        _ if part == 0 => "0%".to_string(),
        _ if part == whole => "100%".to_string(),
        p if p < 0.1 => "<0.1%".to_string(),
        p if p > 99.9 => ">99.9%".to_string(),
        p => format!("{:.1}%", p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symlog_goes_through_zero_and_back() {
        for v in [-1e6, -3.5, -0.01, 0.0, 0.01, 1.0, 42.0, 1e9] {
            let back = symexp(symlog(v, 0.5), 0.5);
            assert!((back - v).abs() <= 1e-9 * v.abs().max(1.0), "{v} -> {back}");
        }
        assert_eq!(symlog(0.0, 1.0), 0.0);
        assert!(symlog(-10.0, 1.0) < 0.0);
        // Large values are spread like a log: 10 to 100 is about as wide as 100 to 1000.
        let a = symlog(100.0, 1.0) - symlog(10.0, 1.0);
        let b = symlog(1000.0, 1.0) - symlog(100.0, 1.0);
        assert!((a - b).abs() < 0.1);
    }

    #[test]
    fn axis_maps_both_ends_and_a_single_value() {
        let axis = Axis::new(Scale::linear(), 10.0, 20.0);
        assert_eq!(axis.frac(10.0), 0.0);
        assert_eq!(axis.frac(20.0), 1.0);
        assert_eq!(axis.frac(15.0), 0.5);
        assert_eq!(axis.frac(99.0), 1.0, "kept inside");
        assert_eq!(Axis::new(Scale::linear(), 5.0, 5.0).frac(5.0), 0.5);
        let log = Axis::new(Scale { log: true, c: 1.0 }, 0.0, 999.0);
        assert!(log.frac(9.0) > 0.3, "a log axis gives small values room");
        assert!((log.value_at(log.frac(42.0)) - 42.0).abs() < 1e-9);
    }

    #[test]
    fn steps_climb_the_ladder() {
        assert_eq!(Step::at_least(3.3, false).value(), 5.0);
        assert_eq!(Step::at_least(2.2, false).value(), 2.5);
        assert_eq!(Step::at_least(2.2, true).value(), 5.0, "2.5 is not whole");
        assert_eq!(Step::at_least(0.3, true).value(), 1.0);
        assert_eq!(Step::at_least(0.013, false).value(), 0.02);
        assert_eq!(Step::at_least(100.0, false).value(), 100.0);
        assert_eq!(Step::near(52.0, false).value(), 50.0);
        assert_eq!(Step::near(80.0, false).value(), 100.0);
        assert_eq!(Step::near(0.6, true).value(), 1.0);
        let s = Step::at_least(1.0, false);
        assert_eq!(s.coarser().value(), 2.0);
        assert_eq!(s.finer().value(), 0.5);
        assert_eq!(s.finer().finer().value(), 0.25);
        assert_eq!(s.coarser().coarser().coarser().value(), 5.0);
        assert_eq!(s.coarser().coarser().coarser().coarser().value(), 10.0);
    }

    #[test]
    fn multiples_are_exact_decimals() {
        let s = Step::at_least(0.1, false);
        assert_eq!(s.multiple(3), 0.3);
        assert_eq!(exact(s.multiple(3)), "0.3");
        assert_eq!(exact(Step::at_least(0.25, false).multiple(7)), "1.75");
        assert_eq!(s.floor_index(0.3), 3);
        assert_eq!(s.floor_index(0.29), 2);
        assert_eq!(s.floor_index(-0.05), -1);
    }

    #[test]
    fn rounding_to_two_digits_respects_the_direction() {
        assert_eq!(round_sig(1234.0, -1), 1200.0);
        assert_eq!(round_sig(1234.0, 1), 1300.0);
        assert_eq!(round_sig(1250.0, 0), 1300.0);
        assert_eq!(round_sig(0.0123, -1), 0.012);
        assert_eq!(round_sig(-1234.0, -1), -1300.0);
        assert_eq!(exact(round_sig(0.0123, 1)), "0.013");
    }

    #[test]
    fn ticks_are_round_and_inside() {
        let (t, step) = ticks(0.0, 100.0, 5, false);
        assert_eq!(t, vec![0.0, 25.0, 50.0, 75.0, 100.0]);
        assert_eq!(step, 25.0);
        let (t, _) = ticks(3.0, 97.0, 4, true);
        assert!(t.iter().all(|v| *v >= 3.0 && *v <= 97.0));
        assert!(t.len() <= 4 && !t.is_empty());
        let t = log_ticks(0.0, 5000.0, 1.0, 10);
        assert_eq!(t, vec![0.0, 1.0, 10.0, 100.0, 1000.0]);
        // Less than three powers of ten: 2 and 5 times them too.
        assert_eq!(
            log_ticks(46.0, 600.0, 1.0, 10),
            vec![50.0, 100.0, 200.0, 500.0]
        );
        assert_eq!(log_ticks(-100.0, 100.0, 1.0, 10).len(), 7);
    }

    #[test]
    fn axis_text_is_short() {
        assert_eq!(axis_text(1500.0, 500.0), "1,500");
        assert_eq!(axis_text(25_000.0, 5000.0), "25k");
        assert_eq!(axis_text(2_500_000.0, 500_000.0), "2.5M");
        assert_eq!(axis_text(0.25, 0.25), "0.25");
        assert_eq!(axis_text(-12_000.0, 1000.0), "-12k");
        assert_eq!(
            axis_labels(&[8000.0, 9000.0, 10_000.0], 1000.0),
            vec!["8k", "9k", "10k"],
            "one unit for the whole axis"
        );
        assert_eq!(
            axis_labels(&[0.0, 500.0, 1000.0], 500.0),
            vec!["0", "500", "1,000"]
        );
        assert_eq!(log_axis_text(10_000.0), "10k");
        assert_eq!(log_axis_text(0.01), "0.01");
    }

    #[test]
    fn shares_never_round_to_the_ends() {
        assert_eq!(share(1, 10_000), "<0.1%");
        assert_eq!(share(9_999, 10_000), ">99.9%");
        assert_eq!(share(5, 10), "50.0%");
        assert_eq!(share(0, 10), "0%");
        assert_eq!(share(10, 10), "100%");
        assert_eq!(count(1234567), "1,234,567");
    }
}
