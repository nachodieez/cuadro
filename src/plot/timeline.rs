//! A time series: a number over time, or the rows counted per day (or hour, week,
//! month), as Braille lines with one colour per value of a category.
//!
//! Nothing is smoothed. When more points fall in one column of dots than it can show,
//! the column draws the whole range from the smallest to the largest of them, so a
//! spike stays a spike however many rows the pane squeezes together.

use super::data::Timeline;
use super::draw;
use super::scale::{self, Axis, Scale};

pub const MINUTE: i64 = 60;
pub const HOUR: i64 = 3_600;
pub const DAY: i64 = 86_400;
pub const WEEK: i64 = 7 * DAY;

/// A step of time: a number of seconds, or of calendar months.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Secs(i64),
    Months(i64),
}

/// The steps a bucket or an axis mark can take, from the finest.
pub const LADDER: &[Unit] = &[
    Unit::Secs(1),
    Unit::Secs(5),
    Unit::Secs(15),
    Unit::Secs(30),
    Unit::Secs(MINUTE),
    Unit::Secs(5 * MINUTE),
    Unit::Secs(15 * MINUTE),
    Unit::Secs(30 * MINUTE),
    Unit::Secs(HOUR),
    Unit::Secs(3 * HOUR),
    Unit::Secs(6 * HOUR),
    Unit::Secs(12 * HOUR),
    Unit::Secs(DAY),
    Unit::Secs(2 * DAY),
    Unit::Secs(WEEK),
    Unit::Months(1),
    Unit::Months(3),
    Unit::Months(6),
    Unit::Months(12),
    Unit::Months(24),
    Unit::Months(60),
    Unit::Months(120),
];

/// Year, month and day of a day counted from 1970-01-01 (proleptic Gregorian).
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The day counted from 1970-01-01 of a year, month and day.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn month_index(t: i64) -> i64 {
    let (y, m, _) = civil(t.div_euclid(DAY));
    y * 12 + m - 1
}

fn month_start(index: i64) -> i64 {
    days_from_civil(index.div_euclid(12), index.rem_euclid(12) + 1, 1) * DAY
}

impl Unit {
    /// The start of the step `t` falls in. Weeks start on Monday.
    pub fn floor(self, t: i64) -> i64 {
        match self {
            // 1970-01-05 was a Monday.
            Unit::Secs(WEEK) => (t - 4 * DAY).div_euclid(WEEK) * WEEK + 4 * DAY,
            Unit::Secs(s) => t.div_euclid(s) * s,
            Unit::Months(m) => month_start(month_index(t).div_euclid(m) * m),
        }
    }

    /// The start of the step after the one starting at `t`.
    pub fn next(self, t: i64) -> i64 {
        match self {
            Unit::Secs(s) => t + s,
            Unit::Months(m) => month_start(month_index(t) + m),
        }
    }

    /// About how long the step is, in seconds.
    pub fn approx(self) -> i64 {
        match self {
            Unit::Secs(s) => s,
            Unit::Months(m) => m * 30 * DAY + m * DAY / 2,
        }
    }

    /// `day`, `week`, `hour`, `3 hours`: what one bucket of rows covers.
    pub fn name(self) -> String {
        match self {
            Unit::Secs(DAY) => "day".into(),
            Unit::Secs(WEEK) => "week".into(),
            Unit::Secs(HOUR) => "hour".into(),
            Unit::Secs(MINUTE) => "minute".into(),
            Unit::Secs(1) => "second".into(),
            Unit::Secs(s) if s % DAY == 0 => format!("{} days", s / DAY),
            Unit::Secs(s) if s % HOUR == 0 => format!("{} hours", s / HOUR),
            Unit::Secs(s) if s % MINUTE == 0 => format!("{} minutes", s / MINUTE),
            Unit::Secs(s) => format!("{s} seconds"),
            Unit::Months(1) => "month".into(),
            Unit::Months(3) => "quarter".into(),
            Unit::Months(12) => "year".into(),
            Unit::Months(m) if m % 12 == 0 => format!("{} years", m / 12),
            Unit::Months(m) => format!("{m} months"),
        }
    }

    /// A time as marks of this step read: `2025`, `2025-03`, `2025-03-14`,
    /// `03-14 06:00`, `06:00:15`.
    pub fn label(self, t: i64) -> String {
        let (y, m, d) = civil(t.div_euclid(DAY));
        let s = t.rem_euclid(DAY);
        match self {
            Unit::Months(n) if n >= 12 => format!("{y}"),
            Unit::Months(_) => format!("{y}-{m:02}"),
            Unit::Secs(x) if x >= DAY => format!("{y}-{m:02}-{d:02}"),
            Unit::Secs(x) if x >= MINUTE => {
                format!("{m:02}-{d:02} {:02}:{:02}", s / HOUR, s % HOUR / MINUTE)
            }
            Unit::Secs(_) => format!("{:02}:{:02}:{:02}", s / HOUR, s % HOUR / MINUTE, s % MINUTE),
        }
    }
}

/// A time in full: `2025-03-14`, `2025-03-14 06:30`, `2025-03-14 06:30:15`.
pub fn full_time(t: i64, date_only: bool) -> String {
    let (y, m, d) = civil(t.div_euclid(DAY));
    let s = t.rem_euclid(DAY);
    if date_only {
        return format!("{y}-{m:02}-{d:02}");
    }
    let hm = format!("{y}-{m:02}-{d:02} {:02}:{:02}", s / HOUR, s % HOUR / MINUTE);
    match s % MINUTE {
        0 => hm,
        sec => format!("{hm}:{sec:02}"),
    }
}

/// The finest step that cuts `t0..=t1` into at most `slots` pieces. Dates have no
/// time of day, so their steps are a day or more.
pub fn unit_for(t0: i64, t1: i64, slots: usize, date_only: bool) -> Unit {
    let span = (t1 - t0).max(0);
    LADDER
        .iter()
        .copied()
        .filter(|u| !date_only || u.approx() >= DAY)
        .find(|u| span / u.approx() < slots.max(1) as i64)
        .unwrap_or(Unit::Months(1200))
}

/// A longer step than `unit` when the rows are few: a step with one row or none in
/// each draws a comb, not a shape. The step grows until the steps hold three rows each
/// on average, as long as at least eight steps are left.
pub fn sparse_unit(mut unit: Unit, span: i64, rows: usize, date_only: bool) -> Unit {
    let steps = |u: Unit| span.max(0) / u.approx() + 1;
    let from = unit.approx();
    for &longer in LADDER
        .iter()
        .filter(|u| u.approx() > from && (!date_only || u.approx() >= DAY))
    {
        if rows as i64 >= 3 * steps(unit) || steps(longer) < 8 {
            break;
        }
        unit = longer;
    }
    unit
}

/// The rows of each line counted per step, every step from the first to the last
/// included (a step without rows counts zero). Returns the step starts and, per
/// line, the counts.
pub fn count(tl: &Timeline, unit: Unit) -> (Vec<i64>, Vec<Vec<usize>>) {
    let mut starts = Vec::new();
    let (Some(&first), Some(&last)) = (tl.t.first(), tl.t.last()) else {
        return (starts, Vec::new());
    };
    let mut t = unit.floor(first);
    while t <= last {
        starts.push(t);
        t = unit.next(t);
    }
    let mut counts = vec![vec![0usize; starts.len()]; tl.names.len()];
    let mut b = 0;
    for (t, g) in tl.t.iter().zip(&tl.group) {
        while b + 1 < starts.len() && starts[b + 1] <= *t {
            b += 1;
        }
        counts[*g][b] += 1;
    }
    (starts, counts)
}

/// Where the cursor can stop: a step of counted rows, or a column of cells holding
/// points, with what each line has there.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// First and last time in it (for a step: its start and the next step's start).
    pub from: i64,
    pub to: i64,
    /// The cell column.
    pub cx: u16,
    /// Per line: the smallest and largest value and the rows; `None` when it has none.
    pub lines: Vec<Option<(f64, f64, usize)>>,
    /// The row `Enter` goes to: the largest value, or the first row of the step.
    pub row: Option<usize>,
}

/// The lines laid over a plot of `w` by `h` cells.
#[derive(Debug, Clone)]
pub struct Raster {
    pub w: u16,
    pub h: u16,
    pub log_y: bool,
    pub t0: i64,
    pub t1: i64,
    pub y_axis: Axis,
    pub y_range: (f64, f64),
    /// The step rows are counted in (counts only).
    pub unit: Option<Unit>,
    /// Each cell's dots and the line that drew last in it (`usize::MAX`: none).
    pub cells: Vec<(u8, usize)>,
    pub slots: Vec<Slot>,
}

impl Raster {
    /// The dot column of time `t`.
    pub fn dx(&self, t: i64) -> u32 {
        dot_x(t, self.t0, self.t1, self.w)
    }

    /// The dot row of value `v`, from the top.
    pub fn dy(&self, v: f64) -> u32 {
        ((1.0 - self.y_axis.frac(v)) * (4 * self.h as u32 - 1) as f64).round() as u32
    }
}

/// The step of the marks along the time axis: the finest whose labels fit `w` cells.
pub fn mark_unit(t0: i64, t1: i64, w: u16, date_only: bool) -> Unit {
    LADDER
        .iter()
        .copied()
        .filter(|u| !date_only || u.approx() >= DAY)
        .find(|u| {
            let label = super::draw::width(&u.label(t0)) as i64 + 2;
            ((t1 - t0) / u.approx() + 1) * label <= w as i64
        })
        .unwrap_or(Unit::Months(1200))
}

/// What the readout says of a slot: when, and then what each line has.
pub fn readout(
    slot: &Slot,
    unit: Option<Unit>,
    date_only: bool,
    names: &[String],
) -> (String, String) {
    let when = match unit {
        Some(Unit::Secs(WEEK)) => format!("week of {}", full_time(slot.from, true)),
        Some(u @ Unit::Months(_)) => u.label(slot.from),
        Some(Unit::Secs(s)) if s >= DAY => full_time(slot.from, true),
        Some(Unit::Secs(_)) => full_time(slot.from, false),
        None if slot.from == slot.to => full_time(slot.from, date_only),
        None => format!(
            "{} to {}",
            full_time(slot.from, date_only),
            full_time(slot.to, date_only)
        ),
    };
    let rows = |n: usize| {
        format!(
            "{} {}",
            scale::count(n),
            if n == 1 { "row" } else { "rows" }
        )
    };
    let parts: Vec<String> = slot
        .lines
        .iter()
        .zip(names)
        .filter_map(|(line, name)| {
            let text = match (line, unit) {
                (Some((_, _, n)), Some(_)) => rows(*n),
                (Some((a, b, 1)), None) if a == b => scale::exact_grouped(*a),
                (Some((a, b, n)), None) => format!(
                    "{} to {} in {}",
                    scale::exact_grouped(*a),
                    scale::exact_grouped(*b),
                    rows(*n)
                ),
                (None, _) => return None,
            };
            Some(if name.is_empty() {
                text
            } else {
                format!("{name} {text}")
            })
        })
        .collect();
    (when, parts.join(" · "))
}

fn dot_x(t: i64, t0: i64, t1: i64, w: u16) -> u32 {
    let dw = 2 * w as u32 - 1;
    if t1 <= t0 {
        return dw / 2;
    }
    (((t - t0) as f64 / (t1 - t0) as f64) * dw as f64)
        .round()
        .clamp(0.0, dw as f64) as u32
}

/// Every dot of the straight line from `a` to `b`.
fn line(a: (i64, i64), b: (i64, i64), mut put: impl FnMut(i64, i64)) {
    let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
    let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let (mut x, mut y, mut err) = (a.0, a.1, dx + dy);
    loop {
        put(x, y);
        if (x, y) == b {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

/// One line's points: time, value, row.
type Points = Vec<(i64, f64, usize)>;

pub fn raster(tl: &Timeline, w: u16, h: u16, log_y: bool) -> Raster {
    let (w, h) = (w.max(1), h.max(1));
    let lines = tl.names.len();
    // Counted rows: one point per step, at the step's start.
    let (unit, series): (Option<Unit>, Vec<Points>) = if tl.counts {
        let (t0, t1) = (tl.t[0], tl.t[tl.t.len() - 1]);
        let unit = sparse_unit(
            unit_for(t0, t1, 2 * w as usize, tl.date_only),
            t1 - t0,
            tl.t.len(),
            tl.date_only,
        );
        let (starts, counts) = count(tl, unit);
        let series = counts
            .iter()
            .map(|c| {
                starts
                    .iter()
                    .zip(c)
                    .map(|(s, n)| (*s, *n as f64, 0))
                    .collect()
            })
            .collect();
        (Some(unit), series)
    } else {
        let mut series = vec![Vec::new(); lines];
        for i in 0..tl.t.len() {
            series[tl.group[i]].push((tl.t[i], tl.v[i], tl.row[i]));
        }
        (None, series)
    };
    let all = series.iter().flatten();
    let (t0, t1) = all
        .clone()
        .fold((i64::MAX, i64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (mut lo, mut hi) = all.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
        (a.min(p.1), b.max(p.1))
    });
    if tl.counts {
        lo = 0.0;
    }
    if hi <= lo {
        let pad = if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 };
        lo -= if tl.counts { 0.0 } else { pad };
        hi += pad;
    }
    let values: Vec<f64> = series.iter().flatten().map(|p| p.1).collect();
    let c = if tl.counts {
        1.0
    } else {
        scale::log_constant(&values, false)
    };
    let y_axis = Axis::new(Scale { log: log_y, c }, lo, hi);
    let dh = 4 * h as u32 - 1;
    let dy = |v: f64| ((1.0 - y_axis.frac(v)) * dh as f64).round() as i64;
    let mut cells = vec![(0u8, usize::MAX); w as usize * h as usize];
    let (dw, dhi) = (2 * w as i64, 4 * h as i64);
    let mut set = |x: i64, y: i64, g: usize| {
        if x < 0 || y < 0 || x >= dw || y >= dhi {
            return;
        }
        let cell = &mut cells[(y / 4) as usize * w as usize + (x / 2) as usize];
        cell.0 |= draw::dot_bit((x % 2) as u32, (y % 4) as u32);
        cell.1 = g;
    };
    // Per line, per dot column: the range of values in it, joined to the column before.
    for (g, points) in series.iter().enumerate() {
        let mut prev: Option<(i64, i64)> = None;
        let mut i = 0;
        while i < points.len() {
            let x = dot_x(points[i].0, t0, t1, w) as i64;
            let first = dy(points[i].1);
            let (mut top, mut bottom, mut last) = (first, first, first);
            let mut j = i + 1;
            while j < points.len() && dot_x(points[j].0, t0, t1, w) as i64 == x {
                let y = dy(points[j].1);
                top = top.min(y);
                bottom = bottom.max(y);
                last = y;
                j += 1;
            }
            if let Some(p) = prev {
                line(p, (x, first), |a, b| set(a, b, g));
            }
            for y in top..=bottom {
                set(x, y, g);
            }
            prev = Some((x, last));
            i = j;
        }
    }
    let mut raster = Raster {
        w,
        h,
        log_y,
        t0,
        t1,
        y_axis,
        y_range: (lo, hi),
        unit,
        cells,
        slots: Vec::new(),
    };
    raster.slots = slots(tl, &series, &raster);
    raster
}

fn slots(tl: &Timeline, series: &[Points], raster: &Raster) -> Vec<Slot> {
    let lines = series.len();
    if let Some(unit) = raster.unit {
        // A step per slot; `Enter` goes to the step's first row.
        let starts: Vec<i64> = series
            .first()
            .map_or(Vec::new(), |s| s.iter().map(|p| p.0).collect());
        let mut first_row = vec![None; starts.len()];
        let mut b = 0;
        for (t, row) in tl.t.iter().zip(&tl.row) {
            while b + 1 < starts.len() && starts[b + 1] <= *t {
                b += 1;
            }
            first_row[b] = first_row[b].or(Some(*row));
        }
        return starts
            .iter()
            .enumerate()
            .map(|(b, s)| Slot {
                from: *s,
                to: unit.next(*s),
                cx: (raster.dx(*s) / 2) as u16,
                lines: series
                    .iter()
                    .map(|line| Some((line[b].1, line[b].1, line[b].1 as usize)))
                    .collect(),
                row: first_row[b],
            })
            .collect();
    }
    // A cell column per slot, with every point that falls in it.
    let mut out: Vec<Slot> = Vec::new();
    let mut order: Vec<(u16, i64, usize, f64, usize)> = series
        .iter()
        .enumerate()
        .flat_map(|(g, s)| {
            s.iter()
                .map(move |p| ((raster.dx(p.0) / 2) as u16, p.0, g, p.1, p.2))
        })
        .collect();
    order.sort_by_key(|p| (p.0, p.1));
    for (cx, t, g, v, row) in order {
        if !matches!(out.last(), Some(s) if s.cx == cx) {
            out.push(Slot {
                from: t,
                to: t,
                cx,
                lines: vec![None; lines],
                row: Some(row),
            });
        }
        let Some(slot) = out.last_mut() else {
            continue;
        };
        slot.to = t;
        let biggest = slot
            .lines
            .iter()
            .flatten()
            .map(|l| l.1)
            .fold(f64::NEG_INFINITY, f64::max);
        if v > biggest {
            slot.row = Some(row);
        }
        slot.lines[g] = Some(match slot.lines[g] {
            Some((a, b, n)) => (a.min(v), b.max(v), n + 1),
            None => (v, v, 1),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_days_go_both_ways() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_089), (2025, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
        assert_eq!(civil(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        for d in [-800_000, -1, 0, 59, 11_016, 20_000, 2_932_896] {
            let (y, m, dd) = civil(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
    }

    #[test]
    fn steps_start_on_round_times() {
        let t = days_from_civil(2025, 3, 14) * DAY + 15 * HOUR + 47 * MINUTE;
        assert_eq!(full_time(Unit::Secs(DAY).floor(t), true), "2025-03-14");
        assert_eq!(
            full_time(Unit::Secs(HOUR).floor(t), false),
            "2025-03-14 15:00"
        );
        // 2025-03-14 was a Friday: its week started on Monday the 10th.
        assert_eq!(full_time(Unit::Secs(WEEK).floor(t), true), "2025-03-10");
        assert_eq!(full_time(Unit::Months(1).floor(t), true), "2025-03-01");
        assert_eq!(full_time(Unit::Months(3).floor(t), true), "2025-01-01");
        assert_eq!(
            full_time(Unit::Months(1).next(Unit::Months(1).floor(t)), true),
            "2025-04-01"
        );
        assert_eq!(Unit::Months(12).label(t), "2025");
        assert_eq!(Unit::Secs(HOUR).label(t), "03-14 15:47");
        assert_eq!(full_time(t + 5, false), "2025-03-14 15:47:05");
    }

    #[test]
    fn the_step_fits_the_room() {
        let d0 = days_from_civil(2025, 1, 1) * DAY;
        assert_eq!(unit_for(d0, d0 + 59 * DAY, 180, true), Unit::Secs(DAY));
        assert_eq!(unit_for(d0, d0 + 729 * DAY, 180, true), Unit::Secs(WEEK));
        assert_eq!(
            unit_for(d0, d0 + 2 * DAY, 180, false),
            Unit::Secs(30 * MINUTE)
        );
        assert_eq!(unit_for(d0, d0 + 2 * DAY, 180, true), Unit::Secs(DAY));
        // Few rows over a long span: a week, so each step holds a few rows.
        assert_eq!(
            sparse_unit(Unit::Secs(DAY), 150 * DAY, 100, true),
            Unit::Secs(WEEK)
        );
        // Enough rows: the step stays.
        assert_eq!(
            sparse_unit(Unit::Secs(DAY), 150 * DAY, 2000, true),
            Unit::Secs(DAY)
        );
        // Never fewer than eight steps.
        assert_eq!(
            sparse_unit(Unit::Secs(DAY), 20 * DAY, 5, true),
            Unit::Secs(2 * DAY)
        );
        assert_eq!(Unit::Secs(3 * HOUR).name(), "3 hours");
        assert_eq!(Unit::Months(3).name(), "quarter");
    }

    fn timeline(points: &[(i64, f64, usize)], counts: bool) -> Timeline {
        Timeline {
            t: points.iter().map(|p| p.0).collect(),
            v: points.iter().map(|p| p.1).collect(),
            row: (0..points.len()).collect(),
            group: points.iter().map(|p| p.2).collect(),
            names: if points.iter().any(|p| p.2 == 1) {
                vec!["a".into(), "b".into()]
            } else {
                vec![String::new()]
            },
            rows: points.len(),
            empty: 0,
            date_only: true,
            counts,
        }
    }

    #[test]
    fn rows_are_counted_per_step_with_the_empty_steps() {
        let d = days_from_civil(2025, 1, 1) * DAY;
        let tl = timeline(&[(d, 1.0, 0), (d, 1.0, 1), (d + 3 * DAY, 1.0, 0)], true);
        let (starts, counts) = count(&tl, Unit::Secs(DAY));
        assert_eq!(starts.len(), 4);
        assert_eq!(counts, vec![vec![1, 0, 0, 1], vec![1, 0, 0, 0]]);
        let r = raster(&tl, 40, 10, false);
        assert_eq!(r.unit, Some(Unit::Secs(DAY)));
        assert_eq!(r.slots.len(), 4);
        assert_eq!(
            r.slots[0].lines,
            vec![Some((1.0, 1.0, 1)), Some((1.0, 1.0, 1))]
        );
        assert_eq!(r.slots[1].lines[0], Some((0.0, 0.0, 0)));
        assert_eq!(r.slots[3].row, Some(2));
        assert_eq!(r.y_range.0, 0.0, "counts start at zero");
    }

    #[test]
    fn a_spike_squeezed_into_one_column_is_kept() {
        // 1000 points, all 1 but one 100, on a plot 10 cells wide.
        let pts: Vec<(i64, f64, usize)> = (0..1000)
            .map(|i| (i as i64 * 60, if i == 500 { 100.0 } else { 1.0 }, 0))
            .collect();
        let tl = timeline(&pts, false);
        let r = raster(&tl, 10, 5, false);
        // The top row of cells has dots: the spike reaches it.
        assert!(r.cells[..10].iter().any(|c| c.0 != 0));
        let spike = r
            .slots
            .iter()
            .find(|s| s.lines[0].is_some_and(|l| l.1 == 100.0))
            .unwrap();
        assert_eq!(spike.row, Some(500), "Enter goes to the spike's row");
        assert!(spike.lines[0].unwrap().2 > 1);
    }

    #[test]
    fn lines_join_their_points() {
        let tl = timeline(&[(0, 0.0, 0), (100, 10.0, 0)], false);
        let r = raster(&tl, 10, 5, false);
        // From the bottom left to the top right: every cell column has a dot.
        for cx in 0..10 {
            assert!(
                (0..5).any(|cy| r.cells[cy * 10 + cx].0 != 0),
                "column {cx} is empty"
            );
        }
        assert_eq!(r.slots.len(), 2);
    }
}
