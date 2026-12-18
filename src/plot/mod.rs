//! Charts of the table, drawn in text cells.
//!
//! `p` draws the column under the cursor, whatever it holds: a number its histogram
//! ([`hist`]), a text or true/false column its bars ([`bars`]), a date its rows over time
//! ([`timeline`]). `v` in any chart picks a second column, and the chart becomes the
//! cross of the two ([`cross`]): two numbers a scatter ([`scatter`]), a number and a
//! text a box per value ([`boxes`]), a text and a number bars of the number, a date and
//! anything a time series. A block of columns gives the same charts. A chart owns its
//! state, keys and drawing; `App` holds it in `plot.chart` while `Mode::Plot`, and
//! [`PlotState::handle_key`] acts on what a key asks of the chart itself (another chart,
//! back one) before the caller acts on the [`Outcome`].
//!
//! The same keys mean the same in every chart: `v` versus, `m` the measure, `Tab`
//! another view of the same columns ([`Chart::views`]: a name per view, a drawing per
//! name), `Enter` keeps what the cursor reads as filters, `o` goes to a row of it,
//! `x` / `y` log scales, `Esc` back one chart, then closed.
//!
//! The numbers are taken out of the table once ([`data`]) and kept until the table's
//! view changes: the chart remembers `App::view_version` and reads the view again only
//! when that has moved. Bins and the Braille raster are kept too, until the axis, the
//! bins asked for or the size of the pane change.

pub mod bars;
pub mod boxes;
pub mod curve;
pub mod data;
pub mod draw;
pub mod grid;
pub mod hist;
pub mod keys;
pub mod ladder;
pub(crate) mod measure;
pub mod scale;
pub mod scatter;
pub mod table;
pub mod timeline;

pub use bars::Measure;

use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use polars::prelude::DataFrame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};
use std::collections::HashMap;

/// What a key asks of the caller.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    /// Add these filters on `col`, close the chart and say `what` the rows are.
    Filter {
        col: String,
        queries: Vec<String>,
        what: String,
    },
    /// Add these filters, each on its own column, close the chart and say `what` the
    /// rows are.
    Filters {
        filters: Vec<(String, String)>,
        what: String,
    },
    /// Put the table's cursor on this row of the view and close the chart.
    GoToRow(usize),
    Say(String),
    /// Put `text` on the clipboard and say `what` was copied.
    Copy {
        text: String,
        what: String,
    },
    /// The keys of a closed map: chart the key `key` of `map` as `p` charts its column,
    /// with `Esc` back to the keys.
    ChartKey {
        map: String,
        key: String,
    },
    /// The keys of a closed map: keep the rows whose map has `key`, and close.
    KeepKey {
        map: String,
        key: String,
    },
    /// The keys of a map keyed by data: open its rows view (`L`) with these filters on
    /// its key column, and close; `what` is the key or the range.
    KeyRows {
        map: String,
        filters: Vec<String>,
        what: String,
    },
    /// The elements of a list column: keep the rows whose list holds `element`.
    KeepElement {
        list: String,
        element: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Histogram {
        col: String,
    },
    Scatter {
        x: String,
        y: String,
    },
    /// `value` over `time`, a line per value of `by`; without `value`, rows counted.
    Timeline {
        time: String,
        value: Option<String>,
        by: Option<String>,
    },
    /// A bar per value of a text or true/false column.
    Bars {
        col: String,
    },
    /// A box per value of `by`, of the numbers of `value`.
    Boxes {
        value: String,
        by: String,
    },
    /// A grid of counts: a line per value of `rows`, a column per value of `cols`.
    Grid {
        rows: String,
        cols: String,
    },
    /// The keys of a closed map column: a bar per key ([`keys`]).
    Keys {
        map: String,
    },
}

impl Kind {
    /// The name a chart's settings are kept under.
    fn key(&self) -> String {
        match self {
            Kind::Histogram { col } => format!("histogram\u{1f}{col}"),
            Kind::Scatter { x, y } => format!("scatter\u{1f}{x}\u{1f}{y}"),
            Kind::Timeline { time, value, by } => format!(
                "timeline\u{1f}{time}\u{1f}{}\u{1f}{}",
                value.as_deref().unwrap_or_default(),
                by.as_deref().unwrap_or_default()
            ),
            Kind::Bars { col } => format!("bars\u{1f}{col}"),
            Kind::Boxes { value, by } => format!("boxes\u{1f}{value}\u{1f}{by}"),
            Kind::Grid { rows, cols } => format!("grid\u{1f}{rows}\u{1f}{cols}"),
            Kind::Keys { map } => format!("keys\u{1f}{map}"),
        }
    }

    /// The column `v` crosses with another: the one the chart was opened on.
    fn first(&self) -> &str {
        match self {
            Kind::Histogram { col } | Kind::Bars { col } | Kind::Keys { map: col } => col,
            Kind::Scatter { x, .. } => x,
            Kind::Timeline { time, .. } => time,
            Kind::Boxes { value, .. } => value,
            Kind::Grid { rows, .. } => rows,
        }
    }

    /// Every column the chart draws.
    fn columns(&self) -> Vec<&str> {
        match self {
            Kind::Histogram { col } | Kind::Bars { col } | Kind::Keys { map: col } => vec![col],
            Kind::Scatter { x, y } => vec![x, y],
            Kind::Timeline { time, value, by } => std::iter::once(time.as_str())
                .chain(value.as_deref())
                .chain(by.as_deref())
                .collect(),
            Kind::Boxes { value, by } => vec![value, by],
            Kind::Grid { rows, cols } => vec![rows, cols],
        }
    }
}

/// The chart of `first` crossed with `second` (the table "What `p` and `v` draw" of the
/// manual), with the measure of bars of a number. Says why not when there is none.
pub fn cross(
    view: &DataFrame,
    first: &str,
    second: &str,
) -> Result<(Kind, Option<Measure>), String> {
    use data::Kind as Col;
    let (a, b) = (
        data::column_kind(view, first),
        data::column_kind(view, second),
    );
    let number = |k: Col| matches!(k, Col::Number { .. });
    let time = |k: Col| matches!(k, Col::Date | Col::Datetime);
    let label = |k: Col| matches!(k, Col::Text | Col::Bool);
    let (f, s) = (first.to_string(), second.to_string());
    let timeline = |time: String, value: Option<String>, by: Option<String>| {
        data::timeline(view, &time, value.as_deref(), by.as_deref())?;
        Ok((Kind::Timeline { time, value, by }, None))
    };
    match (a, b) {
        _ if matches!(a, Col::Other) => {
            Err(format!("{first} holds lists or other values: no chart"))
        }
        _ if matches!(b, Col::Other) => {
            Err(format!("{second} holds lists or other values: no chart"))
        }
        (a, b) if number(a) && number(b) => Ok((Kind::Scatter { x: f, y: s }, None)),
        (a, b) if number(a) && label(b) => Ok((Kind::Boxes { value: f, by: s }, None)),
        (a, b) if label(a) && number(b) => Ok((Kind::Bars { col: f }, Some(Measure::Sum(s)))),
        (a, b) if number(a) && time(b) => timeline(s, Some(f), None),
        (a, b) if time(a) && number(b) => timeline(f, Some(s), None),
        (a, b) if label(a) && time(b) => timeline(s, None, Some(f)),
        (a, b) if time(a) && label(b) => timeline(f, None, Some(s)),
        (a, b) if label(a) && label(b) => Ok((Kind::Grid { rows: f, cols: s }, None)),
        _ => Err(format!(
            "{first} against {second}: two dates have no chart · pick a number or a text"
        )),
    }
}

/// How a chart was left, so that it opens again the same way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub log_x: bool,
    pub log_y: bool,
    pub zoom: i32,
    /// The start of the histogram bin the cursor was on.
    pub anchor: Option<f64>,
    /// The time the time series' cursor was on.
    pub at: Option<i64>,
    /// What the bars measure, and what they were last sorted by.
    pub measure: Measure,
    pub sort: Measure,
    /// The value the cursor of bars or boxes was on (its key).
    pub value: Option<String>,
    /// The view `Tab` was left on.
    pub view: usize,
    /// The step of rows counted over time `+` and `-` asked for.
    pub step: Option<timeline::Unit>,
    /// The weekday and hour the grid's cursor was on.
    pub grid: Option<(usize, usize)>,
    /// The cell of the grid of counts the cursor was on: its line's and column's keys.
    pub cell: Option<(String, String)>,
    /// The chart was open before: it opens on the view it was left on.
    pub seen: bool,
    /// The text column `b` picked (`Some(None)`: none), for a scatter's colours or a
    /// time series' lines.
    pub by: Option<Option<String>>,
    /// The kind of the column when `p` opened the chart: a chart left under another
    /// kind (before `t`) does not come back in its place.
    pub as_kind: Option<crate::kind::Kind>,
    /// The histogram's cutoffs (`c`), smallest first.
    pub cutoffs: Vec<f64>,
    /// The line of the table of percentiles the cursor was on.
    pub rung: Option<usize>,
    /// The histogram chose the log scale itself (how many times the median the largest
    /// value is): said in the status line until `x`, also when it opens again.
    pub auto_log: Option<f64>,
}

/// The open chart and how every chart was last left. Lives in `App::plot`.
#[derive(Default)]
pub struct PlotState {
    pub chart: Option<Chart>,
    pub kept: HashMap<String, Kept>,
}

impl PlotState {
    /// Open a chart of `kind`, as it was left the last time.
    pub fn open(&mut self, kind: Kind) {
        self.open_with(kind, None);
    }

    /// Open `p`'s chart of a number column whose kind is `as_kind`: as it was left
    /// under that kind, or fresh; bars of an id open on "values by rows".
    pub fn open_as(&mut self, kind: Kind, as_kind: crate::kind::Kind) {
        let kept = self
            .kept
            .get(&kind.key())
            .filter(|k| k.as_kind.map_or(true, |a| a == as_kind))
            .cloned();
        let kept = kept.unwrap_or_else(|| Kept {
            view: usize::from(
                as_kind == crate::kind::Kind::Id && matches!(kind, Kind::Bars { .. }),
            ),
            seen: as_kind == crate::kind::Kind::Id,
            ..Kept::default()
        });
        self.chart = Some(Chart::new(
            kind,
            Kept {
                as_kind: Some(as_kind),
                ..kept
            },
        ));
    }

    /// The open chart is drawn over `under`: `Esc` goes back to it.
    pub fn stack(&mut self, under: Chart) {
        if let Some(chart) = self.chart.as_mut() {
            chart.back = Some(Box::new(under));
        }
    }

    /// Open a chart of `kind` as it was left, measuring `measure` when one is given.
    pub fn open_with(&mut self, kind: Kind, measure: Option<Measure>) {
        self.chart = Some(self.fresh(kind, measure));
    }

    fn fresh(&self, kind: Kind, measure: Option<Measure>) -> Chart {
        let mut kept = self.kept.get(&kind.key()).cloned().unwrap_or_default();
        if let Some(measure) = measure {
            kept.measure = measure;
        }
        Chart::new(kind, kept)
    }

    /// Close the chart, keeping how it was left (and how the charts it came from were;
    /// the one on screen last, as it wins for a chart of the same columns).
    pub fn close(&mut self) {
        let mut chain = Vec::new();
        let mut next = self.chart.take();
        while let Some(mut chart) = next {
            next = chart.back.take().map(|b| *b);
            chain.push(chart);
        }
        for chart in chain.iter().rev() {
            chart.keep_in(&mut self.kept);
        }
    }

    /// A key for the open chart. Another chart (`v`) and back one (`Esc`) happen here;
    /// the rest is the caller's.
    pub fn handle_key(&mut self, key: &KeyEvent, view: &DataFrame, version: u64) -> Outcome {
        let Some(chart) = self.chart.as_mut() else {
            return Outcome::Close;
        };
        let outcome = chart.handle_key(key, view, version);
        match chart.request.take() {
            Some(Request::Open(kind, measure)) => {
                let mut next = self.fresh(kind, measure);
                next.back = self.chart.take().map(Box::new);
                self.chart = Some(next);
            }
            Some(Request::Back) => {
                if let Some(mut chart) = self.chart.take() {
                    chart.keep_in(&mut self.kept);
                    self.chart = chart.back.take().map(|b| *b);
                }
            }
            None => {}
        }
        outcome
    }
}

/// What a chart asks of [`PlotState`] after a key.
enum Request {
    /// Draw this chart, with `Esc` back to this one.
    Open(Kind, Option<Measure>),
    /// Back to the chart before.
    Back,
}

enum Data {
    Sample(data::Sample),
    Points(data::Points),
    Timeline(data::Timeline),
    Bars(data::Bars),
    Boxes(data::Boxes),
    Grid(grid::Cross),
    Keys(data::KeyBars),
}

/// What a list of columns is for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pick {
    /// `v`: the column to draw against.
    Versus,
    /// `m`: the number column the bars measure.
    Measure,
    /// `b`: the text column a scatter is coloured by, or a time series split by.
    By,
}

/// The first line of the list `b` opens on a chart already coloured or split: none.
const NONE_KEY: &str = "\u{1f}none";

/// The list `v` (or `m`) opens: columns, each with its kind, narrowed with `/`.
struct Picker {
    pick: Pick,
    /// Name and kind word.
    items: Vec<(String, String)>,
    /// The items the query leaves, as indices into `items`.
    shown: Vec<usize>,
    /// Into `shown`.
    cursor: usize,
    query: String,
    typing: bool,
}

impl Picker {
    fn new(pick: Pick, items: Vec<(String, String)>) -> Self {
        let shown = (0..items.len()).collect();
        Picker {
            pick,
            items,
            shown,
            cursor: 0,
            query: String::new(),
            typing: false,
        }
    }

    /// The columns that hold the query, the one named as typed first.
    fn narrow(&mut self) {
        let names = self.items.iter().map(|(name, _)| name.as_str());
        self.shown = crate::app::narrowed(names, &self.query);
        self.cursor = 0;
    }

    fn current(&self) -> Option<&str> {
        self.shown
            .get(self.cursor)
            .map(|i| self.items[*i].0.as_str())
    }

    fn move_by(&mut self, by: isize) {
        let last = self.shown.len().saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + by).clamp(0, last) as usize;
    }
}

pub struct Chart {
    pub kind: Kind,
    /// The number columns whose kind is id (the guess or `t`): never summed, so `m`
    /// leaves them out and `v` onto one from bars says why. Set by the caller.
    pub ids: Vec<String>,
    pub log_x: bool,
    pub log_y: bool,
    /// Steps of `+` (up) and `-` (down) from the automatic bins.
    zoom: i32,
    /// The histogram bin under the cursor.
    cursor: usize,
    /// The start of the bin the cursor was put on. When the bins change, the cursor
    /// goes to the bin holding this value, so it stays on the same values.
    anchor: Option<f64>,
    /// The scatter point under the crosshair, an index into the points.
    point: Option<usize>,
    picker: Option<Picker>,
    /// The chart this one was opened from with `v`; `Esc` goes back to it.
    back: Option<Box<Chart>>,
    /// `App::view_version` the data was read at.
    version: Option<u64>,
    data: Option<Result<Data, String>>,
    bins: Option<(hist::Spec, hist::Bins)>,
    raster: Option<scatter::Raster>,
    lines: Option<timeline::Raster>,
    /// The time series' cursor: a slot of `lines`.
    slot: usize,
    /// The start of the slot the cursor was put on; it stays on that time when the
    /// pane is resized.
    at: Option<i64>,
    /// Cells for the bars, on the last frame.
    room: usize,
    /// Cells of the scatter's plot, on the last frame.
    plot: (u16, u16),
    /// What the bars measure, and what they are ordered by (`s`).
    measure: Measure,
    sort: Measure,
    /// The numbers of the measure's column, per value of the bars.
    measured: Option<bars::Measured>,
    /// The bars' values in the order they are drawn: indices into the counts.
    order: Vec<usize>,
    /// The key of the bar or box under the cursor; `None` before it is put anywhere.
    value: Option<String>,
    /// Lines of bars or boxes the pane had room for, on the last frame.
    lines_room: usize,
    /// The view `Tab` is on: an index into [`Chart::views`].
    view: usize,
    request: Option<Request>,
    /// The step of rows counted over time, asked for with `+` and `-`.
    step: Option<timeline::Unit>,
    /// The weekday and hour under the grid's cursor.
    grid: Option<(usize, usize)>,
    /// The share curve of the histogram's column, or why there is none.
    curve: Option<Result<curve::Curve, String>>,
    /// Columns of the share curve, on the last frame.
    curve_w: u16,
    /// Where the chart was drawn last, so `Y` copies it at that size.
    area: Rect,
    /// The cell of the grid of counts under the cursor: its line's and column's keys.
    cell: Option<(String, String)>,
    /// The numbers of the grid's measure, per cell.
    grid_numbers: Option<grid::Numbers>,
    /// The first column and line of the grid drawn, and how many of each fitted, on
    /// the last frame.
    grid_window: ((usize, usize), (usize, usize)),
    /// Whether the chart was open before (see [`Kept::seen`]).
    seen: bool,
    /// The kind of the column `p` opened it for (see [`Kept::as_kind`]).
    as_kind: Option<crate::kind::Kind>,
    /// The key of the chart as it was opened, before `b` changed it: how it is left
    /// is kept under this name too.
    origin: String,
    /// What `b` picked (see [`Kept::by`]).
    asked_by: Option<Option<String>>,
    /// The text column the scatter's dots are coloured by.
    by: Option<String>,
    colours: Option<Result<scatter::Colours, String>>,
    /// The scatter's ranges of the first number, for the axis and room they were made for.
    ranges: Option<((bool, usize), Vec<scatter::Range>)>,
    /// The rank correlation of the scatter's two numbers, once worked out.
    rank: Option<Option<f64>>,
    /// The box being drawn over the scatter: the cell it started at and the cell it
    /// has grown to.
    boxsel: Option<((u16, u16), (u16, u16))>,
    /// The histogram's cutoffs (`c`), smallest first, and the one `j` / `k` picked.
    cutoffs: Vec<f64>,
    cut_at: Option<usize>,
    /// The value of a cutoff being typed after `c`.
    asking: Option<String>,
    /// The line of the table of percentiles under the cursor: an index into
    /// [`ladder::RUNGS`].
    rung: usize,
    /// The running sums of the sample, for shares of the sum (`None` inside: none).
    sums: Option<Option<Vec<f64>>>,
    /// Every row of the table while a filter leaves fewer, set by the caller.
    all: Option<AllRows>,
    /// The chart chose the log scale itself, for a long tail: the status line says so.
    auto_log: Option<f64>,
    /// The first line of the keys of a map drawn, on the last frame.
    top: usize,
}

/// The histogram's column over every row of the table, beside the filtered rows.
pub struct AllRows {
    pub col: String,
    pub sample: data::Sample,
    pub sums: Option<Vec<f64>>,
    /// A filter is on this column itself: its rows are a slice of all rows by their
    /// values, so the histogram does not draw all rows behind them.
    pub own: bool,
    /// What they are called: `all rows`, or `first 3,000 rows` of a cut result.
    pub name: String,
}

/// The most cutoffs a histogram lists.
const MAX_CUTOFFS: usize = 6;
/// The lines the cutoffs take under a histogram: the longest list and its header.
const CUTOFF_LINES: u16 = MAX_CUTOFFS as u16 + 1;
/// The fewest lines of bars a histogram keeps beside its cutoffs.
const MIN_BARS: u16 = 6;
/// The largest value from this many times the median up opens the histogram on a log
/// scale.
const LONG_TAIL: f64 = 50.0;

/// The smallest and the largest of some values.
type Span = (f64, f64);

/// The share of values with one row from which bars open on "values by rows".
const ONCE_SHARE: f64 = 0.9;

/// The shades of the grid of weekday by hour: none, then quarters of the fullest cell.
const SHADES: [&str; 5] = ["·", "░", "▒", "▓", "█"];

/// Bars a histogram is given before it has been drawn once (in tests).
const DEFAULT_ROOM: usize = 80;
const DEFAULT_PLOT: (u16, u16) = (60, 20);
/// Lines of bars or boxes before the chart has been drawn once (in tests).
const DEFAULT_LINES: usize = 20;
/// Columns of the share curve, and the size `Y` draws at, before the chart has been
/// drawn once (in tests).
const DEFAULT_CURVE: u16 = 60;
const DEFAULT_AREA: Rect = Rect::new(0, 0, 100, 25);

impl Chart {
    pub fn new(mut kind: Kind, kept: Kept) -> Self {
        let origin = kind.key();
        let mut by = None;
        match (&mut kind, &kept.by) {
            (Kind::Timeline { by: split, .. }, Some(asked)) => *split = asked.clone(),
            (Kind::Scatter { .. }, Some(asked)) => by = asked.clone(),
            _ => {}
        }
        Chart {
            kind,
            log_x: kept.log_x,
            log_y: kept.log_y,
            zoom: kept.zoom,
            cursor: 0,
            anchor: kept.anchor,
            point: None,
            picker: None,
            back: None,
            version: None,
            data: None,
            bins: None,
            raster: None,
            lines: None,
            slot: 0,
            at: kept.at,
            room: 0,
            plot: (0, 0),
            measure: kept.measure,
            sort: kept.sort,
            measured: None,
            order: Vec::new(),
            value: kept.value,
            lines_room: 0,
            view: kept.view,
            request: None,
            step: kept.step,
            grid: kept.grid,
            curve: None,
            curve_w: 0,
            area: Rect::default(),
            cell: kept.cell,
            grid_numbers: None,
            grid_window: ((0, 0), (0, 0)),
            seen: kept.seen,
            as_kind: kept.as_kind,
            origin,
            asked_by: kept.by,
            by,
            colours: None,
            ranges: None,
            rank: None,
            boxsel: None,
            ids: Vec::new(),
            cutoffs: kept.cutoffs,
            cut_at: None,
            asking: None,
            rung: kept.rung.unwrap_or(6),
            sums: None,
            all: None,
            auto_log: kept.auto_log,
            top: 0,
        }
    }

    fn kept(&self) -> Kept {
        Kept {
            log_x: self.log_x,
            log_y: self.log_y,
            zoom: self.zoom,
            anchor: self.anchor,
            at: self.at,
            measure: self.measure.clone(),
            sort: self.sort.clone(),
            value: self.value.clone(),
            view: self.view,
            step: self.step,
            grid: self.grid,
            cell: self.cell.clone(),
            seen: true,
            by: self.asked_by.clone(),
            as_kind: self.as_kind,
            cutoffs: self.cutoffs.clone(),
            rung: Some(self.rung),
            auto_log: self.auto_log,
        }
    }

    /// Keep how the chart was left, under its name and the name it was opened with.
    fn keep_in(&self, kept: &mut HashMap<String, Kept>) {
        kept.insert(self.kind.key(), self.kept());
        if self.origin != self.kind.key() {
            kept.insert(self.origin.clone(), self.kept());
        }
    }

    /// The names of the chart's views, in the order `Tab` goes through them. A chart
    /// with one view has none: `Tab` says so. A new view is a name here and its drawing
    /// in `render`.
    pub fn views(&self) -> &'static [&'static str] {
        match &self.kind {
            Kind::Boxes { .. } => &["Box per value", "Histogram per value"],
            Kind::Scatter { .. } => &["Scatter", "Median in ranges"],
            Kind::Bars { .. } => &["Bars", "Values by rows"],
            Kind::Grid { .. } => &[
                "Grid",
                "Share of the row",
                "Share of the column",
                "Share of all",
            ],
            Kind::Histogram { .. } => &["Histogram", "Percentiles", "Share curve", "Running total"],
            Kind::Keys { .. } => self.key_views(),
            Kind::Timeline {
                value: None,
                by: Some(_),
                ..
            } => &["Rows", "Share of the period"],
            Kind::Timeline {
                value: None,
                by: None,
                ..
            } if self.timeline().is_some_and(|t| !t.date_only) => {
                &["Rows over time", "Weekday by hour"]
            }
            _ => &[],
        }
    }

    /// The view on screen is the one named `name`.
    fn on(&self, name: &str) -> bool {
        self.view_name() == Some(name)
    }

    /// The name of the view on screen.
    fn view_name(&self) -> Option<&'static str> {
        self.views().get(self.view).copied()
    }

    /// The list `v` or `m` opened has the keys and is being typed into.
    pub fn is_typing(&self) -> bool {
        self.picker.as_ref().is_some_and(|p| p.typing) || self.asking.is_some()
    }

    /// Read the view again if it changed since the data was taken.
    pub fn sync(&mut self, view: &DataFrame, version: u64) {
        if self.version == Some(version) && self.data.is_some() {
            return;
        }
        self.version = Some(version);
        self.bins = None;
        self.raster = None;
        self.lines = None;
        self.curve = None;
        self.colours = None;
        self.ranges = None;
        self.rank = None;
        self.boxsel = None;
        self.sums = None;
        self.data = Some(match &self.kind {
            Kind::Histogram { col } => data::sample(view, col).map(Data::Sample),
            Kind::Scatter { x, y } => data::points(view, x, y).map(Data::Points),
            Kind::Timeline { time, value, by } => {
                data::timeline(view, time, value.as_deref(), by.as_deref()).map(Data::Timeline)
            }
            Kind::Bars { col } => data::bars(view, col).map(Data::Bars),
            Kind::Boxes { value, by } => data::boxes(view, value, by).map(Data::Boxes),
            Kind::Grid { rows, cols } => grid::cross(view, rows, cols).map(Data::Grid),
            // Given by the app (`set_keys`), from what the map's reader keeps.
            Kind::Keys { map } => Err(format!("The keys of {map} are being counted")),
        });
        self.order_bars(view);
        self.grid_numbers = None;
        self.remeasure(view);
        // Bars opened for the first time on a column where almost every value appears
        // once open on how many values have one row, two rows and so on.
        if let (false, Measure::Rows, Some(Ok(Data::Bars(b)))) =
            (self.seen, &self.measure, &self.data)
        {
            if bars::once_share(&b.counts) >= ONCE_SHARE {
                self.view = 1;
            }
        }
        // A histogram opened for the first time on a long tail opens on a log scale.
        if let (false, Some(Ok(Data::Sample(s)))) = (self.seen, &self.data) {
            if let Some(times) = long_tail(&s.sorted) {
                self.log_x = true;
                self.auto_log = Some(times);
            }
        }
        self.seen = true;
        let points = match &self.data {
            Some(Ok(Data::Points(p))) => p.x.len(),
            _ => 0,
        };
        if self.point.is_some_and(|p| p >= points) {
            self.point = None;
        }
    }

    /// The colours of the scatter's points, when `b` picked a column and they are not
    /// worked out yet.
    fn colour(&mut self, view: &DataFrame) {
        let (Some(by), None, Some(Ok(Data::Points(points)))) =
            (&self.by, &self.colours, &self.data)
        else {
            return;
        };
        self.colours = Some(scatter::colours(view, points, by));
    }

    /// Why the chart cannot be drawn, if it cannot.
    pub fn problem(&self) -> Option<&str> {
        match &self.data {
            Some(Err(why)) => Some(why),
            _ => None,
        }
    }

    fn sample(&self) -> Option<&data::Sample> {
        match &self.data {
            Some(Ok(Data::Sample(s))) => Some(s),
            _ => None,
        }
    }

    fn points(&self) -> Option<&data::Points> {
        match &self.data {
            Some(Ok(Data::Points(p))) => Some(p),
            _ => None,
        }
    }

    /// The histogram's bins for the axis, zoom and room of now.
    pub fn bins(&mut self) -> Option<&hist::Bins> {
        let Some(Ok(Data::Sample(sample))) = &self.data else {
            return None;
        };
        let spec = hist::Spec {
            log: self.log_x,
            zoom: self.zoom,
            room: if self.room == 0 {
                DEFAULT_ROOM
            } else {
                self.room
            },
        };
        if self.bins.as_ref().map(|b| b.0) != Some(spec) {
            let bins = hist::build(sample, spec);
            let anchor = self
                .anchor
                .unwrap_or_else(|| hist::percentile(&sample.sorted, 50.0));
            self.cursor = bins.bin_of(anchor);
            if self.anchor.is_none() {
                self.anchor = Some(bins.edges[self.cursor]);
            }
            self.bins = Some((spec, bins));
        }
        let bins = &self.bins.as_ref()?.1;
        self.cursor = self.cursor.min(bins.len() - 1);
        Some(bins)
    }

    /// The bin under the cursor.
    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The share curve of the histogram's column, or why there is none.
    fn curve(&mut self) -> Option<&Result<curve::Curve, String>> {
        if self.curve.is_none() {
            let sample = self.sample()?;
            let empty = sample.empty;
            let curve = curve::curve(&sample.sorted).map(|mut c| {
                c.empty = empty;
                c
            });
            self.curve = Some(curve);
        }
        self.curve.as_ref()
    }

    /// The value the share curve is cut at: the one the cursor was put on, or at
    /// first the median.
    fn cut(&self) -> f64 {
        self.anchor.unwrap_or_else(|| {
            self.sample()
                .map_or(0.0, |s| hist::percentile(&s.sorted, 50.0))
        })
    }

    /// After `Tab`: the new view's cursor on what the last one was on. The bins hold
    /// the value the curve was cut at; the grid the weekday and hour of the time.
    fn enter_view(&mut self) {
        match self.kind {
            // The curve is cut where the bin under the cursor starts, unless the value
            // the cursor was put on lies in that bin already.
            Kind::Histogram { .. } if self.on("Share curve") => {
                let (cursor, anchor) = (self.cursor, self.anchor);
                let edge = self.bins().and_then(|bins| {
                    let inside = anchor.is_some_and(|a| bins.holds(cursor, a));
                    (!inside).then(|| bins.edges[cursor])
                });
                if edge.is_some() {
                    self.anchor = edge;
                }
            }
            // The table opens on the first percentile at or above the cursor's bin.
            Kind::Histogram { .. } if self.on("Percentiles") => {
                let from = self.anchor.unwrap_or(f64::NEG_INFINITY);
                let rungs = self.rungs();
                let first = rungs
                    .iter()
                    .copied()
                    .find(|r| self.rung_value_at(*r).is_some_and(|v| v >= from));
                if let Some(r) = first.or(rungs.last().copied()) {
                    self.rung = r;
                }
            }
            Kind::Histogram { .. } if !self.on("Share curve") => {
                if let Some(anchor) = self.anchor {
                    if let Some(at) = self.bins().map(|b| b.bin_of(anchor)) {
                        self.cursor = at;
                    }
                }
            }
            // How many rows the bar under the cursor has: its line of values by rows.
            Kind::Bars { .. } if self.on("Values by rows") => {
                let lines = self.bar_lines();
                let keys: Vec<&str> = lines.iter().map(|l| l.key.as_str()).collect();
                if let Some(line) = lines.get(self.cursor_in(&keys)) {
                    if line.key != bars::OTHER_KEY {
                        self.anchor = Some(line.rows as f64);
                    }
                }
            }
            // The ranges open on the one holding the crosshair's point.
            Kind::Scatter { .. } if self.on("Median in ranges") => {
                let at = self.point.and_then(|i| self.points().map(|p| p.x[i]));
                if at.is_some() {
                    self.anchor = at;
                }
            }
            Kind::Timeline { .. } if self.on("Weekday by hour") => {
                let slot = self.slot;
                let at = self
                    .at
                    .or_else(|| self.lines().and_then(|l| l.slots.get(slot).map(|s| s.from)));
                self.grid = at.map(timeline::weekday_hour);
            }
            _ => {}
        }
    }

    /// The scatter's points laid over the plot of now.
    fn raster(&mut self) -> Option<&scatter::Raster> {
        let Some(Ok(Data::Points(points))) = &self.data else {
            return None;
        };
        let (w, h) = if self.plot.0 == 0 {
            DEFAULT_PLOT
        } else {
            self.plot
        };
        let fresh = self
            .raster
            .as_ref()
            .is_some_and(|r| (r.w, r.h, r.log_x, r.log_y) == (w, h, self.log_x, self.log_y));
        if !fresh {
            self.raster = Some(scatter::raster(points, w, h, self.log_x, self.log_y));
        }
        let raster = self.raster.as_ref()?;
        if self.point.is_none() {
            self.point = scatter::nearest(&raster.dots, (raster.w as u32, raster.h as u32 * 2));
        }
        Some(raster)
    }

    fn timeline(&self) -> Option<&data::Timeline> {
        match &self.data {
            Some(Ok(Data::Timeline(t))) => Some(t),
            _ => None,
        }
    }

    /// The time series laid over the plot of now, the cursor on a slot of it.
    fn lines(&mut self) -> Option<&timeline::Raster> {
        let Some(Ok(Data::Timeline(tl))) = &self.data else {
            return None;
        };
        let (w, h) = if self.plot.0 == 0 {
            DEFAULT_PLOT
        } else {
            self.plot
        };
        let share = self.on("Share of the period");
        let fresh = self.lines.as_ref().is_some_and(|r| {
            (r.w, r.h, r.log_y, r.asked, r.share) == (w, h, self.log_y, self.step, share)
        });
        if !fresh {
            let lines = timeline::raster(tl, w, h, self.log_y, self.step, share);
            // On the slot holding the time it was on; at first, the latest.
            self.slot = match self.at {
                Some(at) => lines.slots.iter().rposition(|s| s.from <= at).unwrap_or(0),
                None => lines.slots.len().saturating_sub(1),
            };
            self.lines = Some(lines);
        }
        let lines = self.lines.as_ref()?;
        self.slot = self.slot.min(lines.slots.len().saturating_sub(1));
        Some(lines)
    }

    /// The time series' slot under the cursor.
    #[cfg(test)]
    pub fn slot(&self) -> usize {
        self.slot
    }

    /// The scatter point under the crosshair.
    #[cfg(test)]
    pub fn point(&self) -> Option<usize> {
        self.point
    }

    pub fn handle_key(&mut self, key: &KeyEvent, view: &DataFrame, version: u64) -> Outcome {
        self.sync(view, version);
        if self.picker.is_some() {
            return self.picker_key(key, view);
        }
        if self.boxsel.is_some() {
            return self.box_key(key);
        }
        if self.asking.is_some() {
            return self.ask_key(key);
        }
        match key.code {
            KeyCode::Esc if self.back.is_some() => {
                self.request = Some(Request::Back);
                Outcome::Stay
            }
            KeyCode::Esc | KeyCode::Char('p') => Outcome::Close,
            KeyCode::Char('v' | 'b') if matches!(self.kind, Kind::Keys { .. }) => Outcome::Say(
                match self.keys_of() {
                    data::KeysOf::Map => {
                        " The keys are not a column to draw against: Enter charts the key "
                    }
                    data::KeysOf::Data { .. } => {
                        " The keys are not a column to draw against: Enter opens a key's rows "
                    }
                    data::KeysOf::List => {
                        " The elements are not a column to draw against: Enter keeps their rows "
                    }
                }
                .to_string(),
            ),
            KeyCode::Char('v') => self.versus(view),
            KeyCode::Char('b') => self.by_list(view),
            KeyCode::Tab => {
                let n = self.views().len();
                if n < 2 {
                    return Outcome::Say(" This chart has one view ".to_string());
                }
                self.view = (self.view + 1) % n;
                self.enter_view();
                Outcome::Stay
            }
            KeyCode::Char('Y') => self.copy_text(view, version),
            KeyCode::Char('M') => self.copy_table(),
            // Time runs straight; bars start at zero; the share curve's axes are shares.
            KeyCode::Char('x')
                if matches!(
                    self.kind,
                    Kind::Timeline { .. }
                        | Kind::Bars { .. }
                        | Kind::Grid { .. }
                        | Kind::Keys { .. }
                ) || self.on("Share curve")
                    || self.on("Percentiles") =>
            {
                Outcome::Stay
            }
            KeyCode::Char('x') => {
                self.log_x = !self.log_x;
                self.zoom = 0;
                self.auto_log = None;
                Outcome::Stay
            }
            // Bars and boxes have no scale up the side; shares and the grid neither.
            KeyCode::Char('y')
                if matches!(
                    self.kind,
                    Kind::Bars { .. } | Kind::Boxes { .. } | Kind::Grid { .. } | Kind::Keys { .. }
                ) || self.on("Running total")
                    || self.on("Share curve")
                    || self.on("Percentiles")
                    || self.on("Share of the period")
                    || self.on("Weekday by hour") =>
            {
                Outcome::Stay
            }
            KeyCode::Char('y') => {
                self.log_y = !self.log_y;
                Outcome::Stay
            }
            _ => match self.kind.clone() {
                Kind::Histogram { col } => self.histogram_key(key, &col, view),
                Kind::Scatter { x, .. } => self.scatter_key(key, &x),
                Kind::Timeline { time, .. } => self.timeline_key(key, &time),
                Kind::Bars { col } => self.bars_key(key, &col, view),
                Kind::Boxes { by, .. } => self.boxes_key(key, &by),
                Kind::Grid { rows, cols } => self.grid_key(key, &rows, &cols, view),
                Kind::Keys { map } => self.keys_key(key, &map),
            },
        }
    }

    /// `v`: the list of the other columns, to draw this one against.
    fn versus(&mut self, view: &DataFrame) -> Outcome {
        let own = self.kind.columns();
        let names: Vec<String> = view
            .get_column_names()
            .iter()
            .map(|n| n.to_string())
            .filter(|n| !own.contains(&n.as_str()))
            .filter(|n| !matches!(data::column_kind(view, n), data::Kind::Other))
            .collect();
        if names.is_empty() {
            return Outcome::Say(format!(
                " ✗ No other column to draw against {} ",
                self.kind.first()
            ));
        }
        let items = data::ids_last(names)
            .into_iter()
            .map(|n| {
                let word = data::kind_word(data::column_kind(view, &n));
                (n, word.to_string())
            })
            .collect();
        self.picker = Some(Picker::new(Pick::Versus, items));
        Outcome::Stay
    }

    fn timeline_key(&mut self, key: &KeyEvent, time: &str) -> Outcome {
        if self.on("Weekday by hour") {
            return self.week_key(key);
        }
        if matches!(key.code, KeyCode::Char('+' | '=' | '-')) {
            return self.change_step(key.code != KeyCode::Char('-'));
        }
        let slot = self.slot;
        let date_only = self.timeline().is_some_and(|t| t.date_only);
        let Some(lines) = self.lines() else {
            return Outcome::Stay;
        };
        let last = lines.slots.len().saturating_sub(1);
        let here = lines.slots.get(slot);
        let to = match key.code {
            KeyCode::Char('h') | KeyCode::Left => slot.saturating_sub(1),
            KeyCode::Char('l') | KeyCode::Right => (slot + 1).min(last),
            KeyCode::Char('g') | KeyCode::Home => 0,
            KeyCode::Char('G') | KeyCode::End => last,
            KeyCode::Char('o') => {
                return match here.and_then(|s| s.row) {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row at this time ".to_string()),
                }
            }
            KeyCode::Enter => {
                return match here {
                    Some(s) => keep_period(time, s, lines.unit, date_only),
                    None => Outcome::Stay,
                }
            }
            _ => return Outcome::Stay,
        };
        self.at = lines.slots.get(to).map(|s| s.from);
        self.slot = to;
        Outcome::Stay
    }

    /// `+` (`finer`) and `-`: the step rows are counted in. The cursor stays on its
    /// time; the status line names the step.
    fn change_step(&mut self, finer: bool) -> Outcome {
        let Some((t0, t1, date_only, counts)) = self
            .timeline()
            .map(|t| (t.t[0], t.t[t.t.len() - 1], t.date_only, t.counts))
        else {
            return Outcome::Stay;
        };
        if !counts {
            return Outcome::Say(
                " Each row is drawn at its own time: a step is for rows counted ".to_string(),
            );
        }
        let Some((now, w)) = self.lines().and_then(|l| Some((l.unit?, l.w))) else {
            return Outcome::Stay;
        };
        let Some(auto) = self.timeline().map(|tl| timeline::auto_unit(tl, w)) else {
            return Outcome::Stay;
        };
        match timeline::next_step(now, auto, finer, (t0, t1), 2 * w as usize, date_only) {
            // The step the room picks is no step asked for: it follows the pane.
            Some(next) => {
                self.step = (next != auto).then_some(next);
                Outcome::Stay
            }
            None if finer => Outcome::Say(match (now, date_only) {
                (timeline::Unit::Secs(timeline::MINUTE), _) => {
                    " A minute is the finest step ".to_string()
                }
                (timeline::Unit::Secs(timeline::DAY), true) => {
                    " A day is the finest step for dates ".to_string()
                }
                _ => " The pane has no room for a finer step ".to_string(),
            }),
            None => Outcome::Say(match now {
                timeline::Unit::Months(m) if m >= 1 => " A month is the longest step ".to_string(),
                _ => " The time span is too short for a longer step ".to_string(),
            }),
        }
    }

    /// The grid of weekday by hour: `h l` the hour, `j k` the day. A weekday and an
    /// hour are not one filter the filter line can write, so `Enter` says so and `o`
    /// goes to a row.
    fn week_key(&mut self, key: &KeyEvent) -> Outcome {
        let (d, h) = self.grid.unwrap_or((0, 0));
        let to = match key.code {
            KeyCode::Char('h') | KeyCode::Left => (d, h.saturating_sub(1)),
            KeyCode::Char('l') | KeyCode::Right => (d, (h + 1).min(23)),
            KeyCode::Char('k') | KeyCode::Up => (d.saturating_sub(1), h),
            KeyCode::Char('j') | KeyCode::Down => ((d + 1).min(6), h),
            KeyCode::Char('g') | KeyCode::Home => (d, 0),
            KeyCode::Char('G') | KeyCode::End => (d, 23),
            KeyCode::Enter => {
                return Outcome::Say(
                    " A weekday and an hour cannot be one filter · o goes to a row of it "
                        .to_string(),
                )
            }
            KeyCode::Char('o') => {
                let row = self
                    .timeline()
                    .and_then(|tl| timeline::week(tl).first_row[d][h]);
                return match row {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row at this weekday and hour ".to_string()),
                };
            }
            _ => return Outcome::Stay,
        };
        self.grid = Some(to);
        Outcome::Stay
    }

    fn histogram_key(&mut self, key: &KeyEvent, col: &str, view: &DataFrame) -> Outcome {
        if self.on("Share curve") {
            return self.curve_key(key, col, view);
        }
        if self.on("Percentiles") {
            return self.percentiles_key(key, col, view);
        }
        if let Some(outcome) = self.cutoff_key(key, col, view) {
            return outcome;
        }
        let running = self.on("Running total");
        let cursor = self.cursor;
        let Some(bins) = self.bins() else {
            return Outcome::Stay;
        };
        let last = bins.len() - 1;
        let move_to = |to: usize| Some(to.min(last));
        let to = match key.code {
            KeyCode::Char('h') | KeyCode::Left => move_to(cursor.saturating_sub(1)),
            KeyCode::Char('l') | KeyCode::Right => move_to(cursor + 1),
            KeyCode::Char('g') | KeyCode::Home => move_to(0),
            KeyCode::Char('G') | KeyCode::End => move_to(last),
            _ => None,
        };
        if let Some(to) = to {
            self.anchor = Some(bins.edges[to]);
            self.cursor = to;
            // The bin has the keys again: Enter keeps it, not the cutoff picked.
            self.cut_at = None;
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Char('+') | KeyCode::Char('=') => {
                if bins.finest {
                    return Outcome::Say(if bins.integer && !bins.scale.log {
                        " Each bin is one value already ".to_string()
                    } else {
                        " As many bins as the pane has room for ".to_string()
                    });
                }
                self.zoom += 1;
                Outcome::Stay
            }
            KeyCode::Char('-') => {
                if bins.len() == 1 {
                    return Outcome::Say(" One bin already ".to_string());
                }
                self.zoom -= 1;
                Outcome::Stay
            }
            // The running total reads the rows up to the bin: Enter keeps those.
            KeyCode::Enter if running => Outcome::Filter {
                col: col.to_string(),
                queries: vec![bins.below_filter(cursor)],
                what: format!("{col} {}", bins.below_text(cursor)),
            },
            KeyCode::Char('o') if running => {
                let first = data::values(view, col)
                    .unwrap_or_default()
                    .iter()
                    .position(|v| v.is_some_and(|v| bins.holds(bins.bin_of(v).min(cursor), v)));
                match first {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row up to this bin ".to_string()),
                }
            }
            KeyCode::Enter => Outcome::Filter {
                col: col.to_string(),
                queries: bins.bin_filters(cursor),
                what: format!("{col} {}", bins.range_label(cursor)),
            },
            KeyCode::Char('o') => {
                let first = data::values(view, col)
                    .unwrap_or_default()
                    .iter()
                    .position(|v| v.is_some_and(|v| bins.holds(cursor, v)));
                match first {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row in this bin ".to_string()),
                }
            }
            KeyCode::Char('>') => Outcome::Filter {
                col: col.to_string(),
                queries: vec![bins.above_filter(cursor)],
                what: format!(
                    "{col} at or above {}",
                    scale::exact_grouped(bins.edges[cursor])
                ),
            },
            KeyCode::Char('<') => Outcome::Filter {
                col: col.to_string(),
                queries: vec![bins.below_filter(cursor)],
                what: format!("{col} up to {}", bins.range_label(cursor)),
            },
            _ => Outcome::Stay,
        }
    }

    /// The share curve's keys: the cursor moves along the curve a column at a time, or
    /// to a share of rows of the ladder; `Enter` keeps the rows at or above the cut.
    fn curve_key(&mut self, key: &KeyEvent, col: &str, view: &DataFrame) -> Outcome {
        let w = match self.curve_w {
            0 => DEFAULT_CURVE,
            w => w,
        } as usize;
        let v = self.cut();
        let Some(Ok(curve)) = self.curve() else {
            return Outcome::Stay;
        };
        let to = match key.code {
            KeyCode::Char('h') | KeyCode::Left => curve.step(v, w, -1),
            KeyCode::Char('l') | KeyCode::Right => curve.step(v, w, 1),
            KeyCode::Char('g') | KeyCode::Home => curve.desc.first().copied(),
            KeyCode::Char('G') | KeyCode::End => curve.desc.last().copied(),
            KeyCode::Char(c @ '1'..='9') => {
                Some(curve.cut(curve::LADDER[c as usize - '1' as usize]))
            }
            KeyCode::Enter => {
                return Outcome::Filter {
                    col: col.to_string(),
                    queries: vec![format!(">= {}", scale::exact(v))],
                    what: format!("{col} at or above {}", scale::exact_grouped(v)),
                }
            }
            KeyCode::Char('o') => {
                let first = data::values(view, col)
                    .unwrap_or_default()
                    .iter()
                    .position(|x| x.is_some_and(|x| x >= v));
                return match first {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row at or above the cut ".to_string()),
                };
            }
            _ => None,
        };
        if let Some(to) = to {
            self.anchor = Some(to);
        }
        Outcome::Stay
    }

    fn picker_key(&mut self, key: &KeyEvent, view: &DataFrame) -> Outcome {
        let Some(picker) = self.picker.as_mut() else {
            return Outcome::Stay;
        };
        if picker.typing {
            match key.code {
                KeyCode::Esc => {
                    picker.typing = false;
                    picker.query.clear();
                    picker.narrow();
                }
                KeyCode::Enter => return self.pick(view),
                KeyCode::Down => picker.move_by(1),
                KeyCode::Up => picker.move_by(-1),
                KeyCode::Backspace => {
                    picker.query.pop();
                    picker.narrow();
                }
                KeyCode::Char(c) => {
                    picker.query.push(c);
                    picker.narrow();
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => picker.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => picker.move_by(-1),
            KeyCode::Char('g') | KeyCode::Home => picker.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => picker.move_by(isize::MAX),
            KeyCode::Char('/') => picker.typing = true,
            // Esc first undoes the narrowing, then closes the list.
            KeyCode::Esc if !picker.query.is_empty() => {
                picker.query.clear();
                picker.narrow();
            }
            KeyCode::Esc => self.picker = None,
            KeyCode::Char('p') => return Outcome::Close,
            KeyCode::Enter => return self.pick(view),
            _ => {}
        }
        Outcome::Stay
    }

    /// `Enter` in the list: draw against the column, or measure the bars with it.
    fn pick(&mut self, view: &DataFrame) -> Outcome {
        let Some(picker) = &self.picker else {
            return Outcome::Stay;
        };
        let Some(name) = picker.current().map(str::to_string) else {
            return Outcome::Say(" ✗ No column has that in its name ".to_string());
        };
        match picker.pick {
            Pick::Measure => {
                self.picker = None;
                self.measure = Measure::Sum(name);
                self.remeasure(view);
                Outcome::Stay
            }
            Pick::Versus => match cross(view, self.kind.first(), &name) {
                // Bars would sum the ids: nothing is drawn, the list stays.
                Ok((_, Some(Measure::Sum(s)))) if self.ids.contains(&s) => Outcome::Say(format!(
                    " ✗ {s} is an id: a sum of ids says nothing · pick a measure "
                )),
                Ok((kind, measure)) => {
                    self.picker = None;
                    self.request = Some(Request::Open(kind, measure));
                    Outcome::Stay
                }
                Err(why) => Outcome::Say(format!(" ✗ {why} ")),
            },
            Pick::By => {
                let by = (name != NONE_KEY).then_some(name);
                match self.kind.clone() {
                    Kind::Timeline { time, value, .. } => {
                        // A column with too many values for lines says so; the list stays.
                        if let Err(why) =
                            data::timeline(view, &time, value.as_deref(), by.as_deref())
                        {
                            return Outcome::Say(format!(" ✗ {why} "));
                        }
                        self.kind = Kind::Timeline {
                            time,
                            value,
                            by: by.clone(),
                        };
                        // The views of a split series are others: back to the lines.
                        self.view = 0;
                        self.data = None;
                    }
                    _ => {
                        self.by = by.clone();
                        self.colours = None;
                    }
                }
                self.asked_by = Some(by);
                self.picker = None;
                Outcome::Stay
            }
        }
    }

    /// `b`: the list of text columns to colour a scatter or split a time series by,
    /// the ones with the fewest values first; on a chart already coloured or split,
    /// "none" first.
    fn by_list(&mut self, view: &DataFrame) -> Outcome {
        let split = match &self.kind {
            Kind::Scatter { .. } => self.by.is_some(),
            Kind::Timeline { by, .. } => by.is_some(),
            _ => {
                return Outcome::Say(
                    " b colours a scatter or splits a time series by a text column ".to_string(),
                )
            }
        };
        let own = self.kind.columns();
        let mut columns: Vec<(String, usize)> = view
            .get_columns()
            .iter()
            .filter(|c| {
                matches!(
                    data::kind_of(c.dtype()),
                    data::Kind::Text | data::Kind::Bool
                )
            })
            .filter(|c| !own.contains(&c.name().as_str()))
            .map(|c| (c.name().to_string(), c.n_unique().unwrap_or(0)))
            .collect();
        columns.sort_by_key(|(_, n)| *n);
        let mut items: Vec<(String, String)> = Vec::new();
        if split {
            items.push((NONE_KEY.to_string(), String::new()));
        }
        items.extend(columns.into_iter().map(|(name, n)| (name, values(n))));
        if items.is_empty() {
            return Outcome::Say(" ✗ No text column to colour or split by ".to_string());
        }
        self.picker = Some(Picker::new(Pick::By, items));
        Outcome::Stay
    }

    fn scatter_key(&mut self, key: &KeyEvent, x_name: &str) -> Outcome {
        if self.on("Median in ranges") {
            return self.ranges_key(key, x_name);
        }
        let dir = match key.code {
            KeyCode::Char('h') | KeyCode::Left => Some(scatter::Dir::Left),
            KeyCode::Char('l') | KeyCode::Right => Some(scatter::Dir::Right),
            KeyCode::Char('k') | KeyCode::Up => Some(scatter::Dir::Up),
            KeyCode::Char('j') | KeyCode::Down => Some(scatter::Dir::Down),
            _ => None,
        };
        if self.raster().is_none() {
            return Outcome::Stay;
        }
        let point = self.point;
        if let (Some(dir), Some(from), Some(raster)) = (dir, point, self.raster.as_ref()) {
            if let Some(to) = scatter::step(&raster.dots, from, dir) {
                self.point = Some(to);
            }
            return Outcome::Stay;
        }
        // A box starts on the crosshair's cell; the movement keys grow it.
        if let (KeyCode::Char('V'), Some(i), Some(raster)) = (key.code, point, &self.raster) {
            let at = scatter::Raster::cell_of(raster.dots[i]);
            self.boxsel = Some((at, at));
            return Outcome::Stay;
        }
        // A point is one row: keeping it and going to it are the same.
        match (key.code, point, self.points()) {
            (KeyCode::Enter | KeyCode::Char('o'), Some(i), Some(points)) => {
                Outcome::GoToRow(points.row[i])
            }
            _ => Outcome::Stay,
        }
    }

    /// The scatter's ranges of the first number for the axis and plot of now.
    fn scatter_ranges(&mut self) -> Option<&[scatter::Range]> {
        let Some(Ok(Data::Points(points))) = &self.data else {
            return None;
        };
        let w = match self.plot.0 {
            0 => DEFAULT_PLOT.0,
            w => w,
        } as usize;
        if self.ranges.as_ref().map(|r| r.0) != Some((self.log_x, w)) {
            self.ranges = Some(((self.log_x, w), scatter::ranges(points, self.log_x, w)));
        }
        self.ranges.as_ref().map(|r| r.1.as_slice())
    }

    /// The range under the cursor: the one holding the value it was put on (at first,
    /// the crosshair's point).
    fn range_cursor(&mut self) -> usize {
        let at = self.anchor.or_else(|| {
            let i = self.point?;
            self.points().map(|p| p.x[i])
        });
        let Some(ranges) = self.scatter_ranges() else {
            return 0;
        };
        match at {
            Some(v) => ranges
                .iter()
                .position(|r| r.holds(v))
                .unwrap_or_else(|| ranges.iter().rposition(|r| r.lo <= v).unwrap_or(0)),
            None => 0,
        }
    }

    /// The median in ranges: `h l` move a range, `Enter` keeps its rows, `o` goes to
    /// the first.
    fn ranges_key(&mut self, key: &KeyEvent, x_name: &str) -> Outcome {
        let at = self.range_cursor();
        let Some(ranges) = self.scatter_ranges().map(<[_]>::to_vec) else {
            return Outcome::Stay;
        };
        let Some(range) = ranges.get(at) else {
            return Outcome::Stay;
        };
        let last = ranges.len() - 1;
        let to = match key.code {
            KeyCode::Char('h') | KeyCode::Left => Some(at.saturating_sub(1)),
            KeyCode::Char('l') | KeyCode::Right => Some((at + 1).min(last)),
            KeyCode::Char('g') | KeyCode::Home => Some(0),
            KeyCode::Char('G') | KeyCode::End => Some(last),
            _ => None,
        };
        if let Some(to) = to {
            self.anchor = Some(ranges[to].lo);
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Enter => Outcome::Filter {
                col: x_name.to_string(),
                queries: range.filters(),
                what: format!("{x_name} {}", range.label()),
            },
            KeyCode::Char('o') => {
                let first = self.points().and_then(|p| {
                    let i = p.x.iter().position(|v| range.holds(*v))?;
                    Some(p.row[i])
                });
                match first {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row in this range ".to_string()),
                }
            }
            _ => Outcome::Stay,
        }
    }

    /// While a box is drawn: the movement keys grow it a cell at a time, `Enter` keeps
    /// the rows inside, `Esc` (or `V`) drops it.
    fn box_key(&mut self, key: &KeyEvent) -> Outcome {
        let (Some((a, mut b)), Some(raster)) = (self.boxsel, self.raster.as_ref()) else {
            self.boxsel = None;
            return Outcome::Stay;
        };
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => b.0 = b.0.saturating_sub(1),
            KeyCode::Char('l') | KeyCode::Right => b.0 = (b.0 + 1).min(raster.w - 1),
            KeyCode::Char('k') | KeyCode::Up => b.1 = b.1.saturating_sub(1),
            KeyCode::Char('j') | KeyCode::Down => b.1 = (b.1 + 1).min(raster.h - 1),
            KeyCode::Esc | KeyCode::Char('V') => {
                self.boxsel = None;
                return Outcome::Stay;
            }
            KeyCode::Enter => return self.keep_box(),
            KeyCode::Char('p') => return Outcome::Close,
            _ => return Outcome::Stay,
        }
        self.boxsel = Some((a, b));
        Outcome::Stay
    }

    /// The rows in the box: how many, and the smallest and largest of each number.
    fn box_rows(&self) -> Option<(usize, Span, Span)> {
        let ((a, b), raster, points) = (self.boxsel?, self.raster.as_ref()?, self.points()?);
        let inside = scatter::in_box(raster, a, b);
        let span = |v: &[f64]| {
            inside
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), i| {
                    (lo.min(v[*i]), hi.max(v[*i]))
                })
        };
        Some((inside.len(), span(&points.x), span(&points.y)))
    }

    /// `Enter` on a box: `>=` and `<=` on each number, from the smallest to the largest
    /// value of the rows inside it, so exactly those rows are kept.
    fn keep_box(&mut self) -> Outcome {
        let Kind::Scatter { x, y } = self.kind.clone() else {
            return Outcome::Stay;
        };
        match self.box_rows() {
            Some((n, xs, ys)) if n > 0 => {
                let e = scale::exact;
                let g = scale::exact_grouped;
                Outcome::Filters {
                    filters: vec![
                        (x.clone(), format!(">= {}", e(xs.0))),
                        (x.clone(), format!("<= {}", e(xs.1))),
                        (y.clone(), format!(">= {}", e(ys.0))),
                        (y.clone(), format!("<= {}", e(ys.1))),
                    ],
                    what: format!(
                        "{x} {} to {}, {y} {} to {}",
                        g(xs.0),
                        g(xs.1),
                        g(ys.0),
                        g(ys.1)
                    ),
                }
            }
            _ => Outcome::Say(" No point in the box: grow it with h j k l ".to_string()),
        }
    }

    /// The lines of bars or boxes there is room for.
    fn room_lines(&self) -> usize {
        if self.lines_room == 0 {
            DEFAULT_LINES
        } else {
            self.lines_room
        }
    }

    /// The line under the cursor among lines with these keys: the value it was put on,
    /// or the line of other values when that one went into it.
    fn cursor_in(&self, keys: &[&str]) -> usize {
        let Some(value) = &self.value else {
            return 0;
        };
        keys.iter()
            .position(|k| k == value)
            .or_else(|| keys.iter().position(|k| *k == bars::OTHER_KEY))
            .unwrap_or(0)
    }

    /// The bars' lines for the room of now.
    fn bar_lines(&self) -> Vec<bars::Line> {
        match &self.data {
            Some(Ok(Data::Bars(b))) => bars::lines(&b.counts, &self.order, self.room_lines()),
            _ => Vec::new(),
        }
    }

    /// The bars ordered by what they are sorted by, with the numbers their measure needs.
    fn order_bars(&mut self, view: &DataFrame) {
        let (Kind::Bars { col }, Some(Ok(Data::Bars(b)))) = (&self.kind, &self.data) else {
            return;
        };
        let by_sort = self.sort.column().map(|c| bars::measured(view, col, c));
        self.order = bars::order(&b.counts, &self.sort, by_sort.as_ref());
        self.measured = match (self.measure.column(), by_sort) {
            (Some(c), Some(m)) if m.column == c => Some(m),
            (Some(c), _) => Some(bars::measured(view, col, c)),
            (None, _) => None,
        };
    }

    /// The numbers of the measure's column, when the measure changed to another column.
    fn remeasure(&mut self, view: &DataFrame) {
        if let (Kind::Grid { .. }, Some(Ok(Data::Grid(x)))) = (&self.kind, &self.data) {
            if let Some(c) = self.measure.column() {
                if !self.grid_numbers.as_ref().is_some_and(|m| m.column == c) {
                    self.grid_numbers = Some(grid::numbers(view, x, c));
                }
            }
            return;
        }
        let Kind::Bars { col } = &self.kind else {
            return;
        };
        if let Some(c) = self.measure.column() {
            if !self.measured.as_ref().is_some_and(|m| m.column == c) {
                self.measured = Some(bars::measured(view, col, c));
            }
        }
    }

    /// `m`: the next measure; from rows, the list of number columns to measure.
    fn next_measure(&mut self, col: &str, view: &DataFrame) -> Outcome {
        if let Some(next) = self.measure.next() {
            self.measure = next;
            self.remeasure(view);
            return Outcome::Stay;
        }
        let names: Vec<String> = data::number_columns(view)
            .into_iter()
            .filter(|n| n != col && !self.ids.contains(n))
            .collect();
        if names.is_empty() {
            return Outcome::Say(" ✗ No number column to measure ".to_string());
        }
        let items = data::ids_last(names)
            .into_iter()
            .map(|n| (n, "number".to_string()))
            .collect();
        self.picker = Some(Picker::new(Pick::Measure, items));
        Outcome::Stay
    }

    /// The lines of "values by rows" for the room of now.
    fn repeat_lines(&self) -> Vec<bars::Repeat> {
        match &self.data {
            Some(Ok(Data::Bars(b))) => bars::repeats(&b.counts, self.room_lines()),
            _ => Vec::new(),
        }
    }

    /// The line of "values by rows" under the cursor: the one holding the count it was
    /// put on (kept in `anchor`), at first the first.
    fn repeat_cursor(&self, lines: &[bars::Repeat]) -> usize {
        let at = self.anchor.map_or(1, |a| a as usize);
        lines
            .iter()
            .position(|l| l.holds(at))
            .unwrap_or_else(|| lines.iter().rposition(|l| l.lo <= at).unwrap_or(0))
    }

    /// "Values by rows": `j k` move a line, `Enter` keeps the rows of its values, `o`
    /// goes to the first.
    fn repeats_key(&mut self, key: &KeyEvent, col: &str, view: &DataFrame) -> Outcome {
        let lines = self.repeat_lines();
        let Some(Ok(Data::Bars(b))) = &self.data else {
            return Outcome::Stay;
        };
        if lines.is_empty() {
            return Outcome::Stay;
        }
        let at = self.repeat_cursor(&lines);
        let last = lines.len() - 1;
        let to = match key.code {
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Char('l') | KeyCode::Right => {
                Some((at + 1).min(last))
            }
            KeyCode::Char('k') | KeyCode::Up | KeyCode::Char('h') | KeyCode::Left => {
                Some(at.saturating_sub(1))
            }
            KeyCode::Char('g') | KeyCode::Home => Some(0),
            KeyCode::Char('G') | KeyCode::End => Some(last),
            _ => None,
        };
        if let Some(to) = to {
            self.anchor = Some(lines[to].lo as f64);
            return Outcome::Stay;
        }
        let line = &lines[at];
        match key.code {
            KeyCode::Enter => match bars::repeat_query(&b.counts, line) {
                Ok(query) => Outcome::Filter {
                    col: col.to_string(),
                    queries: vec![query],
                    what: format!("{col} values with {}", line.label()),
                },
                Err(why) => Outcome::Say(format!(" ✗ {why} ")),
            },
            KeyCode::Char('o') => {
                let keys: Vec<String> = b
                    .counts
                    .iter()
                    .filter(|(_, n)| line.holds(*n))
                    .map(|(k, _)| k.clone())
                    .collect();
                match data::first_row_of(view, col, &keys, false) {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row of these values ".to_string()),
                }
            }
            KeyCode::Char('m' | 's') => {
                Outcome::Say(" m and s are for the bars: Tab goes back to them ".to_string())
            }
            _ => Outcome::Stay,
        }
    }

    fn bars_key(&mut self, key: &KeyEvent, col: &str, view: &DataFrame) -> Outcome {
        if self.on("Values by rows") {
            return self.repeats_key(key, col, view);
        }
        let lines = self.bar_lines();
        if lines.is_empty() {
            return Outcome::Stay;
        }
        let keys: Vec<&str> = lines.iter().map(|l| l.key.as_str()).collect();
        let at = self.cursor_in(&keys);
        let last = lines.len() - 1;
        let to = match key.code {
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Char('l') | KeyCode::Right => {
                Some((at + 1).min(last))
            }
            KeyCode::Char('k') | KeyCode::Up | KeyCode::Char('h') | KeyCode::Left => {
                Some(at.saturating_sub(1))
            }
            KeyCode::Char('g') | KeyCode::Home => Some(0),
            KeyCode::Char('G') | KeyCode::End => Some(last),
            _ => None,
        };
        if let Some(to) = to {
            self.value = Some(lines[to].key.clone());
            return Outcome::Stay;
        }
        let line = &lines[at];
        let other = line.key == bars::OTHER_KEY;
        // The values drawn on lines of their own.
        let drawn: Vec<String> = lines
            .iter()
            .filter(|l| l.key != bars::OTHER_KEY)
            .map(|l| l.key.clone())
            .collect();
        match key.code {
            KeyCode::Enter => Outcome::Filter {
                col: col.to_string(),
                queries: vec![if other {
                    let drawn: Vec<&str> = drawn.iter().map(String::as_str).collect();
                    bars::other_query(&drawn)
                } else {
                    bars::keep_query(&line.key)
                }],
                what: format!("{col} {}", line.label),
            },
            KeyCode::Char('o') => {
                let row = if other {
                    data::first_row_of(view, col, &drawn, true)
                } else {
                    data::first_row_of(view, col, &line.keys, false)
                };
                match row {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row of this bar ".to_string()),
                }
            }
            KeyCode::Char('m') => self.next_measure(col, view),
            KeyCode::Char('s') => {
                self.value = Some(line.key.clone());
                self.sort = self.measure.clone();
                self.order_bars(view);
                Outcome::Stay
            }
            _ => Outcome::Stay,
        }
    }

    fn boxes_key(&mut self, key: &KeyEvent, by: &str) -> Outcome {
        let Some(Ok(Data::Boxes(b))) = &self.data else {
            return Outcome::Stay;
        };
        let shown = &b.groups[..b.groups.len().min(self.room_lines())];
        if shown.is_empty() {
            return Outcome::Stay;
        }
        let keys: Vec<&str> = shown.iter().map(|g| g.key.as_str()).collect();
        let at = self.cursor_in(&keys);
        let last = shown.len() - 1;
        let to = match key.code {
            KeyCode::Char('j') | KeyCode::Down => Some((at + 1).min(last)),
            KeyCode::Char('k') | KeyCode::Up => Some(at.saturating_sub(1)),
            KeyCode::Char('g') | KeyCode::Home => Some(0),
            KeyCode::Char('G') | KeyCode::End => Some(last),
            _ => None,
        };
        if let Some(to) = to {
            self.value = Some(shown[to].key.clone());
            return Outcome::Stay;
        }
        let group = &shown[at];
        match key.code {
            KeyCode::Enter => Outcome::Filter {
                col: by.to_string(),
                queries: vec![bars::keep_query(&group.key)],
                what: format!("{by} {}", data::shown(&group.key)),
            },
            KeyCode::Char('o') => Outcome::GoToRow(group.first_row),
            _ => Outcome::Stay,
        }
    }

    /// The grid's cell under the cursor: the one put there, or the first.
    fn grid_cursor(&self) -> (usize, usize) {
        match (&self.data, &self.cell) {
            (Some(Ok(Data::Grid(x))), Some(keys)) => x.find(keys),
            _ => (0, 0),
        }
    }

    /// The grid of counts: `h j k l` move over the cells and the totals, `Enter` keeps
    /// the rows of a cell (two filters) or of a total (one), `o` goes to its first row.
    fn grid_key(&mut self, key: &KeyEvent, rows: &str, cols: &str, view: &DataFrame) -> Outcome {
        let (r, c) = self.grid_cursor();
        let Some(Ok(Data::Grid(x))) = &self.data else {
            return Outcome::Stay;
        };
        let (tr, tc) = (x.total_row(), x.total_col());
        let to = match key.code {
            KeyCode::Char('h') | KeyCode::Left => Some((r, c.saturating_sub(1))),
            KeyCode::Char('l') | KeyCode::Right => Some((r, (c + 1).min(tc))),
            KeyCode::Char('k') | KeyCode::Up => Some((r.saturating_sub(1), c)),
            KeyCode::Char('j') | KeyCode::Down => Some(((r + 1).min(tr), c)),
            KeyCode::Char('g') | KeyCode::Home => Some((0, 0)),
            KeyCode::Char('G') | KeyCode::End => Some((tr, tc)),
            _ => None,
        };
        if let Some((r, c)) = to {
            self.cell = Some(x.keys(r, c));
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Enter => {
                let mut filters = Vec::new();
                let mut what = Vec::new();
                if r < tr {
                    filters.push((rows.to_string(), grid::keep(&x.rows, r)));
                    what.push(format!("{rows} {}", x.row_label(r)));
                }
                if c < tc {
                    filters.push((cols.to_string(), grid::keep(&x.cols, c)));
                    what.push(format!("{cols} {}", x.col_label(c)));
                }
                if filters.is_empty() {
                    return Outcome::Say(" The corner is every row: nothing to keep ".to_string());
                }
                Outcome::Filters {
                    filters,
                    what: what.join(", "),
                }
            }
            KeyCode::Char('o') => match x.first_row(r, c) {
                Some(row) => Outcome::GoToRow(row),
                None => Outcome::Say(" No row in this cell ".to_string()),
            },
            KeyCode::Char('m') => self.next_measure(rows, view),
            _ => Outcome::Stay,
        }
    }

    /// `Y`: the chart as text, as it is drawn now (title, drawing, axes and the bottom
    /// line), without the key bar.
    fn copy_text(&mut self, view: &DataFrame, version: u64) -> Outcome {
        let area = match self.area.area() {
            0 => DEFAULT_AREA,
            _ => self.area,
        };
        let mut buf = Buffer::empty(area);
        self.render(&mut buf, crate::theme::default_theme(), area, view, version);
        let text = table::chart_text(&buf, area);
        let lines = text.lines().count();
        Outcome::Copy {
            text,
            what: format!("the chart as text, {lines} lines"),
        }
    }

    /// `M`: the numbers behind the chart as a Markdown table.
    fn copy_table(&mut self) -> Outcome {
        match self.table() {
            Ok((header, right, rows, what)) => Outcome::Copy {
                text: table::markdown(&header, &right, &rows),
                what: format!("{what} as a Markdown table"),
            },
            Err(why) => Outcome::Say(format!(" {why} ")),
        }
    }

    /// The table `M` copies: its names, which columns are numbers, its lines, and what
    /// they are (`24 bins`). Says why when there is none.
    #[allow(clippy::type_complexity)]
    fn table(&mut self) -> Result<(Vec<String>, Vec<bool>, Vec<Vec<String>>, String), String> {
        let none = || "Nothing drawn to copy".to_string();
        let count = |n: usize| scale::count(n);
        let named = |n: usize, one: &str, many: &str| {
            format!("{} {}", count(n), if n == 1 { one } else { many })
        };
        match self.kind.clone() {
            Kind::Keys { map } => self.keys_table(&map),
            Kind::Histogram { .. } if self.on("Share curve") => {
                let curve = match self.curve() {
                    Some(Ok(c)) => c.clone(),
                    Some(Err(why)) => return Err(why.clone()),
                    None => return Err(none()),
                };
                let of_rows = format!("share of {}", scale::rows_base(curve.empty));
                let header = [
                    "top",
                    "rows",
                    of_rows.as_str(),
                    "at or above",
                    "share of the sum",
                ];
                let rows = curve::LADDER
                    .iter()
                    .map(|p| {
                        let v = curve.cut(*p);
                        let k = curve.at_or_above(v);
                        let asked = format!("{:.1}", p * 100.0);
                        vec![
                            format!("{}%", asked.trim_end_matches(".0")),
                            count(k),
                            scale::share(k, curve.len()),
                            scale::exact_grouped(v),
                            bars::share_of(curve.sum_at_or_above(v), curve.total()),
                        ]
                    })
                    .collect();
                Ok((
                    header.iter().map(|h| h.to_string()).collect(),
                    vec![true; 5],
                    rows,
                    named(curve::LADDER.len(), "share of rows", "shares of rows"),
                ))
            }
            Kind::Histogram { col } if self.on("Percentiles") => {
                let (mut header, lines) = self.percentile_table();
                if lines.is_empty() {
                    return Err(none());
                }
                header[0] = col;
                let right = (0..header.len()).map(|i| i > 0).collect();
                let what = named(lines.len(), "percentile", "percentiles");
                Ok((header, right, lines, what))
            }
            // A cutoff picked: the list of cutoffs, a sweep of cutoffs.
            Kind::Histogram { .. } if self.cut_at.is_some() => {
                let (header, lines) = self.cutoff_table();
                let right = (0..header.len()).map(|i| i > 0).collect();
                let what = named(lines.len(), "cutoff", "cutoffs");
                Ok((header, right, lines, what))
            }
            Kind::Histogram { col } => {
                let running = self.on("Running total");
                let bins = self.bins().cloned().ok_or_else(none)?;
                let of_rows = format!("share of {}", scale::rows_base(bins.empty));
                let mut header = vec![col, "rows".into(), of_rows];
                if running {
                    header.push("rows so far".into());
                    header.push("share so far".into());
                }
                let rows = (0..bins.len())
                    .map(|i| {
                        let mut line = vec![
                            bins.range_label(i),
                            count(bins.counts[i]),
                            scale::share(bins.counts[i], bins.total),
                        ];
                        if running {
                            line.push(count(bins.up_to(i)));
                            line.push(scale::share(bins.up_to(i), bins.total));
                        }
                        line
                    })
                    .collect();
                let right = (0..header.len()).map(|i| i > 0).collect();
                Ok((header, right, rows, named(bins.len(), "bin", "bins")))
            }
            Kind::Scatter { x, y } if self.on("Median in ranges") => {
                let ranges = self.scatter_ranges().map(<[_]>::to_vec).ok_or_else(none)?;
                let header: Vec<String> = [x.as_str(), "rows", "p25", "median", "p75"]
                    .iter()
                    .map(|h| h.to_string())
                    .collect();
                let g = scale::exact_grouped;
                let lines = ranges
                    .iter()
                    .map(|r| vec![r.label(), count(r.rows), g(r.p25), g(r.median), g(r.p75)])
                    .collect();
                let what = format!(
                    "the median of {y} in {}",
                    named(ranges.len(), "range", "ranges")
                );
                Ok((header, vec![false, true, true, true, true], lines, what))
            }
            Kind::Scatter { .. } => {
                Err("A scatter has no table to copy: each dot is a row of the table".into())
            }
            Kind::Grid { rows, .. } => {
                let Some(Ok(Data::Grid(x))) = &self.data else {
                    return Err(none());
                };
                let show = grid::Show::of_view(self.view);
                let numbers = self.grid_numbers.as_ref();
                if show != grid::Show::Value {
                    if let Some(why) = grid::no_shares(&self.measure, x, numbers) {
                        return Err(why);
                    }
                }
                let texts = grid::texts(show, &self.measure, x, numbers);
                let mut header = vec![rows];
                header.extend((0..=x.total_col()).map(|c| x.col_label(c).to_string()));
                let lines = (0..=x.total_row())
                    .map(|r| {
                        let mut line = vec![x.row_label(r).to_string()];
                        line.extend(texts[r].iter().cloned());
                        line
                    })
                    .collect();
                let right = (0..header.len()).map(|i| i > 0).collect();
                let what = format!(
                    "a grid of {} by {}",
                    values(x.rows.len()),
                    values(x.cols.len())
                );
                Ok((header, right, lines, what))
            }
            Kind::Bars { col } if self.on("Values by rows") => {
                let lines = self.repeat_lines();
                let Some(Ok(Data::Bars(b))) = &self.data else {
                    return Err(none());
                };
                let header: Vec<String> = [
                    format!("rows per value of {col}"),
                    "values".to_string(),
                    "share of values".to_string(),
                    "rows".to_string(),
                    "share of rows".to_string(),
                ]
                .to_vec();
                let table = lines
                    .iter()
                    .map(|l| {
                        vec![
                            l.label(),
                            count(l.values),
                            scale::share(l.values, b.counts.len()),
                            count(l.rows),
                            scale::share(l.rows, b.rows),
                        ]
                    })
                    .collect();
                Ok((
                    header,
                    vec![false, true, true, true, true],
                    table,
                    named(
                        lines.len(),
                        "line of values by rows",
                        "lines of values by rows",
                    ),
                ))
            }
            Kind::Bars { col } => {
                let Some(Ok(Data::Bars(b))) = &self.data else {
                    return Err(none());
                };
                let total = b.rows;
                let lines = self.bar_lines();
                let measure = self.measure.clone();
                let measured = self.measured.as_ref();
                let amounts: Vec<Option<f64>> = lines
                    .iter()
                    .map(|l| {
                        let keys: Vec<&str> = l.keys.iter().map(String::as_str).collect();
                        bars::value_of(&measure, &keys, l.rows, measured)
                    })
                    .collect();
                let numbers = bars::value_texts(&measure, &amounts);
                let whole = measured
                    .filter(|m| m.sums.values().all(|v| *v >= 0.0))
                    .map(|m| m.sums.values().sum::<f64>());
                let mut header = vec![col, "rows".into(), "share of rows".into()];
                if measure != Measure::Rows {
                    header.push(measure.name());
                }
                let sum_share = matches!(measure, Measure::Sum(_)) && whole.is_some();
                if sum_share {
                    header.push("share of the sum".into());
                }
                let rows = lines
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let mut line =
                            vec![l.label.clone(), count(l.rows), scale::share(l.rows, total)];
                        if measure != Measure::Rows {
                            line.push(numbers[i].clone());
                        }
                        if let (true, Some(v), Some(whole)) = (sum_share, amounts[i], whole) {
                            line.push(bars::share_of(v, whole));
                        } else if sum_share {
                            line.push(String::new());
                        }
                        line
                    })
                    .collect();
                let right = (0..header.len()).map(|i| i > 0).collect();
                Ok((header, right, rows, named(lines.len(), "value", "values")))
            }
            Kind::Boxes { by, .. } => {
                let Some(Ok(Data::Boxes(b))) = &self.data else {
                    return Err(none());
                };
                let shown = &b.groups[..b.groups.len().min(self.room_lines())];
                let header: Vec<String> = [
                    by.as_str(),
                    "rows",
                    "p5",
                    "p25",
                    "median",
                    "p75",
                    "p95",
                    "max",
                ]
                .iter()
                .map(|h| h.to_string())
                .collect();
                let g = scale::exact_grouped;
                let rows = shown
                    .iter()
                    .map(|group| {
                        let s = boxes::stats(&group.sorted);
                        vec![
                            data::shown(&group.key).to_string(),
                            count(group.sorted.len()),
                            g(s.p5),
                            g(s.p25),
                            g(s.median),
                            g(s.p75),
                            g(s.p95),
                            g(s.max),
                        ]
                    })
                    .collect();
                let right = (0..header.len()).map(|i| i > 0).collect();
                Ok((header, right, rows, named(shown.len(), "value", "values")))
            }
            Kind::Timeline { .. } if self.on("Weekday by hour") => {
                let week = self.timeline().map(timeline::week).ok_or_else(none)?;
                let mut header = vec!["weekday".to_string()];
                header.extend((0..24).map(|h| format!("{h}")));
                let rows = timeline::WEEKDAYS
                    .iter()
                    .zip(week.rows.iter())
                    .map(|(day, hours)| {
                        let mut line = vec![day.to_string()];
                        line.extend(hours.iter().map(|n| count(*n)));
                        line
                    })
                    .collect();
                let right = (0..25).map(|i| i > 0).collect();
                Ok((header, right, rows, "7 weekdays by 24 hours".to_string()))
            }
            Kind::Timeline { time, value, .. } => {
                let share = self.on("Share of the period");
                let tl = self.timeline().cloned().ok_or_else(none)?;
                let raster = self.lines().cloned().ok_or_else(none)?;
                let names: Vec<String> = match (tl.names.as_slice(), &value) {
                    ([one], Some(v)) if one.is_empty() => vec![v.clone()],
                    ([one], None) if one.is_empty() => vec!["rows".to_string()],
                    (names, _) => names.to_vec(),
                };
                let mut header = vec![time];
                header.extend(names.iter().cloned());
                let right = (0..header.len()).map(|i| i > 0).collect();
                let rows: Vec<Vec<String>> = match raster.unit {
                    Some(unit) => raster
                        .slots
                        .iter()
                        .map(|slot| {
                            let (when, _) =
                                timeline::readout(slot, Some(unit), tl.date_only, &[], false);
                            let mut line = vec![when];
                            line.extend(slot.lines.iter().map(|l| match (l, share) {
                                (Some((v, _, _)), true) => format!("{v:.1}%"),
                                (Some((_, _, n)), false) => count(*n),
                                (None, _) => String::new(),
                            }));
                            line
                        })
                        .collect(),
                    // A value over time: every row with its time and value.
                    None => (0..tl.t.len())
                        .map(|i| {
                            let mut line = vec![timeline::full_time(tl.t[i], tl.date_only)];
                            line.extend((0..names.len()).map(|g| {
                                if g == tl.group[i] {
                                    scale::exact_grouped(tl.v[i])
                                } else {
                                    String::new()
                                }
                            }));
                            line
                        })
                        .collect(),
                };
                if rows.len() > crate::config::MAX_MARKDOWN_ROWS {
                    return Err(format!(
                        "✗ {} lines is too long for a note: filter first",
                        count(rows.len())
                    ));
                }
                let what = match raster.unit {
                    Some(_) => named(rows.len(), "period", "periods"),
                    None => named(rows.len(), "row", "rows"),
                };
                Ok((header, right, rows, what))
            }
        }
    }

    /// The keys of the chart for the key bar: key, what it does, and a rank (the lowest
    /// is left out first when the pane is narrow).
    pub fn keys(&self) -> Vec<(&'static str, &'static str, u8)> {
        if let Some(picker) = &self.picker {
            let enter = match picker.pick {
                Pick::Versus => ("Enter", "Draw", 10),
                Pick::Measure => ("Enter", "Measure", 10),
                Pick::By if matches!(self.kind, Kind::Scatter { .. }) => ("Enter", "Colour", 10),
                Pick::By => ("Enter", "Split", 10),
            };
            return if picker.typing {
                vec![
                    ("type", "Narrow", 8),
                    ("↑ ↓", "Move", 7),
                    enter,
                    ("Esc", "Clear", 10),
                ]
            } else {
                vec![
                    ("j k", "Move", 8),
                    ("/", "Narrow", 6),
                    enter,
                    ("Esc", "Back", 10),
                ]
            };
        }
        // A view that says why it is not drawn offers only the keys that do something
        // there: another view, another column, another measure, and out.
        let refused_grid = match (&self.kind, &self.data) {
            (Kind::Grid { .. }, Some(Ok(Data::Grid(x)))) if self.view != 0 => {
                grid::no_shares(&self.measure, x, self.grid_numbers.as_ref()).is_some()
            }
            _ => false,
        };
        let refused_curve = self.on("Share curve") && matches!(self.curve, Some(Err(_)));
        if self.problem().is_some() || refused_curve || refused_grid {
            let mut keys = Vec::new();
            if refused_grid {
                keys.push(("m", "Measure", 8));
            }
            if refused_curve {
                keys.push(("Tab", "Running total", 8));
            } else if refused_grid {
                keys.push(("Tab", "Next view", 8));
            }
            keys.push(("v", "Versus", 8));
            if self.back.is_some() {
                keys.push(("Esc", "Back", 10));
                keys.push(("p", "Close", 6));
            } else {
                keys.push(("Esc", "Close", 10));
            }
            return keys;
        }
        // The rank: what opens another chart or view (v, Tab, m, b) stays in a narrow
        // pane; moving, going to a row, the order and copying go first.
        let mut keys = match self.kind {
            Kind::Histogram { .. } if self.asking.is_some() => {
                return vec![
                    ("type", "A value", 8),
                    ("Enter", "Draw the cutoff", 10),
                    ("Esc", "Cancel", 10),
                ]
            }
            // The keys of what is on screen (the bin, the line, the cutoffs, going to a
            // row) stay in a narrow pane before the other views.
            Kind::Histogram { .. } if self.on("Percentiles") => vec![
                ("j k", "Line", 9),
                ("Enter", "Keep ≥", 10),
                ("<", "Keep ≤", 8),
                ("o", "Go to row", 8),
                ("Tab", "Share curve", 7),
                ("v", "Versus", 6),
            ],
            Kind::Histogram { .. } if self.on("Share curve") => vec![
                ("h l", "Move", 9),
                ("1-9", "Top 0.1% to 50%", 5),
                ("Enter", "Filter", 10),
                ("o", "Go to row", 8),
                ("Tab", "Running total", 7),
                ("v", "Versus", 6),
            ],
            Kind::Histogram { .. } => {
                let mut keys = vec![("h l", "Bin", 9)];
                if self.cut_at.is_some() {
                    keys.push(("j k", "Pick", 9));
                    keys.push(("d", "Drop", 9));
                } else if !self.cutoffs.is_empty() {
                    keys.push(("j k", "Pick", 9));
                }
                keys.extend([
                    ("Enter", "Filter", 10),
                    ("o", "Go to row", 8),
                    ("> <", "Tail", 5),
                    ("c", "Cutoff", 8),
                    if self.on("Running total") {
                        ("x", "Log X", 4)
                    } else {
                        ("x y", "Log X/Y", 4)
                    },
                    ("+ -", "Bins", 2),
                    (
                        "Tab",
                        if self.on("Running total") {
                            "Histogram"
                        } else {
                            "Percentiles"
                        },
                        7,
                    ),
                    ("v", "Versus", 6),
                ]);
                keys
            }
            Kind::Scatter { .. } if self.boxsel.is_some() => {
                return vec![
                    ("h j k l", "Grow the box", 9),
                    ("Enter", "Filter", 10),
                    ("Esc", "Drop the box", 10),
                ]
            }
            Kind::Scatter { .. } if self.on("Median in ranges") => vec![
                ("h l", "Range", 1),
                ("Enter", "Filter", 10),
                ("o", "Go to row", 2),
                ("x y", "Log X/Y", 6),
                ("Tab", "Points", 8),
                ("v", "Versus", 8),
            ],
            Kind::Scatter { .. } => vec![
                ("h j k l", "Point", 1),
                ("Enter", "Go to row", 9),
                ("V", "Box", 6),
                ("b", "Colour by", 8),
                ("x y", "Log X/Y", 5),
                ("Tab", "Medians", 8),
                ("v", "Versus", 8),
            ],
            Kind::Timeline { .. } if self.on("Weekday by hour") => vec![
                ("h l", "Hour", 1),
                ("j k", "Day", 1),
                ("o", "Go to row", 2),
                ("Tab", "Over time", 8),
                ("b", "Split by", 8),
                ("v", "Versus", 8),
            ],
            Kind::Timeline { .. } => {
                let counts = self.timeline().map_or(true, |t| t.counts);
                let mut keys = vec![
                    ("h l", "Time", 1),
                    ("g G", "First / last", 1),
                    ("Enter", "Filter", 9),
                    ("o", "Go to row", 2),
                ];
                if counts {
                    keys.push(("+ -", "Step", 6));
                }
                match self.view_name() {
                    Some("Rows") => keys.push(("Tab", "Shares", 8)),
                    Some("Share of the period") => keys.push(("Tab", "Rows", 8)),
                    Some("Rows over time") => keys.push(("Tab", "Weekday × hour", 8)),
                    _ => {}
                }
                if !self.on("Share of the period") {
                    keys.push(("y", "Log Y", 5));
                }
                keys.push(("b", "Split by", 8));
                keys.push(("v", "Versus", 8));
                keys
            }
            Kind::Bars { .. } if self.on("Values by rows") => vec![
                ("j k", "Line", 1),
                ("Enter", "Filter", 10),
                ("o", "Go to row", 2),
                ("Tab", "Bars", 8),
                ("v", "Versus", 8),
            ],
            Kind::Bars { .. } => vec![
                ("j k", "Bar", 1),
                ("Enter", "Filter", 10),
                ("o", "Go to row", 2),
                ("m", "Measure", 8),
                ("s", "Sort", 2),
                ("Tab", "Values by rows", 8),
                ("v", "Versus", 8),
            ],
            Kind::Boxes { .. } => vec![
                ("j k", "Value", 1),
                ("Enter", "Filter", 10),
                ("o", "Go to row", 2),
                (
                    "Tab",
                    if self.view == 0 {
                        "Histograms"
                    } else {
                        "Boxes"
                    },
                    8,
                ),
                ("x", "Log X", 6),
                ("v", "Versus", 8),
            ],
            Kind::Keys { .. } => self.keys_bar(),
            Kind::Grid { .. } => vec![
                ("h j k l", "Cell", 1),
                ("Enter", "Filter", 10),
                ("o", "Go to row", 2),
                ("m", "Measure", 8),
                (
                    "Tab",
                    match self.view {
                        0 => "Share of the row",
                        1 => "Share of the column",
                        2 => "Share of all",
                        _ => "Values",
                    },
                    8,
                ),
                ("v", "Versus", 8),
            ],
        };
        keys.push(("Y M", "Copy", 2));
        if self.back.is_some() {
            keys.push(("Esc", "Back", 10));
            keys.push(("p", "Close", 6));
        } else {
            keys.push(("Esc", "Close", 10));
        }
        keys
    }

    /// The chart's part of the status line, in parts with their ranks: in a narrow pane
    /// the lowest rank is left out first, and 0 never (see `ui::fit_status`).
    pub fn status(&mut self) -> Vec<(String, u8)> {
        match self.kind {
            Kind::Histogram { .. } => self.histogram_status(),
            _ => vec![(self.status_text(), 0)],
        }
    }

    /// ` Histogram · 18 bins · log X (max 289 × median) | median 6.53 (p10 0 · p90 100)
    /// · mean 54.93`: what is drawn, and the middle of the rows.
    fn histogram_status(&mut self) -> Vec<(String, u8)> {
        if self.on("Share curve") || self.on("Percentiles") {
            let name = self.view_name().unwrap_or_default();
            let mut parts = vec![(format!(" {name}"), 0)];
            parts.extend(self.middle_parts());
            return parts;
        }
        let name = self.view_name().unwrap_or("Histogram");
        let Some(n) = self.bins().map(|b| b.len()) else {
            return vec![(format!(" {name}"), 0)];
        };
        let mut parts = vec![
            (format!(" {name}"), 0),
            (
                format!(" · {n} {}", if n == 1 { "bin" } else { "bins" }),
                measure::STATUS_BINS,
            ),
        ];
        let running = self.on("Running total");
        if self.log_x {
            parts.push((" · log X".to_string(), 0));
            // The scale the chart chose itself says why, until x changes it.
            if let Some(times) = self.auto_log {
                parts.push((
                    format!(" (max {} × median)", scale::count(times.round() as usize)),
                    measure::STATUS_WHY_LOG,
                ));
            }
        }
        if self.log_y && !running {
            parts.push((" · log Y".to_string(), 0));
        }
        parts.extend(self.middle_parts());
        parts
    }

    /// The status line of a chart other than a histogram: what is drawn and how.
    fn status_text(&mut self) -> String {
        let logs = match (self.log_x, self.log_y) {
            (true, true) => " · log X · log Y",
            (true, false) => " · log X",
            (false, true) => " · log Y",
            (false, false) => "",
        };
        match self.kind.clone() {
            Kind::Histogram { .. } => String::new(),
            Kind::Scatter { .. } if self.on("Median in ranges") => {
                let least = self
                    .points()
                    .map_or(0, |p| scatter::min_range_rows(p.x.len()));
                format!(" Median in ranges · {least} rows or more each{logs}")
            }
            Kind::Scatter { .. } => format!(" Scatter{}", logs),
            Kind::Timeline { .. } if self.on("Weekday by hour") => {
                " Weekday by hour · times as they are stored".to_string()
            }
            Kind::Timeline { .. } => {
                let share = self.on("Share of the period");
                let per = self
                    .lines()
                    .and_then(|l| l.unit)
                    .map_or(String::new(), |u| {
                        let what = if share { "share of rows" } else { "rows" };
                        format!(" · {what} per {}", u.name())
                    });
                let logs = if share { "" } else { logs };
                format!(" Time series{}{}", per, logs)
            }
            Kind::Keys { .. } => self.keys_status(),
            Kind::Bars { .. } if self.on("Values by rows") => " Values by rows".to_string(),
            Kind::Bars { .. } => format!(" Bars · sorted by {}", self.sort.name()),
            Kind::Boxes { .. } => format!(
                " {}{}",
                self.view_name().unwrap_or_default(),
                if self.log_x { " · log X" } else { "" }
            ),
            Kind::Grid { .. } => {
                let ((c0, cn), (r0, rn)) = self.grid_window;
                let Some(Ok(Data::Grid(x))) = &self.data else {
                    return " Grid".to_string();
                };
                let mut text = " Grid".to_string();
                // What is out of the pane, so nothing is cut silently.
                let (cols, lines) = (x.total_col() + 1, x.total_row() + 1);
                if cn > 0 && cn < cols {
                    text += &format!(" · columns {} to {} of {}", c0 + 1, c0 + cn, cols);
                }
                if rn > 0 && rn < lines {
                    text += &format!(" · lines {} to {} of {}", r0 + 1, r0 + rn, lines);
                }
                text
            }
        }
    }

    pub fn render(
        &mut self,
        buf: &mut Buffer,
        theme: &Theme,
        area: Rect,
        view: &DataFrame,
        version: u64,
    ) {
        self.sync(view, version);
        self.colour(view);
        self.area = area;
        // The lines of bars or boxes that fit: the title counts the boxes drawn.
        let height = Block::default().borders(Borders::ALL).inner(area).height as usize;
        self.lines_room = match self.kind {
            Kind::Bars { .. } | Kind::Keys { .. } => height.saturating_sub(2).max(1),
            Kind::Boxes { .. } => height.saturating_sub(3).max(1),
            _ => 0,
        };
        let title = self.title(area.width.saturating_sub(4));
        let block = Block::default()
            .title(title)
            .title_style(
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_idle))
            .style(Style::default().bg(theme.bg).fg(theme.fg));
        let inner = block.inner(area);
        block.render(area, buf);
        if let Some(why) = self.problem().map(str::to_string) {
            say(buf, inner, theme, &why);
            return;
        }
        match self.kind {
            Kind::Histogram { .. } if self.on("Share curve") => {
                self.render_curve(buf, inner, theme)
            }
            Kind::Histogram { .. } if self.on("Percentiles") => {
                self.render_percentiles(buf, inner, theme)
            }
            Kind::Histogram { .. } => self.render_histogram(buf, inner, theme),
            Kind::Scatter { .. } => self.render_scatter(buf, inner, theme),
            Kind::Timeline { .. } if self.on("Weekday by hour") => {
                self.render_week(buf, inner, theme)
            }
            Kind::Timeline { .. } => self.render_timeline(buf, inner, theme),
            Kind::Bars { .. } if self.on("Values by rows") => {
                self.render_repeats(buf, inner, theme)
            }
            Kind::Bars { .. } => self.render_bars(buf, inner, theme),
            Kind::Boxes { .. } => self.render_boxes(buf, inner, theme),
            Kind::Grid { .. } => self.render_grid(buf, inner, theme),
            Kind::Keys { .. } => self.render_keys(buf, inner, theme),
        }
        self.render_picker(buf, inner, theme);
    }

    /// The title: what is drawn, its parts joined by `·`. Parts that do not fit in
    /// `room` cells are left out from the end, and `…` says so.
    fn title(&mut self, room: u16) -> String {
        let mut parts = Vec::new();
        match (&self.kind, &self.data) {
            (Kind::Histogram { col }, Some(Ok(Data::Sample(s)))) => {
                parts.push(col.clone());
                match self.view_name() {
                    Some("Running total") => parts.push("share of rows at or below".to_string()),
                    Some("Percentiles") => parts.push("percentiles".to_string()),
                    Some("Share curve") => {
                        parts.push("share of the sum, largest rows first".to_string())
                    }
                    _ => {}
                }
                parts.push(rows(s.rows));
                if s.empty > 0 {
                    parts.push(format!("{} empty", scale::count(s.empty)));
                }
                if s.zeros > 0 {
                    parts.push(format!(
                        "{} {}",
                        scale::count(s.zeros),
                        if s.zeros == 1 { "zero" } else { "zeros" }
                    ));
                }
            }
            (Kind::Scatter { x, y }, Some(Ok(Data::Points(p)))) => {
                parts.push(match (self.on("Median in ranges"), &self.by) {
                    (true, _) => format!("median of {y} in ranges of {x}"),
                    (false, Some(by)) => format!("{y} against {x} by {by}"),
                    (false, None) => format!("{y} against {x}"),
                });
                let rank = *self
                    .rank
                    .get_or_insert_with(|| scatter::rank_correlation(&p.x, &p.y));
                if let Some(r) = rank {
                    parts.push(format!("rank correlation {r:.2}"));
                }
                parts.push(format!(
                    "{} {}",
                    scale::count(p.x.len()),
                    if p.x.len() == 1 { "point" } else { "points" }
                ));
                if p.empty > 0 {
                    parts.push(format!("{} without both", rows(p.empty)));
                }
            }
            (Kind::Timeline { time, value, by }, Some(Ok(Data::Timeline(tl)))) => {
                parts.push(timeline_name(time, value.as_deref(), by.as_deref()));
                match self.view_name() {
                    Some("Share of the period") => {
                        parts.push("share of each period's rows".to_string())
                    }
                    Some("Weekday by hour") => parts.push("rows by weekday and hour".to_string()),
                    _ => {}
                }
                parts.push(rows(tl.rows));
                if tl.empty > 0 {
                    parts.push(format!("{} empty", scale::count(tl.empty)));
                }
            }
            (Kind::Bars { col }, Some(Ok(Data::Bars(b)))) if self.on("Values by rows") => {
                parts.push(format!("{col} · values by their rows"));
                parts.push(rows(b.rows));
                parts.push(values(b.counts.len()));
                if bars::once_share(&b.counts) >= ONCE_SHARE {
                    parts.push("most values appear once".to_string());
                }
            }
            (Kind::Bars { col }, Some(Ok(Data::Bars(b)))) => {
                parts.push(match &self.measure {
                    Measure::Rows => col.clone(),
                    m => format!("{} by {col}", m.name()),
                });
                parts.push(rows(b.rows));
                parts.push(values(b.counts.len()));
            }
            (Kind::Boxes { value, by }, Some(Ok(Data::Boxes(b)))) => {
                parts.push(format!("{value} by {by}"));
                parts.push(rows(b.rows));
                let drawn = b.groups.len().min(self.room_lines());
                parts.push(if drawn < b.values {
                    format!("top {} of {}", drawn, values(b.values))
                } else {
                    values(b.values)
                });
                if b.empty > 0 {
                    parts.push(format!("{} without {value}", scale::count(b.empty)));
                }
            }
            (Kind::Grid { rows, cols }, Some(Ok(Data::Grid(x)))) => {
                parts.push(format!("{rows} × {cols}"));
                parts.push(self.measure.name());
                if self.view > 0 {
                    parts.push(self.view_name().unwrap_or_default().to_lowercase());
                }
                for (name, shown, all) in [
                    (rows, x.rows.len(), x.row_values),
                    (cols, x.cols.len(), x.col_values),
                ] {
                    if shown < all {
                        parts.push(format!("{name}: top {} of {}", shown - 1, values(all)));
                    }
                }
            }
            (Kind::Grid { rows, cols }, _) => parts.push(format!("{rows} × {cols}")),
            (Kind::Keys { .. }, Some(Ok(Data::Keys(k)))) => parts.extend(self.keys_title(k, room)),
            (Kind::Keys { map }, _) => parts.push(format!("keys of {map}")),
            (Kind::Histogram { col }, _) => parts.push(col.clone()),
            (Kind::Bars { col }, _) => parts.push(col.clone()),
            (Kind::Boxes { value, by }, _) => parts.push(format!("{value} by {by}")),
            (Kind::Scatter { x, y }, _) => parts.push(format!("{y} against {x}")),
            (Kind::Timeline { time, value, by }, _) => {
                parts.push(timeline_name(time, value.as_deref(), by.as_deref()))
            }
        }
        let mut text = parts.join(" · ");
        while parts.len() > 1 && draw::width(&text) + 2 > room {
            parts.pop();
            text = format!("{} · …", parts.join(" · "));
        }
        format!(" {text} ")
    }

    fn render_histogram(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Some(total) = self.sample().map(|s| s.sorted.len()) else {
            return;
        };
        // The counts' labels at the left: as wide as the largest count can be, and as
        // `100%` of the running total, so the bins stay the same in both views.
        let gutter = draw::width(&scale::count(total)).max(4) + 1;
        let running = self.on("Running total");
        // Under the bars: the axis, its labels, the strip (and the strip of all rows
        // while a filter is on), the cutoffs, and the readout.
        let strips: u16 = 1 + u16::from(self.all.is_some());
        let under = 3 + strips;
        if inner.height < under + 3 || inner.width < gutter + 14 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        // The cutoffs take the room of the longest list from the first one on, so the
        // bars keep their height while cutoffs come and go; in a low pane, one line.
        let cut_lines: u16 = match self.cutoffs.len() {
            0 => 0,
            _ if inner.height >= under + CUTOFF_LINES + MIN_BARS => CUTOFF_LINES,
            _ => u16::from(inner.height >= under + 4),
        };
        let axis_x = inner.x + gutter;
        let x0 = axis_x + 1;
        self.room = (inner.right() - x0 - 1) as usize;
        let log_y = self.log_y;
        let Some(bins) = self.bins().cloned() else {
            return;
        };
        let cursor = self.cursor;
        let n = bins.len();
        let cpb = (self.room / n).max(1) as u16;
        let bars_h = inner.height - under - cut_lines;
        let top = inner.y;
        let axis_y = top + bars_h;
        // Every row of the table in the same bins, while a filter is on. They are
        // drawn behind these rows, each as a share of its own rows (a group that is 2%
        // of the rows would be flat otherwise), unless the filter is on this column:
        // then these rows are a slice of all rows by their values.
        let all_counts = self
            .all
            .as_ref()
            .map(|a| measure::counts_in(&bins, &a.sample.sorted));
        let all_total = self
            .all
            .as_ref()
            .map_or(0, |a| a.sample.sorted.len())
            .max(1);
        let behind = match (&self.all, &all_counts) {
            (Some(a), Some(c)) if !running && !a.own => Some(c.clone()),
            _ => None,
        };
        let max = bins.counts.iter().copied().max().unwrap_or(0).max(1);
        let these_total = bins.total.max(1);
        let top_share = match &behind {
            Some(b) => {
                let all = b.iter().copied().max().unwrap_or(0) as f64 / all_total as f64;
                (max as f64 / these_total as f64).max(all)
            }
            None => max as f64 / these_total as f64,
        };
        // How high a share of rows stands, from 0 to 1.
        let level = |share: f64| -> f64 {
            if running {
                share
            } else if log_y {
                let k = these_total as f64;
                (share * k).ln_1p() / (top_share * k).ln_1p()
            } else {
                share / top_share
            }
        };
        // What each bar shows: its rows, or in the running total the share of rows up
        // to and with it.
        let shown: Vec<usize> = if running {
            (0..n).map(|i| bins.up_to(i)).collect()
        } else {
            bins.counts.clone()
        };
        let dim = Style::default().fg(theme.fg_dim);
        let line = Style::default().fg(theme.border_idle);

        // The count axis: marks at round counts, `0` on the axis line; for the running
        // total, quarters of the rows; beside all rows, shares of each one's rows.
        let ticks: Vec<(f64, String)> = if running {
            [0.0, 0.25, 0.5, 0.75, 1.0]
                .iter()
                .map(|f| (*f, format!("{}%", f * 100.0)))
                .collect()
        } else if behind.is_some() {
            let (marks, step) =
                scale::ticks(0.0, top_share * 100.0, (bars_h as usize / 3).max(2), false);
            marks
                .iter()
                .map(|t| (level(t / 100.0), format!("{}%", scale::axis_text(*t, step))))
                .collect()
        } else {
            let ticks = if log_y {
                scale::log_ticks(0.0, max as f64, 1.0, (bars_h as usize / 2).max(2))
            } else {
                scale::ticks(0.0, max as f64, (bars_h as usize / 3).max(2), true).0
            };
            ticks
                .iter()
                .map(|t| {
                    let share = (*t as usize) as f64 / these_total as f64;
                    (level(share), scale::count(*t as usize))
                })
                .collect()
        };
        for y in top..axis_y {
            draw::set(buf, inner, axis_x, y, "│", line);
        }
        draw::set(buf, inner, axis_x, axis_y, "└", line);
        for (f, text) in ticks {
            let r = (f * bars_h as f64).round() as u16;
            let y = axis_y - r.min(bars_h);
            let x = axis_x.saturating_sub(draw::width(&text) + 1);
            draw::put(buf, inner, x, y, &text, dim);
            if y < axis_y {
                draw::set(buf, inner, axis_x, y, "┤", line);
            }
        }

        // The cursor's bin: a band behind it, so an empty bin shows where it is too.
        let band = Style::default().bg(theme.bg_sel);
        for y in top..axis_y {
            for x in x0 + cursor as u16 * cpb..x0 + (cursor as u16 + 1) * cpb {
                if let Some(cell) = buf.cell_mut((x, y)).filter(|_| x < inner.right()) {
                    cell.set_style(band);
                }
            }
        }
        // All rows, behind: whole cells in a colour between the background and the
        // dim text.
        if let Some(behind) = &behind {
            let shade = Style::default().bg(draw::mix(theme.bg, theme.info, 0.28));
            for (i, &count) in behind.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                let cells = ((level(count as f64 / all_total as f64) * bars_h as f64).round()
                    as u16)
                    .max(1);
                for r in 0..cells.min(bars_h) {
                    for dx in 0..cpb {
                        let x = x0 + i as u16 * cpb + dx;
                        if let Some(cell) = buf
                            .cell_mut((x, axis_y - 1 - r))
                            .filter(|_| x < inner.right())
                        {
                            cell.set_style(shade);
                        }
                    }
                }
            }
        }
        // The bars, in eighths of a cell. A bin that holds anything shows at least one
        // eighth, so a lone outlier is never invisible.
        for (i, &count) in shown.iter().enumerate() {
            if count == 0 {
                continue;
            }
            let eighths = ((level(count as f64 / these_total as f64) * bars_h as f64 * 8.0).round()
                as usize)
                .max(1);
            let style = Style::default().fg(if i == cursor {
                theme.accent
            } else {
                theme.info
            });
            for r in 0..bars_h {
                let Some(symbol) = draw::bar_cell(eighths, r as usize) else {
                    break;
                };
                for dx in 0..cpb {
                    let x = x0 + i as u16 * cpb + dx;
                    draw::set(buf, inner, x, axis_y - 1 - r, symbol, style);
                }
            }
        }

        // The value axis: a line, and labels at the edges where they fit.
        let bars_w = cpb * n as u16;
        for x in x0..(x0 + bars_w).min(inner.right()) {
            draw::set(buf, inner, x, axis_y, "─", line);
        }
        let labels = edge_labels(&bins);
        let widest = labels.iter().map(|l| draw::width(l)).max().unwrap_or(1);
        let every = [1usize, 2, 5, 10, 20, 50, 100, 200, 500]
            .into_iter()
            .find(|m| *m as u16 * cpb > widest)
            .unwrap_or(1000);
        let step = match bins.scale.log {
            false => bins.edges.get(1).map(|e| e - bins.edges[0]),
            true => None,
        };
        let mut free = x0;
        for (i, label) in labels.iter().enumerate() {
            let round = match step {
                Some(s) if s > 0.0 => {
                    ((bins.edges[i] / s).round() as i64).rem_euclid(every as i64) == 0
                }
                _ => i % every == 0,
            };
            let x = x0 + i as u16 * cpb;
            if !round || x < free || x + draw::width(label) > inner.right() {
                continue;
            }
            draw::set(buf, inner, x, axis_y, "┬", line);
            free = draw::put(buf, inner, x, axis_y + 1, label, dim) + 1;
        }

        // The cutoffs: a dashed line up from the axis through the empty cells.
        let room_w = bars_w.min(inner.right().saturating_sub(x0));
        for (k, v) in self.cutoffs.iter().enumerate() {
            let Some(dx) = measure::cutoff_cell(&bins, *v, cpb, room_w) else {
                continue;
            };
            let style = if Some(k) == self.cut_at {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.warn)
            };
            for y in top..axis_y {
                if buf.cell((x0 + dx, y)).is_some_and(|c| c.symbol() == " ") {
                    draw::set(buf, inner, x0 + dx, y, "┊", style);
                }
            }
            draw::set(buf, inner, x0 + dx, axis_y, "┴", style);
        }

        // The strip: where the middle half, p10 to p90 and p1 to p99 of the rows lie,
        // each row beyond as a dot, the median and the mean; then all rows.
        let mut strip_rows = Vec::new();
        if let Some(s) = self.sample() {
            strip_rows.push((s.sorted.clone(), false));
        }
        if let Some(a) = &self.all {
            strip_rows.push((a.sample.sorted.clone(), true));
        }
        for (k, (sorted, all)) in strip_rows.iter().enumerate() {
            let y = axis_y + 2 + k as u16;
            let cells = measure::strip(&bins, sorted, cpb, room_w);
            let (body, mark) = if *all {
                // `all`, or `first` for the first rows of a cut result.
                let tag = self
                    .all
                    .as_ref()
                    .map_or("all", |a| a.name.split(' ').next().unwrap_or("all"));
                let x = axis_x.saturating_sub(draw::width(tag) + 1).max(inner.x);
                draw::put(buf, inner, x, y, tag, dim);
                (dim, dim.add_modifier(Modifier::BOLD))
            } else {
                (
                    Style::default().fg(theme.info),
                    Style::default().fg(theme.warn).add_modifier(Modifier::BOLD),
                )
            };
            for (dx, c) in cells.iter().enumerate() {
                let style = match *c {
                    measure::MEDIAN | measure::MEAN => mark,
                    measure::PAST_LEFT | measure::PAST_RIGHT => dim,
                    _ => body,
                };
                if *c != ' ' {
                    draw::set(buf, inner, x0 + dx as u16, y, &c.to_string(), style);
                }
            }
        }

        // The cutoffs read: one in a sentence, several as a table.
        let cut_y = axis_y + 2 + strips;
        let text_w = inner.width.saturating_sub(2) as usize;
        if cut_lines == 1 || (cut_lines > 1 && self.cutoffs.len() == 1) {
            let at = self.cut_at.unwrap_or(self.cutoffs.len() - 1);
            let v = self.cutoffs[at];
            let sentence = self.cutoff_sentence(v, text_w, true);
            let style = if self.cut_at.is_some() {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            draw::put(buf, inner, inner.x + 1, cut_y, &sentence, style);
        } else if cut_lines > 1 {
            let (header, lines) = self.cutoff_table();
            measure::draw_table(
                buf,
                inner,
                (inner.x + 1, cut_y),
                &header,
                &lines,
                self.cut_at,
                theme,
            );
        }

        // The bottom line: the cutoff being typed, or the readout of the cursor's bin;
        // in the running total, the rows up to it.
        let y = inner.bottom() - 1;
        if let Some(typed) = &self.asking {
            let bold = Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD);
            let x = draw::put(
                buf,
                inner,
                inner.x + 1,
                y,
                "Cutoff, rows at or above: ",
                dim,
            );
            let x = draw::put(buf, inner, x, y, &format!("{typed}▏"), bold);
            if typed.is_empty() {
                let hint = format!(
                    "   Enter alone: {}, where the bin starts",
                    scale::exact_grouped(bins.edges[cursor])
                );
                draw::put(buf, inner, x, y, &hint, dim);
            }
            return;
        }
        if running {
            let sentence = bins.running(cursor);
            let (share, rest) = sentence.split_once(" of ").unwrap_or((&sentence, ""));
            let bold = Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD);
            let x = draw::put(buf, inner, inner.x + 1, y, share, bold);
            let rest = format!(" of {rest}");
            draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
            return;
        }
        // Every bin is read at the shortest wording any of them needs in this pane, so
        // moving the cursor changes the numbers and nothing else.
        let mut readouts = Vec::with_capacity(n);
        for i in 0..n {
            let mut r = bins.readout(i);
            r.held = self
                .read_value(bins.edges[i])
                .and_then(|(read, _)| read.held_text())
                .filter(|_| !(bins.zero && i == 0));
            r.all_share = all_counts
                .as_ref()
                .zip(self.all.as_ref())
                .map(|(c, a)| format!("{} {}", a.name, scale::share(c[i], all_total)));
            readouts.push(r);
        }
        let level = readouts
            .iter()
            .map(|r| r.level_for(text_w))
            .max()
            .unwrap_or(0);
        let readout = readouts.swap_remove(cursor);
        let x = draw::put(
            buf,
            inner,
            inner.x + 1,
            y,
            &readout.range,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        );
        let text = readout.at_level(level);
        let rest = text[readout.range.len()..].to_string();
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }

    /// The share curve: a bar per column, as tall as the share of the sum the rows up
    /// to the end of the column hold, the largest rows first.
    fn render_curve(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let v = self.cut();
        let curve = match self.curve() {
            Some(Ok(c)) => c.clone(),
            Some(Err(why)) => {
                let why = why.clone();
                say(buf, inner, theme, &why);
                return;
            }
            None => return,
        };
        let gutter = 5;
        if inner.height < 6 || inner.width < gutter + 14 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let axis_x = inner.x + gutter;
        let x0 = axis_x + 1;
        let w = inner.right() - x0 - 1;
        self.curve_w = w;
        let h = inner.height - 3;
        let (top, axis_y) = (inner.y, inner.y + h);
        let dim = Style::default().fg(theme.fg_dim);
        let line = Style::default().fg(theme.border_idle);

        // Up the side: the share of the sum, in quarters.
        for y in top..axis_y {
            draw::set(buf, inner, axis_x, y, "│", line);
        }
        draw::set(buf, inner, axis_x, axis_y, "└", line);
        for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let y = axis_y - ((f * h as f64).round() as u16).min(h);
            let text = format!("{}%", f * 100.0);
            draw::put(buf, inner, axis_x - draw::width(&text) - 1, y, &text, dim);
            if y < axis_y {
                draw::set(buf, inner, axis_x, y, "┤", line);
            }
        }

        // The cursor's column, a band behind it; then a bar per column.
        let at = curve.column_of(curve.at_or_above(v), w as usize) as u16;
        for y in top..axis_y {
            if let Some(cell) = buf.cell_mut((x0 + at, y)) {
                cell.set_style(Style::default().bg(theme.bg_sel));
            }
        }
        for c in 0..w {
            let f = curve.sum_share(curve.rows_to(c as usize, w as usize));
            let eighths = ((f * h as f64 * 8.0).round() as usize).max(1);
            let style = Style::default().fg(if c == at { theme.accent } else { theme.info });
            for r in 0..h {
                let Some(symbol) = draw::bar_cell(eighths, r as usize) else {
                    break;
                };
                draw::set(buf, inner, x0 + c, axis_y - 1 - r, symbol, style);
            }
        }

        // Along the bottom: the share of rows, its name near the right end.
        for x in x0..x0 + w {
            draw::set(buf, inner, x, axis_y, "─", line);
        }
        let name = " share of rows ";
        let tx = (x0 + w).saturating_sub(draw::width(name) + 1).max(x0);
        let title_end = draw::put(
            buf,
            inner,
            tx,
            axis_y,
            name,
            Style::default().fg(theme.info).add_modifier(Modifier::BOLD),
        );
        let mut free = inner.x + 1;
        for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let cx = x0 + ((f * w as f64).round() as u16).min(w - 1);
            let label = format!("{}%", f * 100.0);
            let lw = draw::width(&label);
            let start = cx.saturating_sub(lw / 2);
            if start < free || start + lw > inner.right() {
                continue;
            }
            if !(tx..title_end).contains(&cx) {
                draw::set(buf, inner, cx, axis_y, "┬", line);
            }
            free = draw::put(buf, inner, start, axis_y + 1, &label, dim) + 1;
        }

        // The sentence, its numbers about the rows really at or above the cut.
        let sentence = curve.sentence(v);
        let y = inner.bottom() - 1;
        let (head, tail) = sentence.split_once(" hold ").unwrap_or((&sentence, ""));
        let x = draw::put(
            buf,
            inner,
            inner.x + 1,
            y,
            head,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        );
        draw::put(
            buf,
            inner,
            x,
            y,
            &format!(" hold {tail}"),
            Style::default().fg(theme.fg),
        );
    }

    /// The grid of weekday by hour: seven lines, 24 columns, each cell shaded by its
    /// rows against the fullest cell.
    fn render_week(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Some((week, empty)) = self.timeline().map(|t| (timeline::week(t), t.empty)) else {
            return;
        };
        if self.grid.is_none() {
            // At first on the latest time.
            self.grid = self
                .timeline()
                .and_then(|t| t.t.last().copied())
                .map(timeline::weekday_hour);
        }
        let (gd, gh) = self.grid.unwrap_or((0, 0));
        let label_w = 4u16;
        let cw = inner.width.saturating_sub(label_w + 2) / 24;
        if inner.height < 11 || cw < 2 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let x0 = inner.x + 1 + label_w;
        let top = inner.y + 1;
        // A taller line per day when the pane has room, with a gap under each.
        let rh = (inner.height.saturating_sub(5) / 7).clamp(1, 3);
        let filled = rh.saturating_sub(1).max(1);
        let max = week
            .rows
            .iter()
            .flatten()
            .copied()
            .max()
            .unwrap_or(0)
            .max(1);
        let dim = Style::default().fg(theme.fg_dim);
        // The hours along the top: every hour when there is room, else every third.
        let every = if cw >= 3 { 1 } else { 3 };
        for hour in (0..24).step_by(every) {
            let label = format!("{hour}");
            let x = x0 + hour as u16 * cw;
            draw::put(buf, inner, x, inner.y, &label, dim);
        }
        // The grid's shades, under glyphs as dense as the share.
        let ramp = draw::shade_ramp(theme);
        let shade = |level: usize| Style::default().fg(theme.info).bg(ramp[level - 1]);
        for (d, name) in timeline::WEEKDAYS.iter().enumerate() {
            let y = top + d as u16 * rh;
            let here_line = d == gd;
            let name_style = if here_line {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            draw::put(buf, inner, inner.x + 1, y, &name[..3], name_style);
            for (hour, &n) in week.rows[d].iter().enumerate() {
                // Five shades: none, then quarters of the fullest cell.
                let level = match n {
                    0 => 0,
                    n => ((n * 4).div_ceil(max)).clamp(1, 4),
                };
                let symbol = SHADES[level];
                let mut style = if level == 0 { dim } else { shade(level) };
                if (d, hour) == (gd, gh) {
                    style = Style::default().fg(theme.accent).bg(theme.bg_sel);
                }
                let x = x0 + hour as u16 * cw;
                for dy in 0..filled {
                    for dx in 0..cw - 1 {
                        let symbol = match level == 0 && (dx > 0 || dy > 0) {
                            true => " ",
                            false => symbol,
                        };
                        draw::set(buf, inner, x + dx, y + dy, symbol, style);
                    }
                }
            }
        }
        // The key to the shades, under the grid: the rows each shade stands for.
        let key_y = top + 7 * rh + 1 - (rh - filled);
        let mut x = draw::put(buf, inner, inner.x + 1, key_y, "· none", dim) + 2;
        let mut below = 0;
        for (level, symbol) in SHADES.iter().enumerate().skip(1) {
            let upto = max * level / 4;
            if upto <= below {
                continue;
            }
            let mut text = if below + 1 == upto {
                scale::count(upto)
            } else {
                format!("{} to {}", scale::count(below + 1), scale::count(upto))
            };
            if level == 4 {
                text += " rows";
            }
            x = draw::put(buf, inner, x, key_y, symbol, shade(level));
            x = draw::put(buf, inner, x + 1, key_y, &text, dim) + 2;
            below = upto;
        }
        // The cell under the cursor.
        let n = week.rows[gd][gh];
        let when = format!(
            "{} {:02}:00 to {:02}:00",
            timeline::WEEKDAYS[gd],
            gh,
            (gh + 1) % 24
        );
        let rest = format!(
            "   {} · {} of {}",
            rows(n),
            scale::share(n, week.total),
            scale::rows_base(empty)
        );
        let y = inner.bottom() - 1;
        let x = draw::put(
            buf,
            inner,
            inner.x + 1,
            y,
            &when,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        );
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }

    fn render_scatter(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Some(points) = self.points() else {
            return;
        };
        let Kind::Scatter {
            x: x_name,
            y: y_name,
        } = self.kind.clone()
        else {
            return;
        };
        let (x_int, y_int) = (points.x_integer, points.y_integer);
        if inner.height < 8 || inner.width < 30 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let h = inner.height - 4;
        let y_range = {
            let p = points;
            p.y.iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                    (a.min(*v), b.max(*v))
                })
        };
        let y_c = scale::log_constant(&points.y, y_int);
        let x_c = scale::log_constant(&points.x, x_int);
        let (y_ticks, y_labels) =
            y_marks(y_range.0, y_range.1, self.log_y.then_some(y_c), h, y_int);
        let gutter = y_labels.iter().map(|l| draw::width(l)).max().unwrap_or(1) + 1;
        let axis_x = inner.x + gutter;
        let x0 = axis_x + 1;
        let w = inner.right().saturating_sub(x0 + 1);
        if w < 10 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        self.plot = (w, h);
        let Some(raster) = self.raster().cloned() else {
            return;
        };
        let point = self.point;
        let top = inner.y + 1;
        let axis_y = top + h;
        let dim = Style::default().fg(theme.fg_dim);
        let line = Style::default().fg(theme.border_idle);
        let name = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);

        // The Y axis, its name above it.
        draw::put(buf, inner, axis_x, inner.y, &y_name, name);
        for y in top..axis_y {
            draw::set(buf, inner, axis_x, y, "│", line);
        }
        draw::set(buf, inner, axis_x, axis_y, "└", line);
        for (v, label) in y_ticks.iter().zip(&y_labels) {
            let y = top + (raster.dot_y(*v) / 4) as u16;
            draw::put(buf, inner, axis_x - draw::width(label) - 1, y, label, dim);
            draw::set(buf, inner, axis_x, y, "┤", line);
        }

        // The X axis: a line with its name at the right end, values under it.
        for x in x0..x0 + w {
            draw::set(buf, inner, x, axis_y, "─", line);
        }
        let x_range = raster.x_range;
        let mut max_ticks = (w as usize / 8).max(2);
        let (x_ticks, x_labels) = loop {
            let (t, labels) = axis_marks(
                x_range.0,
                x_range.1,
                self.log_x.then_some(x_c),
                max_ticks,
                x_int,
            );
            let widest = labels
                .iter()
                .map(|l| draw::width(l) as usize)
                .max()
                .unwrap_or(1);
            if (widest + 2) * labels.len() <= w as usize || max_ticks <= 2 {
                break (t, labels);
            }
            max_ticks -= 1;
        };
        // The name sits in the line near its right end; no tick mark cuts into it.
        let x_title = format!(" {} ", x_name);
        let tx = (x0 + w).saturating_sub(draw::width(&x_title) + 1).max(x0);
        let title_end = draw::put(buf, inner, tx, axis_y, &x_title, name);
        // Under the axis corner the row is empty: a centred label may reach into it.
        let mut free = inner.x + 1;
        for (v, label) in x_ticks.iter().zip(&x_labels) {
            let cx = x0 + (raster.dot_x(*v) / 2) as u16;
            let lw = draw::width(label);
            // Centred on its mark, or left out: a label pushed aside would read as another time.
            let start = cx.saturating_sub(lw / 2);
            if start < free || start + lw > inner.right() {
                continue;
            }
            if !(tx..title_end).contains(&cx) {
                draw::set(buf, inner, cx, axis_y, "┬", line);
            }
            free = draw::put(buf, inner, start, axis_y + 1, label, dim) + 1;
        }

        if self.on("Median in ranges") {
            self.render_ranges(buf, inner, theme, (x0, top), &raster, &x_name, &y_name);
            return;
        }

        // The dots: coloured by the value of `b` when there is one (a cell takes the
        // colour of most of its points; `other` is dim), else by how many points share
        // each cell.
        let colours = match &self.colours {
            Some(Ok(c)) => Some(c),
            _ => None,
        };
        let groups = colours.map(|c| scatter::cell_groups(&raster, &c.group));
        let ramp = draw::density_ramp(theme);
        for cy in 0..raster.h {
            for cx in 0..raster.w {
                let at = cy as usize * raster.w as usize + cx as usize;
                let (bits, count) = raster.cells[at];
                if count == 0 {
                    continue;
                }
                let colour = match (&groups, colours) {
                    (Some(groups), Some(c)) => match groups[at] {
                        Some(g) if (g as usize) < c.names.len() => {
                            theme.series[g as usize % theme.series.len()]
                        }
                        _ => theme.fg_dim,
                    },
                    _ => ramp[draw::density_level(count, raster.max)],
                };
                let mut s = [0u8; 4];
                draw::set(
                    buf,
                    inner,
                    x0 + cx,
                    top + cy,
                    draw::braille(bits).encode_utf8(&mut s),
                    Style::default().fg(colour),
                );
            }
        }
        // The key to the colours, after the name up the side.
        if let Some(c) = colours {
            let mut kx = axis_x + draw::width(&y_name) + 1;
            let names = c
                .names
                .iter()
                .enumerate()
                .map(|(g, n)| (n.clone(), theme.series[g % theme.series.len()]));
            let other = (c.other_values > 0)
                .then(|| (format!("other ({})", values(c.other_values)), theme.fg_dim));
            for (n, colour) in names.chain(other) {
                kx = draw::put(
                    buf,
                    inner,
                    kx + 2,
                    inner.y,
                    "■ ",
                    Style::default().fg(colour),
                );
                kx = draw::put(buf, inner, kx, inner.y, &n, Style::default().fg(theme.fg));
            }
        }

        let y = inner.bottom() - 1;
        let bold = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);
        // A box being drawn: its cells shaded, the rows inside counted.
        if let Some((a, b)) = self.boxsel {
            let (bx0, bx1) = (a.0.min(b.0), a.0.max(b.0));
            let (by0, by1) = (a.1.min(b.1), a.1.max(b.1));
            for cy in by0..=by1.min(raster.h - 1) {
                for cx in bx0..=bx1.min(raster.w - 1) {
                    if let Some(cell) = buf.cell_mut((x0 + cx, top + cy)) {
                        cell.set_bg(theme.bg_sel);
                    }
                }
            }
            if let Some(cell) = buf.cell_mut((x0 + b.0, top + b.1)) {
                cell.set_bg(theme.accent).set_fg(theme.bg);
            }
            let Some((n, xs, ys)) = self.box_rows() else {
                return;
            };
            let head = format!("{} in the box", rows(n));
            let x = draw::put(buf, inner, inner.x + 1, y, &head, bold);
            if n > 0 {
                let g = scale::exact_grouped;
                let rest = format!(
                    " · {x_name} {} to {} · {y_name} {} to {}",
                    g(xs.0),
                    g(xs.1),
                    g(ys.0),
                    g(ys.1)
                );
                draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
            }
            return;
        }

        // The crosshair, through the empty cells of the point's column and row.
        let Some(i) = point else {
            return;
        };
        let (pcx, pcy) = scatter::Raster::cell_of(raster.dots[i]);
        let cross = Style::default().fg(theme.fg_muted);
        let empty =
            |cx: u16, cy: u16| raster.cells[cy as usize * raster.w as usize + cx as usize].1 == 0;
        for cy in 0..raster.h {
            if cy != pcy && empty(pcx, cy) {
                draw::set(buf, inner, x0 + pcx, top + cy, "│", cross);
            }
        }
        for cx in 0..raster.w {
            if cx != pcx && empty(cx, pcy) {
                draw::set(buf, inner, x0 + cx, top + pcy, "─", cross);
            }
        }
        if let Some(cell) = buf.cell_mut((x0 + pcx, top + pcy)) {
            cell.set_style(Style::default().bg(theme.accent).fg(theme.bg));
        }

        // The readout: both values, the value of `b`, and the row.
        let Some(points) = self.points() else {
            return;
        };
        let here = raster.dots[i];
        let same = raster.dots.iter().filter(|d| **d == here).count();
        let mut text = format!(
            "{} {} · {} {}",
            x_name,
            scale::exact_grouped(points.x[i]),
            y_name,
            scale::exact_grouped(points.y[i])
        );
        if let Some(c) = colours {
            text += &format!(" · {} {}", c.column, c.value[i]);
        }
        let mut rest = format!("   row {}", scale::count(points.row[i] + 1));
        if same > 1 {
            rest += &format!(" · {} points on this dot", scale::count(same));
        }
        let x = draw::put(buf, inner, inner.x + 1, y, &text, bold);
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }

    /// The median of the second number in ranges of the first, on the scatter's axes:
    /// a band from p25 to p75 and the median across each range.
    #[allow(clippy::too_many_arguments)]
    fn render_ranges(
        &mut self,
        buf: &mut Buffer,
        inner: Rect,
        theme: &Theme,
        (x0, top): (u16, u16),
        raster: &scatter::Raster,
        x_name: &str,
        y_name: &str,
    ) {
        let at = self.range_cursor();
        let Some(ranges) = self.scatter_ranges().map(<[_]>::to_vec) else {
            return;
        };
        let w = raster.w;
        let col = |v: f64| (raster.dot_x(v) / 2).min(w as u32 - 1) as u16;
        let row = |v: f64| (raster.dot_y(v) / 4).min(raster.h as u32 - 1) as u16;
        let band = Style::default().fg(draw::mix(theme.info, theme.bg, 0.45));
        for (i, r) in ranges.iter().enumerate() {
            let here = i == at;
            // Each range from its first cell to the cell before the next range's.
            let c0 = col(r.lo);
            let c1 = match ranges.get(i + 1) {
                Some(next) => col(next.lo).saturating_sub(1).max(c0),
                None => w - 1,
            };
            let (top_row, bottom_row, mid) = (row(r.p75), row(r.p25), row(r.median));
            for cx in c0..=c1 {
                if here {
                    for cy in 0..raster.h {
                        if let Some(cell) = buf.cell_mut((x0 + cx, top + cy)) {
                            cell.set_bg(theme.bg_sel);
                        }
                    }
                }
                for cy in top_row..=bottom_row {
                    draw::set(buf, inner, x0 + cx, top + cy, "░", band);
                }
                let median = Style::default()
                    .fg(if here { theme.accent } else { theme.info })
                    .add_modifier(Modifier::BOLD);
                draw::set(buf, inner, x0 + cx, top + mid, "━", median);
            }
        }
        let Some(r) = ranges.get(at) else {
            return;
        };
        let g = scale::exact_grouped;
        let head = format!("{x_name} {}", r.label());
        let rest = format!(
            "   {} · median {y_name} {} · p25 {} · p75 {}",
            rows(r.rows),
            g(r.median),
            g(r.p25),
            g(r.p75)
        );
        let y = inner.bottom() - 1;
        let bold = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);
        let x = draw::put(buf, inner, inner.x + 1, y, &head, bold);
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }

    fn render_timeline(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Kind::Timeline { time, value, .. } = self.kind.clone() else {
            return;
        };
        let Some((counts, date_only, names)) = self
            .timeline()
            .map(|t| (t.counts, t.date_only, t.names.clone()))
        else {
            return;
        };
        if inner.height < 8 || inner.width < 30 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let h = inner.height - 4;
        // A first pass at about the final width gives the values the marks need.
        if self.plot.1 != h || self.plot.0 == 0 {
            self.plot = (inner.width.saturating_sub(10), h);
        }
        let Some((lo, hi, c)) = self
            .lines()
            .map(|r| (r.y_range.0, r.y_range.1, r.y_axis.scale.c))
        else {
            return;
        };
        // Shares of the period read in percent.
        let share = self.on("Share of the period");
        let percent = |labels: Vec<String>| -> Vec<String> {
            match share {
                true => labels.into_iter().map(|l| l + "%").collect(),
                false => labels,
            }
        };
        let (_, labels) = y_marks(lo, hi, self.log_y.then_some(c), h, counts);
        let labels = percent(labels);
        let mut gutter = labels.iter().map(|l| draw::width(l)).max().unwrap_or(1) + 1;
        // Rows and their shares keep one gutter, so the times stay put across `Tab`.
        if self.views().contains(&"Share of the period") {
            gutter = gutter.max(5);
        }
        let axis_x = inner.x + gutter;
        let x0 = axis_x + 1;
        let w = inner.right().saturating_sub(x0 + 1);
        if w < 10 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        self.plot = (w, h);
        let Some(raster) = self.lines().cloned() else {
            return;
        };
        let slot = self.slot;
        let (lo, hi) = raster.y_range;
        let (y_ticks, y_labels) = y_marks(lo, hi, self.log_y.then_some(c), h, counts);
        let y_labels = percent(y_labels);
        let top = inner.y + 1;
        let axis_y = top + h;
        let dim = Style::default().fg(theme.fg_dim);
        let line = Style::default().fg(theme.border_idle);
        let bold = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);
        let colour = |g: usize| {
            if names.len() == 1 {
                theme.info
            } else {
                theme.series[g % theme.series.len()]
            }
        };

        // What goes up the side, and a key to the lines' colours.
        let title = match (&value, raster.unit) {
            (Some(v), _) => v.clone(),
            (None, Some(u)) if share => format!("share of rows per {}", u.name()),
            (None, Some(u)) => format!("rows per {}", u.name()),
            (None, None) => "rows".to_string(),
        };
        let mut x = draw::put(buf, inner, axis_x, inner.y, &title, bold);
        if names.len() > 1 {
            for (g, name) in names.iter().enumerate() {
                x = draw::put(
                    buf,
                    inner,
                    x + 3,
                    inner.y,
                    "■ ",
                    Style::default().fg(colour(g)),
                );
                x = draw::put(buf, inner, x, inner.y, name, Style::default().fg(theme.fg));
            }
        }

        // The value axis.
        for y in top..axis_y {
            draw::set(buf, inner, axis_x, y, "│", line);
        }
        draw::set(buf, inner, axis_x, axis_y, "└", line);
        for (v, label) in y_ticks.iter().zip(&y_labels) {
            let y = top + (raster.dy(*v) / 4) as u16;
            let lx = axis_x.saturating_sub(draw::width(label) + 1);
            draw::put(buf, inner, lx, y, label, dim);
            draw::set(buf, inner, axis_x, y, "┤", line);
        }

        // The time axis: marks on round times, the column's name near the right end.
        for x in x0..x0 + w {
            draw::set(buf, inner, x, axis_y, "─", line);
        }
        let x_title = format!(" {} ", time);
        let tx = (x0 + w).saturating_sub(draw::width(&x_title) + 1).max(x0);
        let title_end = draw::put(buf, inner, tx, axis_y, &x_title, bold);
        let unit = timeline::mark_unit(raster.t0, raster.t1, w, date_only);
        let mut t = unit.floor(raster.t0);
        if t < raster.t0 {
            t = unit.next(t);
        }
        // Under the axis corner the row is empty: a centred label may reach into it.
        let mut free = inner.x + 1;
        while t <= raster.t1 {
            let cx = x0 + (raster.dx(t) / 2) as u16;
            let label = unit.label(t);
            let lw = draw::width(&label);
            // Centred on its mark, or left out: a label pushed aside would read as another time.
            let start = cx.saturating_sub(lw / 2);
            if start >= free && start + lw <= inner.right() {
                if !(tx..title_end).contains(&cx) {
                    draw::set(buf, inner, cx, axis_y, "┬", line);
                }
                free = draw::put(buf, inner, start, axis_y + 1, &label, dim) + 1;
            }
            t = unit.next(t);
        }

        // The lines.
        for cy in 0..raster.h {
            for cx in 0..raster.w {
                let (bits, g) = raster.cells[cy as usize * raster.w as usize + cx as usize];
                if bits == 0 {
                    continue;
                }
                let mut s = [0u8; 4];
                let symbol = draw::braille(bits).encode_utf8(&mut s);
                draw::set(
                    buf,
                    inner,
                    x0 + cx,
                    top + cy,
                    symbol,
                    Style::default().fg(colour(g)),
                );
            }
        }

        // The cursor: a column, shaded where the lines cross it.
        let Some(at) = raster.slots.get(slot) else {
            return;
        };
        for cy in 0..raster.h {
            let (x, y) = (x0 + at.cx, top + cy);
            if raster.cells[cy as usize * raster.w as usize + at.cx as usize].0 == 0 {
                draw::set(buf, inner, x, y, "│", Style::default().fg(theme.fg_muted));
            } else if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_bg(theme.bg_sel);
            }
        }
        let (when, what) = timeline::readout(at, raster.unit, date_only, &names, share);
        let y = inner.bottom() - 1;
        let x = draw::put(
            buf,
            inner,
            inner.x + 1,
            y,
            &when,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        );
        draw::put(
            buf,
            inner,
            x,
            y,
            &format!("   {what}"),
            Style::default().fg(theme.fg),
        );
    }

    /// "Values by rows": a line per count of rows (or range of counts), its bar as long
    /// as the values that have it.
    fn render_repeats(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let lines = self.repeat_lines();
        let Some(Ok(Data::Bars(b))) = &self.data else {
            return;
        };
        if lines.is_empty() {
            say(buf, inner, theme, "No rows to chart");
            return;
        }
        if inner.height < 3 || inner.width < 30 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let at = self.repeat_cursor(&lines);
        let total = b.counts.len();
        let labels: Vec<String> = lines.iter().map(bars::Repeat::label).collect();
        let numbers: Vec<String> = lines.iter().map(|l| values(l.values)).collect();
        let shares: Vec<String> = lines
            .iter()
            .map(|l| scale::share(l.values, total))
            .collect();
        let widest = |t: &[String]| t.iter().map(|s| draw::width(s)).max().unwrap_or(0);
        let name_w = widest(&labels);
        let (num_w, share_w) = (widest(&numbers), widest(&shares));
        let x0 = inner.x + 1;
        let right = inner.right() - 1;
        let num_end = right - share_w - 2;
        let bar_x = x0 + name_w + 2;
        let bar_end = num_end.saturating_sub(num_w + 2);
        if bar_end < bar_x + 4 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let bar_w = (bar_end - bar_x) as f64;
        let max = lines.iter().map(|l| l.values).max().unwrap_or(1).max(1) as f64;
        let dim = Style::default().fg(theme.fg_dim);
        for (i, line) in lines.iter().enumerate() {
            let y = inner.y + i as u16;
            let here = i == at;
            if here {
                for x in inner.x..inner.right() {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(Style::default().bg(theme.bg_sel));
                    }
                }
            }
            let name = if here {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            draw::put(buf, inner, x0, y, &labels[i], name);
            let eighths = ((line.values as f64 / max * bar_w * 8.0).round() as usize).max(1);
            let colour = if here { theme.accent } else { theme.info };
            draw::put(
                buf,
                inner,
                bar_x,
                y,
                &draw::side_bar(eighths),
                Style::default().fg(colour),
            );
            let number = &numbers[i];
            let fg = Style::default().fg(theme.fg);
            draw::put(buf, inner, num_end - draw::width(number), y, number, fg);
            draw::put(
                buf,
                inner,
                right - draw::width(&shares[i]),
                y,
                &shares[i],
                dim,
            );
        }
        let line = &lines[at];
        let rest = format!(
            ": {} · {} of values · {} · {} of rows",
            values(line.values),
            scale::share(line.values, total),
            rows(line.rows),
            scale::share(line.rows, b.rows)
        );
        let y = inner.bottom() - 1;
        let bold = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);
        let x = draw::put(buf, inner, x0, y, &labels[at], bold);
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }

    fn render_bars(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let lines = self.bar_lines();
        let Some(Ok(Data::Bars(b))) = &self.data else {
            return;
        };
        if lines.is_empty() {
            say(buf, inner, theme, "No rows to chart");
            return;
        }
        if inner.height < 3 || inner.width < 30 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let keys: Vec<&str> = lines.iter().map(|l| l.key.as_str()).collect();
        let at = self.cursor_in(&keys);
        let measure = &self.measure;
        let measured = self.measured.as_ref();
        let amounts: Vec<Option<f64>> = lines
            .iter()
            .map(|l| {
                let keys: Vec<&str> = l.keys.iter().map(String::as_str).collect();
                bars::value_of(measure, &keys, l.rows, measured)
            })
            .collect();
        // A share of the whole sum reads only when no sum is below zero.
        let whole = measured
            .filter(|m| m.sums.values().all(|v| *v >= 0.0))
            .map(|m| m.sums.values().sum::<f64>());
        let share = |i: usize| -> String {
            match (measure, amounts[i], whole) {
                (Measure::Rows, _, _) => scale::share(lines[i].rows, b.rows),
                (Measure::Sum(_), Some(v), Some(whole)) => bars::share_of(v, whole),
                (Measure::Sum(_), _, _) => String::new(),
                _ => rows(lines[i].rows),
            }
        };
        let numbers = bars::value_texts(measure, &amounts);
        let shares: Vec<String> = (0..lines.len()).map(share).collect();

        // Name, bar, number and share, the numbers right-aligned at the end.
        let widest = |t: &[String]| t.iter().map(|s| draw::width(s)).max().unwrap_or(0);
        let labels: Vec<String> = lines.iter().map(|l| l.label.clone()).collect();
        let name_w = widest(&labels).min((inner.width / 3).max(10));
        let (num_w, share_w) = (widest(&numbers), widest(&shares));
        let x0 = inner.x + 1;
        let right = inner.right() - 1;
        let num_end = right - share_w - if share_w > 0 { 2 } else { 0 };
        let bar_x = x0 + name_w + 2;
        let bar_end = num_end.saturating_sub(num_w + 2);
        if bar_end < bar_x + 4 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let bar_w = (bar_end - bar_x) as f64;
        // The line of the other values is many values together, not one to compare:
        // it has its numbers but no bar, and the bars are scaled without it.
        let is_other = |i: usize| lines[i].key == bars::OTHER_KEY;
        let max = (0..lines.len())
            .filter(|i| !is_other(*i))
            .filter_map(|i| amounts[i])
            .fold(0.0f64, |m, v| m.max(v.abs()));
        let dim = Style::default().fg(theme.fg_dim);
        for (i, line) in lines.iter().enumerate() {
            let y = inner.y + i as u16;
            let here = i == at;
            if here {
                for x in inner.x..inner.right() {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(Style::default().bg(theme.bg_sel));
                    }
                }
            }
            let name = if here {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            let name = if is_other(i) && !here { dim } else { name };
            draw::put(buf, inner, x0, y, &cut(&line.label, name_w), name);
            if let Some(v) = amounts[i].filter(|v| *v != 0.0 && max > 0.0 && !is_other(i)) {
                let eighths = ((v.abs() / max * bar_w * 8.0).round() as usize).max(1);
                let colour = match (here, v < 0.0) {
                    (true, _) => theme.accent,
                    (false, true) => theme.warn,
                    (false, false) => theme.info,
                };
                let bar = draw::side_bar(eighths);
                draw::put(buf, inner, bar_x, y, &bar, Style::default().fg(colour));
            }
            let number = &numbers[i];
            draw::put(
                buf,
                inner,
                num_end - draw::width(number),
                y,
                number,
                Style::default().fg(theme.fg),
            );
            let share = &shares[i];
            draw::put(buf, inner, right - draw::width(share), y, share, dim);
        }

        // The readout of the bar under the cursor.
        let line = &lines[at];
        let mut rest = format!(
            "   {} · {} of rows",
            rows(line.rows),
            scale::share(line.rows, b.rows)
        );
        match (measure, amounts[at]) {
            (Measure::Rows, _) => {}
            (m, None) => rest += &format!(" · no {} in these rows", m.column().unwrap_or_default()),
            (m @ Measure::Sum(_), Some(v)) => {
                rest += &format!(" · {} {}", m.name(), bars::value_text(m, Some(v)));
                if let Some(share) = whole
                    .map(|w| bars::share_of(v, w))
                    .filter(|s| !s.is_empty())
                {
                    rest += &format!(" · {share} of the sum");
                }
            }
            (m, Some(v)) => rest += &format!(" · {} {}", m.name(), bars::value_text(m, Some(v))),
        }
        let y = inner.bottom() - 1;
        let x = draw::put(
            buf,
            inner,
            x0,
            y,
            &line.label,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        );
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }

    fn render_boxes(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Some(Ok(Data::Boxes(b))) = &self.data else {
            return;
        };
        let shown = &b.groups[..b.groups.len().min(self.room_lines())];
        if inner.height < 5 || inner.width < 30 || shown.is_empty() {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let labels: Vec<String> = shown
            .iter()
            .map(|g| data::shown(&g.key).to_string())
            .collect();
        let counts: Vec<String> = shown.iter().map(|g| scale::count(g.sorted.len())).collect();
        let widest = |t: &[String]| t.iter().map(|s| draw::width(s)).max().unwrap_or(0);
        let name_w = widest(&labels).min((inner.width / 4).max(8));
        let rows_w = widest(&counts);
        let x0 = inner.x + 1;
        let right = inner.right() - 1;
        let plot_x = x0 + name_w + 2;
        let plot_end = right.saturating_sub(rows_w + 2);
        if plot_end < plot_x + 10 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let w = plot_end - plot_x;
        let (axis, (lo, hi), c) = boxes::axis(shown, self.log_x, b.integer);
        let keys: Vec<&str> = shown.iter().map(|g| g.key.as_str()).collect();
        let at = self.cursor_in(&keys);
        let shapes = self.view == 1;
        let dim = Style::default().fg(theme.fg_dim);
        let line_style = Style::default().fg(theme.border_idle);
        for (i, group) in shown.iter().enumerate() {
            let y = inner.y + i as u16;
            let here = i == at;
            if here {
                for x in inner.x..inner.right() {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(Style::default().bg(theme.bg_sel));
                    }
                }
            }
            let name = if here {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            draw::put(buf, inner, x0, y, &cut(&labels[i], name_w), name);
            let body = Style::default().fg(if here { theme.accent } else { theme.info });
            if shapes {
                // A small histogram: each cell a bin, as tall as its rows against the
                // line's fullest bin; a bin with any row shows at least an eighth.
                let bins = boxes::shape(&group.sorted, &axis, w);
                let top = bins.iter().copied().max().unwrap_or(1).max(1);
                for (cx, n) in bins.iter().enumerate().filter(|(_, n)| **n > 0) {
                    let eighths = ((*n as f64 / top as f64) * 8.0).round().clamp(1.0, 8.0) as usize;
                    draw::set(
                        buf,
                        inner,
                        plot_x + cx as u16,
                        y,
                        draw::EIGHTHS[eighths - 1],
                        body,
                    );
                }
            } else {
                for (cx, ch) in boxes::box_cells(&group.sorted, &axis, w).iter().enumerate() {
                    let style = match ch {
                        ' ' => continue,
                        '│' => Style::default().fg(theme.warn).add_modifier(Modifier::BOLD),
                        '▒' | '[' | ']' => body,
                        '·' => dim,
                        _ => Style::default().fg(theme.fg),
                    };
                    let mut s = [0u8; 4];
                    draw::set(
                        buf,
                        inner,
                        plot_x + cx as u16,
                        y,
                        ch.encode_utf8(&mut s),
                        style,
                    );
                }
            }
            let count = &counts[i];
            draw::put(buf, inner, right - draw::width(count), y, count, dim);
        }

        // The shared scale under the lines: round numbers, each centred on its mark.
        let axis_y = inner.y + shown.len() as u16;
        for x in plot_x..plot_x + w {
            draw::set(buf, inner, x, axis_y, "─", line_style);
        }
        let mut max_ticks = (w as usize / 8).max(2);
        let (ticks, tick_labels) = loop {
            let (t, labels) = axis_marks(lo, hi, self.log_x.then_some(c), max_ticks, b.integer);
            let widest = labels
                .iter()
                .map(|l| draw::width(l) as usize)
                .max()
                .unwrap_or(1);
            if (widest + 2) * labels.len() <= w as usize || max_ticks <= 2 {
                break (t, labels);
            }
            max_ticks -= 1;
        };
        let mut free = x0;
        for (v, label) in ticks.iter().zip(&tick_labels) {
            let cx = plot_x + boxes::cell(&axis, *v, w);
            let lw = draw::width(label);
            let start = cx.saturating_sub(lw / 2);
            if start < free || start + lw > inner.right() {
                continue;
            }
            draw::set(buf, inner, cx, axis_y, "┬", line_style);
            free = draw::put(buf, inner, start, axis_y + 1, label, dim) + 1;
        }

        // The readout of the line under the cursor.
        let group = &shown[at];
        let y = inner.bottom() - 1;
        let x = draw::put(
            buf,
            inner,
            x0,
            y,
            &labels[at],
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        );
        let rest = format!("   {}", boxes::readout(&group.sorted));
        draw::put(buf, inner, x, y, &rest, Style::default().fg(theme.fg));
    }

    /// The grid of counts: a line per value of the first column, a column per value of
    /// the second, the totals at the edges. Cells are shaded by what they show against
    /// the fullest cell; the totals are not. The first column stays when the grid
    /// scrolls sideways.
    fn render_grid(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let (cr, cc) = self.grid_cursor();
        let Some(Ok(Data::Grid(x))) = &self.data else {
            return;
        };
        let show = grid::Show::of_view(self.view);
        let numbers = self.grid_numbers.as_ref();
        let measure = &self.measure;
        let no_shares = grid::no_shares(measure, x, numbers);
        if show != grid::Show::Value {
            if let Some(why) = &no_shares {
                say(buf, inner, theme, why);
                return;
            }
        }
        let (tr, tc) = (x.total_row(), x.total_col());
        let texts = grid::texts(show, measure, x, numbers);
        // Widths fit the names and every text the views can show, so `Tab` moves nothing.
        let values = grid::texts(grid::Show::Value, measure, x, numbers);
        let share_w = if no_shares.is_none() { 5 } else { 0 };
        const MAX_NAME: u16 = 24;
        let first_w = (0..=tr)
            .map(|r| draw::width(x.row_label(r)))
            .max()
            .unwrap_or(5)
            .min(MAX_NAME);
        let col_w: Vec<u16> = (0..=tc)
            .map(|c| {
                let widest = (0..=tr).map(|r| draw::width(&values[r][c])).max();
                draw::width(x.col_label(c))
                    .min(MAX_NAME)
                    .max(widest.unwrap_or(0))
                    .max(share_w)
            })
            .collect();
        // A column is its text with a cell of room on each side (shaded too), then a gap.
        let slots: Vec<u16> = col_w.iter().map(|w| w + 3).collect();
        let x0 = inner.x + 1;
        let first_end = x0 + first_w + 1;
        let lines_room = inner.height.saturating_sub(4) as usize;
        if lines_room < 2 || inner.width < first_w + 14 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let room = inner.right().saturating_sub(first_end + 2);
        let ((c_from, _), (r_from, _)) = self.grid_window;
        let (c0, cn) = grid::window(&slots, room, c_from, cc);
        let (r0, rn) = grid::window(&vec![1; tr + 1], lines_room as u16, r_from, cr);

        // The shades: the background mixed with one colour of the theme, stronger for
        // more, the numbers readable on each.
        let ramp = draw::shade_ramp(theme);
        let tint = |level: usize| ramp[level - 1];
        let shown = |r: usize, c: usize| -> Option<f64> {
            match show {
                grid::Show::Value => grid::amount(measure, x, numbers, r, c),
                s => grid::share(s, measure, x, numbers, r, c),
            }
        };
        // `other` is many values together, not one to compare: like the totals, it is
        // not shaded, and the shades are of the values drawn on their own.
        let plain = |r: usize, c: usize| {
            r == tr
                || c == tc
                || x.rows[r].key == bars::OTHER_KEY
                || x.cols[c].key == bars::OTHER_KEY
        };
        let max = (0..tr)
            .flat_map(|r| (0..tc).map(move |c| (r, c)))
            .filter(|&(r, c)| !plain(r, c))
            .filter_map(|(r, c)| shown(r, c))
            .fold(0.0f64, f64::max);
        let dim = Style::default().fg(theme.fg_dim);
        let bold = Style::default().fg(theme.fg).add_modifier(Modifier::BOLD);
        let here = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);

        // The names of the columns, right-aligned over their numbers.
        let y = inner.y;
        let mut cx = first_end + 2;
        for c in c0..c0 + cn {
            let name = cut(x.col_label(c), col_w[c]);
            // The totals' name reads plainly: it is not a value of the column.
            let style = match c {
                _ if c == cc => here,
                _ if c == tc => Style::default().fg(theme.fg),
                _ => bold,
            };
            draw::put(
                buf,
                inner,
                cx + 1 + col_w[c] - draw::width(&name),
                y,
                &name,
                style,
            );
            cx += slots[c];
        }
        // Columns out of the pane on either side.
        if c0 > 0 {
            draw::put(buf, inner, first_end, y, "◂", dim);
        }
        if c0 + cn <= tc {
            draw::put(buf, inner, inner.right() - 1, y, "▸", dim);
        }

        for (line, r) in (r0..r0 + rn).enumerate() {
            let y = inner.y + 1 + line as u16;
            let style = match r {
                _ if r == cr => here,
                _ => Style::default().fg(theme.fg),
            };
            draw::put(buf, inner, x0, y, &cut(x.row_label(r), first_w), style);
            let mut cx = first_end + 2;
            for c in c0..c0 + cn {
                let total = plain(r, c);
                let level = match (total, shown(r, c)) {
                    (false, Some(v)) => grid::level(v, max),
                    _ => 0,
                };
                let text = &texts[r][c];
                let mut style = match (total, level) {
                    (true, _) => Style::default().fg(theme.fg),
                    (false, 0) => dim,
                    (false, l) => Style::default().fg(theme.fg).bg(tint(l)),
                };
                if (r, c) == (cr, cc) {
                    style = Style::default()
                        .bg(theme.accent)
                        .fg(theme.bg)
                        .add_modifier(Modifier::BOLD);
                }
                let w = col_w[c] + 2;
                let cell = format!("{:>w$}", format!("{text} "), w = w as usize);
                draw::put(buf, inner, cx, y, &cell, style);
                cx += slots[c];
            }
        }

        // The key to the shades: what each stands for, in what the cells show.
        let key_y = inner.y + 1 + rn as u16 + 1;
        if key_y < inner.bottom() - 1 && max > 0.0 {
            let as_text = |v: f64| -> String {
                match show {
                    grid::Show::Value => bars::value_text(measure, Some(v)),
                    _ => grid::share_text(v),
                }
            };
            let mut kx = draw::put(buf, inner, x0, key_y, "shade", dim) + 1;
            for level in 1..=4 {
                let upto = max * level as f64 / 4.0;
                let upto = match (show, measure) {
                    (grid::Show::Value, Measure::Rows) => upto.floor(),
                    _ => upto,
                };
                if level < 4 && grid::level(upto, max) != level {
                    continue;
                }
                kx = draw::put(
                    buf,
                    inner,
                    kx + 1,
                    key_y,
                    "  ",
                    Style::default().bg(tint(level)),
                );
                kx = draw::put(
                    buf,
                    inner,
                    kx + 1,
                    key_y,
                    &format!("up to {}", as_text(upto)),
                    dim,
                );
            }
        }

        // The cell under the cursor, in words.
        let (name, rest) = grid::readout(measure, x, numbers, cr, cc);
        let y = inner.bottom() - 1;
        let end = draw::put(buf, inner, x0, y, &name, here);
        draw::put(
            buf,
            inner,
            end,
            y,
            &format!(": {rest}"),
            Style::default().fg(theme.fg),
        );
        self.grid_window = ((c0, cn), (r0, rn));
    }

    fn render_picker(&self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Some(picker) = &self.picker else {
            return;
        };
        let title = match picker.pick {
            Pick::Versus => " Draw against ",
            Pick::Measure => " Measure with ",
            Pick::By if matches!(self.kind, Kind::Scatter { .. }) => " Colour by ",
            Pick::By => " Split by ",
        };
        let none = match self.kind {
            Kind::Scatter { .. } => "no colour",
            _ => "no split",
        };
        let label = |name: &str| -> String {
            match name {
                NONE_KEY => none.to_string(),
                _ => name.to_string(),
            }
        };
        let kinds = picker.pick != Pick::Measure;
        let name_w = picker
            .items
            .iter()
            .map(|(n, _)| draw::width(&label(n)))
            .max()
            .unwrap_or(0);
        let kind_w = if kinds {
            picker
                .items
                .iter()
                .map(|(_, k)| draw::width(k))
                .max()
                .unwrap_or(0)
                + 2
        } else {
            0
        };
        // The list keeps the size of every column while it narrows, so nothing moves;
        // what is typed sits in its bottom border.
        let widest = (name_w + kind_w).max(draw::width(title)).max(12);
        let w = (widest + 4).min(inner.width);
        let h = (picker.items.len() as u16 + 2).min(inner.height);
        let area = Rect::new(
            inner.x + (inner.width - w) / 2,
            inner.y + (inner.height - h) / 2,
            w,
            h,
        );
        Clear.render(area, buf);
        let mut block = Block::default()
            .title(title)
            .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.info))
            .style(Style::default().bg(theme.bg).fg(theme.fg));
        if picker.typing || !picker.query.is_empty() {
            let typed = format!("/{}{}", picker.query, if picker.typing { "_" } else { "" });
            // The end of what is typed when it is longer than the border.
            let room = w.saturating_sub(4) as usize;
            let skip = typed.chars().count().saturating_sub(room);
            let typed: String = typed.chars().skip(skip).collect();
            block = block.title_bottom(format!(" {typed} "));
        }
        let list = block.inner(area);
        block.render(area, buf);
        if picker.shown.is_empty() {
            draw::put(
                buf,
                list,
                list.x + 1,
                list.y,
                "no column",
                Style::default().fg(theme.fg_dim),
            );
            return;
        }
        let shown = list.height as usize;
        let first = picker.cursor.saturating_sub(shown.saturating_sub(1));
        for (row, i) in (first..picker.shown.len()).take(shown).enumerate() {
            let y = list.y + row as u16;
            let (name, kind) = &picker.items[picker.shown[i]];
            let here = i == picker.cursor;
            let style = if here {
                Style::default()
                    .bg(theme.accent)
                    .fg(theme.bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            let text = format!(
                " {:<width$} ",
                label(name),
                width = (list.width as usize).saturating_sub(2)
            );
            draw::put(buf, list, list.x, y, &text, style);
            if kinds {
                let x = list.right().saturating_sub(draw::width(kind) + 1);
                let style = if here {
                    style
                } else {
                    Style::default().fg(theme.fg_dim)
                };
                draw::put(buf, list, x, y, kind, style);
            }
        }
    }
}

/// `Enter` on a time: the two filters that keep its period, `>=` its start and `<` the
/// next one's (for a column of the chart, the second after its last time).
fn keep_period(
    time: &str,
    slot: &timeline::Slot,
    unit: Option<timeline::Unit>,
    date_only: bool,
) -> Outcome {
    let next = match unit {
        Some(_) => slot.to,
        None if date_only => slot.to + timeline::DAY,
        None => slot.to + 1,
    };
    let text = |t: i64| timeline::full_time(t, date_only || t.rem_euclid(timeline::DAY) == 0);
    let (when, _) = timeline::readout(slot, unit, date_only, &[], false);
    Outcome::Filter {
        col: time.to_string(),
        queries: vec![
            format!(">= {}", text(slot.from)),
            format!("< {}", text(next)),
        ],
        what: format!("{time} {when}"),
    }
}

/// `sales over day by shop`, or only `day` when its rows are counted.
fn timeline_name(time: &str, value: Option<&str>, by: Option<&str>) -> String {
    let mut name = match value {
        Some(value) => format!("{value} over {time}"),
        None => time.to_string(),
    };
    if let Some(by) = by {
        name += &format!(" by {by}");
    }
    name
}

/// The marks of a value axis from `lo` to `hi` in `h` rows: values and their text.
fn y_marks(lo: f64, hi: f64, log: Option<f64>, h: u16, whole: bool) -> (Vec<f64>, Vec<String>) {
    axis_marks(lo, hi, log, (h as usize / 2).max(2), whole)
}

/// At most `max` marks of an axis from `lo` to `hi` (a log axis when `log` gives its
/// linear part): values and their text.
fn axis_marks(
    lo: f64,
    hi: f64,
    log: Option<f64>,
    max: usize,
    whole: bool,
) -> (Vec<f64>, Vec<String>) {
    match log {
        Some(c) => {
            let t = scale::log_ticks(lo, hi, c, max);
            let text = t.iter().map(|v| scale::log_axis_text(*v)).collect();
            (t, text)
        }
        None => {
            let (t, step) = scale::ticks(lo, hi, max, whole);
            let text = scale::axis_labels(&t, step);
            (t, text)
        }
    }
}

/// How many times the median the largest value is, when that is [`LONG_TAIL`] or
/// more: the histogram then opens on a log scale. A median of 0 (half the rows or more
/// are zero) is read as the median of the values above zero.
fn long_tail(sorted: &[f64]) -> Option<f64> {
    let max = *sorted.last()?;
    let mut median = ladder::value(sorted, 0.5)?;
    if median <= 0.0 {
        let above = &sorted[sorted.partition_point(|v| *v <= 0.0)..];
        median = ladder::value(above, 0.5)?;
    }
    let times = max / median;
    (median > 0.0 && times >= LONG_TAIL).then_some(times)
}

/// `12 rows`, `1 row`.
fn rows(n: usize) -> String {
    format!(
        "{} {}",
        scale::count(n),
        if n == 1 { "row" } else { "rows" }
    )
}

/// `4 values`, `1 value`.
fn values(n: usize) -> String {
    format!(
        "{} {}",
        scale::count(n),
        if n == 1 { "value" } else { "values" }
    )
}

/// `text` cut to `w` cells, ending in `…` when it was longer.
fn cut(text: &str, w: u16) -> String {
    if draw::width(text) <= w {
        return text.to_string();
    }
    let mut out: String = text.chars().take(w.saturating_sub(1) as usize).collect();
    out.push('…');
    out
}

/// One line inside the chart's area saying why there is no chart.
fn say(buf: &mut Buffer, inner: Rect, theme: &Theme, why: &str) {
    if inner.height == 0 {
        return;
    }
    let y = inner.y + inner.height.saturating_sub(1) / 2;
    draw::put(
        buf,
        inner,
        inner.x + 1,
        y,
        why,
        Style::default().fg(theme.fg_dim),
    );
}

/// The bin edges as the value axis reads them: as round as the bins are, in one unit
/// on a linear axis; on a log axis each edge to its own two digits.
fn edge_labels(bins: &hist::Bins) -> Vec<String> {
    if bins.scale.log {
        return bins
            .edges
            .iter()
            .map(|e| {
                let step = scale::decimal(1, (e.abs().max(1e-300)).log10().floor() as i32 - 1);
                let step = if bins.integer { step.max(1.0) } else { step };
                scale::axis_text(*e, step)
            })
            .collect();
    }
    let step = match bins.integer {
        true => 1.0,
        false => bins.edges.get(1).map_or(1.0, |e1| e1 - bins.edges[0]),
    };
    scale::axis_labels(&bins.edges, step)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
