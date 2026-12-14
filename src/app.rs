//! Application state and data-manipulation logic.
//!
//! [`App`] owns two DataFrames: `df` (the original, never mutated after load) and
//! `view` (the current filtered/sorted/grouped result shown in the UI).
//! State is decomposed into focused sub-structs ([`SearchState`], [`FilterState`],
//! [`SortState`], [`GroupByState`], [`PlotState`], [`UniqueValuesState`],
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

pub struct ColumnProfile {
    pub name: String,
    pub dtype: String,
    pub count: usize,
    pub null_count: usize,
    pub unique: usize,
    pub sum: Option<f64>,
    pub min: String,
    pub max: String,
    pub mean: Option<f64>,
    pub median: Option<f64>,
    /// A number column: its sum, mean and median are given and its values right-aligned.
    pub numeric: bool,
    /// Whole numbers: a sum or a median is shown without decimals when it has none.
    pub integer: bool,
}

#[derive(Debug, PartialEq)]
pub enum Mode {
    Search,
    Normal,
    Filter,
    PlotPickY,
    PlotPickX,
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
}

#[derive(Debug, Default, Clone, PartialEq)]
pub enum PlotType {
    #[default]
    Line,
    Bar,
    Histogram,
}

#[derive(Debug, Default, Clone)]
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
}

#[derive(Default, Clone)]
pub struct ColumnStats {
    /// Rows in the view, the empty ones included.
    pub count: usize,
    pub empty: usize,
    pub distinct: usize,
    /// A number column: the percentiles, the mean and the sum are given.
    pub numeric: bool,
    /// Whole numbers: a sum is shown without decimals when it has none.
    pub integer: bool,
    pub sum: Option<f64>,
    /// The smallest and largest value as the table shows them.
    pub min: String,
    pub max: String,
    pub mean: Option<f64>,
    /// p25, median, p75, p90 and p99: values of the column (nearest rank), so each is a
    /// value that is really there, written as the table writes it.
    pub percentiles: Vec<(&'static str, String)>,
    /// The most common value and how many rows hold it, for a column that is not numbers.
    pub top: Option<(String, usize)>,
}

/// Where the value at quantile `q` sits among `len` sorted values (nearest rank): one
/// of the values, never one between two of them.
pub(crate) fn nearest_rank(len: usize, q: f64) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let rank = (q * len as f64).ceil() as usize;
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
}

#[derive(Default)]
pub struct PlotState {
    pub y_cols: Vec<usize>,
    pub y2_cols: Vec<usize>,
    pub x_col: Option<usize>,
    pub plot_type: PlotType,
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
    /// Where the popup was drawn, recorded by [`crate::ui::ui`] for the mouse.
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
    /// Cells of number columns that are not empty.
    pub numbers: usize,
    pub sum: f64,
    /// Every number column holds whole numbers, so the sum is shown without decimals.
    pub integers: bool,
}

impl SelectionStats {
    /// ` · count 12 · sum 1,234 · avg 102.83`, or only the count when no number was selected.
    pub fn label(&self) -> String {
        let mut out = format!(" · count {}", group_digits(&self.filled.to_string()));
        if self.numbers > 0 {
            let sum = if self.integers {
                format!("{:.0}", self.sum)
            } else {
                format!("{:.2}", self.sum)
            };
            let avg = format!("{:.2}", self.sum / self.numbers as f64);
            out += &format!(" · sum {} · avg {}", group_digits(&sum), group_digits(&avg));
        }
        out
    }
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
        self.order.retain(|c| *c < columns);
        for col in 0..columns {
            if !self.order.contains(&col) {
                self.order.push(col);
            }
        }
        self.display = self.pinned.clone();
        self.display.extend(
            self.order
                .iter()
                .filter(|c| !self.hidden.contains(c) && !self.pinned.contains(c)),
        );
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

    /// Where a column is drawn, counting from the left; `None` for a hidden one.
    pub fn position(&self, col: usize) -> Option<usize> {
        self.display.iter().position(|c| *c == col)
    }

    /// The columns that scroll: the ones drawn after the pinned block.
    pub fn scrolling(&self) -> &[usize] {
        &self.display[self.pinned.len().min(self.display.len())..]
    }
}

/// Where the table was drawn, recorded by [`crate::ui::ui`] for the mouse.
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
}

#[derive(Default)]
pub struct ViewportState {
    pub row: usize,
    pub col: usize,
    /// Width of the table pane in cells, recorded by [`crate::ui::ui`] each frame.
    /// Zero until the first render.
    pub width: u16,
}

// --- App ---

pub struct App {
    pub df: DataFrame,        // original data
    pub view: DataFrame,      // current filtered/sorted result
    pub headers: Vec<String>, // column names for display
    pub state: TableState,
    pub should_quit: bool,
    pub file_path: String,
    pub column_widths: Vec<u16>,
    pub mode: Mode,
    pub show_stats: bool,
    pub show_help: bool,
    pub help_scroll: u16,
    pub cached_stats: Option<(usize, ColumnStats)>,
    pub search: SearchState,
    pub filter: FilterState,
    pub sort: SortState,
    pub groupby: GroupByState,
    pub plot: PlotState,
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
    /// The key list of a map column, while it is open (`Mode::MapKeys`).
    pub map_keys: Option<crate::maps::KeyList>,
    /// When and where the left button last went down on a cell, to tell a double click.
    pub last_click: Option<(std::time::Instant, usize, usize)>,
    /// The button went down a second time on the same cell: letting it go there opens
    /// the value, and dragging away from it selects, as after any press.
    pub double_click_pending: bool,
    /// Columns made from a key of a map: name → (map column, key). The filters on them
    /// are written as the map's element when copied as SQL.
    pub key_columns: HashMap<String, (String, String)>,
    /// Light or dark screen, when cuadro follows the system: a theme picked with `T` is
    /// kept for it.
    pub appearance: Option<crate::theme::Appearance>,
    /// Transient one-line message shown in place of the shortcut bar.
    /// Cleared by [`crate::events::dispatch_viewer_key`] on the next keystroke.
    pub status: Option<String>,
    /// Destination typed in [`Mode::Export`]. A bare `String` rather than a state
    /// sub-struct: the mode has exactly one piece of state.
    pub export_path: String,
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
    let counts = (|| {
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
    .unwrap_or_default();
    let truncated = counts.len() > config::MAX_UNIQUE;
    (
        counts.into_iter().take(config::MAX_UNIQUE).collect(),
        truncated,
        df.height(),
    )
}

/// The sum of `measure` for the rows holding each value of `column` in `df` (an empty
/// cell is `(null)`, as in the value list), and over every row. Empty measures add nothing.
fn value_sums(df: &DataFrame, column: &str, measure: &str) -> (HashMap<String, f64>, f64) {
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
    match parse_value_list(query) {
        Some(list) if list.values.len() > 3 => format!(
            "{} ({} values)",
            if list.negate { "not in" } else { "in" },
            list.values.len()
        ),
        _ => query.to_string(),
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
}

impl<'a> FilterQuery<'a> {
    /// Parse an input string. Returns `None` if the operator is present but
    /// the value is empty (user is still typing an operator like `">"`).
    fn parse(input: &'a str) -> Option<Self> {
        if let Some(list) = parse_value_list(input) {
            return Some(Self {
                op: "",
                rest: "",
                raw: input,
                list: Some(list),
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
        })
    }

    /// Returns `Some(error_msg)` if the query is semantically invalid for
    /// the given column (e.g. a numeric operator on a string column).
    fn validate(&self, col_name: &str, df: &DataFrame) -> Option<String> {
        if !matches!(self.op, ">" | "<" | ">=" | "<=") {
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
            if let Ok(value) = self.rest.parse::<f64>() {
                return match self.op {
                    ">=" => col(col_name).gt_eq(lit(value)),
                    "<=" => col(col_name).lt_eq(lit(value)),
                    "!=" => col(col_name).neq(lit(value)),
                    ">" => col(col_name).gt(lit(value)),
                    "<" => col(col_name).lt(lit(value)),
                    _ => col(col_name).eq(lit(value)),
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
    let opts = SortMultipleOptions::default().with_order_descending_multi(descending);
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
            headers,
            state: TableState::default(),
            should_quit: false,
            file_path,
            column_widths: vec![config::DEFAULT_COLUMN_WIDTH; column_count],
            mode: Mode::Normal,
            show_stats: false,
            show_help: false,
            help_scroll: 0,
            cached_stats: None,
            search: SearchState::default(),
            filter: FilterState::default(),
            sort: SortState::default(),
            groupby: GroupByState::default(),
            plot: PlotState::default(),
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
            map_keys: None,
            last_click: None,
            double_click_pending: false,
            key_columns: HashMap::new(),
            appearance: None,
            status: None,
            export_path: String::new(),
        };
        app.layout.rebuild(column_count);
        if !app.df.is_empty() {
            app.state.select(Some(0));
            app.state.select_column(Some(0));
        }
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

    /// Rebuilds `self.view` from `self.df` through the pipeline
    /// raw → filter(raw-cols) → [groupby] → filter(agg-cols + in-progress) → sort.
    ///
    /// Committed filters are routed by column-name membership: filters whose column
    /// exists in `self.df` run pre-aggregation, the rest run post-aggregation. This
    /// lets e.g. a `region = North` filter keep shaping the raw rows that feed a
    /// groupby, while a `sal_sum > 500` filter narrows the aggregated result.
    pub fn update_filter(&mut self) {
        self.cached_stats = None;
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
            match FilterQuery::parse(&self.filter.query) {
                None => {
                    // Incomplete operator (e.g. ">") — suppress errors while typing
                    self.filter.error = None;
                }
                Some(fq) => {
                    let col_idx = self
                        .filter
                        .col
                        .unwrap_or_else(|| self.state.selected_column().unwrap_or(0))
                        .min(self.headers.len().saturating_sub(1));
                    let col_name = self.headers[col_idx].clone();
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
        let agg_exprs: Vec<Expr> = self
            .groupby
            .aggs
            .iter()
            .map(|(i, func)| {
                let name = &schema[*i];
                match func {
                    AggFunc::Sum => col(name).sum().alias(format!("{}_sum", name)),
                    AggFunc::Mean => col(name).mean().alias(format!("{}_mean", name)),
                    AggFunc::Count => col(name).count().alias(format!("{}_count", name)),
                    AggFunc::Min => col(name).min().alias(format!("{}_min", name)),
                    AggFunc::Max => col(name).max().alias(format!("{}_max", name)),
                }
            })
            .collect();
        let first_key = schema[self.groupby.keys[0]].clone();
        base.lazy()
            .group_by(key_exprs)
            .agg(agg_exprs)
            .sort([&first_key], SortMultipleOptions::default())
            .collect()
    }

    pub fn sort_by_column(&mut self) {
        self.cached_stats = None;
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

    fn compute_column_width(&self, col_idx: usize) -> u16 {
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
    fn cursor_position(&self) -> usize {
        self.state
            .selected_column()
            .and_then(|c| self.layout.position(c))
            .unwrap_or(0)
    }

    /// Put the cursor on the column drawn at `position`, kept inside the table.
    fn select_position(&mut self, position: usize) {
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
        match self.layout.hidden.len() {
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
            self.layout.hidden.len()
        ));
    }

    /// Show a hidden column again, where it was.
    pub fn show_column(&mut self, col: usize) {
        if self.layout.hidden.remove(&col) {
            self.layout.rebuild(self.headers.len());
            self.clear_selection();
        }
    }

    /// Hide a shown column, or show a hidden one.
    pub fn toggle_hidden(&mut self, col: usize) {
        if self.layout.hidden.contains(&col) {
            self.show_column(col);
            if let Some(name) = self.headers.get(col) {
                self.status = Some(format!(" ✓ Showing {} again ", name));
            }
        } else {
            self.hide_column(col);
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
        self.view
            .get_columns()
            .get(col)
            .is_some_and(crate::maps::is_map_column)
    }

    /// Opens the key list of a map column: every key found in the rows of the view.
    pub fn open_map_keys(&mut self, col: usize) {
        let Some(column) = self.view.get_columns().get(col) else {
            return;
        };
        let Ok(text) = column.as_materialized_series().str().cloned() else {
            return;
        };
        let summary = crate::maps::summarize(text.into_iter());
        let name = self.headers[col].clone();
        self.map_keys = Some(crate::maps::KeyList::new(col, name, summary));
        self.mode = Mode::MapKeys;
    }

    /// Makes a column of its own out of a key of a map column, named `map.key`, drawn
    /// right after the map, and returns it. A key that already has its column is not
    /// added twice. `None` while the table is grouped: the maps are not in that table.
    pub fn add_key_column(&mut self, map_col: usize, key: &str) -> Option<usize> {
        if self.groupby.active {
            self.status = Some(" ✗ Ungroup first (B): a key becomes a column of the rows ".into());
            return None;
        }
        let map_name = self.headers.get(map_col)?.clone();
        let name = format!("{map_name}.{key}");
        if let Some(existing) = self.headers.iter().position(|h| *h == name) {
            self.show_column(existing);
            return Some(existing);
        }
        // From the table as it was loaded, so the column has a value for every row,
        // filtered out or not.
        let text = self
            .df
            .column(&map_name)
            .ok()?
            .as_materialized_series()
            .str()
            .ok()?
            .clone();
        let column = crate::maps::key_column(&name, key, text.into_iter());
        self.key_columns.insert(name, (map_name, key.to_string()));
        Some(self.add_column(column, map_col))
    }

    /// Adds a column to the table, drawn right after the column `after`, and returns
    /// its index. The only place a column is added: the loaded table, the view, the
    /// names, the widths and the layout change together, and since the new column is
    /// the last one in the data, no index that is kept elsewhere moves.
    pub fn add_column(&mut self, column: Column, after: usize) -> usize {
        let name = column.name().to_string();
        let index = self.headers.len();
        if self.df.with_column(column).is_err() {
            return after;
        }
        self.headers.push(name);
        self.column_widths.push(config::DEFAULT_COLUMN_WIDTH);
        self.layout.place_after(index, after);
        self.layout.rebuild(self.headers.len());
        self.update_filter();
        self.column_widths[index] = self
            .compute_column_width(index)
            .min(config::FIT_ALL_MAX_WIDTH);
        index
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

    /// Says what is selected and how to copy it, unless there is a message already.
    pub fn show_selection_status(&mut self) {
        if self.status.is_some() || self.mode != Mode::Normal {
            return;
        }
        if let Some((r0, r1, c0, c1)) = self.selection() {
            let stats = self.selection_stats().map_or(String::new(), |s| s.label());
            self.status = Some(format!(
                " {} rows × {} columns selected{} · y copy · Y whole rows · Esc clear ",
                r1 - r0 + 1,
                c1 - c0 + 1,
                stats
            ));
        }
    }

    /// Count, sum and average of the selected block, as a spreadsheet shows them: the
    /// count is of the cells that are not empty, the sum and the average are of the
    /// cells in number columns. Text that looks like a number in a text column is not
    /// counted as one.
    pub fn selection_stats(&self) -> Option<SelectionStats> {
        let (r0, r1, _, _) = self.selection()?;
        let len = r1 - r0 + 1;
        let mut stats = SelectionStats {
            filled: 0,
            numbers: 0,
            sum: 0.0,
            integers: true,
        };
        for col in self.selection_columns() {
            let s = self
                .view
                .get_columns()
                .get(col)?
                .as_materialized_series()
                .slice(r0 as i64, len);
            stats.filled += s.len() - s.null_count();
            let dtype = s.dtype();
            if !(dtype.is_primitive_numeric() || matches!(dtype, DataType::Decimal(_, _))) {
                continue;
            }
            stats.integers &= dtype.is_integer();
            let Ok(floats) = s.cast(&DataType::Float64) else {
                continue;
            };
            let Ok(ca) = floats.f64() else {
                continue;
            };
            stats.numbers += ca.len() - ca.null_count();
            stats.sum += ca.sum().unwrap_or(0.0);
        }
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
        let rows = match self.selection() {
            Some((r0, r1, _, _)) => r0..=r1,
            None => row..=row,
        };
        let Some(cells) = self
            .view
            .get_columns()
            .get(col)
            .and_then(|c| c.as_materialized_series().cast(&DataType::String).ok())
            .and_then(|s| {
                s.str().ok().map(|ca| {
                    ca.into_iter()
                        .map(|v| v.map(str::to_string))
                        .collect::<Vec<_>>()
                })
            })
        else {
            return;
        };
        let Some(picked) = cells.get(rows.clone()) else {
            return;
        };
        let mut values: Vec<Option<String>> = Vec::new();
        for v in picked {
            if !values.contains(v) {
                values.push(v.clone());
            }
        }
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
        let dtype = self.view.column(name).ok()?.dtype().clone();
        let bare = dtype.is_primitive_numeric()
            || matches!(dtype, DataType::Decimal(_, _) | DataType::Boolean);
        let values: Vec<String> = picked
            .into_iter()
            .filter(|v| *v != "(null)")
            .map(|v| crate::sql::literal(v, bare))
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

    /// Copies the filters as a SQL `WHERE`, and reports it in `status`. A filter on a
    /// column of the grouped table has no place there and is left out.
    pub fn copy_sql_where(&mut self) {
        if self.filter.filters.is_empty() {
            self.status = Some(" ✗ No filters to copy: f adds one ".to_string());
            return;
        }
        let kind_of = |name: &str| {
            let dtype = self.df.column(name).ok()?.dtype().clone();
            Some(
                if dtype.is_primitive_numeric()
                    || matches!(dtype, DataType::Decimal(_, _) | DataType::Boolean)
                {
                    crate::sql::Kind::Number
                } else {
                    crate::sql::Kind::Text
                },
            )
        };
        let (text, left_out) =
            crate::sql::where_clause(&self.filter.filters, kind_of, &self.key_columns);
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
        if self.groupby.keys.contains(&col_idx) {
            format!("{} [K]", label)
        } else if let Some(func) = self.groupby.aggs.get(&col_idx) {
            let sym = match func {
                AggFunc::Sum => "Σ",
                AggFunc::Mean => "μ",
                AggFunc::Count => "#",
                AggFunc::Min => "↓",
                AggFunc::Max => "↑",
            };
            format!("{} [{}]", label, sym)
        } else {
            label
        }
    }

    pub fn compute_stats(&mut self, col: usize) -> ColumnStats {
        if col >= self.headers.len() {
            return ColumnStats::default();
        }
        let col_name = &self.headers[col];
        let Ok(series) = self.view.column(col_name) else {
            return ColumnStats::default();
        };
        let count = series.len();
        let empty = series.null_count();
        // As the table shows them: text without quotes, a date as a date.
        let shown = |s: PolarsResult<Scalar>| {
            s.ok()
                .map(|s| s.value().str_value().to_string())
                .unwrap_or_default()
        };
        let (min, max) = (shown(series.min_reduce()), shown(series.max_reduce()));
        let s = series.as_materialized_series();
        let distinct = s.n_unique().unwrap_or(0) - usize::from(empty > 0);
        let dtype = s.dtype();
        let numeric = dtype.is_primitive_numeric() || matches!(dtype, DataType::Decimal(_, _));
        let mut stats = ColumnStats {
            count,
            empty,
            distinct,
            numeric,
            integer: dtype.is_integer(),
            min,
            max,
            ..ColumnStats::default()
        };
        if numeric {
            stats.sum = s.sum::<f64>().ok();
            stats.mean = s.mean();
            let sorted = s
                .drop_nulls()
                .sort(SortOptions::default())
                .unwrap_or_else(|_| s.clear());
            stats.percentiles = [
                ("p25", 0.25),
                ("Median", 0.5),
                ("p75", 0.75),
                ("p90", 0.9),
                ("p99", 0.99),
            ]
            .into_iter()
            .filter_map(|(name, q)| {
                let at = nearest_rank(sorted.len(), q)?;
                Some((name, sorted.get(at).ok()?.str_value().to_string()))
            })
            .collect();
        } else {
            let (counts, _, _) = value_counts(&self.view, col_name);
            stats.top = counts.into_iter().find(|(v, _)| v != "(null)");
        }
        stats
    }

    pub fn get_or_compute_stats(&mut self, col: usize) -> ColumnStats {
        if let Some((cached_col, ref stats)) = self.cached_stats {
            if cached_col == col {
                return stats.clone();
            }
        }
        let stats = self.compute_stats(col);
        self.cached_stats = Some((col, stats.clone()));
        stats
    }

    pub fn toggle_groupby_key(&mut self) {
        let col = self.state.selected_column().unwrap_or(0);
        if let Some(pos) = self.groupby.keys.iter().position(|&k| k == col) {
            self.groupby.keys.remove(pos);
        } else {
            self.groupby.keys.push(col);
            self.groupby.aggs.remove(&col);
        }
    }

    pub fn cycle_groupby_agg(&mut self) {
        let col = self.state.selected_column().unwrap_or(0);
        if self.groupby.keys.contains(&col) {
            return;
        };
        let next = match self.groupby.aggs.get(&col) {
            None => Some(AggFunc::Sum),
            Some(AggFunc::Sum) => Some(AggFunc::Mean),
            Some(AggFunc::Mean) => Some(AggFunc::Count),
            Some(AggFunc::Count) => Some(AggFunc::Min),
            Some(AggFunc::Min) => Some(AggFunc::Max),
            Some(AggFunc::Max) => None,
        };
        match next {
            Some(f) => {
                self.groupby.aggs.insert(col, f);
            }
            None => {
                self.groupby.aggs.remove(&col);
            }
        };
    }

    pub fn apply_groupby(&mut self) {
        if self.groupby.keys.is_empty() || self.groupby.aggs.is_empty() {
            return;
        }

        // Stash the raw schema first so `run_groupby_agg` can resolve keys/aggs.
        self.groupby.saved_headers = self.headers.clone();
        self.groupby.saved_column_widths = self.column_widths.clone();
        self.groupby.saved_layout = self.layout.clone();

        // Probe the grouped schema by aggregating the full raw df. Committed
        // raw-column filters will be re-applied below via `update_filter`.
        let grouped_df = match self.run_groupby_agg(self.df.clone()) {
            Ok(df) => df,
            Err(_) => {
                self.groupby.saved_headers.clear();
                self.groupby.saved_column_widths.clear();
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
        self.state.select(Some(0));
        self.state.select_column(Some(0));

        // Rebuild view through the pipeline so raw-column filters reshape the
        // input before aggregation.
        self.update_filter();
    }

    pub fn build_unique_values(&mut self) {
        let col_idx = self.state.selected_column().unwrap_or(0);
        self.unique_values.col = col_idx;
        self.unique_values.query = String::new();
        self.unique_values.searching = false;
        self.unique_values.checked.clear();
        self.unique_values.all_but = false;
        self.unique_values.replaces = None;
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
        let q = self.unique_values.query.to_lowercase();
        self.unique_values.filtered = if q.is_empty() {
            self.unique_values.values.clone()
        } else {
            self.unique_values
                .values
                .iter()
                .filter(|(v, _)| v.to_lowercase().contains(&q))
                .cloned()
                .collect()
        };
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
        self.columns_view.profile = self
            .view
            .get_columns()
            .iter()
            .map(|col| {
                let name = col.name().to_string();
                let dtype = col.dtype().to_string();
                let count = col.len();
                let null_count = col.null_count();
                let unique = col.as_materialized_series().n_unique().unwrap_or(0);
                // The value as the table shows it: text without quotes, a date as a date.
                let min = col
                    .min_reduce()
                    .ok()
                    .map(|s| s.value().str_value().to_string())
                    .unwrap_or_default();
                let max = col
                    .max_reduce()
                    .ok()
                    .map(|s| s.value().str_value().to_string())
                    .unwrap_or_default();
                let dt = col.dtype();
                let numeric = dt.is_primitive_numeric() || matches!(dt, DataType::Decimal(_, _));
                let integer = dt.is_integer();
                let s = col.as_materialized_series();
                // A date has a mean as a count of days: not something to read, so numbers only.
                let (sum, mean, median) = if numeric {
                    (s.sum::<f64>().ok(), s.mean(), s.median())
                } else {
                    (None, None, None)
                };
                ColumnProfile {
                    name,
                    dtype,
                    count,
                    null_count,
                    unique,
                    sum,
                    min,
                    max,
                    mean,
                    median,
                    numeric,
                    integer,
                }
            })
            .collect();
        self.columns_view.query.clear();
        self.columns_view.searching = false;
        self.columns_view.filtered = (0..self.columns_view.profile.len()).collect();
        self.columns_view
            .state
            .select(if self.columns_view.filtered.is_empty() {
                None
            } else {
                Some(0)
            });
    }

    pub fn filter_columns_profile(&mut self) {
        let q = self.columns_view.query.to_lowercase();
        self.columns_view.filtered = if q.is_empty() {
            (0..self.columns_view.profile.len()).collect()
        } else {
            self.columns_view
                .profile
                .iter()
                .enumerate()
                .filter(|(_, p)| p.name.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .collect()
        };
        self.columns_view
            .state
            .select(if self.columns_view.filtered.is_empty() {
                None
            } else {
                Some(0)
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
            _ => false,
        }
    }

    pub fn plot_type_label(&self) -> &str {
        match self.plot.plot_type {
            PlotType::Line => "Line",
            PlotType::Bar => "Bar",
            PlotType::Histogram => "Histogram",
        }
    }

    pub fn clear_groupby(&mut self) {
        if !self.groupby.active {
            return;
        }
        self.cached_stats = None;
        self.viewport.row = 0;
        self.headers = self.groupby.saved_headers.clone();
        self.column_widths = self.groupby.saved_column_widths.clone();
        self.layout = std::mem::take(&mut self.groupby.saved_layout);
        self.layout.rebuild(self.headers.len());
        self.groupby.keys = Vec::new();
        self.groupby.aggs = HashMap::new();
        self.groupby.active = false;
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
