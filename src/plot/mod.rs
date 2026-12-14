//! Charts of the table, drawn in text cells.
//!
//! `p` on a number column draws its histogram ([`hist`]); `p` on a block of two number
//! columns, or `v` in a histogram, draws a scatter of them ([`scatter`]); `p` on a date
//! column, or on a block of a date and a number (and a category), draws a time series
//! ([`timeline`]). A chart owns
//! its state, keys and drawing; `App` holds it in `plot.chart` while `Mode::Plot` and
//! acts on the [`Outcome`] of a key.
//!
//! The numbers are taken out of the table once ([`data`]) and kept until the table's
//! view changes: the chart remembers `App::view_version` and reads the view again only
//! when that has moved. Bins and the Braille raster are kept too, until the axis, the
//! bins asked for or the size of the pane change.

pub mod data;
pub mod draw;
pub mod hist;
pub mod scale;
pub mod scatter;
pub mod timeline;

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
    /// Put the table's cursor on this row of the view and close the chart.
    GoToRow(usize),
    Say(String),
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
        }
    }
}

/// How a chart was left, so that it opens again the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Kept {
    pub log_x: bool,
    pub log_y: bool,
    pub zoom: i32,
    /// The start of the histogram bin the cursor was on.
    pub anchor: Option<f64>,
    /// The time the time series' cursor was on.
    pub at: Option<i64>,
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
        let kept = self.kept.get(&kind.key()).copied().unwrap_or_default();
        self.chart = Some(Chart::new(kind, kept));
    }

    /// Close the chart, keeping how it was left (and how the histogram it came from was).
    pub fn close(&mut self) {
        let mut next = self.chart.take();
        while let Some(chart) = next {
            self.kept.insert(chart.kind.key(), chart.kept());
            next = chart.back.map(|b| *b);
        }
    }
}

enum Data {
    Sample(data::Sample),
    Points(data::Points),
    Timeline(data::Timeline),
}

/// The list `v` opens: the column to draw against the histogram's.
struct Picker {
    names: Vec<String>,
    cursor: usize,
}

pub struct Chart {
    pub kind: Kind,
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
    /// The histogram a scatter was opened from with `v`; `Esc` goes back to it.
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
}

/// Bars a histogram is given before it has been drawn once (in tests).
const DEFAULT_ROOM: usize = 80;
const DEFAULT_PLOT: (u16, u16) = (60, 20);

impl Chart {
    pub fn new(kind: Kind, kept: Kept) -> Self {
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
        }
    }

    fn kept(&self) -> Kept {
        Kept {
            log_x: self.log_x,
            log_y: self.log_y,
            zoom: self.zoom,
            anchor: self.anchor,
            at: self.at,
        }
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
        self.data = Some(match &self.kind {
            Kind::Histogram { col } => data::sample(view, col).map(Data::Sample),
            Kind::Scatter { x, y } => data::points(view, x, y).map(Data::Points),
            Kind::Timeline { time, value, by } => {
                data::timeline(view, time, value.as_deref(), by.as_deref()).map(Data::Timeline)
            }
        });
        let points = match &self.data {
            Some(Ok(Data::Points(p))) => p.x.len(),
            _ => 0,
        };
        if self.point.is_some_and(|p| p >= points) {
            self.point = None;
        }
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
        let fresh = self
            .lines
            .as_ref()
            .is_some_and(|r| (r.w, r.h, r.log_y) == (w, h, self.log_y));
        if !fresh {
            let lines = timeline::raster(tl, w, h, self.log_y);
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
        match key.code {
            KeyCode::Esc => match self.back.take() {
                Some(back) => {
                    *self = *back;
                    Outcome::Stay
                }
                None => Outcome::Close,
            },
            KeyCode::Char('p') => Outcome::Close,
            // Time runs straight.
            KeyCode::Char('x') if matches!(self.kind, Kind::Timeline { .. }) => Outcome::Stay,
            KeyCode::Char('x') => {
                self.log_x = !self.log_x;
                self.zoom = 0;
                Outcome::Stay
            }
            KeyCode::Char('y') => {
                self.log_y = !self.log_y;
                Outcome::Stay
            }
            _ => match self.kind.clone() {
                Kind::Histogram { col } => self.histogram_key(key, &col, view),
                Kind::Scatter { .. } => self.scatter_key(key),
                Kind::Timeline { .. } => self.timeline_key(key),
            },
        }
    }

    fn timeline_key(&mut self, key: &KeyEvent) -> Outcome {
        let slot = self.slot;
        let Some(lines) = self.lines() else {
            return Outcome::Stay;
        };
        let last = lines.slots.len().saturating_sub(1);
        let to = match key.code {
            KeyCode::Char('h') | KeyCode::Left => slot.saturating_sub(1),
            KeyCode::Char('l') | KeyCode::Right => (slot + 1).min(last),
            KeyCode::Char('g') | KeyCode::Home => 0,
            KeyCode::Char('G') | KeyCode::End => last,
            KeyCode::Enter => {
                return match lines.slots.get(slot).and_then(|s| s.row) {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row at this time ".to_string()),
                }
            }
            _ => return Outcome::Stay,
        };
        self.at = lines.slots.get(to).map(|s| s.from);
        self.slot = to;
        Outcome::Stay
    }

    fn histogram_key(&mut self, key: &KeyEvent, col: &str, view: &DataFrame) -> Outcome {
        if key.code == KeyCode::Char('v') {
            // An id is a number nobody draws against: those come last.
            let (ids, mut names): (Vec<String>, Vec<String>) = data::number_columns(view)
                .into_iter()
                .filter(|n| n != col)
                .partition(|n| {
                    let n = n.to_lowercase();
                    n == "id" || n.ends_with("_id") || n.ends_with(" id")
                });
            names.extend(ids);
            if names.is_empty() {
                return Outcome::Say(format!(" ✗ No other number column to draw against {col} "));
            }
            self.picker = Some(Picker { names, cursor: 0 });
            return Outcome::Stay;
        }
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
            KeyCode::Enter => Outcome::Filter {
                col: col.to_string(),
                queries: bins.bin_filters(cursor),
                what: format!("{col} {}", bins.range_label(cursor)),
            },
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

    fn picker_key(&mut self, key: &KeyEvent, _view: &DataFrame) -> Outcome {
        let Some(picker) = self.picker.as_mut() else {
            return Outcome::Stay;
        };
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                picker.cursor = (picker.cursor + 1).min(picker.names.len() - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => picker.cursor = picker.cursor.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => picker.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => picker.cursor = picker.names.len() - 1,
            KeyCode::Esc => self.picker = None,
            KeyCode::Char('p') => return Outcome::Close,
            KeyCode::Enter => {
                let y = picker.names[picker.cursor].clone();
                self.picker = None;
                let Kind::Histogram { col } = self.kind.clone() else {
                    return Outcome::Stay;
                };
                let scatter = Chart::new(Kind::Scatter { x: col, y }, Kept::default());
                let histogram = std::mem::replace(self, scatter);
                self.back = Some(Box::new(histogram));
            }
            _ => {}
        }
        Outcome::Stay
    }

    fn scatter_key(&mut self, key: &KeyEvent) -> Outcome {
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
        match (key.code, point, self.points()) {
            (KeyCode::Enter, Some(i), Some(points)) => Outcome::GoToRow(points.row[i]),
            _ => Outcome::Stay,
        }
    }

    /// The keys of the chart for the key bar: key, what it does, and a rank (the lowest
    /// is left out first when the pane is narrow).
    pub fn keys(&self) -> &'static [(&'static str, &'static str, u8)] {
        if self.picker.is_some() {
            return &[
                ("j k", "Move", 8),
                ("Enter", "Draw", 10),
                ("Esc", "Back", 10),
            ];
        }
        match (&self.kind, self.back.is_some()) {
            (Kind::Histogram { .. }, _) => &[
                ("h l", "Bin", 9),
                ("Enter", "Filter", 10),
                ("> <", "Tail", 6),
                ("x y", "Log X/Y", 7),
                ("+ -", "Bins", 5),
                ("v", "Scatter", 4),
                ("Esc", "Close", 10),
            ],
            (Kind::Scatter { .. }, false) => &[
                ("h j k l", "Point", 9),
                ("Enter", "Go to row", 8),
                ("x y", "Log X/Y", 7),
                ("Esc", "Close", 10),
            ],
            (Kind::Timeline { .. }, _) => &[
                ("h l", "Time", 9),
                ("g G", "First / last", 5),
                ("Enter", "Go to row", 8),
                ("y", "Log Y", 6),
                ("Esc", "Close", 10),
            ],
            (Kind::Scatter { .. }, true) => &[
                ("h j k l", "Point", 9),
                ("Enter", "Go to row", 8),
                ("x y", "Log X/Y", 7),
                ("Esc", "Histogram", 10),
                ("p", "Close", 6),
            ],
        }
    }

    /// The chart's part of the status line: what is drawn and how.
    pub fn status(&mut self) -> String {
        let logs = match (self.log_x, self.log_y) {
            (true, true) => " · log X · log Y",
            (true, false) => " · log X",
            (false, true) => " · log Y",
            (false, false) => "",
        };
        match self.kind.clone() {
            Kind::Histogram { .. } => {
                let Some(bins) = self.bins() else {
                    return " Histogram".to_string();
                };
                let n = bins.len();
                let marks = self.sample().map_or(String::new(), |s| {
                    let p = |q| scale::exact_grouped(hist::percentile(&s.sorted, q));
                    format!(" | p50 {} · p90 {} · p99 {}", p(50.0), p(90.0), p(99.0))
                });
                format!(
                    " Histogram · {} {}{}{}",
                    n,
                    if n == 1 { "bin" } else { "bins" },
                    logs,
                    marks
                )
            }
            Kind::Scatter { .. } => format!(" Scatter{}", logs),
            Kind::Timeline { .. } => {
                let per = self
                    .lines()
                    .and_then(|l| l.unit)
                    .map_or(String::new(), |u| format!(" · rows per {}", u.name()));
                format!(" Time series{}{}", per, logs)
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
        let title = self.title();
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
            Kind::Histogram { .. } => self.render_histogram(buf, inner, theme),
            Kind::Scatter { .. } => self.render_scatter(buf, inner, theme),
            Kind::Timeline { .. } => self.render_timeline(buf, inner, theme),
        }
        self.render_picker(buf, inner, theme);
    }

    fn title(&self) -> String {
        let mut parts = Vec::new();
        match (&self.kind, &self.data) {
            (Kind::Histogram { col }, Some(Ok(Data::Sample(s)))) => {
                parts.push(col.clone());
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
                parts.push(format!("{y} against {x}"));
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
                parts.push(rows(tl.rows));
                if tl.empty > 0 {
                    parts.push(format!("{} empty", scale::count(tl.empty)));
                }
            }
            (Kind::Histogram { col }, _) => parts.push(col.clone()),
            (Kind::Scatter { x, y }, _) => parts.push(format!("{y} against {x}")),
            (Kind::Timeline { time, value, by }, _) => {
                parts.push(timeline_name(time, value.as_deref(), by.as_deref()))
            }
        }
        format!(" {} ", parts.join(" · "))
    }

    fn render_histogram(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Some(total) = self.sample().map(|s| s.sorted.len()) else {
            return;
        };
        // The counts' labels at the left: as wide as the largest count can be.
        let gutter = draw::width(&scale::count(total)) + 1;
        if inner.height < 7 || inner.width < gutter + 14 {
            say(buf, inner, theme, "Pane too small for a chart");
            return;
        }
        let axis_x = inner.x + gutter;
        let x0 = axis_x + 1;
        self.room = (inner.right() - x0 - 1) as usize;
        let log_y = self.log_y;
        let marks: Vec<(f64, &str)> = {
            let s = self.sample().map(|s| s.sorted.clone()).unwrap_or_default();
            [(50.0, "p50"), (90.0, "p90"), (99.0, "p99")]
                .iter()
                .map(|(q, name)| (hist::percentile(&s, *q), *name))
                .collect()
        };
        let Some(bins) = self.bins().cloned() else {
            return;
        };
        let cursor = self.cursor;
        let n = bins.len();
        let cpb = (self.room / n).max(1) as u16;
        let bars_h = inner.height - 4;
        let top = inner.y;
        let axis_y = top + bars_h;
        let max = bins.counts.iter().copied().max().unwrap_or(0).max(1);
        let frac = |c: usize| -> f64 {
            if log_y {
                (c as f64).ln_1p() / (max as f64).ln_1p()
            } else {
                c as f64 / max as f64
            }
        };
        let dim = Style::default().fg(theme.fg_dim);
        let line = Style::default().fg(theme.border_idle);

        // The count axis: marks at round counts, `0` on the axis line.
        let ticks: Vec<f64> = if log_y {
            scale::log_ticks(0.0, max as f64, 1.0, (bars_h as usize / 2).max(2))
        } else {
            scale::ticks(0.0, max as f64, (bars_h as usize / 3).max(2), true).0
        };
        for y in top..axis_y {
            draw::set(buf, inner, axis_x, y, "│", line);
        }
        draw::set(buf, inner, axis_x, axis_y, "└", line);
        for t in ticks {
            let r = (frac(t as usize) * bars_h as f64).round() as u16;
            let y = axis_y - r.min(bars_h);
            let text = scale::count(t as usize);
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
        // The bars, in eighths of a cell. A bin that holds anything shows at least one
        // eighth, so a lone outlier is never invisible.
        for (i, &count) in bins.counts.iter().enumerate() {
            if count == 0 {
                continue;
            }
            let eighths = ((frac(count) * bars_h as f64 * 8.0).round() as usize).max(1);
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

        // p50, p90 and p99 under the labels; marks too close together share one.
        let mut groups: Vec<(u16, String)> = Vec::new();
        for (v, name) in marks {
            let x = x0
                + (bins.position(v) * cpb as f64)
                    .floor()
                    .min((bars_w - 1) as f64) as u16;
            match groups.last_mut() {
                Some((gx, text)) if x < *gx + draw::width(text) + 1 => {
                    text.push(',');
                    text.push_str(name);
                }
                _ => groups.push((x, format!("▲{name}"))),
            }
        }
        let mark = Style::default().fg(theme.warn);
        for (x, text) in groups {
            let w = draw::width(&text);
            if x + w <= inner.right() {
                draw::put(buf, inner, x, axis_y + 2, &text, mark);
            } else {
                // No room after the mark: the names go before it, ▲ still on its value.
                let names = text.trim_start_matches('▲');
                let start = (x + 1).saturating_sub(w);
                draw::put(buf, inner, start, axis_y + 2, &format!("{names}▲"), mark);
            }
        }

        // The readout of the cursor's bin.
        let readout = bins.readout(cursor);
        let y = inner.bottom() - 1;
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
        let rest = readout.text()[readout.range.len()..].to_string();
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

        // The dots, coloured by how many points share each cell.
        let ramp = draw::density_ramp(theme);
        for cy in 0..raster.h {
            for cx in 0..raster.w {
                let (bits, count) = raster.cells[cy as usize * raster.w as usize + cx as usize];
                if count == 0 {
                    continue;
                }
                let style = Style::default().fg(ramp[draw::density_level(count, raster.max)]);
                let mut s = [0u8; 4];
                draw::set(
                    buf,
                    inner,
                    x0 + cx,
                    top + cy,
                    draw::braille(bits).encode_utf8(&mut s),
                    style,
                );
            }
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

        // The readout: both values and the row.
        let Some(points) = self.points() else {
            return;
        };
        let here = raster.dots[i];
        let same = raster.dots.iter().filter(|d| **d == here).count();
        let text = format!(
            "{} {} · {} {}",
            x_name,
            scale::exact_grouped(points.x[i]),
            y_name,
            scale::exact_grouped(points.y[i])
        );
        let mut rest = format!("   row {}", scale::count(points.row[i] + 1));
        if same > 1 {
            rest += &format!(" · {} points on this dot", scale::count(same));
        }
        let y = inner.bottom() - 1;
        let x = draw::put(
            buf,
            inner,
            inner.x + 1,
            y,
            &text,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        );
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
        let (_, labels) = y_marks(lo, hi, self.log_y.then_some(c), h, counts);
        let gutter = labels.iter().map(|l| draw::width(l)).max().unwrap_or(1) + 1;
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
        let (when, what) = timeline::readout(at, raster.unit, date_only, &names);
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

    fn render_picker(&self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let Some(picker) = &self.picker else {
            return;
        };
        let title = " Draw against ";
        let widest = picker
            .names
            .iter()
            .map(|n| draw::width(n))
            .max()
            .unwrap_or(0)
            .max(draw::width(title));
        let w = (widest + 4).min(inner.width);
        let h = (picker.names.len() as u16 + 2).min(inner.height);
        let area = Rect::new(
            inner.x + (inner.width - w) / 2,
            inner.y + (inner.height - h) / 2,
            w,
            h,
        );
        Clear.render(area, buf);
        let block = Block::default()
            .title(title)
            .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.info))
            .style(Style::default().bg(theme.bg).fg(theme.fg));
        let list = block.inner(area);
        block.render(area, buf);
        let shown = list.height as usize;
        let first = picker.cursor.saturating_sub(shown.saturating_sub(1));
        for (row, i) in (first..picker.names.len()).take(shown).enumerate() {
            let y = list.y + row as u16;
            let style = if i == picker.cursor {
                Style::default()
                    .bg(theme.accent)
                    .fg(theme.bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg)
            };
            let text = format!(
                " {:<width$} ",
                picker.names[i],
                width = (list.width as usize).saturating_sub(2)
            );
            draw::put(buf, list, list.x, y, &text, style);
        }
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

/// `12 rows`, `1 row`.
fn rows(n: usize) -> String {
    format!(
        "{} {}",
        scale::count(n),
        if n == 1 { "row" } else { "rows" }
    )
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
