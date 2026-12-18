//! Application state and data-manipulation logic.
//!
//! [`App`] owns two DataFrames: `df` (the original, never mutated after load) and
//! `view` (the current filtered/sorted/grouped result shown in the UI).
//! State is decomposed into focused sub-structs ([`SearchState`], [`FilterState`],
//! [`SortState`], [`GroupByState`], [`crate::plot::PlotState`], [`UniqueValuesState`],
//! [`ColumnsViewState`], [`ViewportState`]) so each concern is self-contained.
//!
//! The [`Mode`] enum is the central state-machine discriminant: [`crate::events`]
//! dispatches key events based on the current mode, and [`crate::ui`] branches on
//! mode to choose what to render.

use crate::config;
use crate::theme::Theme;
use crate::theme_picker::ThemePicker;
use polars::prelude::*;
use ratatui::layout::{Position, Rect};
use ratatui::widgets::TableState;
use std::collections::{HashMap, HashSet};

/// A column of the column list (`i`), as read when the list opens: what the rest of its
/// line says is read per column afterwards ([`crate::glance`]).
pub struct ColumnProfile {
    pub name: String,
    /// Empty cells in the rows of the view.
    pub null_count: usize,
}

#[derive(Debug, PartialEq)]
pub enum Mode {
    Search,
    Normal,
    Filter,
    /// A chart is open ([`crate::plot`]).
    Plot,
    ColumnsView,
    UniqueValues,
    ThemePicker,
    Export,
    /// The value viewer is open ([`crate::value_view`]).
    ValueView,
    /// The row card has the keys ([`crate::row_card`]). The card can also be open
    /// without them, in `Normal`, where it follows the cursor.
    RowCard,
    /// The key list of a map column is open ([`crate::maps::KeyList`]).
    MapKeys,
    /// The info box of a column is open ([`crate::info`]).
    Info,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AggFunc {
    Sum,
    Mean,
    Count,
    Min,
    Max,
    Median,
    /// How many different values, empty cells not counted.
    Distinct,
}

impl AggFunc {
    /// The next summary `a` gives: the first five in the order they always had, the
    /// newer ones after them, then none.
    pub fn next(&self) -> Option<AggFunc> {
        match self {
            AggFunc::Sum => Some(AggFunc::Mean),
            AggFunc::Mean => Some(AggFunc::Count),
            AggFunc::Count => Some(AggFunc::Min),
            AggFunc::Min => Some(AggFunc::Max),
            AggFunc::Max => Some(AggFunc::Median),
            AggFunc::Median => Some(AggFunc::Distinct),
            AggFunc::Distinct => None,
        }
    }

    /// The mark in the column's header and in the status line: `amount [Σ]`.
    pub fn symbol(&self) -> &'static str {
        match self {
            AggFunc::Sum => "Σ",
            AggFunc::Mean => "μ",
            AggFunc::Count => "#",
            AggFunc::Min => "↓",
            AggFunc::Max => "↑",
            AggFunc::Median => "½",
            AggFunc::Distinct => "≠",
        }
    }

    /// The end of the name of the column it makes: `amount_sum`.
    pub fn suffix(&self) -> &'static str {
        match self {
            AggFunc::Sum => "sum",
            AggFunc::Mean => "mean",
            AggFunc::Count => "count",
            AggFunc::Min => "min",
            AggFunc::Max => "max",
            AggFunc::Median => "median",
            AggFunc::Distinct => "distinct",
        }
    }
}

/// Where the value at quantile `q` sits among `len` sorted values (nearest rank): one
/// of the values, never one between two of them. The rank is `ceil(q · len)`, read a hair
/// under so that `0.999 · 12,000`, which floats hold as 11,988.000000000002, is 11,988.
/// Every percentile on screen (info box, column list, charts) goes through here.
pub(crate) fn nearest_rank(len: usize, q: f64) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let at = q * len as f64;
    let rank = (at - at.abs() * 1e-12).ceil() as usize;
    Some(rank.clamp(1, len) - 1)
}

// --- State sub-structs ---

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub results: Vec<usize>,
    pub cursor: usize,
}

#[derive(Default)]
pub struct FilterState {
    // Keyed by column name (not index) so filters remain meaningful
    // across groupby transitions, which rewrite `App::headers`.
    pub filters: Vec<(String, String)>,
    pub query: String,
    pub error: Option<String>,
    pub col: Option<usize>,
}

#[derive(Default)]
pub struct SortState {
    pub sorts: Vec<(usize, SortDirection)>, // ordered: index 0 = primary sort
    pub error: Option<String>,
}

#[derive(Default)]
pub struct GroupByState {
    pub keys: Vec<usize>,
    pub aggs: HashMap<usize, AggFunc>,
    pub active: bool,
    pub saved_headers: Vec<String>,
    pub saved_column_widths: Vec<u16>,
    /// The hidden and pinned columns of the raw table, put back when the grouping ends.
    pub saved_layout: ColumnLayout,
    /// The widths columns had before `b` or `a` widened them for their mark.
    pub unmarked_widths: HashMap<usize, u16>,
    /// Where the cursor was when the first mark was made: where the group-by started.
    pub marked_at: Option<Before>,
    /// The table as it was before the grouping, for `q` to put back.
    pub before: Option<Before>,
}

/// What `q` on a grouped table puts back besides the shape the history keeps: where the
/// cursor and the screen were, and the widths of the columns before they were marked.
pub struct Before {
    /// The shape it goes with: used only when the history's shape is the same view.
    shape: Shape,
    row: Option<usize>,
    column: Option<usize>,
    viewport: (usize, usize),
    widths: Vec<u16>,
}

#[derive(Default)]
pub struct UniqueValuesState {
    pub values: Vec<(String, usize)>,
    pub filtered: Vec<(String, usize)>,
    pub query: String,
    pub state: TableState,
    pub col: usize,
    pub truncated: bool,
    pub searching: bool,
    /// Values ticked in the checklist, by their text in `values`. Kept across
    /// narrowing with `/`, so a value stays ticked while it is out of sight.
    pub checked: HashSet<String>,
    /// Set by ticking the whole list at once: what is then unticked is being
    /// taken out, so the filter names those values instead of the ones left.
    pub all_but: bool,
    /// The filter (column, query) this list was opened from: the column already had
    /// a list of values kept, so its values show ticked and `Enter` replaces it.
    pub replaces: Option<(String, String)>,
    /// How many rows the counts are over, for each value's share of them.
    pub total: usize,
    /// A number column summed for each value (`m`), kept from one list to the next.
    pub measure: Option<usize>,
    /// The sum of the measure for each value, and over every row counted.
    pub sums: Option<(HashMap<String, f64>, f64)>,
    /// The column is a list: the values are its elements, counted by the rows that
    /// hold them, and `Enter` keeps the rows holding any ticked one (`holds`).
    pub list: Option<crate::maps::list::ListForm>,
    /// Where the popup was drawn, recorded by [`crate::ui::ui_named`] for the mouse.
    pub layout: UniqueValuesLayout,
}

/// The clickable parts of the unique-values popup, in screen cells.
#[derive(Default, Clone, Copy)]
pub struct UniqueValuesLayout {
    pub popup: Rect,
    /// The header row; its checkbox ticks or clears every value shown.
    pub header: Rect,
    /// The value rows. The first one shows `state.offset()`.
    pub list: Rect,
    pub ok: Rect,
    pub cancel: Rect,
}

/// What a click in the unique-values popup landed on.
#[derive(Debug, PartialEq)]
pub enum UniqueValuesHit {
    /// Index into `filtered`.
    Value(usize),
    All,
    Ok,
    Cancel,
    /// Inside the popup, on nothing clickable.
    Popup,
    Outside,
}

/// What [`App::selection_stats`] found in the selected block.
#[derive(Debug, PartialEq)]
pub struct SelectionStats {
    /// Cells that are not empty, of any type.
    pub filled: usize,
    /// Every selected column is a measure: the numbers of the block, sorted. `None` for
    /// any other block, which is counted, not summed.
    pub numbers: Option<Vec<f64>>,
    /// Every number column holds whole numbers, so the sum is shown without decimals.
    pub integers: bool,
    /// Different values among the cells that are not empty, for a block that is not all
    /// measures.
    pub distinct: usize,
}

impl SelectionStats {
    /// ` · count 12 · sum 1,234 · median 40 · min 0 · max 890` for a block of measures,
    /// ` · count 12 · 9 different values` for anything else.
    pub fn label(&self) -> String {
        let mut out = format!(" · count {}", group_digits(&self.filled.to_string()));
        match &self.numbers {
            Some(numbers) if !numbers.is_empty() => {
                let sum: f64 = numbers.iter().sum();
                let sum = if self.integers {
                    format!("{sum:.0}")
                } else {
                    format!("{sum:.2}")
                };
                // Values of the block, written whole: they are cells, not computed.
                let value = |v: f64| group_digits(&v.to_string());
                let median = numbers[nearest_rank(numbers.len(), 0.5).unwrap_or(0)];
                out += &format!(
                    " · sum {} · median {} · min {} · max {}",
                    group_digits(&sum),
                    value(median),
                    value(numbers[0]),
                    value(numbers[numbers.len() - 1])
                );
            }
            Some(_) => {}
            None => {
                out += &format!(
                    " · {} different value{}",
                    group_digits(&self.distinct.to_string()),
                    if self.distinct == 1 { "" } else { "s" }
                )
            }
        }
        out
    }
}

/// How well `name` answers `query`, typed to narrow a list: 0 the name itself, 1 a name
/// that starts with it, 2 a name that holds it, `None` neither. Upper and lower case
/// count as equal.
pub(crate) fn name_match(name: &str, query: &str) -> Option<u8> {
    let (name, query) = (name.to_lowercase(), query.to_lowercase());
    if name == query {
        Some(0)
    } else if name.starts_with(&query) {
        Some(1)
    } else if name.contains(&query) {
        Some(2)
    } else {
        None
    }
}

/// The places of the `names` that hold `query`: the name as typed first, then the
/// names that start with it, then the others ([`name_match`]), each group in the
/// order of `names`. So `Enter` on the first line takes the name that was typed.
pub(crate) fn narrowed<'a>(names: impl Iterator<Item = &'a str>, query: &str) -> Vec<usize> {
    if query.is_empty() {
        return names.enumerate().map(|(i, _)| i).collect();
    }
    let mut found: Vec<(u8, usize)> = names
        .enumerate()
        .filter_map(|(i, name)| Some((name_match(name, query)?, i)))
        .collect();
    found.sort();
    found.into_iter().map(|(_, i)| i).collect()
}

/// `-1234567.5` → `-1,234,567.5`: commas between groups of three digits before the point.
pub(crate) fn group_digits(number: &str) -> String {
    let (sign, rest) = match number.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", number),
    };
    let (whole, fraction) = match rest.find('.') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    if !whole.bytes().all(|b| b.is_ascii_digit()) {
        return number.to_string(); // inf, NaN
    }
    let mut grouped = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped}{fraction}")
}

/// Which columns are drawn and in what order.
///
/// Hiding and pinning change the screen, never the data: `view` keeps every column,
/// and the cursor, the filters and the sorts go on naming columns by their index
/// there. Only what is *shown* follows the layout: movement, selection, copy, save.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ColumnLayout {
    /// Columns kept at the left while the rest scrolls, in the order they were pinned.
    pub pinned: Vec<usize>,
    pub hidden: HashSet<usize>,
    /// Columns folded away by a map ([`crate::maps::fold`]): an open map, and the key
    /// columns of a map that is closed. Not drawn, and not counted as hidden.
    pub folded: HashSet<usize>,
    /// Every column, in the order the unpinned ones are drawn. It is the order of the
    /// data, except that a column made from a map key sits right after its map.
    order: Vec<usize>,
    /// Columns in the order they are drawn: the pinned ones, then every other column
    /// that is not hidden. Derived; only [`ColumnLayout::rebuild`] writes it.
    display: Vec<usize>,
}

impl ColumnLayout {
    /// Recompute the drawing order for a table of `columns` columns.
    pub fn rebuild(&mut self, columns: usize) {
        self.pinned.retain(|c| *c < columns);
        self.hidden.retain(|c| *c < columns);
        self.folded.retain(|c| *c < columns);
        self.order.retain(|c| *c < columns);
        for col in 0..columns {
            if !self.order.contains(&col) {
                self.order.push(col);
            }
        }
        self.display = self.pinned.clone();
        self.display.extend(self.order.iter().filter(|c| {
            !self.hidden.contains(c) && !self.pinned.contains(c) && !self.folded.contains(c)
        }));
    }

    /// Draw `col` right after `after`. Takes effect at the next [`ColumnLayout::rebuild`].
    pub fn place_after(&mut self, col: usize, after: usize) {
        self.order.retain(|c| *c != col);
        let at = self.order.iter().position(|c| *c == after);
        self.order
            .insert(at.map_or(self.order.len(), |p| p + 1), col);
    }

    pub fn display(&self) -> &[usize] {
        &self.display
    }

    /// The hidden columns that a map has not folded away: the ones the user hid, which
    /// the bar counts and `a` shows again, in the order of the data.
    pub fn hidden_shown(&self) -> Vec<usize> {
        let mut cols: Vec<usize> = self
            .hidden
            .iter()
            .copied()
            .filter(|c| !self.folded.contains(c))
            .collect();
        cols.sort_unstable();
        cols
    }

    /// `columns` in the order the unpinned columns are drawn (hidden ones where they
    /// would be): a column made from a map key comes right after its map.
    pub fn order_of(&self, columns: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut columns: Vec<usize> = columns.collect();
        columns.sort_by_key(|c| self.order.iter().position(|o| o == c).unwrap_or(usize::MAX));
        columns
    }

    /// Where a column is drawn, counting from the left; `None` for a hidden one.
    pub fn position(&self, col: usize) -> Option<usize> {
        self.display.iter().position(|c| *c == col)
    }

    /// The columns that scroll: the ones drawn after the pinned block.
    pub fn scrolling(&self) -> &[usize] {
        &self.display[self.pinned.len().min(self.display.len())..]
    }
}

/// Where the table was drawn, recorded by [`crate::ui::ui_named`] for the mouse.
#[derive(Default)]
pub struct TableLayout {
    pub area: Rect,
    /// `(first cell, one past the last cell, column index)` of each visible column.
    pub columns: Vec<(u16, u16, usize)>,
    /// Data rows on screen.
    pub rows: usize,
}

/// What a click on the table landed on.
#[derive(Debug, PartialEq)]
pub enum TableHit {
    Header(usize),
    /// Row in the view, column index.
    Cell(usize, usize),
}

#[derive(Default)]
pub struct ColumnsViewState {
    pub profile: Vec<ColumnProfile>,
    pub filtered: Vec<usize>,
    pub query: String,
    pub state: TableState,
    pub searching: bool,
    /// The rows the list describes, and the view version they were read at.
    pub rows: usize,
    pub version: u64,
    /// The lines read: column → the view version, the kind chosen with `t` then, and
    /// what the line shows. Kept between openings while the view is the same.
    pub read: HashMap<usize, (u64, Option<crate::kind::Kind>, crate::glance::Glance)>,
    /// Some line was unread when the list opened: its shape keeps the widest room.
    pub wide: bool,
    /// The lines on screen at the last frame (first, how many, in `lines`): read first.
    pub on_screen: (usize, usize),
    /// The maps opened in the list with `(`, by name: each key is a line under its map.
    /// Kept between openings.
    pub open: Vec<String>,
    /// The lines of the list after narrowing: the columns of `filtered`, each map open
    /// in the list followed by its keys. The cursor (`state`) is on one of them.
    pub lines: Vec<crate::glance::ListLine>,
    /// The lines of the whole list, narrowed or not: the list keeps this height.
    pub all_lines: usize,
    /// The keys of each map open in the list over the rows of the view: map column →
    /// the view version, the keys, the most rows first.
    pub keys: HashMap<usize, (u64, Vec<String>)>,
    /// The lines of keys read: (map column, key) → the view version, the kind chosen
    /// with `t` then, and what the line shows.
    pub key_read: HashMap<(usize, String), (u64, Option<crate::kind::Kind>, crate::glance::Glance)>,
    /// Where the list was drawn at the last frame, recorded by [`crate::glance::render`]
    /// for the mouse: the popup, and the room of its lines (the first one shows
    /// `on_screen.0`).
    pub popup: Rect,
    pub list: Rect,
    /// When and on which line the left button last went down, to tell a double click.
    pub last_click: Option<(std::time::Instant, crate::glance::ListLine)>,
}

#[derive(Default)]
pub struct ViewportState {
    pub row: usize,
    pub col: usize,
    /// Width of the table pane in cells, recorded by [`crate::ui::ui_named`] each frame.
    /// Zero until the first render.
    pub width: u16,
}

/// What shapes the view of a table: the filters, the sorts, the columns drawn, the
/// grouping and the columns made from map keys. Never the data: a step back puts these
/// back and the view is built again from them.
#[derive(Clone, Default)]
pub struct Shape {
    filters: Vec<(String, String)>,
    sorts: Vec<(usize, SortDirection)>,
    layout: ColumnLayout,
    /// The grouping on screen, and the layout of the table under it.
    group: Option<(Grouping, ColumnLayout)>,
    /// Keys and summaries marked with `b` and `a`, run or not. Put back with the rest,
    /// but marking them is not a step of its own.
    marks: Grouping,
    /// Columns made from map keys, by name, in the order they were made.
    added: Vec<String>,
    /// The maps open as columns.
    folders: Vec<crate::maps::Folder>,
    /// The names of the columns, to say what a step changed.
    headers: Vec<String>,
}

/// The view with the cursor and the status line, as [`App::snapshot`] takes them.
pub struct Snapshot {
    shape: Shape,
    row: Option<usize>,
    column: Option<usize>,
    viewport: (usize, usize),
    status: Option<String>,
}

/// Keys and summaries of a group-by, by column index in the table as loaded.
#[derive(Clone, Default, PartialEq)]
struct Grouping {
    keys: Vec<usize>,
    aggs: Vec<(usize, AggFunc)>,
}

impl Shape {
    /// Whether the two shapes show the same view (the marks aside).
    fn same_view(&self, other: &Shape) -> bool {
        self.filters == other.filters
            && self.sorts == other.sorts
            && self.layout == other.layout
            && self.group == other.group
            && self.added == other.added
            && self.folders == other.folders
    }

    fn name(&self, col: usize) -> &str {
        self.headers.get(col).map_or("?", |h| h.as_str())
    }
}

/// What a change from `before` to `after` did, in a few words: `filter status = closed`.
fn describe(before: &Shape, after: &Shape) -> String {
    if before.group.as_ref().map(|g| &g.0) != after.group.as_ref().map(|g| &g.0) {
        // The grouping takes the filters, sorts and columns of the other table with it.
        return match &after.group {
            Some((g, _)) => format!(
                "group by {}",
                after.headers[..g.keys.len().min(after.headers.len())].join(", ")
            ),
            None => "ungroup".to_string(),
        };
    }
    let mut parts = Vec::new();
    let opened = after.folders.iter().find(|f| !before.folders.contains(f));
    let closed = before.folders.iter().find(|f| !after.folders.contains(f));
    let made: Vec<&String> = after
        .added
        .iter()
        .filter(|n| !before.added.contains(n))
        .collect();
    if let Some(folder) = opened {
        let keys = if folder.keys == 1 { "key" } else { "keys" };
        parts.push(format!("open {} ({} {keys})", folder.map, folder.keys));
    } else if let Some(folder) = closed {
        parts.push(format!("close {}", folder.map));
    } else if let [name] = made[..] {
        parts.push(format!("column {name}"));
    } else if let [first, .., last] = made[..] {
        let middle = &made[1..made.len() - 1];
        let names: Vec<&str> = std::iter::once(first)
            .chain(middle.iter().copied())
            .map(String::as_str)
            .collect();
        parts.push(format!("columns {} and {last}", names.join(", ")));
    }
    let added: Vec<&(String, String)> = after
        .filters
        .iter()
        .filter(|f| !before.filters.contains(f))
        .collect();
    let removed: Vec<&(String, String)> = before
        .filters
        .iter()
        .filter(|f| !after.filters.contains(f))
        .collect();
    let named = |filters: &[&(String, String)]| {
        filters
            .iter()
            .map(|(c, q)| {
                let key = after.added.contains(c) || before.added.contains(c);
                format!("{c} {}", filter_words(q, key))
            })
            .collect::<Vec<_>>()
            .join(" · ")
    };
    if !added.is_empty() {
        parts.push(format!("filter {}", named(&added)));
    } else if after.filters.is_empty() && before.filters.len() > 1 {
        parts.push("clear filters".to_string());
    } else if !removed.is_empty() {
        parts.push(format!("remove filter {}", named(&removed)));
    }
    if before.sorts != after.sorts {
        let changed = after
            .sorts
            .iter()
            .chain(&before.sorts)
            .map(|(c, _)| *c)
            .find(|&c| direction_of(&before.sorts, c) != direction_of(&after.sorts, c));
        parts.push(match changed {
            // No sort left: `S` (or the last `s`) cleared them, one or several.
            _ if after.sorts.is_empty() => "clear sorts".to_string(),
            Some(c) => match direction_of(&after.sorts, c) {
                Some(d) => format!("sort {} {}", after.name(c), arrow(&d)),
                None => format!("no sort on {}", before.name(c)),
            },
            None => "sort order".to_string(),
        });
    }
    let names = |cols: Vec<usize>, shape: &Shape| {
        cols.iter()
            .map(|&c| shape.name(c).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let hidden: Vec<usize> = after
        .layout
        .hidden
        .difference(&before.layout.hidden)
        .copied()
        .collect();
    let shown: Vec<usize> = before
        .layout
        .hidden
        .difference(&after.layout.hidden)
        .copied()
        .collect();
    let pinned: Vec<usize> = after
        .layout
        .pinned
        .iter()
        .filter(|c| !before.layout.pinned.contains(c))
        .copied()
        .collect();
    let unpinned: Vec<usize> = before
        .layout
        .pinned
        .iter()
        .filter(|c| !after.layout.pinned.contains(c))
        .copied()
        .collect();
    if !pinned.is_empty() {
        parts.push(format!("pin {}", names(pinned, after)));
    } else if !hidden.is_empty() {
        parts.push(format!("hide {}", names(hidden, after)));
    }
    if !shown.is_empty() && parts.is_empty() {
        parts.push(format!("show {}", names(shown, after)));
    }
    if !unpinned.is_empty() {
        parts.push(format!("unpin {}", names(unpinned, before)));
    }
    if parts.is_empty() {
        parts.push("columns".to_string());
    }
    parts.join(", ")
}

fn direction_of(sorts: &[(usize, SortDirection)], col: usize) -> Option<SortDirection> {
    sorts
        .iter()
        .find(|(c, _)| *c == col)
        .map(|(_, d)| d.clone())
}

fn arrow(direction: &SortDirection) -> &'static str {
    match direction {
        SortDirection::Ascending => "▲",
        SortDirection::Descending => "▼",
    }
}

/// One step of the history: the shape to go back to, and what the change did.
#[derive(Clone)]
struct Step {
    shape: Shape,
    label: String,
}

/// The changes of one table, for `U` and `Ctrl-r`. Each step keeps only the shape of
/// the view, so a long history of a large table costs next to nothing.
#[derive(Default)]
pub struct History {
    undo: std::collections::VecDeque<Step>,
    redo: Vec<Step>,
    /// The shape after the last change that was recorded.
    seen: Shape,
    /// The last step is the key column a pick made (`f` on a closed map, the map's
    /// column here), and the filter prompt it opened is still open: the filter joins
    /// that step, and `Esc` takes it back.
    pick: Option<usize>,
}

/// Where the cursor was before a step back, to find its row again afterwards.
struct Anchor {
    row: usize,
    /// The cursor's line on screen, counted from the first row drawn.
    line: usize,
    column: Option<String>,
    position: usize,
    /// The rows of the view as rows of the table as loaded (not while grouped).
    ids: Option<Vec<IdxSize>>,
    /// The cursor's row, by column name.
    values: Vec<(String, Option<String>)>,
}

/// `1,204 of 61,000 rows (2.0%)`: the rows a filter leaves, of every row of the table.
pub fn share_of_rows(rows: usize, total: usize) -> String {
    let pct = if total == 0 {
        0.0
    } else {
        100.0 * rows as f64 / total as f64
    };
    let pct = if pct > 0.0 && pct < 0.1 {
        "<0.1%".to_string()
    } else if rows < total && pct >= 99.95 {
        // Rows were dropped: never round to all of them.
        ">99.9%".to_string()
    } else {
        format!("{pct:.1}%")
    };
    format!(
        "{} of {} rows ({pct})",
        group_digits(&rows.to_string()),
        group_digits(&total.to_string())
    )
}

/// The values a filter drops, when it only drops values: `!= v`, `!= (null)` or
/// `not in [...]`. `None` (an empty cell) is in the list when the filter drops empty
/// cells: `!=` does, when the column has any (`has_empty`).
fn dropped_values(query: &str, has_empty: bool) -> Option<Vec<Option<String>>> {
    if let Some(list) = parse_value_list(query) {
        return list.negate.then_some(list.values);
    }
    match parse_operator(query) {
        ("!=", "(null)") => Some(vec![None]),
        ("!=", v) if !v.is_empty() => {
            let mut values = vec![Some(v.to_string())];
            if has_empty {
                values.push(None);
            }
            Some(values)
        }
        _ => None,
    }
}

/// The filter that drops `values` and nothing else: `!= v` where that says exactly
/// this, else `not in [...]`, which keeps the empty cells unless `null` is listed.
fn drop_query(values: &[Option<String>], has_empty: bool, numeric: bool) -> String {
    match values {
        [None] => "!= (null)".to_string(),
        // `!=` also drops empty cells, and compares a number as a number.
        [Some(v)]
            if !has_empty
                && !v.is_empty()
                && v.trim() == v
                && v != "(null)"
                && (numeric || v.parse::<f64>().is_err()) =>
        {
            format!("!= {v}")
        }
        _ => {
            let list: Vec<Option<&str>> = values.iter().map(|v| v.as_deref()).collect();
            value_list_query(&list, true)
        }
    }
}

/// Cells of a column as text, `None` for an empty one.
type Cells = Vec<Option<String>>;

/// How many history steps a table keeps.
const HISTORY_STEPS: usize = 50;

// --- App ---

pub struct App {
    pub df: DataFrame,   // original data
    pub view: DataFrame, // current filtered/sorted result
    /// Grows by one each time `view` is assigned, so what is computed from the view
    /// (a chart's numbers) knows when to compute it again.
    pub view_version: u64,
    pub headers: Vec<String>, // column names for display
    pub state: TableState,
    pub should_quit: bool,
    pub file_path: String,
    /// The tab's title when one was given (`--title`, `ctl open` with `title`, a
    /// rename): the table's frame shows it in place of the file.
    pub title: Option<String>,
    pub column_widths: Vec<u16>,
    pub mode: Mode,
    pub show_help: bool,
    pub help_scroll: u16,
    /// The info box (`e`), and the kinds of the columns.
    pub info: crate::info::InfoState,
    pub search: SearchState,
    pub filter: FilterState,
    pub sort: SortState,
    pub groupby: GroupByState,
    /// The open chart, and how each chart was left.
    pub plot: crate::plot::PlotState,
    pub unique_values: UniqueValuesState,
    pub columns_view: ColumnsViewState,
    pub viewport: ViewportState,
    pub table_layout: TableLayout,
    /// Hidden and pinned columns, and the order columns are drawn in.
    pub layout: ColumnLayout,
    /// The corner of the selected block opposite the cursor, `(row, column)`. `None`
    /// when only the cursor's cell is selected. See [`App::selection`].
    pub selection_anchor: Option<(usize, usize)>,
    /// The cell the left button went down on, while it is held.
    pub drag_anchor: Option<(usize, usize)>,
    /// Where the pointer was last seen during a drag, for [`App::drag_tick`].
    pub drag_pointer: Option<(u16, u16)>,
    drag_ticks: u8,
    pub theme: &'static Theme,
    pub picker: Option<ThemePicker>,
    /// The value viewer, while it is open (`Mode::ValueView`).
    pub value_view: Option<crate::value_view::ValueView>,
    /// The value viewer was opened from the row card, and closing it goes back there.
    pub value_view_from_card: bool,
    /// The row card, while it is open.
    pub row_card: Option<crate::row_card::RowCard>,
    /// The column whose value the value viewer shows.
    pub value_view_col: Option<usize>,
    /// The path of the key of `value_view_col` whose value the viewer shows (opened on
    /// a key's line of the row card); empty for the whole cell.
    pub value_view_path: Vec<String>,
    /// The key list of a map column, while it is open (`Mode::MapKeys`).
    pub map_keys: Option<crate::maps::KeyList>,
    /// When and where the left button last went down on a cell, to tell a double click.
    pub last_click: Option<(std::time::Instant, usize, usize)>,
    /// The button went down a second time on the same cell: letting it go there opens
    /// the value, and dragging away from it selects, as after any press.
    pub double_click_pending: bool,
    /// When a press closed a popup (a click outside it, or on its button). The next
    /// press within a double click's time is that click's second half, aimed at the
    /// popup and not at the table it uncovered, so it is dropped.
    pub popup_closed_at: Option<std::time::Instant>,
    /// Columns made from a key of a map: name → (map column, key). The filters on them
    /// are written as the map's element when copied as SQL. The map may itself be a key
    /// column, for a nested key.
    pub key_columns: HashMap<String, (String, String)>,
    /// What was read of the map columns, and which maps are open as columns.
    pub maps: crate::maps::MapsState,
    /// In a rows tab (`L`): the columns taken from the source that were keys of its
    /// maps or made by hand there, and the columns `L` made, by name. Empty elsewhere.
    pub carried: HashMap<String, crate::maps::Carried>,
    /// A key was picked for `D` on a closed map: the tabs open the compare prompt on
    /// its column after the key, and its answer joins the pick's step.
    pub ask_compare: bool,
    /// Light or dark screen, when cuadro follows the system: a theme picked with `T` is
    /// kept for it.
    pub appearance: Option<crate::theme::Appearance>,
    /// Transient one-line message shown in place of the shortcut bar.
    /// Cleared by [`crate::events::dispatch_viewer_key`] on the next keystroke.
    pub status: Option<String>,
    /// Destination typed in [`Mode::Export`]. A bare `String` rather than a state
    /// sub-struct: the mode has exactly one piece of state.
    pub export_path: String,
    /// The sender cut the result at a row limit (`ctl open` with `partial`), so the
    /// table is the first rows of a longer answer. A file opened by name never is.
    pub partial: bool,
    /// The rows of the cut result a rows tab (`L`) was made from: its status line says
    /// the source's cut, `first 2,000 rows only`, not its own count of entries.
    pub partial_of: Option<usize>,
    /// The changes to the view, for `U` and `Ctrl-r`.
    pub history: History,
    /// A table made here that asks for a tab of its own (`L`): the tabs take it after
    /// the key.
    pub new_tab: Option<Box<crate::maps::rows::NewTab>>,
    /// Column name → whether it holds maps or lists, decided once over the loaded table
    /// ([`App::nested`]) and kept while the tab lives.
    nested: std::cell::RefCell<HashMap<String, crate::maps::Nested>>,
}

/// Strips a leading comparison operator from `query`.
/// Returns `(op, rest)` where `op` is one of `">="`, `"<="`, `"!="`, `">"`, `"<"`, `"="`,
/// or `""` (no operator found), and `rest` is the trimmed remainder of the string.
/// Two-character operators are checked before their single-character prefixes.
pub(crate) fn parse_operator(query: &str) -> (&'static str, &str) {
    let q = query.trim();
    if let Some(r) = q.strip_prefix(">=") {
        return (">=", r.trim());
    }
    if let Some(r) = q.strip_prefix("<=") {
        return ("<=", r.trim());
    }
    if let Some(r) = q.strip_prefix("!=") {
        return ("!=", r.trim());
    }
    if let Some(r) = q.strip_prefix('>') {
        return (">", r.trim());
    }
    if let Some(r) = q.strip_prefix('<') {
        return ("<", r.trim());
    }
    if let Some(r) = q.strip_prefix('=') {
        return ("=", r.trim());
    }
    ("", q)
}

/// A filter on a set of values: `in ["North","South"]` or `not in ["West"]`.
///
/// The list is a JSON array so that any value — one with a comma, a quote or a
/// space at either end — survives being stored and shown as text. `null` in the
/// list is an empty cell. `not in` keeps empty cells unless `null` is listed,
/// which is what unticking values in the checklist means.
pub(crate) struct ValueList {
    pub negate: bool,
    pub values: Vec<Option<String>>,
}

pub(crate) fn parse_value_list(query: &str) -> Option<ValueList> {
    let q = query.trim();
    let (negate, rest) = match q.strip_prefix("not in") {
        Some(rest) => (true, rest),
        None => (false, q.strip_prefix("in")?),
    };
    let rest = rest.trim_start();
    // Anything else that starts with "in", such as the regex `inch`, stays a regex.
    if !rest.starts_with('[') {
        return None;
    }
    let values = serde_json::from_str(rest).ok()?;
    Some(ValueList { negate, values })
}

/// The values a checklist filter names, and whether it drops them (`!=`, `not in`)
/// instead of keeping them (`=`, `in`). `None` for any other filter, such as `> 5`.
/// An empty cell is listed as `(null)`, as in the checklist.
fn checklist_values(query: &str) -> Option<(bool, Vec<String>)> {
    if let Some(list) = parse_value_list(query) {
        let values = list
            .values
            .into_iter()
            .map(|v| v.unwrap_or_else(|| "(null)".to_string()))
            .collect();
        return Some((list.negate, values));
    }
    match parse_operator(query) {
        ("=", v) if !v.is_empty() => Some((false, vec![v.to_string()])),
        ("!=", v) if !v.is_empty() => Some((true, vec![v.to_string()])),
        _ => None,
    }
}

/// Every distinct value of `column` in `df` with its count, the most common first,
/// whether the list was cut at [`config::MAX_UNIQUE`], and how many rows were counted.
fn value_counts(df: &DataFrame, column: &str) -> (Vec<(String, usize)>, bool, usize) {
    let counts = every_value_count(df, column);
    let truncated = counts.len() > config::MAX_UNIQUE;
    (
        counts.into_iter().take(config::MAX_UNIQUE).collect(),
        truncated,
        df.height(),
    )
}

/// Every distinct value of `column` in `df` with its count, the most common first (an
/// empty cell is `(null)`), uncut: the value list and the bar chart count with it.
pub(crate) fn every_value_count(df: &DataFrame, column: &str) -> Vec<(String, usize)> {
    (|| {
        let s = df.column(column).ok()?.as_materialized_series().clone();
        let str_s = s.cast(&DataType::String).ok()?;
        let ca = str_s.str().ok()?.clone();
        // Use Option<String> keys so actual nulls and the string "null" are
        // counted separately. None is displayed as "(null)" below.
        let mut map: HashMap<Option<String>, usize> = HashMap::new();
        for v in ca.into_iter() {
            *map.entry(v.map(|s| s.to_string())).or_insert(0) += 1;
        }
        let mut pairs: Vec<(String, usize)> = map
            .into_iter()
            .map(|(k, v)| (k.unwrap_or_else(|| "(null)".to_string()), v))
            .collect();
        pairs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Some(pairs)
    })()
    .unwrap_or_default()
}

/// The sum of `measure` for the rows holding each value of `column` in `df` (an empty
/// cell is `(null)`, as in the value list), and over every row. Empty measures add nothing.
pub(crate) fn value_sums(
    df: &DataFrame,
    column: &str,
    measure: &str,
) -> (HashMap<String, f64>, f64) {
    let (Ok(keys), Ok(amounts)) = (df.column(column), df.column(measure)) else {
        return (HashMap::new(), 0.0);
    };
    let (Ok(keys), Ok(amounts)) = (
        keys.as_materialized_series().cast(&DataType::String),
        amounts.as_materialized_series().cast(&DataType::Float64),
    ) else {
        return (HashMap::new(), 0.0);
    };
    let (Ok(keys), Ok(amounts)) = (keys.str(), amounts.f64()) else {
        return (HashMap::new(), 0.0);
    };
    let mut sums: HashMap<String, f64> = HashMap::new();
    let mut total = 0.0;
    for (key, amount) in keys.into_iter().zip(amounts) {
        let Some(amount) = amount.filter(|a| !a.is_nan()) else {
            continue;
        };
        *sums
            .entry(key.unwrap_or("(null)").to_string())
            .or_insert(0.0) += amount;
        total += amount;
    }
    (sums, total)
}

/// The filter text that keeps (or with `negate`, drops) the rows holding one of `values`.
pub fn value_list_query(values: &[Option<&str>], negate: bool) -> String {
    let list = serde_json::to_string(values).unwrap_or_else(|_| "[]".to_string());
    format!("{} {}", if negate { "not in" } else { "in" }, list)
}

/// A committed filter as the status bar shows it: a long value list is counted
/// rather than spelled out, so it cannot push the row and column counters off screen.
pub fn filter_label(query: &str) -> String {
    if let Some(holds) = crate::maps::list::parse_holds(query) {
        return holds.label();
    }
    match parse_value_list(query) {
        Some(list) if list.values.len() > 3 => format!(
            "{} ({} values)",
            if list.negate { "not in" } else { "in" },
            list.values.len()
        ),
        _ => query.to_string(),
    }
}

/// `has` and `no` in a filter on a key column: the words for `!= (null)` (the rows whose
/// map has the key, with a value that is not null and not empty text, which the reader
/// makes an empty cell) and `= (null)` (the rows without it). `None` for anything else.
pub(crate) fn presence_query(query: &str) -> Option<&'static str> {
    match query.trim() {
        "has" => Some("!= (null)"),
        "no" => Some("= (null)"),
        _ => None,
    }
}

/// A filter as the status bar shows it: on a key column, `!= (null)` reads `has` and
/// `= (null)` reads `no`; anything else as [`filter_label`] writes it.
pub fn filter_words(query: &str, key_column: bool) -> String {
    match (key_column, query) {
        (true, "!= (null)") => "has".to_string(),
        (true, "= (null)") => "no".to_string(),
        _ => filter_label(query),
    }
}

/// Parsed representation of a filter input string.
///
/// `FilterQuery::parse` returns `None` when the user has typed only an operator
/// with no value yet (e.g. `">"`), so callers can suppress error display while
/// the user is still typing. A `Some(FilterQuery)` is ready to validate and
/// build a Polars expression.
struct FilterQuery<'a> {
    op: &'static str,        // "", ">", "<", ">=", "<=", "!=", "="
    rest: &'a str,           // value portion after the operator
    raw: &'a str,            // original input (needed for substring fallback)
    list: Option<ValueList>, // `in [...]` / `not in [...]`; takes over from the rest
    /// `holds [...]`: the rows whose list holds one of the elements.
    holds: Option<crate::maps::list::Holds>,
}

impl<'a> FilterQuery<'a> {
    /// Parse an input string. Returns `None` if the operator is present but
    /// the value is empty (user is still typing an operator like `">"`).
    fn parse(input: &'a str) -> Option<Self> {
        if let Some(holds) = crate::maps::list::parse_holds(input) {
            return Some(Self {
                op: "",
                rest: "",
                raw: input,
                list: None,
                holds: Some(holds),
            });
        }
        if let Some(list) = parse_value_list(input) {
            return Some(Self {
                op: "",
                rest: "",
                raw: input,
                list: Some(list),
                holds: None,
            });
        }
        let (op, rest) = parse_operator(input);
        if !op.is_empty() && rest.is_empty() {
            return None; // incomplete operator — suppress errors
        }
        Some(Self {
            op,
            rest,
            raw: input,
            list: None,
            holds: None,
        })
    }

    /// Returns `Some(error_msg)` if the query is semantically invalid for
    /// the given column (e.g. a numeric operator on a string column).
    fn validate(&self, col_name: &str, df: &DataFrame) -> Option<String> {
        if !matches!(self.op, ">" | "<" | ">=" | "<=") {
            return None;
        }
        // A date column compares with a date (`>= 2025-03-02`), as a chart's period keeps.
        let is_date_col = df
            .column(col_name)
            .is_ok_and(|c| matches!(c.dtype(), DataType::Date | DataType::Datetime(_, _)));
        if is_date_col && is_date_text(self.rest) {
            return None;
        }
        // Numeric operators require a numeric value
        if !self.rest.is_empty() && self.rest.parse::<f64>().is_err() {
            return Some(format!(
                "'{}' requires a number (got '{}')",
                self.op, self.rest
            ));
        }
        // Numeric operators require a numeric column
        let is_numeric_col = df
            .column(col_name)
            .ok()
            .map(|c| c.as_materialized_series())
            .map(|s| {
                s.dtype().is_primitive_numeric() || matches!(s.dtype(), DataType::Decimal(_, _))
            })
            .unwrap_or(false);
        if !is_numeric_col {
            return Some(format!("'{}' can only filter numeric columns", self.op));
        }
        None
    }

    /// Build the Polars filter expression for this query against `col_name`.
    fn build_expr(&self, col_name: &str) -> Expr {
        // Read cell by cell: an element is compared whole, never found inside another.
        if let Some(holds) = &self.holds {
            let holds = holds.clone();
            return col(col_name).map(
                move |c| holds.mask(&c).map(Some),
                GetOutput::from_type(DataType::Boolean),
            );
        }
        if let Some(list) = &self.list {
            // Compared as text, the way the unique-values list shows every dtype.
            let texts: Vec<&str> = list.values.iter().flatten().map(String::as_str).collect();
            let mut member = col(col_name)
                .cast(DataType::String)
                .is_in(lit(Series::new("".into(), texts)))
                .fill_null(lit(false));
            if list.values.iter().any(Option::is_none) {
                member = member.or(col(col_name).is_null());
            }
            return if list.negate { member.not() } else { member };
        }
        if !self.op.is_empty() {
            // A whole number is compared as one, so an id of 17 digits or one past i64
            // is never rounded onto its neighbours through a decimal.
            let value = match (self.rest.parse::<i64>(), self.rest.parse::<u64>()) {
                (Ok(whole), _) => Some(lit(whole)),
                (_, Ok(whole)) => Some(lit(whole)),
                _ => self.rest.parse::<f64>().ok().map(lit),
            };
            if let Some(value) = value {
                return match self.op {
                    ">=" => col(col_name).gt_eq(value),
                    "<=" => col(col_name).lt_eq(value),
                    "!=" => col(col_name).neq(value),
                    ">" => col(col_name).gt(value),
                    "<" => col(col_name).lt(value),
                    _ => col(col_name).eq(value),
                };
            }
            // A date (validated against a date column): ISO text sorts as time does, and
            // a stored time reads as at least its date, so midnight is `>=` its day.
            if matches!(self.op, ">" | "<" | ">=" | "<=") && is_date_text(self.rest) {
                let text = col(col_name).cast(DataType::String);
                let value = lit(self.rest.to_string());
                return match self.op {
                    ">=" => text.gt_eq(value),
                    "<=" => text.lt_eq(value),
                    ">" => text.gt(value),
                    _ => text.lt(value),
                };
            }
            // Non-numeric value with = / != : exact string match.
            // "(null)" is a sentinel for actual null values (not the string "null").
            if self.op == "=" {
                if self.rest == "(null)" {
                    return col(col_name).is_null();
                }
                return col(col_name)
                    .cast(DataType::String)
                    .eq(lit(self.rest.to_string()));
            }
            if self.op == "!=" {
                if self.rest == "(null)" {
                    return col(col_name).is_not_null();
                }
                return col(col_name)
                    .cast(DataType::String)
                    .neq(lit(self.rest.to_string()));
            }
        }
        // Strict, so a malformed pattern such as `(` is an error rather than
        // silently matching nothing.
        col(col_name)
            .cast(DataType::String)
            .str()
            .contains(lit(self.raw), true)
    }
}

/// `2025-03-02`, `2025-03-02 06:00` or `2025-03-02 06:00:15`: a date a filter on a date
/// column compares with.
pub(crate) fn is_date_text(text: &str) -> bool {
    let shape = |s: &str, pattern: &str| {
        s.len() == pattern.len()
            && s.bytes().zip(pattern.bytes()).all(|(c, p)| match p {
                b'9' => c.is_ascii_digit(),
                _ => c == p,
            })
    };
    ["9999-99-99", "9999-99-99 99:99", "9999-99-99 99:99:99"]
        .iter()
        .any(|p| shape(text, p))
}

/// The last line of a polars error. Regex errors span several lines (pattern, caret,
/// reason) and the bars that show them are one row; the reason is the last line.
fn error_line(e: &PolarsError) -> String {
    let msg = e.to_string();
    let last = msg.lines().last().unwrap_or_default().trim();
    last.strip_prefix("error: ").unwrap_or(last).to_string()
}

fn apply_sorts(
    df: DataFrame,
    sorts: &[(usize, SortDirection)],
    headers: &[String],
) -> Result<DataFrame, PolarsError> {
    if sorts.is_empty() {
        return Ok(df);
    }
    let col_names: Vec<&str> = sorts.iter().map(|(i, _)| headers[*i].as_str()).collect();
    let descending: Vec<bool> = sorts
        .iter()
        .map(|(_, d)| matches!(d, SortDirection::Descending))
        .collect();
    // Stable: rows that tie keep their order, so the same sorts always give the same
    // rows in the same places (a step back finds the cursor's row by it).
    let opts = SortMultipleOptions::default()
        .with_order_descending_multi(descending)
        .with_maintain_order(true);
    df.sort(col_names, opts)
}

/// Build a filter expression for an already-committed filter entry (col, query).
/// Committed filters are never incomplete, so we unwrap the parse result.
fn build_committed_filter_expr(col_name: &str, query: &str) -> Expr {
    FilterQuery::parse(query)
        .map(|fq| fq.build_expr(col_name))
        .unwrap_or_else(|| {
            // Fallback: plain substring match (should not occur for committed filters)
            col(col_name)
                .cast(DataType::String)
                .str()
                .contains(lit(query), false)
        })
}

impl App {
    pub fn new(df: DataFrame, file_path: String, theme: &'static Theme) -> App {
        let headers: Vec<String> = df
            .get_column_names()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let column_count = headers.len();
        let view = df.clone();
        let mut app = App {
            df,
            view,
            view_version: 0,
            headers,
            state: TableState::default(),
            should_quit: false,
            file_path,
            column_widths: vec![config::DEFAULT_COLUMN_WIDTH; column_count],
            mode: Mode::Normal,
            show_help: false,
            help_scroll: 0,
            info: crate::info::InfoState::default(),
            search: SearchState::default(),
            filter: FilterState::default(),
            sort: SortState::default(),
            groupby: GroupByState::default(),
            plot: crate::plot::PlotState::default(),
            unique_values: UniqueValuesState::default(),
            columns_view: ColumnsViewState::default(),
            viewport: ViewportState::default(),
            table_layout: TableLayout::default(),
            layout: ColumnLayout::default(),
            selection_anchor: None,
            drag_anchor: None,
            drag_pointer: None,
            drag_ticks: 0,
            theme,
            picker: None,
            value_view: None,
            value_view_from_card: false,
            row_card: None,
            value_view_col: None,
            value_view_path: Vec::new(),
            map_keys: None,
            last_click: None,
            double_click_pending: false,
            popup_closed_at: None,
            key_columns: HashMap::new(),
            maps: crate::maps::MapsState::default(),
            carried: HashMap::new(),
            ask_compare: false,
            appearance: None,
            status: None,
            export_path: String::new(),
            partial: false,
            partial_of: None,
            title: None,
            history: History::default(),
            new_tab: None,
            nested: Default::default(),
        };
        app.layout.rebuild(column_count);
        if !app.df.is_empty() {
            app.state.select(Some(0));
            app.state.select_column(Some(0));
        }
        app.history.seen = app.shape();
        app
    }

    pub fn update_search(&mut self) {
        let current_column = self.state.selected_column().unwrap_or(0);
        if self.headers.is_empty() || current_column >= self.headers.len() || self.view.is_empty() {
            self.search.results.clear();
            return;
        }
        let col_name = &self.headers[current_column];
        let query = self.search.query.to_lowercase();
        let Some(series) = self
            .view
            .column(col_name)
            .ok()
            .map(|c| c.as_materialized_series())
            .and_then(|s| s.cast(&DataType::String).ok())
        else {
            self.search.results.clear();
            return;
        };
        self.search.results = series
            .str()
            .map(|ca| {
                ca.into_iter()
                    .enumerate()
                    .filter(|(_, v)| v.is_some_and(|s| s.to_lowercase().contains(&query)))
                    .map(|(i, _)| i)
                    .collect()
            })
            .unwrap_or_default();
        self.search.cursor = 0;
    }

    /// Commit `query` as a filter on `col_name`. The only way a filter is added.
    ///
    /// The filter is tried on a zero-row frame first: one that fails inside
    /// `update_filter` makes its whole stage fall back to the unfiltered frame, so every
    /// other filter would silently vanish from the view. Both failure kinds (a dtype
    /// mismatch, a malformed regex) surface at plan time, so zero rows is enough.
    pub fn add_filter(&mut self, col_name: &str, query: &str) -> Result<(), String> {
        let query = self.query_for(col_name, query);
        let query = query.as_str();
        let fq = match FilterQuery::parse(query) {
            Some(fq) if !query.trim().is_empty() => fq,
            _ => return Err(format!("incomplete filter '{}'", query.trim())),
        };
        // Same routing as `update_filter`: a raw column is filtered before any group-by.
        let probe = if self.df.column(col_name).is_ok() {
            self.df.clear()
        } else {
            self.view.clear()
        };
        if let Some(err) = fq.validate(col_name, &probe) {
            return Err(err);
        }
        probe
            .lazy()
            .filter(fq.build_expr(col_name))
            .collect()
            .map_err(|e| format!("Filter error: {}", error_line(&e)))?;
        let duplicate = self
            .filter
            .filters
            .iter()
            .any(|(c, q)| c == col_name && q == query);
        if !duplicate {
            self.filter
                .filters
                .push((col_name.to_string(), query.to_string()));
            self.update_filter();
        }
        Ok(())
    }

    /// A filter as it is kept: on a key column, `has` and `no` are the words for
    /// `!= (null)` and `= (null)` ([`presence_query`]); anything else as typed.
    fn query_for(&self, col_name: &str, query: &str) -> String {
        match presence_query(query) {
            Some(kept) if self.is_key_column(col_name) => kept.to_string(),
            _ => query.to_string(),
        }
    }

    /// Whether a column was made from a key of a map (not a `map.…` column), here or,
    /// in a rows tab, in its source.
    pub fn is_key_column(&self, name: &str) -> bool {
        self.key_columns.contains_key(name) || self.carried.get(name).is_some_and(|c| c.key)
    }

    /// A kept filter on `col_name` as the bar says it: [`filter_words`].
    pub fn filter_text(&self, col_name: &str, query: &str) -> String {
        filter_words(query, self.is_key_column(col_name))
    }

    /// Rebuilds `self.view` from `self.df` through the pipeline
    /// raw → filter(raw-cols) → [groupby] → filter(agg-cols + in-progress) → sort.
    ///
    /// Committed filters are routed by column-name membership: filters whose column
    /// exists in `self.df` run pre-aggregation, the rest run post-aggregation. This
    /// lets e.g. a `region = North` filter keep shaping the raw rows that feed a
    /// groupby, while a `sal_sum > 500` filter narrows the aggregated result.
    pub fn update_filter(&mut self) {
        self.viewport.row = 0;

        let raw_cols: HashSet<String> = self
            .df
            .get_column_names()
            .iter()
            .map(|s| s.to_string())
            .collect();

        // Split committed filters by which stage of the pipeline they apply to.
        let mut raw_mask = lit(true);
        let mut agg_mask = lit(true);
        for (col_name, query) in &self.filter.filters {
            let expr = build_committed_filter_expr(col_name, query);
            if raw_cols.contains(col_name) {
                raw_mask = raw_mask.and(expr);
            } else {
                agg_mask = agg_mask.and(expr);
            }
        }

        let raw_filtered = match self.df.clone().lazy().filter(raw_mask).collect() {
            Ok(df) => df,
            Err(e) => {
                self.filter.error = Some(format!("Filter error: {}", e));
                self.df.clone()
            }
        };

        let base = if self.groupby.active {
            match self.run_groupby_agg(raw_filtered.clone()) {
                Ok(df) => df,
                Err(e) => {
                    self.filter.error = Some(format!("Groupby error: {}", e));
                    raw_filtered
                }
            }
        } else {
            raw_filtered
        };

        // In-progress filter (user is still typing). It targets `self.headers`,
        // which matches `base`'s schema, so it always joins the post-agg mask.
        if !self.filter.query.is_empty() {
            let col_idx = self
                .filter
                .col
                .unwrap_or_else(|| self.state.selected_column().unwrap_or(0))
                .min(self.headers.len().saturating_sub(1));
            let col_name = self.headers[col_idx].clone();
            let typed = self.query_for(&col_name, &self.filter.query);
            match FilterQuery::parse(&typed) {
                None => {
                    // Incomplete operator (e.g. ">") — suppress errors while typing
                    self.filter.error = None;
                }
                Some(fq) => {
                    self.filter.error = fq.validate(&col_name, &base);
                    if self.filter.error.is_none() {
                        agg_mask = agg_mask.and(fq.build_expr(&col_name));
                    }
                }
            }
        } else {
            self.filter.error = None;
        }

        let filtered = match base.clone().lazy().filter(agg_mask).collect() {
            Ok(df) => df,
            Err(e) => {
                self.filter.error = Some(format!("Filter error: {}", error_line(&e)));
                base
            }
        };

        self.view_version += 1;
        self.view = if self.sort.sorts.is_empty() {
            filtered
        } else {
            let sorts = self.sort.sorts.clone();
            let headers = self.headers.clone();
            match apply_sorts(filtered.clone(), &sorts, &headers) {
                Ok(sorted) => sorted,
                Err(_) => filtered,
            }
        };
        if !self.search.query.is_empty() {
            self.update_search();
        }
    }

    /// Rebuilds the groupby aggregation from an arbitrary raw-schema base
    /// (typically the already-filtered `self.df`). Uses `groupby.saved_headers`
    /// to resolve keys/aggs so this works after `apply_groupby` has swapped in
    /// the grouped schema.
    fn run_groupby_agg(&self, base: DataFrame) -> PolarsResult<DataFrame> {
        if self.groupby.keys.is_empty() || self.groupby.aggs.is_empty() {
            return Ok(base);
        }
        let schema = &self.groupby.saved_headers;
        let key_exprs: Vec<Expr> = self.groupby.keys.iter().map(|&i| col(&schema[i])).collect();
        // In the order of the table, so the same grouping always gives the same columns
        // (a step back or forward names them by their place).
        let mut aggs: Vec<(&usize, &AggFunc)> = self.groupby.aggs.iter().collect();
        aggs.sort_by_key(|(i, _)| **i);
        let agg_exprs: Vec<Expr> = aggs
            .into_iter()
            .map(|(i, func)| {
                let name = &schema[*i];
                let expr = match func {
                    AggFunc::Sum => col(name).sum(),
                    AggFunc::Mean => col(name).mean(),
                    AggFunc::Count => col(name).count(),
                    AggFunc::Min => col(name).min(),
                    AggFunc::Max => col(name).max(),
                    // Nearest rank, as the info box and the charts give it: a value of
                    // the column, never one between two of them.
                    AggFunc::Median => col(name).quantile(lit(0.5), QuantileMethod::Lower),
                    AggFunc::Distinct => col(name).drop_nulls().n_unique(),
                };
                expr.alias(format!("{}_{}", name, func.suffix()))
            })
            .collect();
        // By every key: groups come out of polars in any order, and two runs of the same
        // grouping (a filter, a step back) must put them in the same places.
        let key_names: Vec<String> = self
            .groupby
            .keys
            .iter()
            .map(|&i| schema[i].clone())
            .collect();
        base.lazy()
            .group_by(key_exprs)
            .agg(agg_exprs)
            .sort(key_names, SortMultipleOptions::default())
            .collect()
    }

    pub fn sort_by_column(&mut self) {
        let current_column = self.state.selected_column().unwrap_or(0);
        if let Some(pos) = self
            .sort
            .sorts
            .iter()
            .position(|(c, _)| *c == current_column)
        {
            match self.sort.sorts[pos].1 {
                SortDirection::Ascending => self.sort.sorts[pos].1 = SortDirection::Descending,
                SortDirection::Descending => {
                    self.sort.sorts.remove(pos);
                }
            }
        } else {
            self.sort
                .sorts
                .push((current_column, SortDirection::Ascending));
        }
        if self.sort.sorts.is_empty() {
            self.update_filter();
            return;
        }
        let sorts = self.sort.sorts.clone();
        let headers = self.headers.clone();
        self.view_version += 1;
        self.view = match apply_sorts(self.view.clone(), &sorts, &headers) {
            Ok(sorted) => {
                self.sort.error = None;
                sorted
            }
            Err(e) => {
                self.sort.error = Some(format!("Sort error: {}", e));
                self.view.clone()
            }
        };
        if !self.search.query.is_empty() {
            self.update_search();
        }
    }

    pub fn clear_sorts(&mut self) {
        self.sort.sorts.clear();
        self.sort.error = None;
        self.update_filter();
    }

    pub(crate) fn compute_column_width(&self, col_idx: usize) -> u16 {
        self.compute_column_width_in(col_idx, None)
    }

    /// The width that shows the column's name and its values, measured on the first
    /// `rows` rows when given (fitting a whole table must stay instant on a big file).
    fn compute_column_width_in(&self, col_idx: usize, rows: Option<usize>) -> u16 {
        let header_width = self.header_label(col_idx).chars().count() as u16;
        let max_data = self
            .view
            .column(&self.headers[col_idx])
            .ok()
            .and_then(|col| {
                let series = col.as_materialized_series();
                let series = match rows {
                    Some(n) => series.head(Some(n)),
                    None => series.clone(),
                };
                let cast = series.cast(&DataType::String).ok()?;
                cast.str()
                    .ok()?
                    .into_iter()
                    .flatten()
                    .map(|s| s.chars().count())
                    .max()
                    .map(|n| n as u16)
            })
            .unwrap_or(0);
        max_data
            .max(header_width)
            .clamp(config::MIN_COLUMN_WIDTH, self.max_column_width())
    }

    /// Widest a column may become: what the table pane can actually display.
    /// A column wider than the pane cannot be scrolled into, so fitting past
    /// this point only hides other columns without revealing more text.
    /// Before the first render the pane width is unknown, so fitting is
    /// unbounded; the floor keeps `clamp` well-ordered on tiny terminals.
    fn max_column_width(&self) -> u16 {
        if self.viewport.width == 0 {
            u16::MAX
        } else {
            self.viewport.width.max(config::MIN_COLUMN_WIDTH)
        }
    }

    pub fn select_next_row(&mut self) {
        let max = self.view.height().saturating_sub(1);
        let next = self.state.selected().map_or(0, |r| (r + 1).min(max));
        self.state.select(Some(next));
    }

    pub fn select_previous_row(&mut self) {
        let prev = self.state.selected().map_or(0, |r| r.saturating_sub(1));
        self.state.select(Some(prev));
    }

    pub fn select_first_row(&mut self) {
        self.state.select(Some(0));
    }

    pub fn select_last_row(&mut self) {
        let last = self.view.height().saturating_sub(1);
        self.state.select(Some(last));
    }

    pub fn scroll_down_rows(&mut self, amount: u16) {
        let max = self.view.height().saturating_sub(1);
        let next = self
            .state
            .selected()
            .map_or(0, |r| (r + amount as usize).min(max));
        self.state.select(Some(next));
    }

    pub fn scroll_up_rows(&mut self, amount: u16) {
        let prev = self
            .state
            .selected()
            .map_or(0, |r| r.saturating_sub(amount as usize));
        self.state.select(Some(prev));
    }

    /// Where the cursor's column is drawn, counting from the left. A cursor on a
    /// column that is not drawn (none is selected yet) counts as the first.
    pub(crate) fn cursor_position(&self) -> usize {
        self.state
            .selected_column()
            .and_then(|c| self.layout.position(c))
            .unwrap_or(0)
    }

    /// Put the cursor on the column drawn at `position`, kept inside the table.
    pub(crate) fn select_position(&mut self, position: usize) {
        let display = self.layout.display();
        if let Some(&col) = display.get(position.min(display.len().saturating_sub(1))) {
            self.state.select_column(Some(col));
        }
    }

    pub fn select_next_column(&mut self) {
        let next = match self.state.selected_column() {
            Some(_) => self.cursor_position() + 1,
            None => 0,
        };
        self.select_position(next);
    }

    pub fn select_previous_column(&mut self) {
        self.select_position(self.cursor_position().saturating_sub(1));
    }

    pub fn select_first_column(&mut self) {
        self.select_position(0);
    }

    pub fn select_last_column(&mut self) {
        self.select_position(usize::MAX);
    }

    /// `Col 3/12`, counted over the columns that are drawn, and how many are hidden.
    pub fn column_counter(&self) -> String {
        let shown = self.layout.display().len();
        let at = match self.state.selected_column() {
            Some(_) => (self.cursor_position() + 1).min(shown),
            None => 0,
        };
        match self.layout.hidden_shown().len() {
            0 => format!("Col {at}/{shown}"),
            hidden => format!("Col {at}/{shown} · {hidden} hidden"),
        }
    }

    /// Hide a column. The last column that is drawn cannot be hidden.
    pub fn hide_column(&mut self, col: usize) {
        if col >= self.headers.len() || self.layout.hidden.contains(&col) {
            return;
        }
        if self.layout.display().len() <= 1 {
            self.status = Some(" ✗ The last column cannot be hidden ".to_string());
            return;
        }
        // The cursor goes to the column that takes this one's place.
        let position = self.layout.position(col);
        let on_it = self.state.selected_column() == Some(col);
        self.layout.pinned.retain(|c| *c != col);
        self.layout.hidden.insert(col);
        self.layout.rebuild(self.headers.len());
        if let (true, Some(position)) = (on_it, position) {
            self.select_position(position);
        }
        self.clear_selection();
        self.status = Some(format!(
            " ✓ Hid {} — {} hidden · i lists them, Space there shows one ",
            self.headers[col],
            self.layout.hidden_shown().len()
        ));
    }

    /// Show a hidden column again, where it was.
    pub fn show_column(&mut self, col: usize) {
        if self.layout.hidden.remove(&col) {
            self.layout.rebuild(self.headers.len());
            self.clear_selection();
        }
    }

    /// Hide a shown column, or show a hidden one (`Space` in the column list).
    pub fn toggle_hidden(&mut self, col: usize) {
        if self.layout.hidden.contains(&col) {
            self.show_column(col);
            if let Some(name) = self.headers.get(col) {
                self.status = Some(format!(" ✓ Showing {} again ", name));
            }
        } else {
            self.hide_column(col);
            // Said in the list: the way back is there.
            if self.layout.hidden.contains(&col) {
                self.status = Some(format!(
                    " ✓ Hid {} — {} hidden · Space shows it again, a shows all ",
                    self.headers[col],
                    self.layout.hidden_shown().len()
                ));
            }
        }
    }

    /// Pin a column to the left, where it stays while the others scroll, or unpin it.
    /// Pinning a hidden column shows it.
    pub fn toggle_pin(&mut self, col: usize) {
        if col >= self.headers.len() {
            return;
        }
        let name = self.headers[col].clone();
        if self.layout.pinned.contains(&col) {
            self.layout.pinned.retain(|c| *c != col);
            self.status = Some(format!(" ✓ Unpinned {} ", name));
        } else {
            self.layout.hidden.remove(&col);
            self.layout.pinned.push(col);
            self.status = Some(format!(
                " ✓ Pinned {} — it stays at the left; ! again unpins ",
                name
            ));
        }
        self.layout.rebuild(self.headers.len());
        self.clear_selection();
    }

    pub fn autofit_selected_column(&mut self) {
        if let Some(col_idx) = self.state.selected_column() {
            let fitted = self.compute_column_width(col_idx);
            // Pressing again on an already-fitted column restores the default,
            // so a very wide column is one keystroke away from being tidy again.
            self.column_widths[col_idx] = if self.column_widths[col_idx] == fitted {
                config::DEFAULT_COLUMN_WIDTH
            } else {
                fitted
            };
        }
    }

    /// Widens the selected column by one step, up to what the pane can display.
    pub fn grow_selected_column(&mut self) {
        if let Some(col_idx) = self.state.selected_column() {
            let width = self.column_widths[col_idx].saturating_add(config::COLUMN_WIDTH_STEP);
            self.column_widths[col_idx] = width.min(self.max_column_width());
        }
    }

    /// Narrows the selected column by one step, down to [`config::MIN_COLUMN_WIDTH`].
    pub fn shrink_selected_column(&mut self) {
        if let Some(col_idx) = self.state.selected_column() {
            let width = self.column_widths[col_idx].saturating_sub(config::COLUMN_WIDTH_STEP);
            self.column_widths[col_idx] = width.max(config::MIN_COLUMN_WIDTH);
        }
    }

    /// The text of one cell of the view: `Some(None)` for NULL, `None` when there is
    /// no such cell. Only that row is cast to text, so it is cheap on any table.
    pub fn cell_value(&self, row: usize, col: usize) -> Option<Option<String>> {
        if row >= self.view.height() {
            return None;
        }
        let series = self
            .view
            .get_columns()
            .get(col)?
            .as_materialized_series()
            .slice(row as i64, 1);
        let text = series.cast(&DataType::String).ok()?;
        Some(text.str().ok()?.get(0).map(str::to_string))
    }

    /// Opens the value viewer on the cell under the cursor.
    pub fn open_value_view(&mut self) {
        if let Some(col) = self.state.selected_column() {
            self.open_value_view_of(col);
        }
    }

    /// Opens the value viewer on a column of the cursor's row.
    pub fn open_value_view_of(&mut self, col: usize) {
        let Some(row) = self.state.selected() else {
            return;
        };
        let Some(value) = self.cell_value(row, col) else {
            return;
        };
        let title = format!("{} · row {}", self.headers[col], row + 1);
        self.value_view = Some(crate::value_view::ValueView::open(title, value.as_deref()));
        self.value_view_col = Some(col);
        self.value_view_path = Vec::new();
        self.value_view_from_card = self.mode == Mode::RowCard;
        self.mode = Mode::ValueView;
    }

    /// Opens the value viewer on the value of a key of the map column `map` in the
    /// cursor's row (a key's line of the row card).
    pub fn open_key_value(&mut self, map: usize, path: Vec<String>, value: Option<String>) {
        let row = self.state.selected().unwrap_or(0);
        let name = path.iter().fold(self.headers[map].clone(), |name, key| {
            crate::maps::key_name(&name, key)
        });
        let title = format!("{name} · row {}", row + 1);
        self.value_view = Some(crate::value_view::ValueView::open(title, value.as_deref()));
        self.value_view_col = Some(map);
        self.value_view_path = path;
        self.value_view_from_card = self.mode == Mode::RowCard;
        self.mode = Mode::ValueView;
    }

    /// Closes the value viewer and goes back to where it was opened from.
    pub fn close_value_view(&mut self) {
        self.value_view = None;
        self.mode = if self.value_view_from_card && self.row_card.is_some() {
            Mode::RowCard
        } else {
            Mode::Normal
        };
        self.value_view_from_card = false;
    }

    /// Whether a column of the view holds maps (JSON objects as text).
    pub fn is_map_column(&self, col: usize) -> bool {
        self.nested(col) == crate::maps::Nested::Map
    }

    /// Whether the column `col` holds maps or lists, decided once over the loaded table
    /// (a column of the grouped table that is not in it: over the view) and kept, so a
    /// sort, a filter or an empty view never changes the answer.
    pub fn nested(&self, col: usize) -> crate::maps::Nested {
        let Some(name) = self.headers.get(col) else {
            return crate::maps::Nested::Plain;
        };
        if let Some(known) = self.nested.borrow().get(name) {
            return *known;
        }
        let column = match self.df.column(name) {
            Ok(column) => column,
            Err(_) => match self.view.get_columns().get(col) {
                Some(column) => column,
                None => return crate::maps::Nested::Plain,
            },
        };
        let found = crate::maps::nested_of(column);
        self.nested.borrow_mut().insert(name.clone(), found);
        found
    }

    /// The rows of the cut result this table is (or was made from, for a rows tab).
    pub fn cut_rows(&self) -> usize {
        self.partial_of.unwrap_or(self.df.height())
    }

    /// Opens the key list of a map column: every key found in the rows of the view,
    /// counted from what the reader made of the map (read first when it was not yet).
    pub fn open_map_keys(&mut self, col: usize) {
        self.open_key_list(col, None);
    }

    /// `f`, `s` or `b` on a closed map: the key list, to pick the key the command runs
    /// on.
    pub fn open_key_picker(&mut self, col: usize, pick: crate::maps::Pick) {
        self.open_key_list(col, Some(pick));
    }

    fn open_key_list(&mut self, col: usize, pick: Option<crate::maps::Pick>) {
        let then = match pick {
            Some(pick) => crate::maps::Then::Pick(pick),
            None => crate::maps::Then::Keys,
        };
        if self.map_read(col, then).is_none() {
            return;
        }
        let Some(summary) = self.map_summary(col) else {
            return;
        };
        let name = self.headers[col].clone();
        self.map_keys = Some(match pick {
            Some(pick) => crate::maps::KeyList::picking(col, name, summary, pick),
            None => crate::maps::KeyList::new(col, name, summary),
        });
        self.mode = Mode::MapKeys;
    }

    /// Every key of the map column `col` found in the rows of the view, with its rows,
    /// values and type, from what the reader made of the map. `None` until it is read.
    pub fn map_summary(&self, col: usize) -> Option<crate::maps::Summary> {
        let read = self.maps.reads.get(self.headers.get(col)?)?;
        let all_rows = self.filter.filters.is_empty() && self.view.height() == self.df.height();
        let summary = if all_rows {
            read.summary(None)
        } else {
            self.view_row_ids().and_then(|ids| read.summary(Some(&ids)))
        };
        // A map keyed by data keeps no values: its keys are counted from the text.
        summary.or_else(|| {
            let column = self.view.get_columns().get(col)?;
            let text = column.as_materialized_series().str().ok()?.clone();
            Some(crate::maps::summarize(text.into_iter()))
        })
    }

    /// Makes a column of its own out of a key of a map column and returns it: see
    /// [`App::add_key_columns`].
    pub fn add_key_column(&mut self, map_col: usize, key: &str) -> Option<usize> {
        self.add_key_columns(map_col, &[key.to_string()])
            .first()
            .copied()
    }

    /// Adds columns to the table, drawn one after the other right after the column
    /// `after`, and returns their indexes. The only place a column is added: the loaded
    /// table, the view, the names, the widths and the layout change together, and since
    /// the new columns are the last ones in the data, no index that is kept elsewhere
    /// moves.
    pub fn add_columns(&mut self, columns: Vec<Column>, after: usize) -> Vec<usize> {
        let mut added = Vec::new();
        let mut placed = after;
        for column in columns {
            let name = column.name().to_string();
            let index = self.headers.len();
            if self.df.with_column(column).is_err() {
                continue;
            }
            self.headers.push(name);
            self.column_widths.push(config::DEFAULT_COLUMN_WIDTH);
            self.layout.place_after(index, placed);
            placed = index;
            added.push(index);
        }
        if added.is_empty() {
            return added;
        }
        self.layout.rebuild(self.headers.len());
        self.update_filter();
        for &index in &added {
            self.column_widths[index] = self
                .compute_column_width(index)
                .min(config::FIT_ALL_MAX_WIDTH);
        }
        added
    }

    /// Opens the row card with the keys in it, or closes it.
    pub fn toggle_row_card(&mut self) {
        if self.row_card.take().is_some() {
            self.mode = Mode::Normal;
        } else if self.state.selected().is_some() && !self.headers.is_empty() {
            self.row_card = Some(crate::row_card::RowCard::default());
            self.mode = Mode::RowCard;
        }
    }

    /// Give the keys back to the table. A card drawn over the table closes; one beside
    /// it stays and follows the cursor.
    pub fn leave_row_card(&mut self) {
        if self.row_card.as_ref().is_some_and(|card| card.popup) {
            self.row_card = None;
        }
        self.mode = Mode::Normal;
    }

    /// The value of every column in the cursor's row, for the row card.
    pub fn row_values(&self) -> Vec<Option<String>> {
        let row = self.state.selected().unwrap_or(0);
        (0..self.headers.len())
            .map(|col| self.cell_value(row, col).flatten())
            .collect()
    }

    /// The map columns of the cursor's row the row card shows key by key, each with
    /// the order of its keys in the table (the order of its reader, the most common
    /// first; empty while a large map is still being read: then as written).
    pub fn card_maps(&mut self, values: &[Option<String>]) -> HashMap<usize, Vec<String>> {
        let mut maps = HashMap::new();
        if self.groupby.active {
            return maps;
        }
        for (col, value) in values.iter().enumerate() {
            let starts = value
                .as_deref()
                .is_some_and(|v| v.trim_start().starts_with('{'));
            if !starts || self.layout.folded.contains(&col) || !self.is_map_column(col) {
                continue;
            }
            let order = self
                .map_read(col, crate::maps::Then::List)
                .map(|read| read.keys.iter().map(|(k, _)| k.clone()).collect())
                .unwrap_or_default();
            maps.insert(col, order);
        }
        maps
    }

    /// Puts `text` on the clipboard and says so: ` ✓ Copied <what> `.
    pub fn copy_text(&mut self, text: &str, what: &str) {
        self.status = Some(match crate::clipboard::copy(text) {
            Ok(()) => format!(" ✓ Copied {} ", what),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// Copies the selected cell to the clipboard and reports the result in `status`.
    pub fn copy_cell(&mut self) {
        let (Some(row), Some(col)) = (self.state.selected(), self.state.selected_column()) else {
            return;
        };
        let Some(text) = crate::clipboard::cell_text(&self.view, row, col) else {
            return;
        };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(" ✓ Copied cell — {} ", self.headers[col]),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// Copies the selected row, tab-separated, and reports the result in `status`.
    pub fn copy_row(&mut self) {
        let Some(row) = self.state.selected() else {
            return;
        };
        // The columns that are drawn, in their order: a hidden column stays behind.
        let columns = self.layout.display().to_vec();
        let Some(text) = crate::clipboard::row_text(&self.view, row, columns.iter().copied())
        else {
            return;
        };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(" ✓ Copied row — {} columns ", columns.len()),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// The selected block as `(first row, last row, first column, last column)`, all
    /// inclusive: the rectangle between the anchor and the cursor, kept inside the view.
    /// The columns are positions on screen, counted from the left over the columns that
    /// are drawn; [`App::selection_columns`] gives the columns themselves.
    pub fn selection(&self) -> Option<(usize, usize, usize, usize)> {
        let (anchor_row, anchor_col) = self.selection_anchor?;
        let (row, col) = (self.state.selected()?, self.state.selected_column()?);
        let max_row = self.view.height().checked_sub(1)?;
        let (anchor_row, row) = (anchor_row.min(max_row), row.min(max_row));
        let anchor_pos = self.layout.position(anchor_col)?;
        let pos = self.layout.position(col)?;
        Some((
            anchor_row.min(row),
            anchor_row.max(row),
            anchor_pos.min(pos),
            anchor_pos.max(pos),
        ))
    }

    /// The columns of the selected block, in the order they are drawn.
    pub fn selection_columns(&self) -> Vec<usize> {
        match self.selection() {
            Some((_, _, p0, p1)) => self.layout.display()[p0..=p1].to_vec(),
            None => Vec::new(),
        }
    }

    /// Starts a selection at the cursor, or ends the one in progress.
    pub fn toggle_selection(&mut self) {
        self.selection_anchor = match self.selection_anchor {
            Some(_) => None,
            None => self.state.selected().zip(self.state.selected_column()),
        };
    }

    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.end_drag();
    }

    /// The button came up, or something else took over: the selection stays.
    pub fn end_drag(&mut self) {
        self.drag_anchor = None;
        self.drag_pointer = None;
    }

    /// Called on every idle tick of the event loop. While the button is held with the
    /// pointer past an edge of the rows or the columns, the selection keeps growing
    /// that way without the pointer having to move: rows on every tick, columns on
    /// every fourth, which is about as fast as the eye follows them. Returns whether
    /// anything changed.
    pub fn drag_tick(&mut self) -> bool {
        let Some((x, y)) = self.drag_pointer else {
            return false;
        };
        let layout = &self.table_layout;
        let (Some(&(first_x, ..)), Some(&(_, last_end, _))) =
            (layout.columns.first(), layout.columns.last())
        else {
            return false;
        };
        let first_row_y = layout.area.y + 3;
        let outside_rows = y < first_row_y || y >= first_row_y + layout.rows as u16;
        let outside_cols = x < first_x || x > last_end;
        if !outside_rows && !outside_cols {
            return false;
        }
        self.drag_ticks = self.drag_ticks.wrapping_add(1);
        let x = if outside_cols && self.drag_ticks % 4 != 0 {
            x.clamp(first_x, last_end)
        } else {
            x
        };
        let pointer = self.drag_pointer;
        let changed = self.drag_to(x, y);
        self.drag_pointer = pointer;
        changed
    }

    /// Says what is selected and how to copy it, unless there is a message already. The
    /// keys are left out when the line would not fit the pane.
    pub fn show_selection_status(&mut self) {
        if self.status.is_some() || self.mode != Mode::Normal {
            return;
        }
        if let Some((r0, r1, c0, c1)) = self.selection() {
            let stats = self.selection_stats().map_or(String::new(), |s| s.label());
            let what = format!(
                " {} rows × {} columns selected{}",
                r1 - r0 + 1,
                c1 - c0 + 1,
                stats
            );
            let room = self.viewport.width as usize + 2;
            let line = [" · y copy · Y whole rows · Esc clear ", " · y copy ", " "]
                .iter()
                .map(|keys| format!("{what}{keys}"))
                .find(|line| self.viewport.width == 0 || line.chars().count() <= room)
                .unwrap_or_else(|| format!("{what} "));
            self.status = Some(line);
        }
    }

    /// What the selected block holds, as the kind of its columns asks: a block of
    /// measures is counted, summed and spread (median, min, max); any other block is
    /// counted, with its different values. The count is of the cells that are not empty.
    pub fn selection_stats(&mut self) -> Option<SelectionStats> {
        let (r0, r1, _, _) = self.selection()?;
        let len = r1 - r0 + 1;
        let columns = self.selection_columns();
        let measures = columns
            .iter()
            .all(|&col| self.column_kind(col) == crate::kind::Kind::Measure);
        let mut stats = SelectionStats {
            filled: 0,
            numbers: measures.then(Vec::new),
            integers: true,
            distinct: 0,
        };
        let mut seen: HashSet<String> = HashSet::new();
        for col in columns {
            let s = self
                .view
                .get_columns()
                .get(col)?
                .as_materialized_series()
                .slice(r0 as i64, len);
            stats.filled += s.len() - s.null_count();
            let Some(numbers) = stats.numbers.as_mut() else {
                if let Ok(text) = s.cast(&DataType::String) {
                    if let Ok(text) = text.str() {
                        seen.extend(text.into_iter().flatten().map(str::to_string));
                    }
                }
                continue;
            };
            stats.integers &= s.dtype().is_integer();
            let Ok(floats) = s.cast(&DataType::Float64) else {
                continue;
            };
            if let Ok(ca) = floats.f64() {
                numbers.extend(ca.into_iter().flatten().filter(|v| !v.is_nan()));
            }
        }
        if let Some(numbers) = stats.numbers.as_mut() {
            numbers.sort_by(f64::total_cmp);
        }
        stats.distinct = seen.len();
        Some(stats)
    }

    /// Copies the selected block with the column names on top, or with `whole_rows`
    /// every column of the selected rows, and reports the result in `status`.
    pub fn copy_selection(&mut self, whole_rows: bool) {
        let Some((r0, r1, _, _)) = self.selection() else {
            return;
        };
        // Whole rows are the columns that are drawn: a hidden column stays behind.
        let columns = if whole_rows {
            self.layout.display().to_vec()
        } else {
            self.selection_columns()
        };
        let (rows, cols) = (r1 - r0 + 1, columns.len());
        // One value is copied bare: a column name on top of it is only in the way.
        if rows == 1 && cols == 1 {
            return self.copy_cell();
        }
        if rows.saturating_mul(cols) > crate::config::MAX_COPY_CELLS {
            self.status = Some(format!(
                " ✗ Too much to copy ({} rows × {} columns) — press w to save a file ",
                rows, cols
            ));
            return;
        }
        let Some(text) = crate::clipboard::block_text(&self.view, r0..=r1, columns) else {
            return;
        };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(
                " ✓ Copied {} rows × {} columns with column names ",
                rows, cols
            ),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// Copies the different values of the selected block, or of the cursor's column in
    /// every row of the view, as a list for SQL's `IN`, and reports it in `status`.
    pub fn copy_sql_list(&mut self) {
        let (rows, columns) = match self.selection() {
            Some((r0, r1, _, _)) => (r0..=r1, self.selection_columns()),
            None => {
                let (Some(col), Some(last)) = (
                    self.state.selected_column(),
                    self.view.height().checked_sub(1),
                ) else {
                    return;
                };
                (0..=last, vec![col])
            }
        };
        let cells = (rows.end() - rows.start() + 1).saturating_mul(columns.len());
        if cells > crate::config::MAX_COPY_CELLS {
            self.status = Some(format!(
                " ✗ Too much to copy ({} cells) — filter the rows first ",
                group_digits(&cells.to_string())
            ));
            return;
        }
        let Some((text, count, empty)) = crate::clipboard::sql_list(&self.view, rows, &columns)
        else {
            return;
        };
        if count == 0 {
            self.status = Some(" ✗ Nothing to copy: every cell is empty ".to_string());
            return;
        }
        let of = match columns.as_slice() {
            [col] => format!(" of {}", self.headers[*col]),
            _ => String::new(),
        };
        let values = if count == 1 { "value" } else { "values" };
        let left_out = match empty {
            0 => String::new(),
            n => format!(", {} empty left out", group_digits(&n.to_string())),
        };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(
                " ✓ Copied {} {values}{of} as a SQL list{left_out} ",
                group_digits(&count.to_string())
            ),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// Copies the selected block, or with no selection the whole view (the columns that
    /// are shown), as a Markdown table for a note or a message, and reports it in `status`.
    pub fn copy_markdown(&mut self) {
        let (rows, columns) = match self.selection() {
            Some((r0, r1, _, _)) => (r0..=r1, self.selection_columns()),
            None => match self.view.height().checked_sub(1) {
                Some(last) => (0..=last, self.layout.display().to_vec()),
                None => return,
            },
        };
        let n_rows = rows.end() - rows.start() + 1;
        if n_rows > crate::config::MAX_MARKDOWN_ROWS {
            self.status = Some(format!(
                " ✗ {} rows is too long for a note: select the rows to copy (v) or filter first ",
                group_digits(&n_rows.to_string())
            ));
            return;
        }
        let Some(text) = crate::clipboard::markdown_table(&self.view, rows, &columns) else {
            return;
        };
        let plural = |n: usize, one: &str| {
            format!(
                "{} {one}{}",
                group_digits(&n.to_string()),
                if n == 1 { "" } else { "s" }
            )
        };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(
                " ✓ Copied {} × {} as a Markdown table ",
                plural(n_rows, "row"),
                plural(columns.len(), "column")
            ),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// Keeps the rows whose value in the cursor's column is the one under the cursor
    /// (`*`, as Vim's `*` finds the word under the cursor). With a selection, the rows
    /// holding any of the values of the selected rows in that column. The cursor stays
    /// on the row it was on, which is always one of the rows kept.
    pub fn filter_by_cell(&mut self) {
        let (Some(row), Some(col)) = (self.state.selected(), self.state.selected_column()) else {
            return;
        };
        let Some((cells, values)) = self.picked_values(row, col) else {
            return;
        };
        let query = match values.as_slice() {
            [None] => "= (null)".to_string(),
            // `= v` reads best; a value the filter text would read otherwise goes in a list.
            [Some(v)] if !v.is_empty() && v.trim() == v && v != "(null)" => format!("= {v}"),
            _ => {
                let list: Vec<Option<&str>> = values.iter().map(|v| v.as_deref()).collect();
                value_list_query(&list, false)
            }
        };
        // Where the cursor's row lands: the rows before it that are kept.
        let landing = cells[..row].iter().filter(|v| values.contains(v)).count();
        let name = self.headers[col].clone();
        match self.add_filter(&name, &query) {
            Ok(()) => {
                self.clear_selection();
                self.state.select(Some(landing));
            }
            Err(e) => self.status = Some(format!(" ✗ {} ", e)),
        }
    }

    /// The text of every cell of column `col` in the view, and the different values of
    /// the selected rows there (of the cursor's row without a selection), in order.
    fn picked_values(&self, row: usize, col: usize) -> Option<(Cells, Cells)> {
        let rows = match self.selection() {
            Some((r0, r1, _, _)) => r0..=r1,
            None => row..=row,
        };
        let series = self
            .view
            .get_columns()
            .get(col)?
            .as_materialized_series()
            .cast(&DataType::String)
            .ok()?;
        let cells: Vec<Option<String>> = series
            .str()
            .ok()?
            .into_iter()
            .map(|v| v.map(str::to_string))
            .collect();
        let mut values: Vec<Option<String>> = Vec::new();
        for v in cells.get(rows)? {
            if !values.contains(v) {
                values.push(v.clone());
            }
        }
        Some((cells, values))
    }

    /// Drops the rows whose value in the cursor's column is the one under the cursor
    /// (`x`, the twin of `*`). With a selection, the rows holding any of the values of
    /// the selected rows in that column. Pressed again on the same column, the filter it
    /// made takes the new value too, so the column keeps one filter: `not in [a, b, c]`.
    /// The cursor stays on its line, on the row that takes its row's place.
    pub fn drop_by_cell(&mut self) {
        let (Some(row), Some(col)) = (self.state.selected(), self.state.selected_column()) else {
            return;
        };
        let Some((cells, values)) = self.picked_values(row, col) else {
            return;
        };
        let first = self.selection().map_or(row, |(r0, _, _, _)| r0);
        let name = self.headers[col].clone();
        let column = self
            .df
            .column(&name)
            .or_else(|_| self.view.column(&name))
            .ok();
        let has_empty = column.is_some_and(|c| c.null_count() > 0);
        let numeric = column.is_some_and(|c| {
            c.dtype().is_primitive_numeric() || matches!(c.dtype(), DataType::Decimal(_, _))
        });
        // The filter `x` made just before on this column, to add to.
        let last = self
            .filter
            .filters
            .last()
            .filter(|(c, _)| *c == name)
            .cloned()
            .and_then(|f| Some((dropped_values(&f.1, has_empty)?, f)));
        let mut dropped = last.as_ref().map(|(v, _)| v.clone()).unwrap_or_default();
        for v in &values {
            if !dropped.contains(v) {
                dropped.push(v.clone());
            }
        }
        let query = drop_query(&dropped, has_empty, numeric);
        // The rows before the first one dropped that stay: the row after the dropped
        // ones lands where the cursor was.
        let landing = cells[..first.min(cells.len())]
            .iter()
            .filter(|v| !values.contains(v))
            .count();
        let line = row.saturating_sub(self.viewport.row);
        let result = match &last {
            Some((_, old)) => self.replace_filter(old, &name, Some(&query)),
            None => self.add_filter(&name, &query),
        };
        match result {
            Ok(()) => {
                self.clear_selection();
                let landing = landing.min(self.view.height().saturating_sub(1));
                self.state.select(Some(landing));
                self.viewport.row = landing.saturating_sub(line);
            }
            Err(e) => self.status = Some(format!(" ✗ {} ", e)),
        }
    }

    /// The shape of the view now: what a step back puts back.
    pub fn shape(&self) -> Shape {
        let sorted = |aggs: &HashMap<usize, AggFunc>| {
            let mut aggs: Vec<(usize, AggFunc)> =
                aggs.iter().map(|(c, f)| (*c, f.clone())).collect();
            aggs.sort_by_key(|(c, _)| *c);
            aggs
        };
        let marks = Grouping {
            keys: self.groupby.keys.clone(),
            aggs: sorted(&self.groupby.aggs),
        };
        Shape {
            filters: self.filter.filters.clone(),
            sorts: self.sort.sorts.clone(),
            layout: self.layout.clone(),
            group: self
                .groupby
                .active
                .then(|| (marks.clone(), self.groupby.saved_layout.clone())),
            marks,
            added: self
                .df
                .get_column_names()
                .iter()
                .map(|n| n.to_string())
                .filter(|n| self.key_columns.contains_key(n) || self.maps.rest.contains_key(n))
                .collect(),
            folders: self.maps.folders.clone(),
            headers: self.headers.clone(),
        }
    }

    /// The view, the cursor and the status line now: what a ctl request that fails puts
    /// back ([`App::put_back`]), so an error changes nothing on screen.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            shape: self.shape(),
            row: self.state.selected(),
            column: self.state.selected_column(),
            viewport: (self.viewport.row, self.viewport.col),
            status: self.status.clone(),
        }
    }

    /// Puts back what [`App::snapshot`] took: a key column a failed request made goes
    /// away, a column it showed is folded again, and nothing is left to undo.
    pub fn put_back(&mut self, s: Snapshot) {
        if !self.shape().same_view(&s.shape) {
            self.restore(&s.shape);
        }
        self.state.select(s.row);
        self.state.select_column(s.column);
        (self.viewport.row, self.viewport.col) = s.viewport;
        self.status = s.status;
    }

    /// Records a change to the view as a step that `U` takes back, and says whether
    /// there was one. Every way the view changes (a key, a click, a paste, a ctl
    /// request) passes here afterwards, so no handler has to remember to; a key that
    /// changed nothing records nothing.
    pub fn checkpoint(&mut self) -> bool {
        // The pick's step waits for the filter prompt, or for the compare prompt of `D`.
        if self.mode != Mode::Filter && !self.ask_compare {
            self.history.pick = None;
        }
        let now = self.shape();
        if now.same_view(&self.history.seen) {
            // Marks made with `b` and `a` are not a step, but a step back keeps them.
            self.history.seen = now;
            return false;
        }
        // Anything else that changes the view (a ctl request while the prompt is open)
        // is a step of its own: the pick's step is no longer the last.
        self.history.pick = None;
        let label = describe(&self.history.seen, &now);
        let before = std::mem::replace(&mut self.history.seen, now);
        self.history.undo.push_back(Step {
            shape: before,
            label,
        });
        if self.history.undo.len() > HISTORY_STEPS {
            self.history.undo.pop_front();
        }
        self.history.redo.clear();
        true
    }

    /// The key column a pick made for the filter prompt (`f` on a closed map, `map`
    /// the map's column), or for the compare prompt (`D`), is recorded as a step that
    /// the filter will join.
    pub fn pick_step(&mut self, map: usize) {
        if self.checkpoint() {
            self.history.pick = Some(map);
        }
    }

    /// The filter typed after a pick is committed: it joins the pick's step, so one `U`
    /// takes back both. Nothing when another step came in between.
    pub fn join_pick(&mut self) {
        if self.history.pick.take().is_none() {
            return;
        }
        let now = self.shape();
        if now.same_view(&self.history.seen) {
            return;
        }
        if let Some(step) = self.history.undo.back_mut() {
            step.label = describe(&step.shape, &now);
        }
        self.history.seen = now;
        self.history.redo.clear();
    }

    /// `Esc` at the filter prompt after a pick: the key column the pick made goes
    /// away (a column there before stays as it was), the cursor back on the map, and
    /// nothing is left to undo. Nothing when another step came in between.
    pub fn drop_pick(&mut self) {
        let Some(map) = self.history.pick.take() else {
            return;
        };
        if !self.shape().same_view(&self.history.seen) {
            return;
        }
        let Some(step) = self.history.undo.pop_back() else {
            return;
        };
        self.restore(&step.shape);
        self.history.seen = self.shape();
        self.state.select_column(Some(map));
    }

    /// Whether no change has been recorded yet.
    #[cfg(test)]
    pub fn history_is_empty(&self) -> bool {
        self.history.undo.is_empty() && self.history.redo.is_empty()
    }

    /// `U`: puts the view back as it was before the last change.
    pub fn undo(&mut self) {
        self.checkpoint();
        let Some(step) = self.history.undo.pop_back() else {
            self.status = Some(" ✗ Nothing to undo ".to_string());
            return;
        };
        let now = self.shape();
        self.restore(&step.shape);
        self.history.seen = self.shape();
        self.status = Some(format!(" ✓ undid: {} ", step.label));
        self.history.redo.push(Step {
            shape: now,
            label: step.label,
        });
    }

    /// `Ctrl-r`: makes again the change `U` took back.
    pub fn redo(&mut self) {
        self.checkpoint();
        let Some(step) = self.history.redo.pop() else {
            self.status = Some(" ✗ Nothing to redo ".to_string());
            return;
        };
        let now = self.shape();
        self.restore(&step.shape);
        self.history.seen = self.shape();
        self.status = Some(format!(" ✓ redid: {} ", step.label));
        self.history.undo.push_back(Step {
            shape: now,
            label: step.label,
        });
    }

    /// The rows of the view as rows of the table as loaded, built the way
    /// [`App::update_filter`] builds the view. `None` while grouped: a row is a group.
    pub(crate) fn view_row_ids(&self) -> Option<Vec<IdxSize>> {
        if self.groupby.active {
            return None;
        }
        const ROW: &str = "\u{0}row";
        let mut mask = lit(true);
        for (col_name, query) in &self.filter.filters {
            mask = mask.and(build_committed_filter_expr(col_name, query));
        }
        let rows = self
            .df
            .clone()
            .with_row_index(ROW.into(), None)
            .ok()?
            .lazy()
            .filter(mask)
            .collect()
            .ok()?;
        let rows = apply_sorts(rows, &self.sort.sorts, &self.headers).ok()?;
        let ids: Vec<IdxSize> = rows
            .column(ROW)
            .ok()?
            .idx()
            .ok()?
            .into_no_null_iter()
            .collect();
        (ids.len() == self.view.height()).then_some(ids)
    }

    /// Where the cursor is, in a form that outlives the view being built again.
    fn anchor(&self) -> Anchor {
        let row = self.state.selected().unwrap_or(0);
        let column = self.state.selected_column();
        Anchor {
            row,
            line: row.saturating_sub(self.viewport.row),
            column: column.and_then(|c| self.headers.get(c).cloned()),
            position: self.cursor_position(),
            ids: self.view_row_ids(),
            values: self
                .headers
                .iter()
                .cloned()
                .zip(self.row_values())
                .collect(),
        }
    }

    /// The first row of the view whose values in `names` are those of `values`.
    fn find_row(&self, names: &[String], values: &[(String, Option<String>)]) -> Option<usize> {
        if names.is_empty() {
            return None;
        }
        let mut columns = Vec::new();
        for name in names {
            let wanted = values.iter().find(|(n, _)| n == name)?.1.clone();
            let text = self
                .view
                .column(name)
                .ok()?
                .as_materialized_series()
                .cast(&DataType::String)
                .ok()?;
            columns.push((text, wanted));
        }
        (0..self.view.height()).find(|&row| {
            columns.iter().all(|(text, wanted)| {
                text.str().ok().and_then(|ca| ca.get(row)) == wanted.as_deref()
            })
        })
    }

    /// The names of the keys of the grouping on screen.
    fn group_key_names(&self) -> Vec<String> {
        if !self.groupby.active {
            return Vec::new();
        }
        self.groupby
            .keys
            .iter()
            .filter_map(|&k| self.groupby.saved_headers.get(k).cloned())
            .collect()
    }

    /// Puts the view in the shape `s`, and the cursor back on its row when that row is
    /// still there (else on the row that took its place), on the same line of the screen.
    fn restore(&mut self, s: &Shape) {
        let anchor = self.anchor();
        let mut keys = self.group_key_names();
        let target = s.group.as_ref().map(|(g, _)| g);
        let current = self.shape();
        if current.group.as_ref().map(|(g, _)| g) != target {
            self.clear_groupby();
        }
        if !self.groupby.active {
            self.restore_added(&s.added);
        }
        self.maps.folders = s.folders.clone();
        if let (Some((g, raw_layout)), false) = (&s.group, self.groupby.active) {
            self.layout = raw_layout.clone();
            self.layout.rebuild(self.headers.len());
            self.groupby.keys = g.keys.clone();
            self.groupby.aggs = g.aggs.iter().cloned().collect();
            self.apply_groupby();
        }
        self.filter.filters = s.filters.clone();
        self.sort.sorts = s.sorts.clone();
        self.sort.error = None;
        self.layout = s.layout.clone();
        self.layout.rebuild(self.headers.len());
        if let Some((_, raw_layout)) = &s.group {
            self.groupby.saved_layout = raw_layout.clone();
        }
        self.groupby.keys = s.marks.keys.clone();
        self.groupby.aggs = s.marks.aggs.iter().cloned().collect();
        self.update_filter();
        if keys.is_empty() {
            keys = self.group_key_names();
        }

        // The cursor: its row, else the row that took its place, on the same line.
        let height = self.view.height();
        let found = match (&anchor.ids, self.view_row_ids()) {
            (Some(old), Some(new)) => old.get(anchor.row).and_then(|id| {
                new.iter().position(|x| x == id).or_else(|| {
                    let kept: HashSet<&IdxSize> = new.iter().collect();
                    Some(
                        old[..anchor.row]
                            .iter()
                            .filter(|x| kept.contains(x))
                            .count(),
                    )
                })
            }),
            // Into or out of a grouping: the row of the cursor's group.
            _ => self.find_row(&keys, &anchor.values),
        };
        let row = found.unwrap_or(anchor.row).min(height.saturating_sub(1));
        self.state.select(Some(row));
        self.viewport.row = row.saturating_sub(anchor.line);
        let column = anchor
            .column
            .and_then(|name| self.headers.iter().position(|h| *h == name))
            .filter(|&c| self.layout.position(c).is_some());
        match column {
            Some(c) => self.state.select_column(Some(c)),
            None => self.select_position(anchor.position),
        }
        self.clear_selection();
    }

    /// Takes away the columns made from map keys that `added` does not name, and makes
    /// again the ones it names that are not there. Only while the table is not grouped.
    fn restore_added(&mut self, added: &[String]) {
        let present: Vec<String> = self.shape().added;
        for name in present.iter().rev().filter(|n| !added.contains(n)) {
            // Columns made from keys are the last ones, so no other index moves.
            if self.headers.last() == Some(name) && self.df.drop_in_place(name).is_ok() {
                self.headers.pop();
                self.column_widths.pop();
                self.layout.rebuild(self.headers.len());
            }
        }
        // Made again from what was read, in the order they were made, so each comes
        // back at the index it had.
        let missing: Vec<String> = added
            .iter()
            .filter(|n| !present.contains(n))
            .cloned()
            .collect();
        let columns: Vec<Column> = missing
            .iter()
            .filter_map(|name| self.made_column(name))
            .collect();
        self.add_columns(columns, 0);
    }

    /// `m` in the value list: sum the next number column for each value (then none),
    /// over the same rows as the counts. The ticks and the cursor stay.
    pub fn cycle_unique_measure(&mut self) {
        let col = self.unique_values.col;
        let numbers: Vec<usize> = self
            .layout
            .display()
            .iter()
            .copied()
            .filter(|&c| c != col)
            .filter(|&c| {
                self.view.get_columns().get(c).is_some_and(|s| {
                    s.dtype().is_primitive_numeric() || matches!(s.dtype(), DataType::Decimal(_, _))
                })
            })
            .collect();
        if numbers.is_empty() {
            self.status = Some(" ✗ No number column to sum ".to_string());
            return;
        }
        // An id is a number nobody sums: those come last.
        let is_id = |c: &usize| {
            let name = self.headers[*c].to_lowercase();
            name == "id" || name.ends_with("_id") || name.ends_with(" id")
        };
        let (ids, mut numbers): (Vec<usize>, Vec<usize>) = numbers.into_iter().partition(is_id);
        numbers.extend(ids);
        let next = match self.unique_values.measure {
            None => Some(numbers[0]),
            Some(m) => numbers
                .iter()
                .position(|&c| c == m)
                .and_then(|i| numbers.get(i + 1))
                .copied(),
        };
        self.unique_values.measure = next;
        let (Some(name), Some(measure)) = (
            self.headers.get(col).cloned(),
            next.and_then(|m| self.headers.get(m).cloned()),
        ) else {
            self.unique_values.sums = None;
            return;
        };
        // Over the rows the counts are over: without the filter the list replaces.
        let removed = self.unique_values.replaces.clone().and_then(|old| {
            let at = self.filter.filters.iter().position(|f| *f == old)?;
            Some((at, self.filter.filters.remove(at)))
        });
        let row = self.viewport.row;
        if removed.is_some() {
            self.update_filter();
        }
        self.unique_values.sums = Some(value_sums(&self.view, &name, &measure));
        if let Some((at, filter)) = removed {
            self.filter.filters.insert(at, filter);
            self.update_filter();
            self.viewport.row = row;
        }
    }

    /// The ticked values of the value list, or the one under its cursor when none is
    /// ticked, as a list for SQL's `IN`, in the order of the list. An empty cell is
    /// left out. Returns the text and how many values it lists.
    pub fn unique_values_sql(&self) -> Option<(String, usize)> {
        let uv = &self.unique_values;
        let picked: Vec<&str> = if uv.checked.is_empty() {
            let at = uv.state.selected()?;
            vec![uv.filtered.get(at)?.0.as_str()]
        } else {
            uv.values
                .iter()
                .map(|(v, _)| v.as_str())
                .filter(|v| uv.checked.contains(*v))
                .collect()
        };
        let name = self.headers.get(uv.col)?;
        let kind = crate::sql::Kind::of(self.view.column(name).ok()?.dtype());
        let values: Vec<String> = picked
            .into_iter()
            .filter(|v| *v != "(null)")
            .map(|v| kind.literal(v))
            .collect();
        (!values.is_empty()).then(|| (format!("({})", values.join(", ")), values.len()))
    }

    /// `C` in the value list: copies [`App::unique_values_sql`].
    pub fn copy_unique_values_as_sql(&mut self) {
        let Some((text, count)) = self.unique_values_sql() else {
            self.status = Some(" ✗ Nothing to copy: an empty cell has no SQL value ".into());
            return;
        };
        let name = self.headers[self.unique_values.col].clone();
        let values = if count == 1 { "value" } else { "values" };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(" ✓ Copied {count} {values} of {name} as a SQL list "),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// `y` in the value list: the value under the cursor, as the table writes it (an
    /// empty cell is empty text, as `y` on the table copies it).
    pub fn copy_unique_value(&mut self) {
        let uv = &self.unique_values;
        let Some((value, _)) = uv.state.selected().and_then(|i| uv.filtered.get(i)) else {
            return;
        };
        let text = if value == "(null)" {
            ""
        } else {
            value.as_str()
        };
        let shown = match text {
            "" => "an empty cell".to_string(),
            t if t.chars().count() > 40 => format!("{}…", t.chars().take(39).collect::<String>()),
            t => t.to_string(),
        };
        let name = &self.headers[uv.col];
        self.status = Some(match crate::clipboard::copy(text) {
            Ok(()) => format!(" ✓ Copied {shown} — {name} "),
            Err(e) => format!(" ✗ Clipboard copy failed: {e} "),
        });
    }

    /// The value list as a Markdown table: each value, its rows and its share of them,
    /// and with a measure on (`m`) its sum and that sum's share. The ticked values, else
    /// the ones a narrowing leaves, else the whole list. Returns the text and how many
    /// values it holds.
    pub fn unique_values_markdown(&self) -> Option<(String, usize)> {
        let uv = &self.unique_values;
        let picked: Vec<&(String, usize)> = if !uv.checked.is_empty() {
            uv.values
                .iter()
                .filter(|(v, _)| uv.checked.contains(v))
                .collect()
        } else {
            uv.filtered.iter().collect()
        };
        if picked.is_empty() {
            return None;
        }
        let clean = |s: &str| s.replace(['\n', '\r', '\t'], " ").replace('|', "\\|");
        let share = |part: f64, whole: f64| {
            let pct = if whole == 0.0 {
                0.0
            } else {
                100.0 * part / whole
            };
            if pct > 0.0 && pct < 0.1 {
                "<0.1%".to_string()
            } else {
                format!("{pct:.1}%")
            }
        };
        let column = self.view.get_columns().get(uv.col);
        let numeric = column.is_some_and(|c| {
            c.dtype().is_primitive_numeric() || matches!(c.dtype(), DataType::Decimal(_, _))
        });
        let measure = uv
            .measure
            .and_then(|m| Some((self.headers.get(m)?, self.view.get_columns().get(m)?)));
        let sums = uv.sums.as_ref().zip(measure);
        let mut head = vec![
            clean(&self.headers[uv.col]),
            "rows".to_string(),
            "share of rows".to_string(),
        ];
        let mut rule = vec![if numeric { "---:" } else { "---" }, "---:", "---:"];
        if let Some((_, (name, _))) = sums {
            head.push(format!("Σ {}", clean(name)));
            head.push("share of the sum".to_string());
            rule.extend(["---:", "---:"]);
        }
        let mut out = vec![
            format!("| {} |", head.join(" | ")),
            format!("| {} |", rule.join(" | ")),
        ];
        for (value, n) in &picked {
            let mut cells = vec![
                clean(value),
                group_digits(&n.to_string()),
                share(*n as f64, uv.total as f64),
            ];
            if let Some(((by_value, total), (_, column))) = sums {
                let sum = by_value.get(value).copied().unwrap_or(0.0);
                cells.push(crate::ui::stat_text(Some(sum), column.dtype().is_integer()));
                cells.push(share(sum, *total));
            }
            out.push(format!("| {} |", cells.join(" | ")));
        }
        Some((out.join("\n"), picked.len()))
    }

    /// `M` in the value list: [`App::unique_values_markdown`] to the clipboard, capped as
    /// the table's Markdown copy is, and what was copied in `status`.
    pub fn copy_unique_values_markdown(&mut self) {
        let uv = &self.unique_values;
        let listed = if uv.checked.is_empty() {
            uv.filtered.len()
        } else {
            uv.checked.len()
        };
        if listed > crate::config::MAX_MARKDOWN_ROWS {
            self.status = Some(format!(
                " ✗ {} values is too long for a note: tick the ones to copy, or narrow with / ",
                group_digits(&listed.to_string())
            ));
            return;
        }
        let Some((text, n)) = self.unique_values_markdown() else {
            self.status = Some(" ✗ Nothing to copy: no value is listed ".to_string());
            return;
        };
        let uv = &self.unique_values;
        let name = &self.headers[uv.col];
        let count = group_digits(&n.to_string());
        let values = if n == 1 { "value" } else { "values" };
        let what = if !uv.checked.is_empty() {
            format!("{count} ticked {values} of {name}")
        } else if !uv.query.is_empty() {
            format!("{count} {values} of {name} holding “{}”", uv.query)
        } else if uv.truncated {
            format!("the first {count} values of {name}")
        } else {
            format!("{count} {values} of {name}")
        };
        let with = match uv.measure.and_then(|m| self.headers.get(m)) {
            Some(m) if uv.sums.is_some() => format!(", with Σ {m}"),
            _ => String::new(),
        };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(" ✓ Copied {what} as a Markdown table{with} "),
            Err(e) => format!(" ✗ Clipboard copy failed: {e} "),
        });
    }

    /// How a filter on the column `name` is written in SQL: by its name, as a key of a
    /// map of the query ([`App::origin`], its values numbers or not by the column's
    /// type), or refused with the reason when no expression reads it as cuadro does: a
    /// column made here, or a path a JSON path does not read the same
    /// ([`crate::sql::json_path_refusal`]).
    pub fn sql_column(&self, name: &str) -> crate::sql::Written {
        use crate::sql::Written;
        let key = self.is_key_column(name);
        let (map, path) = match self.origin(name) {
            crate::maps::Origin::Plain => return Written::Plain,
            crate::maps::Origin::Made(why) => return Written::Refused { why, key },
            crate::maps::Origin::Key { map, path } => (map, path),
        };
        let column = self.df.column(name).ok();
        // A rows tab was given the source's verdict on the path when it was made.
        if path.len() > 1 && !self.carried.contains_key(name) {
            let refusal = match self.df.column(&map).ok().and_then(|c| c.str().ok()) {
                Some(text) => crate::sql::json_path_refusal(text.into_iter(), &path),
                None if path.len() > 2 => Some(format!(
                    "its map {map} is not in this tab to check the path"
                )),
                // One step of JSON path below the first key: only the values matter.
                None => column
                    .and_then(|c| c.str().ok())
                    .filter(|text| {
                        text.into_iter().flatten().any(|v| {
                            crate::maps::pairs(v).is_some()
                                || crate::maps::is_empty_map(v)
                                || crate::maps::is_list(v)
                        })
                    })
                    .map(|_| "its values are maps or lists".to_string()),
            };
            if let Some(why) = refusal {
                return Written::Refused { why, key };
            }
        }
        let number = column.and_then(|c| crate::sql::Number::of(c.dtype()));
        // A first-level key whose values are maps or lists: cuadro spells them its own
        // way. Looked for in the map's text only when a value looks like one.
        let looks_nested = path.len() == 1
            && column.and_then(|c| c.str().ok()).is_some_and(|text| {
                text.into_iter().flatten().any(|v| {
                    let v = v.trim_start();
                    v.starts_with('{') || v.starts_with('[')
                })
            });
        let nested = looks_nested
            && match self.df.column(&map).ok().and_then(|c| c.str().ok()) {
                Some(text) => crate::sql::holds_nested(text.into_iter(), &path[0]),
                // A rows tab without the map: the values decide, as they look.
                None => true,
            };
        Written::Key(crate::sql::Key {
            map,
            path,
            number,
            nested,
        })
    }

    /// Copies the filters as a SQL `WHERE`, and reports it in `status`. A filter on a
    /// column of the grouped table has no place there and is left out.
    pub fn copy_sql_where(&mut self) {
        if self.filter.filters.is_empty() {
            self.status = Some(" ✗ No filters to copy: f adds one ".to_string());
            return;
        }
        let kind_of = |name: &str| Some(crate::sql::Kind::of(self.df.column(name).ok()?.dtype()));
        // The elements of a list, over every row, say what array SQL holds them in.
        let elements_of = |name: &str, form: &crate::maps::list::ListForm| {
            let column = self.df.column(name).map_err(|e| e.to_string())?;
            crate::maps::list::sql_elements(column.as_materialized_series(), form)
        };
        let column_of = |name: &str| self.sql_column(name);
        let (text, left_out) =
            match crate::sql::where_lists(&self.filter.filters, kind_of, column_of, elements_of) {
                Ok(written) => written,
                // What happened first, so a narrow pane never cuts it off.
                Err(why) => {
                    let why = why.replacen("No SQL", "no SQL", 1);
                    self.status = Some(format!(" ✗ Nothing copied: {why} "));
                    return;
                }
            };
        let copied = self.filter.filters.len() - left_out;
        if copied == 0 {
            self.status =
                Some(" ✗ The filters are on the grouped table: none fits a WHERE ".to_string());
            return;
        }
        let what = match copied {
            1 => "the filter".to_string(),
            n => format!("the {n} filters"),
        };
        let left_out = match left_out {
            0 => String::new(),
            n => format!(" ({n} on the grouped table left out)"),
        };
        self.status = Some(match crate::clipboard::copy(&text) {
            Ok(()) => format!(" ✓ Copied {what} as a SQL WHERE{left_out} "),
            Err(e) => format!(" ✗ Clipboard copy failed: {} ", e),
        });
    }

    /// Moves the cursor to the cell under a dragged pointer and selects the block from
    /// the cell the button went down on. Past an edge of the table the cursor steps one
    /// row or column that way, so a drag scrolls. Returns whether anything changed.
    pub fn drag_to(&mut self, x: u16, y: u16) -> bool {
        let Some(anchor) = self.drag_anchor else {
            return false;
        };
        if self.mode != Mode::Normal || self.show_help {
            return false;
        }
        self.drag_pointer = Some((x, y));
        let layout = &self.table_layout;
        let Some(max_row) = self.view.height().checked_sub(1) else {
            return false;
        };
        let (Some(&(first_x, _, first_col)), Some(&(_, last_end, last_col))) =
            (layout.columns.first(), layout.columns.last())
        else {
            return false;
        };
        // The column drawn before or after `col`, or `col` itself at either end.
        let neighbour = |col: usize, step: isize| {
            let display = self.layout.display();
            self.layout
                .position(col)
                .map(|p| p.saturating_add_signed(step).min(display.len() - 1))
                .map_or(col, |p| display[p])
        };
        let first_row_y = layout.area.y + 3;
        let row = match y.checked_sub(first_row_y) {
            None => self.viewport.row.saturating_sub(1),
            Some(dy) => self.viewport.row + (dy as usize).min(layout.rows),
        }
        .min(max_row);
        let col = if x < first_x {
            neighbour(first_col, -1)
        } else if x > last_end {
            neighbour(last_col, 1)
        } else {
            // The gap after a column counts as that column.
            layout
                .columns
                .iter()
                .find(|(_, to, _)| x <= *to)
                .map_or(last_col, |&(_, _, col)| col)
        };

        let cursor = (self.state.selected(), self.state.selected_column());
        let anchor = Some(anchor).filter(|&a| a != (row, col));
        if cursor == (Some(row), Some(col)) && anchor == self.selection_anchor {
            return false;
        }
        self.state.select(Some(row));
        self.state.select_column(Some(col));
        self.selection_anchor = anchor;
        self.status = None;
        self.show_selection_status();
        true
    }

    /// Writes the current view to `path` as CSV and reports the result in `status`.
    ///
    /// Exports `view` — the filtered, sorted and grouped DataFrame — so the file
    /// matches what is on screen. Nulls are written by Polars as empty fields: the
    /// `∅` display glyph and the `(null)` filter sentinel are rendering concerns and
    /// never reach the file.
    pub fn export_view(&mut self, path: &str) {
        let Some(path) = crate::export::resolve_path(path) else {
            return;
        };
        let rows = self.view.height();
        // What is on screen is what leaves: the columns that are drawn, in their order.
        let names: Vec<String> = self
            .layout
            .display()
            .iter()
            .filter_map(|&c| self.headers.get(c).cloned())
            .collect();
        let mut shown = match self.view.select(names) {
            Ok(shown) => shown,
            Err(e) => {
                self.status = Some(format!(" ✗ Export failed: {} ", e));
                return;
            }
        };
        self.status = Some(match crate::export::write_csv(&mut shown, &path) {
            Ok(()) => format!(" ✓ Wrote {} rows → {} ", rows, path.display()),
            Err(e) => format!(" ✗ Export failed: {} ", e),
        });
    }

    /// Fits every column to its name and values, up to [`config::FIT_ALL_MAX_WIDTH`]:
    /// a column with huge values is cut there, and the value viewer shows the rest.
    /// Measured on the first [`config::FIT_ALL_SAMPLE_ROWS`] rows. A table is fitted
    /// this way when it opens, so it never draws once cut and then again fitted.
    pub fn autofit_all_columns(&mut self) {
        for col_idx in 0..self.headers.len() {
            self.column_widths[col_idx] = self
                .compute_column_width_in(col_idx, Some(config::FIT_ALL_SAMPLE_ROWS))
                .min(config::FIT_ALL_MAX_WIDTH);
        }
    }

    pub fn header_label(&self, col_idx: usize) -> String {
        let base = &self.headers[col_idx];
        let label = if let Some(pos) = self.sort.sorts.iter().position(|(c, _)| *c == col_idx) {
            let dir = if matches!(self.sort.sorts[pos].1, SortDirection::Descending) {
                "▼"
            } else {
                "▲"
            };
            // ①–⑳ (U+2460–U+2473); fall back to plain number beyond 20
            let glyph = char::from_u32(0x2460 + pos as u32)
                .map_or_else(|| (pos + 1).to_string(), |c| c.to_string());
            format!("{} {}{}", base, glyph, dir)
        } else {
            base.clone()
        };
        // The marks name columns of the table as loaded; the grouped table's names
        // already say what each column is (`amount_sum`).
        if self.groupby.active {
            label
        } else if self.groupby.keys.contains(&col_idx) {
            format!("{} [K]", label)
        } else if let Some(func) = self.groupby.aggs.get(&col_idx) {
            format!("{} [{}]", label, func.symbol())
        } else {
            label
        }
    }

    /// While grouped, the keys and summaries name columns of the table under it, not
    /// of the one on screen: they change after `B` ungroups.
    fn refuse_while_grouped(&mut self) -> bool {
        if self.groupby.active {
            self.status =
                Some(" ✗ B ungroups first: keys and summaries are set on the rows ".into());
        }
        self.groupby.active
    }

    pub fn toggle_groupby_key(&mut self) {
        if self.refuse_while_grouped() {
            return;
        }
        self.note_first_mark();
        let col = self.state.selected_column().unwrap_or(0);
        if let Some(pos) = self.groupby.keys.iter().position(|&k| k == col) {
            self.groupby.keys.remove(pos);
        } else {
            self.groupby.keys.push(col);
            self.groupby.aggs.remove(&col);
        }
        self.widen_to_header(col);
    }

    /// Where the table stands as the first mark of a group-by is made, so `q` on the
    /// grouped table can put the cursor back where the group-by started.
    fn note_first_mark(&mut self) {
        if self.groupby.keys.is_empty() && self.groupby.aggs.is_empty() {
            self.groupby.marked_at = Some(Before {
                shape: self.shape(),
                row: self.state.selected(),
                column: self.state.selected_column(),
                viewport: (self.viewport.row, self.viewport.col),
                widths: self.column_widths.clone(),
            });
        }
    }

    /// Widen a column so its header shows the mark just put on it: `a` cycles through
    /// seven summaries, and a mark cut at the edge would not say which one is on.
    fn widen_to_header(&mut self, col: usize) {
        let Some(width) = self.column_widths.get(col).copied() else {
            return;
        };
        let need = self.header_label(col).chars().count() as u16;
        if need > width {
            self.groupby.unmarked_widths.entry(col).or_insert(width);
            self.column_widths[col] = need.min(self.max_column_width());
        }
    }

    pub fn cycle_groupby_agg(&mut self) {
        if self.refuse_while_grouped() {
            return;
        }
        self.note_first_mark();
        let col = self.state.selected_column().unwrap_or(0);
        if self.groupby.keys.contains(&col) {
            return;
        };
        let next = match self.groupby.aggs.get(&col) {
            None => Some(AggFunc::Sum),
            Some(func) => func.next(),
        };
        match next {
            Some(f) => {
                self.groupby.aggs.insert(col, f);
            }
            None => {
                self.groupby.aggs.remove(&col);
            }
        };
        self.widen_to_header(col);
    }

    pub fn apply_groupby(&mut self) {
        if self.groupby.keys.is_empty() || self.groupby.aggs.is_empty() {
            return;
        }

        // The table as it is now, without the widening the marks needed, for `q`; the
        // cursor as it was at the first mark, when the table has not changed since.
        let mut widths = self.column_widths.clone();
        for (&col, &width) in &self.groupby.unmarked_widths {
            if let Some(w) = widths.get_mut(col) {
                *w = width;
            }
        }
        let now = Before {
            shape: self.shape(),
            row: self.state.selected(),
            column: self.state.selected_column(),
            viewport: (self.viewport.row, self.viewport.col),
            widths,
        };

        // Stash the raw schema first so `run_groupby_agg` can resolve keys/aggs.
        self.groupby.saved_headers = self.headers.clone();
        self.groupby.saved_column_widths = self.column_widths.clone();
        self.groupby.saved_layout = self.layout.clone();

        // Probe the grouped schema by aggregating the full raw df. Committed
        // raw-column filters will be re-applied below via `update_filter`.
        let grouped_df = match self.run_groupby_agg(self.df.clone()) {
            Ok(df) => df,
            Err(e) => {
                self.groupby.saved_headers.clear();
                self.groupby.saved_column_widths.clear();
                // A sum of a text column, say: the summary cannot be made, and B says so.
                self.status = Some(format!(" ✗ Group-by: {} ", error_line(&e)));
                return;
            }
        };

        self.headers = grouped_df
            .get_column_names()
            .iter()
            .map(|s| s.to_string())
            .collect();
        self.column_widths = vec![config::DEFAULT_COLUMN_WIDTH; grouped_df.width()];
        // The grouped table has other columns: it starts with all of them shown.
        self.layout = ColumnLayout::default();
        self.layout.rebuild(self.headers.len());

        // Drop any sort or in-progress filter: their indices referenced the raw
        // schema and would be meaningless under the grouped schema.
        self.sort.sorts.clear();
        self.sort.error = None;
        self.filter.query.clear();
        self.filter.col = None;
        self.filter.error = None;
        self.search.results = Vec::new();
        self.search.cursor = 0;
        self.groupby.active = true;
        self.groupby.before = Some(match self.groupby.marked_at.take() {
            Some(at) if at.shape.same_view(&now.shape) => Before {
                shape: now.shape,
                widths: now.widths,
                ..at
            },
            _ => now,
        });
        self.groupby.unmarked_widths.clear();
        self.state.select(Some(0));
        self.state.select_column(Some(0));

        // Rebuild view through the pipeline so raw-column filters reshape the
        // input before aggregation.
        self.update_filter();
        // The grouped table opens fitted, as any table does.
        self.autofit_all_columns();
    }

    pub fn build_unique_values(&mut self) {
        let col_idx = self.state.selected_column().unwrap_or(0);
        self.unique_values.col = col_idx;
        self.unique_values.query = String::new();
        self.unique_values.searching = false;
        self.unique_values.checked.clear();
        self.unique_values.all_but = false;
        self.unique_values.replaces = None;
        self.unique_values.list = None;
        let Some(name) = self.headers.get(col_idx).cloned() else {
            self.unique_values.values.clear();
            self.unique_values.filtered.clear();
            return;
        };

        // When the column already has a list of values kept (the last one, if several),
        // list the values the other filters leave, with the kept ones ticked, as a
        // spreadsheet's filter box does. The view is rebuilt without that one filter
        // to count them, then rebuilt as it was.
        let kept = self
            .filter
            .filters
            .iter()
            .rposition(|(c, q)| c == &name && checklist_values(q).is_some());
        let measure = self
            .unique_values
            .measure
            .and_then(|m| self.headers.get(m).cloned())
            .filter(|m| *m != name);
        let ((counts, truncated, total), sums) = match kept {
            Some(i) => {
                let row = self.viewport.row;
                let removed = self.filter.filters.remove(i);
                self.update_filter();
                let counts = (
                    value_counts(&self.view, &name),
                    measure.map(|m| value_sums(&self.view, &name, &m)),
                );
                self.filter.filters.insert(i, removed.clone());
                self.update_filter();
                self.viewport.row = row;
                self.unique_values.replaces = Some(removed);
                counts
            }
            None => (
                value_counts(&self.view, &name),
                measure.map(|m| value_sums(&self.view, &name, &m)),
            ),
        };
        self.unique_values.truncated = truncated;
        self.unique_values.total = total;
        self.unique_values.sums = sums;
        self.unique_values.values = counts;

        if let Some((negate, named)) = self
            .unique_values
            .replaces
            .as_ref()
            .and_then(|(_, q)| checklist_values(q))
        {
            let named: HashSet<String> = named.into_iter().collect();
            let uv = &mut self.unique_values;
            uv.checked = uv
                .values
                .iter()
                .filter(|(v, _)| named.contains(v) != negate)
                .map(|(v, _)| v.clone())
                .collect();
            uv.all_but = negate;
        }

        self.unique_values.filtered = self.unique_values.values.clone();
        self.unique_values.state = TableState::default();
        // The cursor starts on the first ticked value, so a reopened list shows where it was.
        let uv = &self.unique_values;
        let first = uv
            .filtered
            .iter()
            .position(|(v, _)| uv.checked.contains(v))
            .unwrap_or(0);
        if !self.unique_values.filtered.is_empty() {
            self.unique_values.state.select(Some(first));
        }
    }

    /// Put `query` on `col_name` in place of the filter `old`, or only take `old` away
    /// when `query` is `None`. When the new filter is refused, `old` stays.
    pub fn replace_filter(
        &mut self,
        old: &(String, String),
        col_name: &str,
        query: Option<&str>,
    ) -> Result<(), String> {
        let at = self.filter.filters.iter().position(|f| f == old);
        let removed = at.map(|i| self.filter.filters.remove(i));
        let result = match query {
            Some(q) => self.add_filter(col_name, q),
            None => Ok(()),
        };
        if let (Err(_), Some(i), Some(f)) = (&result, at, removed) {
            self.filter.filters.insert(i, f);
        }
        self.update_filter();
        result
    }

    pub fn filter_unique_values(&mut self) {
        let uv = &self.unique_values;
        let names = uv.values.iter().map(|(v, _)| v.as_str());
        self.unique_values.filtered = narrowed(names, &uv.query)
            .into_iter()
            .map(|i| uv.values[i].clone())
            .collect();
        self.unique_values
            .state
            .select(if self.unique_values.filtered.is_empty() {
                None
            } else {
                Some(0)
            });
    }

    /// Tick or untick the value at `idx` in the narrowed list.
    pub fn toggle_unique_value(&mut self, idx: usize) {
        if let Some((value, _)) = self.unique_values.filtered.get(idx) {
            if !self.unique_values.checked.remove(value) {
                self.unique_values.checked.insert(value.clone());
            }
        }
    }

    /// Whether every value in the narrowed list is ticked.
    pub fn all_unique_values_checked(&self) -> bool {
        let uv = &self.unique_values;
        !uv.filtered.is_empty() && uv.filtered.iter().all(|(v, _)| uv.checked.contains(v))
    }

    /// Tick every value in the narrowed list, or untick them when all already are.
    pub fn toggle_all_unique_values(&mut self) {
        let all = self.all_unique_values_checked();
        let uv = &mut self.unique_values;
        for (value, _) in &uv.filtered {
            if all {
                uv.checked.remove(value);
            } else {
                uv.checked.insert(value.clone());
            }
        }
        // Only the whole list ticked at once reads as "everything but…".
        uv.all_but = !all && uv.filtered.len() == uv.values.len();
    }

    /// The filter the checklist stands for, or `None` when it would change nothing
    /// (every value ticked, or an empty list).
    ///
    /// With nothing ticked it is the value under the cursor, as before there were
    /// checkboxes. Ticked one by one, the ticked values are kept: `in [...]`. After
    /// ticking the whole list and unticking a few, those few are dropped:
    /// `not in [...]` — the same rows, said the way the user did it. A list cut at
    /// 500 values cannot say that, because the values past the cut are not ticked.
    pub fn unique_values_query(&self) -> Option<String> {
        let uv = &self.unique_values;
        if let Some(form) = &uv.list {
            return crate::maps::list::checklist_query(uv, form);
        }
        // "(null)" is how an empty cell is listed; a filter spells it `null`.
        fn cells<'a>(values: &[&'a str]) -> Vec<Option<&'a str>> {
            values
                .iter()
                .map(|&v| (v != "(null)").then_some(v))
                .collect()
        }

        if uv.checked.is_empty() {
            let (value, _) = uv.filtered.get(uv.state.selected()?)?;
            return Some(format!("= {}", value));
        }
        // In list order, so the same ticks always give the same filter text.
        let (ticked, unticked): (Vec<&str>, Vec<&str>) = uv
            .values
            .iter()
            .map(|(v, _)| v.as_str())
            .partition(|v| uv.checked.contains(*v));
        if unticked.is_empty() && !uv.truncated {
            return None;
        }
        if uv.all_but && !uv.truncated {
            return Some(match unticked[..] {
                [one] => format!("!= {}", one),
                _ => value_list_query(&cells(&unticked), true),
            });
        }
        Some(match ticked[..] {
            [one] => format!("= {}", one),
            _ => value_list_query(&cells(&ticked), false),
        })
    }

    /// What the cell at screen position `(x, y)` of the unique-values popup is.
    pub fn unique_values_hit(&self, x: u16, y: u16) -> UniqueValuesHit {
        let layout = &self.unique_values.layout;
        let at = Position::new(x, y);
        if !layout.popup.contains(at) {
            return UniqueValuesHit::Outside;
        }
        if layout.ok.contains(at) {
            return UniqueValuesHit::Ok;
        }
        if layout.cancel.contains(at) {
            return UniqueValuesHit::Cancel;
        }
        if layout.header.contains(at) {
            return UniqueValuesHit::All;
        }
        if layout.list.contains(at) {
            let idx = self.unique_values.state.offset() + (y - layout.list.y) as usize;
            if idx < self.unique_values.filtered.len() {
                return UniqueValuesHit::Value(idx);
            }
        }
        UniqueValuesHit::Popup
    }

    /// What the cell at screen position `(x, y)` of the table is, if anything.
    pub fn table_hit(&self, x: u16, y: u16) -> Option<TableHit> {
        let layout = &self.table_layout;
        let (_, _, col) = *layout
            .columns
            .iter()
            .find(|(from, to, _)| (*from..*to).contains(&x))?;
        // Top border, header, the header's bottom margin, then the rows.
        let header_y = layout.area.y + 1;
        let first_row_y = layout.area.y + 3;
        if y == header_y {
            return Some(TableHit::Header(col));
        }
        let row = y.checked_sub(first_row_y)? as usize;
        (row < layout.rows).then(|| TableHit::Cell(self.viewport.row + row, col))
    }

    pub fn build_columns_profile(&mut self) {
        // Only what is known at once: the facts that take reading the values come per
        // column, while the list is open (`crate::glance`).
        self.columns_view.profile = self
            .view
            .get_columns()
            .iter()
            .map(|col| ColumnProfile {
                name: col.name().to_string(),
                null_count: col.null_count(),
            })
            .collect();
        self.columns_view.rows = self.view.height();
        self.columns_view.version = self.view_version;
        self.columns_view.wide = false;
        self.columns_view.on_screen = (0, 0);
        self.columns_view.last_click = None;
        self.columns_view.query.clear();
        self.columns_view.searching = false;
        self.list_lines();
        self.columns_view
            .state
            .select(if self.columns_view.lines.is_empty() {
                None
            } else {
                Some(0)
            });
    }

    /// The list narrowed to the query, the cursor on the line that answers it best
    /// ([`name_match`]: a key line by its key or its column's name), not on a map kept
    /// above its keys.
    pub fn filter_columns_profile(&mut self) {
        self.list_lines();
        let query = self.columns_view.query.clone();
        let best = self
            .columns_view
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| {
                let names = match line {
                    crate::glance::ListLine::Column(c) => {
                        let key = self.key_columns.get(&self.headers[*c]).map(|(_, k)| k);
                        vec![self.headers[*c].clone()]
                            .into_iter()
                            .chain(key.cloned())
                            .collect()
                    }
                    crate::glance::ListLine::Key { map, key } => {
                        vec![key.clone(), self.key_line_name(*map, key)]
                    }
                };
                let rank = names.iter().filter_map(|n| name_match(n, &query)).min()?;
                Some((rank, i))
            })
            .min()
            .map(|(_, i)| i);
        let first = (!self.columns_view.lines.is_empty()).then_some(0);
        self.columns_view.state.select(if query.is_empty() {
            first
        } else {
            best.or(first)
        });
    }

    pub fn is_typing(&self) -> bool {
        match self.mode {
            Mode::Search | Mode::Filter | Mode::Export => true,
            Mode::ColumnsView => self.columns_view.searching,
            Mode::UniqueValues => self.unique_values.searching,
            Mode::ValueView => self.value_view.as_ref().is_some_and(|v| v.is_typing()),
            Mode::RowCard => self.row_card.as_ref().is_some_and(|c| c.is_typing()),
            Mode::MapKeys => self.map_keys.as_ref().is_some_and(|k| k.is_typing()),
            Mode::Plot => self.plot.chart.as_ref().is_some_and(|c| c.is_typing()),
            Mode::Info => self.info.asking.is_some(),
            _ => false,
        }
    }

    /// `q` on a grouped table: back to the table as it was before the grouping. Its
    /// filters, sorts and columns come from the last step the history keeps of it
    /// ungrouped, and the cursor, the screen and the widths from what
    /// [`App::apply_groupby`] kept when they go with that step. The marks go with the
    /// grouping. One step for `U`, which groups again. With no such step (the history
    /// is shorter than the session) it ends the grouping as `B` does.
    pub fn leave_groupby(&mut self) {
        if !self.groupby.active {
            return;
        }
        let before = self.groupby.before.take();
        let Some(mut shape) = self
            .history
            .undo
            .iter()
            .rev()
            .find(|step| step.shape.group.is_none())
            .map(|step| step.shape.clone())
        else {
            self.clear_groupby();
            return;
        };
        shape.marks = Grouping::default();
        self.restore(&shape);
        let Some(before) = before.filter(|b| b.shape.same_view(&shape)) else {
            return;
        };
        if before.widths.len() == self.column_widths.len() {
            self.column_widths = before.widths;
        }
        let last = self.view.height().saturating_sub(1);
        self.state.select(before.row.map(|row| row.min(last)));
        self.state.select_column(before.column);
        (self.viewport.row, self.viewport.col) = before.viewport;
    }

    pub fn clear_groupby(&mut self) {
        if !self.groupby.active {
            return;
        }
        self.viewport.row = 0;
        self.headers = self.groupby.saved_headers.clone();
        self.column_widths = self.groupby.saved_column_widths.clone();
        self.layout = std::mem::take(&mut self.groupby.saved_layout);
        self.layout.rebuild(self.headers.len());
        self.groupby.keys = Vec::new();
        self.groupby.aggs = HashMap::new();
        self.groupby.active = false;
        self.groupby.before = None;
        self.groupby.marked_at = None;
        self.groupby.unmarked_widths.clear();
        self.sort.sorts.clear();
        self.search.results = Vec::new();
        self.search.cursor = 0;

        // Preserve filters still tied to raw columns; drop the ones that
        // referenced aggregated columns that no longer exist.
        let raw_cols: HashSet<String> = self
            .df
            .get_column_names()
            .iter()
            .map(|s| s.to_string())
            .collect();
        self.filter
            .filters
            .retain(|(col, _)| raw_cols.contains(col));
        self.filter.query.clear();
        self.filter.col = None;
        self.filter.error = None;

        self.update_filter();
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod app_tests;
