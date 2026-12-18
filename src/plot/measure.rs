//! What the histogram says about a measure beyond its bars: the strip of percentiles
//! under the axis, the table of percentiles (`Tab`), the cutoffs (`c`) and every row of
//! the table beside the filtered ones. Percentiles come from [`ladder`], so the strip,
//! the table, the cutoffs and the info box agree.

use super::hist::Bins;
use super::{data, draw, ladder, scale, AllRows, Chart, Data, Outcome, MAX_CUTOFFS};
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use polars::prelude::DataFrame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// The glyphs of the strip: the middle half of the rows, p10 to p90, p1 to p99, a row
/// beyond, the median and the mean.
pub const MIDDLE: char = '█';
pub const USUAL: char = '▒';
pub const WIDE: char = '░';
pub const BEYOND: char = '·';
pub const MEDIAN: char = '│';
pub const MEAN: char = '◆';
/// The values go on past the left or right end of the axis.
pub const PAST_LEFT: char = '◂';
pub const PAST_RIGHT: char = '▸';

/// The ranks of the parts of a histogram's status line: in a narrow pane the lowest is
/// left out first (see `ui::fit_status`). 0 is never left out.
pub const STATUS_WHY_LOG: u8 = 1;
pub const STATUS_RANGE: u8 = 2;
pub const STATUS_MEAN: u8 = 3;
pub const STATUS_BINS: u8 = 5;
pub const STATUS_MEDIAN: u8 = 6;

/// Where `v` falls along `width` cells of bins `cpb` cells wide.
fn cell_of(bins: &Bins, v: f64, cpb: u16, width: u16) -> u16 {
    ((bins.position(v) * cpb as f64).floor() as u16).min(width.saturating_sub(1))
}

/// The strip of `sorted` (ascending) under the bins: one glyph per cell. The strong
/// band holds the middle half of the rows (p25 to p75), the next p10 to p90 (from ten
/// rows), the light one p1 to p99 (from 1,000 rows); each row beyond the outer band is
/// a dot; `│` is the median and `◆` the mean. Values past either end of the axis show
/// as `◂` or `▸` there.
pub fn strip(bins: &Bins, sorted: &[f64], cpb: u16, width: u16) -> Vec<char> {
    let mut cells = vec![' '; width as usize];
    let n = sorted.len();
    if n == 0 || width == 0 {
        return cells;
    }
    let (lo, hi) = (bins.edges[0], bins.edges[bins.len()]);
    let inside = |v: f64| v >= lo && v <= hi;
    let at = |q: f64| ladder::value(sorted, q).unwrap_or(f64::NAN);
    let mut bands = vec![(0.25, MIDDLE)];
    if ladder::supported(n, 0.1) {
        bands.push((0.1, USUAL));
    }
    if ladder::supported(n, 0.01) {
        bands.push((0.01, WIDE));
    }
    let outer = bands.last().map_or(0.25, |b| b.0);
    let (out_lo, out_hi) = (at(outer), at(1.0 - outer));
    // The outer band first, the middle last, each over the one before.
    for &(q, glyph) in bands.iter().rev() {
        let (a, b) = (at(q).max(lo), at(1.0 - q).min(hi));
        if a > b {
            continue;
        }
        let (x0, x1) = (cell_of(bins, a, cpb, width), cell_of(bins, b, cpb, width));
        for c in &mut cells[x0 as usize..=x1 as usize] {
            *c = glyph;
        }
    }
    let mut past = (false, false);
    let beyond = sorted
        .iter()
        .take_while(|v| **v < out_lo)
        .chain(sorted.iter().rev().take_while(|v| **v > out_hi));
    for &v in beyond {
        if v < lo {
            past.0 = true;
        } else if v > hi {
            past.1 = true;
        } else {
            let c = &mut cells[cell_of(bins, v, cpb, width) as usize];
            if *c == ' ' {
                *c = BEYOND;
            }
        }
    }
    // A band that runs past an end of the axis says so too.
    past.0 |= at(0.25) < lo;
    past.1 |= at(0.75) > hi;
    let mean = sorted.iter().sum::<f64>() / n as f64;
    let median = at(0.5);
    if inside(mean) {
        // On the median's cell but not the median, the mean goes a cell to its side,
        // so it is never hidden.
        let mut c = cell_of(bins, mean, cpb, width);
        if inside(median) && c == cell_of(bins, median, cpb, width) && mean != median {
            c = match mean > median {
                true if c + 1 < width => c + 1,
                false if c > 0 => c - 1,
                _ => c,
            };
        }
        cells[c as usize] = MEAN;
    }
    if inside(median) {
        cells[cell_of(bins, median, cpb, width) as usize] = MEDIAN;
    }
    if past.0 {
        cells[0] = PAST_LEFT;
    }
    if past.1 {
        cells[width as usize - 1] = PAST_RIGHT;
    }
    cells
}

/// Rows of every bin of `bins` among `sorted` (ascending): values outside the bins are
/// in none of them.
pub fn counts_in(bins: &Bins, sorted: &[f64]) -> Vec<usize> {
    (0..bins.len())
        .map(|i| {
            let (lo, hi) = (bins.edges[i], bins.edges[i + 1]);
            let start = sorted.partition_point(|v| *v < lo);
            let end = if bins.zero && i == 0 {
                sorted.partition_point(|v| *v <= 0.0)
            } else if lo == hi || (bins.closed_last && i + 1 == bins.len()) {
                sorted.partition_point(|v| *v <= hi)
            } else {
                sorted.partition_point(|v| *v < hi)
            };
            end.saturating_sub(start)
        })
        .collect()
}

/// The first cell of the rows at or above `v` along `width` cells of bins `cpb` wide,
/// or `None` when `v` is outside the bins.
pub fn cutoff_cell(bins: &Bins, v: f64, cpb: u16, width: u16) -> Option<u16> {
    let (lo, hi) = (bins.edges[0], bins.edges[bins.len()]);
    if v < lo || v > hi {
        return None;
    }
    let i = bins.bin_of(v);
    let (a, b) = (bins.edges[i], bins.edges[i + 1]);
    // A cutoff above 0 in the zero bar's place leaves the zeros out: at its right edge.
    let f = if bins.zero && i == 0 && v > 0.0 {
        1.0
    } else if b <= a || (bins.zero && i == 0) {
        0.0
    } else if bins.integer {
        (v - a) / (b - a)
    } else {
        (bins.scale.fwd(v) - bins.scale.fwd(a)) / (bins.scale.fwd(b) - bins.scale.fwd(a))
    };
    let x = ((i as f64 + f.clamp(0.0, 1.0)) * cpb as f64).round() as u16;
    Some(x.min(width.saturating_sub(1)))
}

/// The columns a table on screen leaves out, in this order, when it is wider than the
/// pane: the count of all rows (their share says the same as a share), the percentile,
/// the share of all rows, the share of the sum. All rows are named `all rows`, or
/// `first 3,000 rows` for a cut result.
fn droppable(header: &[String]) -> Vec<String> {
    let all_count = |h: &str| h.ends_with(" at or above") && h != "rows at or above";
    let all_share = |h: &str| {
        h.starts_with("of ") && !matches!(h, "of rows" | "of rows with a value" | "of the sum")
    };
    let tests: [&dyn Fn(&str) -> bool; 4] =
        [&all_count, &|h| h == "percentile", &all_share, &|h| {
            h == "of the sum"
        }];
    tests
        .iter()
        .flat_map(|f| header.iter().filter(|h| f(h)).cloned().collect::<Vec<_>>())
        .collect()
}

/// The width of a table drawn by [`draw_table`].
fn table_width(header: &[String], lines: &[Vec<String>]) -> usize {
    (0..header.len())
        .map(|c| {
            lines
                .iter()
                .map(|l| l.get(c).map_or(0, |t| t.chars().count()))
                .chain(std::iter::once(header[c].chars().count()))
                .max()
                .unwrap_or(0)
        })
        .sum::<usize>()
        + 3 * header.len().saturating_sub(1)
}

/// A table drawn in text: columns three cells apart, numbers at the right, the header
/// dim, the line `at` on the selection colour. Too wide for the pane, it leaves out
/// whole columns, those of [`droppable`] first, then from the end, so no number is cut
/// (`M` still copies them). Returns the width it took.
#[allow(clippy::too_many_arguments)]
pub fn draw_table(
    buf: &mut Buffer,
    area: Rect,
    (x, y): (u16, u16),
    header: &[String],
    lines: &[Vec<String>],
    at: Option<usize>,
    theme: &Theme,
) -> u16 {
    let room = area.right().saturating_sub(x) as usize;
    let mut header = header.to_vec();
    let mut lines = lines.to_vec();
    let mut order = droppable(&header);
    order.reverse();
    while table_width(&header, &lines) > room && header.len() > 2 {
        let c = order
            .pop()
            .and_then(|name| header.iter().position(|h| *h == name))
            .unwrap_or(header.len() - 1);
        header.remove(c);
        for line in &mut lines {
            if c < line.len() {
                line.remove(c);
            }
        }
    }
    let (header, lines) = (&header[..], &lines[..]);
    let cols = header.len();
    let widths: Vec<usize> = (0..cols)
        .map(|c| {
            lines
                .iter()
                .chain(std::iter::once(&header.to_vec()))
                .map(|l| l.get(c).map_or(0, |t| t.chars().count()))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let text = |line: &[String]| {
        let mut out = String::new();
        for (c, w) in widths.iter().enumerate() {
            let cell = line.get(c).map_or("", String::as_str);
            if c == 0 {
                out += &format!("{cell:<w$}");
            } else {
                out += &format!("   {cell:>w$}");
            }
        }
        out
    };
    let head = Style::default()
        .fg(theme.fg_dim)
        .add_modifier(Modifier::BOLD);
    draw::put(buf, area, x, y, &text(header), head);
    let full: u16 = draw::width(&text(header));
    for (i, line) in lines.iter().enumerate() {
        let row = y + 1 + i as u16;
        let mut style = Style::default().fg(theme.fg);
        if Some(i) == at {
            style = style.bg(theme.bg_sel).fg(theme.accent);
        }
        draw::put(buf, area, x, row, &text(line), style);
    }
    full
}

impl Chart {
    /// Every row of the table beside the rows of the view, while a filter leaves fewer
    /// (`df`), with the columns that have a filter of their own, and what they are
    /// called (`all rows`, or `first 3,000 rows` of a cut result). Read once per column:
    /// the table never changes.
    pub fn set_all(&mut self, df: Option<&DataFrame>, filtered: &[String], name: &str) {
        let super::Kind::Histogram { col } = &self.kind else {
            return;
        };
        let Some(df) = df else {
            self.all = None;
            return;
        };
        let own = filtered.iter().any(|c| c == col);
        match &mut self.all {
            Some(all) if all.col == *col => {
                all.own = own;
                all.name = name.to_string();
            }
            _ => {
                self.all = data::sample(df, col).ok().map(|sample| AllRows {
                    col: col.clone(),
                    sums: ladder::sums(&sample.sorted),
                    sample,
                    own,
                    name: name.to_string(),
                });
            }
        }
    }

    pub(super) fn ensure_sums(&mut self) {
        if self.sums.is_none() {
            let sums = match &self.data {
                Some(Ok(Data::Sample(s))) => ladder::sums(&s.sorted),
                _ => None,
            };
            self.sums = Some(sums);
        }
    }

    /// Where `v` sits among the rows, and among all rows while a filter is on.
    pub(super) fn read_value(
        &mut self,
        v: f64,
    ) -> Option<(ladder::Reading, Option<ladder::Reading>)> {
        self.ensure_sums();
        let Some(Ok(Data::Sample(sample))) = &self.data else {
            return None;
        };
        let sums = self.sums.as_ref().and_then(|s| s.as_deref());
        let these = ladder::read(&sample.sorted, sums, v);
        let all = self
            .all
            .as_ref()
            .map(|a| ladder::read(&a.sample.sorted, a.sums.as_deref(), v));
        Some((these, all))
    }

    /// ` | median 12 (p10 0 · p90 120) · mean 61.4`: the middle of the rows and their
    /// usual range, as the info box and the column list say it, in parts of the status
    /// line, each with its rank: in a narrow pane the range goes first, then the mean.
    pub(super) fn middle_parts(&self) -> Vec<(String, u8)> {
        let Some(s) = self.sample().filter(|s| !s.sorted.is_empty()) else {
            return Vec::new();
        };
        let g = |q: f64| ladder::spell(ladder::value(&s.sorted, q).unwrap_or(0.0));
        let mut parts = vec![(format!(" | median {}", g(0.5)), STATUS_MEDIAN)];
        if ladder::supported(s.sorted.len(), 0.1) {
            parts.push((format!(" (p10 {} · p90 {})", g(0.1), g(0.9)), STATUS_RANGE));
        }
        let mean = s.sorted.iter().sum::<f64>() / s.sorted.len() as f64;
        let mean = ladder::mean_text(mean, &s.sorted);
        parts.push((format!(" · mean {mean}"), STATUS_MEAN));
        parts
    }

    /// The rungs of the ladder the rows support: indices into [`ladder::RUNGS`].
    pub(super) fn rungs(&self) -> Vec<usize> {
        let n = self.sample().map_or(0, |s| s.sorted.len());
        (0..ladder::RUNGS.len())
            .filter(|i| ladder::supported(n, ladder::RUNGS[*i].1))
            .collect()
    }

    /// The value of a rung.
    pub(super) fn rung_value_at(&self, rung: usize) -> Option<f64> {
        ladder::value(&self.sample()?.sorted, ladder::RUNGS[rung].1)
    }

    /// What a value reads as in a line of a table: rows at or above, their share, the
    /// percentile, the share of the sum; then the same of all rows while a filter is
    /// on.
    fn reading_cells(&mut self, v: f64, rank: bool) -> Vec<String> {
        let Some((these, all)) = self.read_value(v) else {
            return Vec::new();
        };
        let sums = self.sums.as_ref().is_some_and(Option::is_some);
        let mut cells = vec![scale::count(these.above), these.share()];
        if rank {
            cells.push(these.rank());
        }
        if sums {
            cells.push(these.held_text().unwrap_or_default());
        }
        if let Some(all) = all {
            cells.push(scale::count(all.above));
            cells.push(all.share());
        }
        cells
    }

    /// The header of [`Chart::reading_cells`], after the first column's.
    fn reading_header(&mut self, rank: bool) -> Vec<String> {
        self.ensure_sums();
        let base = self.sample().map_or("rows", |s| scale::rows_base(s.empty));
        let mut header = vec!["rows at or above".to_string(), format!("of {base}")];
        if rank {
            header.push("percentile".to_string());
        }
        if self.sums.as_ref().is_some_and(Option::is_some) {
            header.push("of the sum".to_string());
        }
        if let Some(all) = &self.all {
            header.push(format!("{} at or above", all.name));
            header.push(format!("of {}", all.name));
        }
        header
    }

    /// The table of percentiles: its header and lines.
    pub(super) fn percentile_table(&mut self) -> (Vec<String>, Vec<Vec<String>>) {
        let mut header = vec![String::new(), "value".to_string()];
        header.extend(self.reading_header(false));
        let mut lines = Vec::new();
        for rung in self.rungs() {
            let Some(v) = self.rung_value_at(rung) else {
                continue;
            };
            let mut line = vec![ladder::RUNGS[rung].0.to_string(), scale::exact_grouped(v)];
            line.extend(self.reading_cells(v, false));
            lines.push(line);
        }
        (header, lines)
    }

    /// The list of cutoffs: its header and lines.
    pub(super) fn cutoff_table(&mut self) -> (Vec<String>, Vec<Vec<String>>) {
        let mut header = vec!["cutoff".to_string()];
        header.extend(self.reading_header(true));
        let mut lines = Vec::new();
        for v in self.cutoffs.clone() {
            let mut line = vec![format!("≥ {}", scale::exact_grouped(v))];
            line.extend(self.reading_cells(v, true));
            lines.push(line);
        }
        (header, lines)
    }

    /// One cutoff in a sentence: `≥ 500   980 of 59,960 rows (1.6%) · p98.4 · hold
    /// 52.1% of the sum`, then all rows while a filter is on; in `room` cells, the
    /// share of the sum goes first, then the percentile.
    pub(super) fn cutoff_sentence(&mut self, v: f64, room: usize, rank: bool) -> String {
        let Some((these, all)) = self.read_value(v) else {
            return String::new();
        };
        let base = self.sample().map_or("rows", |s| scale::rows_base(s.empty));
        let head = format!(
            "≥ {}   {} of {} {base} ({})",
            scale::exact_grouped(v),
            scale::count(these.above),
            scale::count(these.n),
            these.share()
        );
        let rank = if rank {
            format!(" · {}", these.rank())
        } else {
            String::new()
        };
        let held = these
            .held_text()
            .map(|h| format!(" · hold {h} of the sum"))
            .unwrap_or_default();
        let name = self.all.as_ref().map_or("", |a| a.name.as_str());
        let all = all
            .map(|a| {
                format!(
                    "   {name}: {} of {} ({})",
                    scale::count(a.above),
                    scale::count(a.n),
                    a.share()
                )
            })
            .unwrap_or_default();
        for text in [
            format!("{head}{rank}{held}{all}"),
            format!("{head}{rank}{all}"),
            format!("{head}{all}"),
        ] {
            if text.chars().count() <= room {
                return text;
            }
        }
        head
    }

    /// `c` and the keys of the cutoffs in the histogram and the running total: `j` /
    /// `k` pick a cutoff, `d` drops it; `Enter`, `>`, `<` and `o` act on the cutoff
    /// picked. `None` when the key is not about cutoffs.
    pub(super) fn cutoff_key(
        &mut self,
        key: &KeyEvent,
        col: &str,
        view: &DataFrame,
    ) -> Option<Outcome> {
        let n = self.cutoffs.len();
        let picked = self.cut_at.and_then(|i| self.cutoffs.get(i).copied());
        let say = |s: &str| Some(Outcome::Say(format!(" {s} ")));
        match key.code {
            KeyCode::Char('c') if n >= MAX_CUTOFFS => {
                say("Six cutoffs at most: j or k picks one, d drops it")
            }
            KeyCode::Char('c') => {
                self.asking = Some(String::new());
                Some(Outcome::Stay)
            }
            KeyCode::Char('j') | KeyCode::Down if n > 0 => {
                self.cut_at = Some(self.cut_at.map_or(0, |i| (i + 1).min(n - 1)));
                Some(Outcome::Stay)
            }
            KeyCode::Char('k') | KeyCode::Up if n > 0 => {
                self.cut_at = Some(self.cut_at.map_or(n - 1, |i| i.saturating_sub(1)));
                Some(Outcome::Stay)
            }
            KeyCode::Char('d') if picked.is_some() => {
                let i = self.cut_at.unwrap_or(0);
                self.cutoffs.remove(i);
                self.cut_at = match self.cutoffs.len() {
                    0 => None,
                    left => Some(i.min(left - 1)),
                };
                Some(Outcome::Stay)
            }
            KeyCode::Char('d') if n == 0 => say("No cutoff to drop: c adds one"),
            KeyCode::Char('d') => say("j or k picks a cutoff to drop"),
            KeyCode::Enter | KeyCode::Char('>') if picked.is_some() => {
                let v = picked.unwrap_or_default();
                Some(Outcome::Filter {
                    col: col.to_string(),
                    queries: vec![format!(">= {}", scale::exact(v))],
                    what: format!("{col} at or above {}", scale::exact_grouped(v)),
                })
            }
            KeyCode::Char('<') if picked.is_some() => {
                let v = picked.unwrap_or_default();
                Some(Outcome::Filter {
                    col: col.to_string(),
                    queries: vec![format!("< {}", scale::exact(v))],
                    what: format!("{col} below {}", scale::exact_grouped(v)),
                })
            }
            KeyCode::Char('o') if picked.is_some() => {
                let v = picked.unwrap_or_default();
                let first = data::values(view, col)
                    .unwrap_or_default()
                    .iter()
                    .position(|x| x.is_some_and(|x| x >= v));
                Some(match first {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row at or above the cutoff ".to_string()),
                })
            }
            _ => None,
        }
    }

    /// The keys while a cutoff is typed: a number, `Enter` draws it (alone, where the
    /// cursor's bin starts), `Esc` gives up.
    pub(super) fn ask_key(&mut self, key: &KeyEvent) -> Outcome {
        let Some(text) = self.asking.as_mut() else {
            return Outcome::Stay;
        };
        match key.code {
            KeyCode::Esc => self.asking = None,
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char(c) if c.is_ascii_digit() || matches!(c, '.' | '-' | ',') => text.push(c),
            KeyCode::Enter => {
                let typed = text.replace(',', "");
                let value = if typed.trim().is_empty() {
                    let cursor = self.cursor;
                    self.bins().map(|b| b.edges[cursor])
                } else {
                    typed.trim().parse::<f64>().ok().filter(|v| v.is_finite())
                };
                let Some(v) = value else {
                    return Outcome::Say(format!(" Not a number: {typed} "));
                };
                self.asking = None;
                if !self.cutoffs.contains(&v) {
                    self.cutoffs.push(v);
                    self.cutoffs.sort_by(f64::total_cmp);
                }
                self.cut_at = self.cutoffs.iter().position(|c| *c == v);
            }
            _ => {}
        }
        Outcome::Stay
    }

    /// The keys of the table of percentiles: `j` / `k` a line, `Enter` or `>` keeps the
    /// rows at or above its value, `<` at or below, `o` goes to a row holding it.
    pub(super) fn percentiles_key(
        &mut self,
        key: &KeyEvent,
        col: &str,
        view: &DataFrame,
    ) -> Outcome {
        let rungs = self.rungs();
        let Some(at) = rungs.iter().position(|r| *r >= self.rung) else {
            return Outcome::Stay;
        };
        let to = match key.code {
            KeyCode::Char('j') | KeyCode::Down => Some((at + 1).min(rungs.len() - 1)),
            KeyCode::Char('k') | KeyCode::Up => Some(at.saturating_sub(1)),
            KeyCode::Char('g') | KeyCode::Home => Some(0),
            KeyCode::Char('G') | KeyCode::End => Some(rungs.len() - 1),
            _ => None,
        };
        if let Some(to) = to {
            self.rung = rungs[to];
            return Outcome::Stay;
        }
        let rung = rungs[at];
        let Some(v) = self.rung_value_at(rung) else {
            return Outcome::Stay;
        };
        let name = ladder::RUNGS[rung].0;
        let (g, e) = (scale::exact_grouped(v), scale::exact(v));
        match key.code {
            KeyCode::Enter | KeyCode::Char('>') => Outcome::Filter {
                col: col.to_string(),
                queries: vec![format!(">= {e}")],
                what: format!("{col} at or above its {name}, {g}"),
            },
            KeyCode::Char('<') => Outcome::Filter {
                col: col.to_string(),
                queries: vec![format!("<= {e}")],
                what: format!("{col} at or below its {name}, {g}"),
            },
            KeyCode::Char('o') => {
                let first = data::values(view, col)
                    .unwrap_or_default()
                    .iter()
                    .position(|x| *x == Some(v));
                match first {
                    Some(row) => Outcome::GoToRow(row),
                    None => Outcome::Say(" No row holds that value ".to_string()),
                }
            }
            _ => Outcome::Stay,
        }
    }

    /// The table of percentiles, with the line under the cursor read in a sentence at
    /// the bottom.
    pub(super) fn render_percentiles(&mut self, buf: &mut Buffer, inner: Rect, theme: &Theme) {
        let rungs = self.rungs();
        if rungs.is_empty() {
            return;
        }
        if !rungs.contains(&self.rung) {
            self.rung = rungs
                .iter()
                .copied()
                .find(|r| *r >= self.rung)
                .unwrap_or(rungs[rungs.len() - 1]);
        }
        let at = rungs.iter().position(|r| *r == self.rung);
        let (header, lines) = self.percentile_table();
        if inner.height < lines.len() as u16 + 3 {
            super::say(buf, inner, theme, "Pane too small for the table");
            return;
        }
        draw_table(
            buf,
            inner,
            (inner.x + 2, inner.y + 1),
            &header,
            &lines,
            at,
            theme,
        );
        let Some(v) = self.rung_value_at(self.rung) else {
            return;
        };
        let room = inner.width.saturating_sub(2) as usize;
        let name = ladder::RUNGS[self.rung].0;
        let sentence = self.cutoff_sentence(v, room.saturating_sub(name.len() + 3), false);
        let y = inner.bottom() - 1;
        let bold = Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);
        let x = draw::put(buf, inner, inner.x + 1, y, name, bold);
        draw::put(
            buf,
            inner,
            x,
            y,
            &format!("   {sentence}"),
            Style::default().fg(theme.fg),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::scale::Scale;

    /// Bins one wide over 0 to 99: a cell per value.
    fn hundred() -> Bins {
        let edges: Vec<f64> = (0..=100).map(f64::from).collect();
        Bins {
            counts: vec![0; 100],
            edges,
            integer: true,
            closed_last: false,
            total: 0,
            empty: 0,
            scale: Scale::linear(),
            finest: true,
            zero: false,
        }
    }

    #[test]
    fn the_strip_bands_the_middle_and_dots_the_rows_beyond() {
        // 20 values: 0 to 18 and one at 90. The median (10th) is 9, p25 (5th) 4, p75
        // (15th) 14, p10 (2nd) 1, p90 (18th) 17; the mean is (171 + 90) / 20 = 13.05.
        let mut v: Vec<f64> = (0..19).map(f64::from).collect();
        v.push(90.0);
        let cells = strip(&hundred(), &v, 1, 100);
        assert_eq!(cells[0], BEYOND, "0 is below p10");
        assert_eq!(cells[1], USUAL);
        assert_eq!(cells[3], USUAL);
        assert_eq!(cells[4], MIDDLE);
        assert_eq!(cells[9], MEDIAN);
        assert_eq!(cells[13], MEAN);
        assert_eq!(cells[14], MIDDLE);
        assert_eq!(cells[15], USUAL);
        assert_eq!(cells[17], USUAL);
        assert_eq!(cells[18], BEYOND);
        assert_eq!(cells[19], ' ');
        assert_eq!(cells[90], BEYOND, "the lone large row");
        // Fewer than 1,000 rows: no light band.
        assert!(!cells.contains(&WIDE));
    }

    #[test]
    fn a_strip_of_rows_past_the_axis_says_so_at_its_ends() {
        let v = [-50.0, 5.0, 6.0, 7.0, 500.0];
        let cells = strip(&hundred(), &v, 1, 100);
        assert_eq!(cells[0], PAST_LEFT);
        assert_eq!(cells[99], PAST_RIGHT);
    }

    #[test]
    fn rows_are_counted_in_the_bins_and_outside_them_in_none() {
        let b = hundred();
        let counts = counts_in(&b, &[-1.0, 0.0, 0.0, 5.0, 99.0, 100.0]);
        assert_eq!(counts[0], 2);
        assert_eq!(counts[5], 1);
        assert_eq!(counts[99], 1);
        assert_eq!(counts.iter().sum::<usize>(), 4);
    }

    #[test]
    fn a_table_too_wide_for_the_pane_leaves_out_whole_columns_the_count_of_all_rows_first() {
        let header: Vec<String> = [
            "cutoff",
            "rows at or above",
            "all rows at or above",
            "of all rows",
        ]
        .iter()
        .map(|h| h.to_string())
        .collect();
        let lines = vec![vec!["≥ 5".into(), "3".into(), "9".into(), "45.0%".into()]];
        // 6 + 3 + 16 + 3 + 20 + 3 + 11 = 62 cells: in 50, the count of all rows goes.
        assert_eq!(table_width(&header, &lines), 62);
        let theme = crate::theme::default_theme();
        let area = Rect::new(0, 0, 50, 3);
        let mut buf = Buffer::empty(area);
        let w = draw_table(&mut buf, area, (0, 0), &header, &lines, None, theme);
        assert_eq!(w, 39);
        let head: String = (0..50).map(|x| buf[(x, 0)].symbol().to_string()).collect();
        assert!(head.contains("of all rows") && !head.contains("all rows at or above"));
        // In 30, the share of all rows goes too: `cutoff   rows at or above`, 25 cells.
        let area = Rect::new(0, 0, 30, 3);
        let mut buf = Buffer::empty(area);
        assert_eq!(
            draw_table(&mut buf, area, (0, 0), &header, &lines, None, theme),
            25
        );
        // A cut result names its rows: the same columns go, in the same order.
        let cut: Vec<String> = [
            "cutoff",
            "rows at or above",
            "percentile",
            "of the sum",
            "first 3,000 rows at or above",
            "of first 3,000 rows",
        ]
        .iter()
        .map(|h| h.to_string())
        .collect();
        assert_eq!(
            droppable(&cut),
            [
                "first 3,000 rows at or above",
                "percentile",
                "of first 3,000 rows",
                "of the sum"
            ]
        );
        // Still too wide with all of those gone, whole columns go from the end.
        let narrow = vec![vec![
            "≥ 5".into(),
            "3".into(),
            "p50".into(),
            "1%".into(),
            "9".into(),
            "4%".into(),
        ]];
        let area = Rect::new(0, 0, 8, 3);
        let mut buf = Buffer::empty(area);
        // `cutoff` and `rows at or above` stay: the line is cut at the pane, never a
        // number in a column.
        assert_eq!(
            draw_table(&mut buf, area, (0, 0), &cut, &narrow, None, theme),
            25
        );
    }

    #[test]
    fn a_cutoff_is_drawn_where_its_rows_start() {
        let b = hundred();
        assert_eq!(cutoff_cell(&b, 40.0, 1, 100), Some(40));
        assert_eq!(cutoff_cell(&b, 40.0, 2, 200), Some(80));
        assert_eq!(cutoff_cell(&b, 400.0, 1, 100), None);
        // With zero a bar of its own (0 to 1, then 1 to 100 on a log axis): a cutoff
        // above 0 leaves the zeros out, so it is drawn at the bar's right edge; a
        // cutoff at 0 at its left edge.
        let mut z = hundred();
        z.zero = true;
        assert_eq!(cutoff_cell(&z, 0.0, 3, 300), Some(0));
        assert_eq!(cutoff_cell(&z, 0.05, 3, 300), Some(3));
        assert_eq!(cutoff_cell(&z, 0.9, 3, 300), Some(3));
    }

    #[test]
    fn a_mean_between_zero_and_the_first_bin_is_not_drawn_on_the_median() {
        // 50 zeros and one 100: the median 0, the mean 1.96, under the first bin above
        // zero (100 to 200). With a cell per bin, 0 is in the zero bar's cell, the
        // mean at its right edge, the next cell.
        let z = Bins {
            counts: vec![50, 1],
            edges: vec![0.0, 100.0, 200.0],
            zero: true,
            ..hundred()
        };
        let mut v = vec![0.0; 50];
        v.push(100.0);
        let cells = strip(&z, &v, 1, 2);
        assert_eq!(cells[0], MEDIAN);
        assert_eq!(cells[1], MEAN);
        // Four cells a bin: 0 in the middle of its bar, the mean in its last cell.
        let cells = strip(&z, &v, 4, 8);
        assert_eq!((cells[2], cells[3]), (MEDIAN, MEAN));
    }
}
