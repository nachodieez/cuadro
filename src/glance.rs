//! The column list (`i`) at a glance: one line per column that says what is in it. After
//! the name come its kind ([`crate::kind`]), the share of empty cells, the number of
//! different values, and a short shape that depends on the kind:
//!
//! | Kind | Shape |
//! |---|---|
//! | measure | eight bars over the range of the values (over their log when a few values are far larger than the rest), then `median 24 (3 to 120) · mean 61.4`: the range is p10 to p90 |
//! | date | eight bars of rows over the span, then the first and the last day |
//! | category, flag | the values with their shares of the rows, as many as fit |
//! | id | `all different`, or how many values appear again (`330 repeat`) |
//! | map | how many keys |
//! | other | nothing |
//!
//! The facts are about the rows in view, as in the info box. A line is read per column,
//! the lines on screen first, and kept per view version (`ColumnsViewState::read`), so
//! the list of a wide table of many rows opens at once: a line not read yet says `…`,
//! and the event loop reads the rest while no key is pressed ([`App::columns_tick`]).

use crate::app::{group_digits, nearest_rank, App, ColumnLayout, Mode};
use crate::info;
use crate::kind::Kind;
use crate::plot::ladder;
use crate::plot::scale::{log_constant, symlog};
use crate::theme::Theme;
use polars::prelude::*;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use std::time::{Duration, Instant};

/// Time spent reading lines when the list opens; the rest is read between keys.
pub const OPEN_BUDGET: Duration = Duration::from_millis(80);
/// Time spent reading lines each time the event loop has waited for a key.
pub const TICK_BUDGET: Duration = Duration::from_millis(30);
/// The widest a shape gets.
pub const SHAPE_MAX: usize = 64;
/// A shape narrower than this says nothing, and is left out.
const SHAPE_MIN: usize = 8;
/// The widest a name and its mark get, and the narrowest a pane can cut them to.
const NAME_MAX: usize = 50;
const NAME_MIN: usize = 12;
/// The widest kind, `category`, and the widest share, `100%`.
const KIND_W: usize = 8;
const EMPTY_W: usize = 5;
/// Bars of a measure or a date.
pub const BARS: usize = 8;
/// A bar's cell by how many eighths of it are filled (1 to 8).
const EIGHTHS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
const SEP: &str = " · ";

/// What the line of one column shows after its name and its empty cells.
#[derive(Debug, Clone, PartialEq)]
pub struct Glance {
    pub kind: Kind,
    /// Different values, the empty cell left out.
    pub distinct: usize,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Nothing,
    /// Eight bars, each 0 to 8 eighths high, then words.
    Bars([u8; BARS], Vec<Part>),
    /// The values with their share of the rows, the most rows first. The empty cell is
    /// left out: the line already says how much is empty.
    Shares(Vec<(String, f64)>),
    Words(Vec<Part>),
}

/// A piece of the words of a shape: a value, or a word around it (drawn dim).
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Value(String),
    Word(String),
    /// What follows, up to the next of these, is left out whole when the words of bars
    /// are too long for their room: the lowest first.
    Spare(u8),
}

fn width(text: &str) -> usize {
    text.chars().count()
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

/// A share short enough for a line of the list: whole percents from 10%, one decimal
/// below. A share that is not nothing never reads `0%`, and one that is not all never
/// reads `100%`.
pub fn short_share(p: f64) -> String {
    if p > 0.0 && p < 0.1 {
        "<0.1%".to_string()
    } else if p > 0.0 && p < 9.95 {
        format!("{p:.1}%")
    } else if p > 99.0 && p < 100.0 {
        ">99%".to_string()
    } else {
        format!("{p:.0}%")
    }
}

/// Rows in each of eight equal ranges of `t(v)` between the smallest and the largest.
/// One value only fills the middle range.
fn counts_of(values: &[f64], t: impl Fn(f64) -> f64) -> [usize; BARS] {
    let (lo, hi) = values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(t(*v)), hi.max(t(*v)))
        });
    let mut counts = [0; BARS];
    for &v in values {
        let at = if hi > lo {
            ((t(v) - lo) / (hi - lo) * BARS as f64) as usize
        } else {
            BARS / 2
        };
        counts[at.min(BARS - 1)] += 1;
    }
    counts
}

/// Each count as a bar of 0 to 8 eighths of the tallest; a range with rows shows at
/// least one eighth.
pub fn heights(counts: &[usize; BARS]) -> [u8; BARS] {
    let max = counts.iter().copied().max().unwrap_or(0);
    counts.map(|n| match n {
        0 => 0,
        n => ((n * 8 + max / 2) / max).max(1) as u8,
    })
}

/// Bars at the floor: empty, or one eighth high.
fn low(bars: &[u8; BARS]) -> usize {
    bars.iter().filter(|&&e| e <= 1).count()
}

/// The bars of a measure: equal ranges of the values, or of their log when that leaves
/// fewer bars at the floor (a few values far larger than the rest put nearly every row
/// in the first range: one bar and seven empty ones).
pub fn spread(values: &[f64], integer: bool) -> [u8; BARS] {
    let linear = heights(&counts_of(values, |v| v));
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let c = log_constant(&sorted, integer);
    let log = heights(&counts_of(values, |v| symlog(v, c)));
    if low(&log) < low(&linear) {
        log
    } else {
        linear
    }
}

/// The line of a column of `kind`, over the rows of `series`.
pub fn glance(series: &Series, kind: Kind) -> Glance {
    let rows = series.len();
    let (distinct, shape) = match kind {
        Kind::Id => {
            let counts = info::value_counts(series);
            let distinct = counts.iter().filter(|(v, _)| v.is_some()).count();
            let again = counts.iter().filter(|(v, n)| v.is_some() && *n > 1).count();
            let shape = match (distinct, again) {
                (0, _) => Shape::Nothing,
                (_, 0) => Shape::Words(vec![Part::Value("all different".to_string())]),
                (_, n) => Shape::Words(vec![
                    Part::Value(count(n)),
                    Part::Word(" repeat".to_string()),
                ]),
            };
            (distinct, shape)
        }
        Kind::Category | Kind::Flag => {
            let shares: Vec<(String, f64)> = info::value_counts(series)
                .into_iter()
                .filter_map(|(v, n)| Some((v?, pct(n, rows))))
                .collect();
            let shape = if shares.is_empty() {
                Shape::Nothing
            } else {
                Shape::Shares(shares.clone())
            };
            (shares.len(), shape)
        }
        Kind::Measure => (info::distinct(series), measure_shape(series)),
        Kind::Date => (info::distinct(series), date_shape(series)),
        Kind::Map => {
            let keys = series
                .str()
                .map(|t| crate::maps::summarize(t.into_iter()).keys.len())
                .unwrap_or(0);
            return map_glance(series, keys);
        }
        Kind::Other => (info::distinct(series), Shape::Nothing),
    };
    Glance {
        kind,
        distinct,
        shape,
    }
}

/// The line of a map column whose keys were counted: `8 keys`.
pub fn map_glance(series: &Series, keys: usize) -> Glance {
    let word = if keys == 1 { " key" } else { " keys" };
    Glance {
        kind: Kind::Map,
        distinct: info::distinct(series),
        shape: Shape::Words(vec![Part::Value(count(keys)), Part::Word(word.to_string())]),
    }
}

/// Eight bars over the values, then the median with its usual range (p10 to p90, from
/// ten rows) as the table writes them, and the mean.
fn measure_shape(series: &Series) -> Shape {
    let values: Vec<f64> = series
        .cast(&DataType::Float64)
        .ok()
        .and_then(|s| {
            s.f64()
                .ok()
                .map(|ca| ca.into_iter().flatten().filter(|v| v.is_finite()).collect())
        })
        .unwrap_or_default();
    if values.is_empty() {
        return Shape::Nothing;
    }
    let bars = spread(&values, series.dtype().is_integer());
    let sorted = series
        .drop_nulls()
        .sort(SortOptions::default())
        .unwrap_or_else(|_| series.clear());
    // As the table writes the value, without the `.0` of a whole number; with NaN or
    // infinities among the values (left out, as the chart leaves them), from the number.
    let mut finite = values.clone();
    finite.sort_by(f64::total_cmp);
    let odd = sorted.len() != finite.len();
    let at = |q: f64| -> String {
        let Some(i) = nearest_rank(finite.len(), q) else {
            return String::new();
        };
        if odd {
            return ladder::spell(finite[i]);
        }
        sorted
            .slice(i as i64, 1)
            .cast(&DataType::String)
            .ok()
            .and_then(|s| s.str().ok().and_then(|t| t.get(0).map(str::to_string)))
            .map(|v| group_digits(ladder::plain(&v)))
            .unwrap_or_default()
    };
    // Too long for its room, the range goes first, then the mean.
    let mut words = vec![Part::Word("median ".to_string()), Part::Value(at(0.5))];
    if ladder::supported(finite.len(), 0.1) {
        words.push(Part::Spare(1));
        words.push(Part::Word(" (".to_string()));
        words.push(Part::Value(at(0.1)));
        words.push(Part::Word(" to ".to_string()));
        words.push(Part::Value(at(0.9)));
        words.push(Part::Word(")".to_string()));
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    words.push(Part::Spare(2));
    words.push(Part::Word(" · mean ".to_string()));
    words.push(Part::Value(ladder::mean_text(mean, &values)));
    Shape::Bars(bars, words)
}

/// Eight bars of rows over the span, then the first and the last day.
fn date_shape(series: &Series) -> Shape {
    let (seconds, _, _) = info::date_seconds(series);
    let values: Vec<f64> = seconds.iter().flatten().map(|s| *s as f64).collect();
    let (Some(first), Some(last)) = (
        seconds.iter().flatten().min(),
        seconds.iter().flatten().max(),
    ) else {
        return Shape::Nothing;
    };
    let day = |s: i64| info::day_text(s.div_euclid(86_400));
    let (first, last) = (day(*first), day(*last));
    let mut words = vec![Part::Value(first.clone())];
    if last != first {
        words.push(Part::Word(" to ".to_string()));
        words.push(Part::Value(last));
    }
    Shape::Bars(heights(&counts_of(&values, |v| v)), words)
}

fn parts_width(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|p| match p {
            Part::Value(t) | Part::Word(t) => width(t),
            Part::Spare(_) => 0,
        })
        .sum()
}

/// The width the shape takes when nothing has to be cut.
pub fn natural_width(shape: &Shape) -> usize {
    match shape {
        Shape::Nothing => 0,
        Shape::Bars(_, parts) => BARS + 2 + parts_width(parts),
        Shape::Shares(list) => list
            .iter()
            .enumerate()
            .map(|(i, (v, p))| {
                let sep = if i > 0 { width(SEP) } else { 0 };
                sep + width(v) + 1 + width(&short_share(*p))
            })
            .sum(),
        Shape::Words(parts) => parts_width(parts),
    }
}

/// How a piece of a line is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Bar,
    Value,
    Word,
}

fn cut(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The parts that fit in `room` cells; the first one that does not is cut with `…`.
fn fit_parts(parts: &[Part], room: usize) -> Vec<(String, Role)> {
    let mut out = Vec::new();
    let mut left = room;
    for part in parts {
        let (text, role) = match part {
            Part::Value(t) => (t, Role::Value),
            Part::Word(t) => (t, Role::Word),
            Part::Spare(_) => continue,
        };
        if left == 0 {
            break;
        }
        let shown = cut(text, left);
        left -= width(&shown);
        let whole = shown == *text;
        out.push((shown, role));
        if !whole {
            break;
        }
    }
    out
}

/// The words after bars in `room` cells, never a value cut: the spare parts are left
/// out whole, the lowest first; still too long, the words go (a first day alone would
/// read as the whole span).
fn whole_parts(parts: &[Part], room: usize) -> Vec<(String, Role)> {
    let mut spare: Vec<u8> = parts
        .iter()
        .filter_map(|p| match p {
            Part::Spare(k) => Some(*k),
            _ => None,
        })
        .collect();
    spare.sort_unstable();
    let mut dropped: Vec<u8> = Vec::new();
    let kept = |dropped: &[u8]| {
        let mut out = Vec::new();
        let mut off = false;
        for part in parts {
            match part {
                Part::Spare(k) => off = dropped.contains(k),
                Part::Value(t) if !off => out.push((t.clone(), Role::Value)),
                Part::Word(t) if !off => out.push((t.clone(), Role::Word)),
                _ => {}
            }
        }
        out
    };
    let mut out = kept(&dropped);
    let used = |out: &[(String, Role)]| out.iter().map(|(t, _)| width(t)).sum::<usize>();
    for k in spare {
        if used(&out) <= room {
            break;
        }
        dropped.push(k);
        out = kept(&dropped);
    }
    if used(&out) > room {
        out.clear();
    }
    out
}

/// The shape in at most `room` cells. Bars are never cut: with no room for them the
/// shape is left out. Shares stop at the last one that fits whole.
pub fn fit(shape: &Shape, room: usize) -> Vec<(String, Role)> {
    match shape {
        Shape::Nothing => Vec::new(),
        Shape::Bars(bars, parts) => {
            if room < BARS {
                return Vec::new();
            }
            let drawn: String = bars
                .iter()
                .map(|&e| match e {
                    0 => " ",
                    e => EIGHTHS[(e as usize).min(8) - 1],
                })
                .collect();
            let mut out = vec![(drawn, Role::Bar)];
            let words = room
                .checked_sub(BARS + 2)
                .map_or(Vec::new(), |r| whole_parts(parts, r));
            if !words.is_empty() {
                out.push(("  ".to_string(), Role::Word));
                out.extend(words);
            }
            out
        }
        Shape::Shares(list) => {
            let mut out = Vec::new();
            let mut used = 0;
            for (i, (value, p)) in list.iter().enumerate() {
                let sep = if i > 0 { SEP } else { "" };
                let share = format!(" {}", short_share(*p));
                let need = width(sep) + width(value) + width(&share);
                if used + need > room {
                    // The first value is cut to fit; the others stop the list.
                    if i == 0 && room > width(&share) {
                        out.push((cut(value, room - width(&share)), Role::Value));
                        out.push((share, Role::Word));
                    }
                    break;
                }
                if i > 0 {
                    out.push((sep.to_string(), Role::Word));
                }
                out.push((value.clone(), Role::Value));
                out.push((share, Role::Word));
                used += need;
            }
            out
        }
        Shape::Words(parts) => fit_parts(parts, room),
    }
}

/// The width of a mark.
const MARK_W: usize = 10;

/// How a column stands in the layout, said after its name.
pub fn mark(layout: &ColumnLayout, col: usize) -> &'static str {
    if layout.hidden.contains(&col) {
        "  (hidden)"
    } else if layout.pinned.contains(&col) {
        "  (pinned)"
    } else {
        ""
    }
}

/// The widths of the list's columns in a pane `room` cells wide (inside the borders):
/// the name, the values and the shape. The shape is cut, then left out, before the name
/// is cut.
pub fn widths(name_need: usize, values_w: usize, shape_need: usize, room: usize) -> Widths {
    let name_need = name_need.clamp(width("column"), NAME_MAX);
    // A space at either end, two between columns.
    let rest = 2 + KIND_W + 2 + EMPTY_W + 2 + values_w;
    let fixed = 1 + rest + 1;
    let shape = shape_need.min(room.saturating_sub(fixed + name_need + 2));
    let shape = if shape < SHAPE_MIN.min(shape_need.max(1)) || shape_need == 0 {
        0
    } else {
        shape
    };
    let name = if fixed + name_need <= room {
        name_need
    } else {
        room.saturating_sub(fixed).max(NAME_MIN.min(name_need))
    };
    let inner = fixed + name + if shape > 0 { 2 + shape } else { 0 };
    Widths {
        name,
        values: values_w,
        shape,
        inner,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Widths {
    pub name: usize,
    pub values: usize,
    pub shape: usize,
    /// Inside the borders.
    pub inner: usize,
}

/// The keys of the list, for the key bar, by how much each is needed (the bar leaves
/// out the lowest first in a narrow pane).
pub fn key_bar(searching: bool) -> Vec<(&'static str, &'static str, u8)> {
    if searching {
        vec![
            ("type", "Search", 9),
            ("↑ ↓", "Navigate", 5),
            ("Enter", "Jump to column", 8),
            ("Tab", "Hide or show", 7),
            ("Esc", "Exit search", 10),
        ]
    } else {
        vec![
            ("/", "Search", 2),
            ("j / k", "Navigate", 1),
            ("Enter", "Go to", 9),
            ("Space", "Hide or show", 8),
            ("!", "Pin", 3),
            ("a", "Show all", 6),
            ("e", "Info", 5),
            ("Esc", "Close", 10),
        ]
    }
}

impl App {
    /// `i`: the column list, with as many lines read as [`OPEN_BUDGET`] allows.
    pub fn open_columns_list(&mut self) {
        self.build_columns_profile();
        self.read_columns(OPEN_BUDGET);
        // While some line is unread its shape may need any width: the list takes the
        // widest at once, so it does not grow under the user's eyes.
        self.columns_view.wide = self.columns_unread();
        self.mode = Mode::ColumnsView;
    }

    /// What the line of column `col` shows, once it is read for this view.
    pub fn column_glance(&self, col: usize) -> Option<&Glance> {
        let name = self.headers.get(col)?;
        let (version, chosen, glance) = self.columns_view.read.get(&col)?;
        (*version == self.view_version && *chosen == self.info.chosen.get(name).copied())
            .then_some(glance)
    }

    fn columns_unread(&self) -> bool {
        (0..self.columns_view.profile.len())
            .filter(|col| !self.layout.folded.contains(col))
            .any(|col| self.column_glance(col).is_none())
    }

    /// Reads the lines not read yet, those on screen first, until `budget` is spent (one
    /// line at least). Returns whether it read any.
    pub fn read_columns(&mut self, budget: Duration) -> bool {
        let start = Instant::now();
        let (from, shown) = self.columns_view.on_screen;
        let order: Vec<usize> = self
            .columns_view
            .filtered
            .iter()
            .skip(from)
            .take(shown)
            .copied()
            .chain(0..self.columns_view.profile.len())
            .collect();
        let mut done = false;
        for col in order {
            if self.column_glance(col).is_some() || self.layout.folded.contains(&col) {
                continue;
            }
            if done && start.elapsed() >= budget {
                break;
            }
            let kind = self.column_kind(col);
            let Some(series) = self
                .view
                .get_columns()
                .get(col)
                .map(|c| c.as_materialized_series().clone())
            else {
                continue;
            };
            // A map's keys are counted by the reader, which reads every row once and
            // keeps what it found; a large map is read off the screen's thread, and its
            // line waits for it.
            let line = if kind == Kind::Map && !self.groupby.active {
                match self.map_read(col, crate::maps::Then::List) {
                    Some(read) => map_glance(&series, read.keys.len()),
                    None => continue,
                }
            } else {
                glance(&series, kind)
            };
            let chosen = self.info.chosen.get(&self.headers[col]).copied();
            self.columns_view
                .read
                .insert(col, (self.view_version, chosen, line));
            done = true;
        }
        done
    }

    /// While the event loop waits for a key: reads more lines of the open list. Returns
    /// whether there is something new to draw.
    pub fn columns_tick(&mut self) -> bool {
        self.mode == Mode::ColumnsView && self.columns_unread() && self.read_columns(TICK_BUDGET)
    }

    /// The view changed under the open list (a request from `cuadro ctl`): read it
    /// again, with the narrowing and the cursor kept.
    fn refresh_columns_list(&mut self) {
        let cv = &self.columns_view;
        if cv.version == self.view_version && cv.profile.len() == self.headers.len() {
            return;
        }
        let (query, searching, at) = (cv.query.clone(), cv.searching, cv.state.selected());
        self.build_columns_profile();
        self.columns_view.query = query;
        self.filter_columns_profile();
        self.columns_view.searching = searching;
        if !self.columns_view.filtered.is_empty() {
            self.columns_view.state.select(at);
        }
        self.read_columns(OPEN_BUDGET);
    }

    /// `a` in the list: every hidden column shown again, each where it was. A key
    /// column of a closed map stays folded away with its map.
    pub fn show_all_columns(&mut self) {
        let hidden = self.layout.hidden_shown();
        let n = hidden.len();
        if n == 0 {
            self.status = Some(" No column is hidden ".to_string());
            return;
        }
        for col in hidden {
            self.show_column(col);
        }
        let columns = if n == 1 { "column" } else { "columns" };
        self.status = Some(format!(" ✓ Showing {n} hidden {columns} again "));
    }
}

/// Draws the list over `area` (the table's), as wide as its lines need.
pub fn render(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect) {
    // Inside the table's frame: never over its top border and title, or its bottom.
    let area = Rect {
        y: area.y + 1,
        height: area.height.saturating_sub(2),
        ..area
    };
    app.refresh_columns_list();
    let rows = app.columns_view.rows;
    // A column folded away by a map is not in the list.
    let total = (0..app.columns_view.profile.len())
        .filter(|c| !app.layout.folded.contains(c))
        .count();
    let names: Vec<(String, &'static str)> = app
        .columns_view
        .profile
        .iter()
        .enumerate()
        .map(|(col, p)| (p.name.clone(), mark(&app.layout, col)))
        .collect();
    // Measured on every column, not only the narrowed ones, so the list keeps its size
    // while a name is typed; and with room for a mark, so hiding or showing a column
    // does not move the list.
    let name_need = names.iter().map(|(n, _)| width(n)).max().unwrap_or(0) + MARK_W;
    let values_w = width(&count(rows)).max(width("values"));
    let shape_need = if app.columns_view.wide {
        SHAPE_MAX
    } else {
        (0..app.columns_view.profile.len())
            .filter_map(|col| app.column_glance(col))
            .map(|g| natural_width(&g.shape))
            .max()
            .unwrap_or(0)
            .min(SHAPE_MAX)
    };
    let room = area.width.saturating_sub(2) as usize;
    let w = widths(name_need, values_w, shape_need, room);

    let shown = app.columns_view.filtered.len();
    let title = if shown == total {
        format!(" Columns · {} rows ", count(rows))
    } else {
        format!(
            " Columns · {} of {} · {} rows ",
            count(shown),
            count(total),
            count(rows)
        )
    };
    // A cut result says so last, as the table's status line does.
    let cut_notice = app
        .partial
        .then(|| format!("first {} rows only ", count(app.df.height())));
    let title_w = width(&title) + cut_notice.as_deref().map_or(0, |c| 2 + width(c));
    let width_needed = (w.inner.max(title_w + 2) + 2) as u16;
    let height_needed = (total + 3) as u16;
    let (pw, ph) = (width_needed.min(area.width), height_needed.min(area.height));
    let popup = Rect {
        x: area.x + area.width.saturating_sub(pw) / 2,
        y: area.y + area.height.saturating_sub(ph) / 2,
        width: pw,
        height: ph,
    };
    let page = (ph.saturating_sub(3) as usize).max(1);

    // The cursor stays on a line, and on screen.
    let cv = &mut app.columns_view;
    let selected = match shown {
        0 => None,
        n => Some(cv.state.selected().unwrap_or(0).min(n - 1)),
    };
    cv.state.select(selected);
    let mut offset = cv.state.offset().min(shown.saturating_sub(page));
    if let Some(s) = selected {
        if s < offset {
            offset = s;
        } else if s >= offset + page {
            offset = s + 1 - page;
        }
    }
    *cv.state.offset_mut() = offset;
    cv.on_screen = (offset, page);

    let inner_w = popup.width.saturating_sub(2) as usize;
    let dim = Style::default().fg(theme.fg_dim);
    let plain = Style::default().fg(theme.fg);
    let head = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);
    let gap = |n: usize| Span::raw(" ".repeat(n));
    let mut text: Vec<Line> = Vec::new();
    let mut header = vec![
        gap(1),
        Span::styled(format!("{:<nw$}", "column", nw = w.name), head),
        gap(2),
        Span::styled(format!("{:<KIND_W$}", "kind"), head),
        gap(2),
        Span::styled(format!("{:>EMPTY_W$}", "empty"), head),
        gap(2),
        Span::styled(format!("{:>vw$}", "values", vw = w.values), head),
    ];
    if w.shape > 0 {
        header.push(gap(2));
        header.push(Span::styled("shape", head));
    }
    text.push(Line::from(header));

    let filtered: Vec<usize> = app
        .columns_view
        .filtered
        .iter()
        .skip(offset)
        .take(page)
        .copied()
        .collect();
    for (i, col) in filtered.into_iter().enumerate() {
        let at = offset + i;
        let (name, mark) = &names[col];
        let p = &app.columns_view.profile[col];
        let hidden = app.layout.hidden.contains(&col);
        let name_style = if hidden {
            Style::default().fg(theme.fg_muted)
        } else {
            plain
        };
        let name_cut = cut(name, w.name);
        let mark_cut = cut(mark, w.name.saturating_sub(width(&name_cut)));
        let pad = w.name.saturating_sub(width(&name_cut) + width(&mark_cut));
        let empty = if rows == 0 {
            String::new()
        } else {
            short_share(pct(p.null_count, rows))
        };
        let empty_style = if p.null_count > 0 { plain } else { dim };
        let glance = app.column_glance(col);
        let (kind, values) = match glance {
            Some(g) => (g.kind.label().to_string(), count(g.distinct)),
            None => ("…".to_string(), "…".to_string()),
        };
        let mut spans = vec![
            gap(1),
            Span::styled(name_cut, name_style),
            Span::styled(mark_cut, Style::default().fg(theme.warn)),
            gap(pad + 2),
            Span::styled(format!("{kind:<KIND_W$}"), dim),
            gap(2),
            Span::styled(format!("{empty:>EMPTY_W$}"), empty_style),
            gap(2),
            Span::styled(format!("{values:>vw$}", vw = w.values), plain),
        ];
        if let (Some(g), true) = (glance, w.shape > 0) {
            let parts = fit(&g.shape, w.shape);
            if !parts.is_empty() {
                spans.push(gap(2));
            }
            for (piece, role) in parts {
                let style = match role {
                    Role::Bar => Style::default().fg(theme.accent),
                    Role::Value => plain,
                    Role::Word => dim,
                };
                spans.push(Span::styled(piece, style));
            }
        }
        let used: usize = spans.iter().map(|s| width(&s.content)).sum();
        spans.push(gap(inner_w.saturating_sub(used)));
        let bg = if Some(at) == selected {
            theme.bg_sel
        } else if at % 2 == 1 {
            theme.bg_alt
        } else {
            theme.bg
        };
        text.push(Line::from(spans).style(Style::default().bg(bg)));
    }
    let query = &app.columns_view.query;
    if shown == 0 {
        text.push(Line::from(Span::styled(
            format!(" no column name holds “{query}”"),
            dim,
        )));
    }

    frame.render_widget(Clear, popup);
    let title_style = Style::default()
        .fg(theme.success)
        .add_modifier(Modifier::BOLD);
    let mut title = vec![Span::styled(title, title_style)];
    if let Some(notice) = cut_notice {
        title.push(Span::styled("· ", title_style));
        title.push(Span::styled(notice, Style::default().fg(theme.warn)));
    }
    let mut block = Block::default()
        .title(Line::from(title))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.info));
    if app.columns_view.searching {
        block = block.title_bottom(Line::from(format!(" /{query}_ ")).style(plain));
    } else if !query.is_empty() {
        block = block.title_bottom(Line::from(format!(" /{query} ")).style(dim));
    }
    // Where the lines on screen are, when they are not all of them.
    if shown > page {
        let last = (offset + page).min(shown);
        block = block.title_bottom(
            Line::from(format!(
                " {}–{} of {} ",
                count(offset + 1),
                count(last),
                count(shown)
            ))
            .style(dim)
            .right_aligned(),
        );
    }
    frame.render_widget(
        Paragraph::new(text)
            .block(block)
            .style(Style::default().bg(theme.bg).fg(theme.fg)),
        popup,
    );
}

#[cfg(test)]
#[path = "glance_tests.rs"]
mod tests;
