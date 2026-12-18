//! Map columns: text columns whose values are JSON objects.
//!
//! A result often carries a column of key and value pairs, so that one column can hold
//! what would otherwise be many. In the file such a value is one long line of
//! `{"k":"v",...}`. This module makes it readable at several distances:
//!
//! - one cell in the table: [`preview`] gives the first pairs, drawn as `k: v · k: v`;
//! - one map: the value viewer ([`crate::value_view`]) lists every key;
//! - every map of a column: [`read::read`] parses each map once and makes a typed
//!   column of every key; the [`KeyList`] popup shows the keys with their counts;
//! - a map as a folder of columns ([`fold`]): `(` shows its keys as columns in its
//!   place, `)` puts the map back. A key that holds maps opens the same way, one level
//!   deeper (`details.shipping.method`).

use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use polars::prelude::*;
use ratatui::{
    layout::{Constraint, Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Cell, Clear, Paragraph, Row, Table},
    Frame,
};
use serde::de::{Deserializer as _, MapAccess, Visitor};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub mod closed;
pub mod fold;
pub mod list;
pub mod read;
pub mod rows;

/// Rows looked at to decide whether a column holds maps.
const SAMPLE_ROWS: usize = 50;
/// Distinct values counted per key; past this the count is shown as `10000+`.
const MAX_DISTINCT: usize = 10_000;
/// Rows the wheel moves in the key list.
const WHEEL_ROWS: isize = 3;

/// A scalar as it is shown and compared: a string without its quotes, anything else as
/// JSON writes it. A nested map or list is its JSON text.
pub fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The first pairs of a map, in the order they are written, until their text reaches
/// `budget` characters. `None` when `text` is not a JSON object with at least one key.
///
/// The rest of the map is not read: a cell is drawn on every frame, and a map can be
/// very long.
pub fn preview(text: &str, budget: usize) -> Option<Vec<(String, String)>> {
    read_pairs(text, budget).map(|(pairs, _)| pairs)
}

/// [`preview`], and whether the reading stopped before the end of the map.
fn read_pairs(text: &str, budget: usize) -> Option<(Vec<(String, String)>, bool)> {
    struct First {
        budget: usize,
        pairs: Vec<(String, String)>,
    }
    /// The error that stops reading once enough pairs are in.
    const ENOUGH: &str = "enough";

    impl<'de> Visitor<'de> for &mut First {
        type Value = ();

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            let mut used = 0;
            while let Some(key) = map.next_key::<String>()? {
                let value = match map.next_value::<Value>()? {
                    Value::Object(inner) => format!("{{{}}}", counted(inner.len(), "key")),
                    Value::Array(items) => format!("[{}]", counted(items.len(), "item")),
                    scalar => value_text(&scalar),
                };
                // A key written twice has the value written last, as the reader and
                // the value viewer take it, in the place it was first written.
                if let Some(pair) = self.pairs.iter_mut().find(|(k, _)| *k == key) {
                    pair.1 = value;
                    continue;
                }
                used += key.chars().count() + value.chars().count() + 5;
                self.pairs.push((key, value));
                if used >= self.budget {
                    // Enough to fill the cell. Stop here, unless this was the last
                    // pair: then the map was read whole and nothing is left out.
                    return match map.next_key::<serde::de::IgnoredAny>()? {
                        Some(_) => Err(serde::de::Error::custom(ENOUGH)),
                        None => Ok(()),
                    };
                }
            }
            Ok(())
        }
    }

    if !text.trim_start().starts_with('{') {
        return None;
    }
    let mut first = First {
        budget,
        pairs: Vec::new(),
    };
    let mut reader = serde_json::Deserializer::from_str(text);
    let stopped = match reader.deserialize_map(&mut first) {
        Ok(()) => false,
        // Stopped on purpose: what was read so far is well formed.
        Err(e) if e.to_string().starts_with(ENOUGH) => true,
        Err(_) => return None,
    };
    (!first.pairs.is_empty()).then_some((first.pairs, stopped))
}

/// The top level of a map: its keys with their values as text. `None` when `text` is
/// not a JSON object.
pub fn pairs(text: &str) -> Option<Vec<(String, Value)>> {
    if !text.trim_start().starts_with('{') {
        return None;
    }
    match serde_json::from_str::<Value>(text).ok()? {
        Value::Object(map) => Some(map.into_iter().collect()),
        _ => None,
    }
}

/// Every pair of a map in the order the map writes them, a key written twice once, in
/// its first place, with the value written last (as the reader takes it). Whole numbers
/// too long for 64 bits are kept as text. `None` when `text` is not a JSON object.
pub fn ordered_pairs(text: &str) -> Option<Vec<(String, Value)>> {
    struct Ordered(Vec<(String, Value)>);

    impl<'de> Visitor<'de> for &mut Ordered {
        type Value = ();

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while let Some(key) = map.next_key::<String>()? {
                let value = map.next_value::<Value>()?;
                match self.0.iter_mut().find(|(k, _)| *k == key) {
                    Some(pair) => pair.1 = value,
                    None => self.0.push((key, value)),
                }
            }
            Ok(())
        }
    }

    if !text.trim_start().starts_with('{') {
        return None;
    }
    let json = read::long_numbers_as_text(text);
    let mut ordered = Ordered(Vec::new());
    let mut reader = serde_json::Deserializer::from_str(&json);
    reader.deserialize_map(&mut ordered).ok()?;
    reader.end().ok()?;
    Some(ordered.0)
}

/// `1 key`, `3 keys`, `1,204 items`.
fn counted(n: usize, what: &str) -> String {
    let n_text = crate::app::group_digits(&n.to_string());
    if n == 1 {
        format!("{n_text} {what}")
    } else {
        format!("{n_text} {what}s")
    }
}

/// `{1 key}`, `{3 keys}`: a map said by how many keys it has.
pub fn keys_count(n: usize) -> String {
    format!("{{{}}}", counted(n, "key"))
}

/// A list in brackets (a JSON array, or `[a, b]`) too long for `width` cells, said by
/// how many items it has: `[3 items]` (cut with `…` when even that does not fit).
/// `None` when the text is not a list or fits as it is, flat on one line.
pub fn list_line(text: &str, width: usize) -> Option<String> {
    list::list_line(text, width, &list::ListForm::Brackets)
}

/// A JSON list: `["gift","rush"]`.
pub(crate) fn is_list(text: &str) -> bool {
    text.trim_start().starts_with('[')
        && serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_array())
}

/// A map with no keys: `{}`, `{ }`.
pub fn is_empty_map(text: &str) -> bool {
    text.trim()
        .strip_prefix('{')
        .and_then(|t| t.strip_suffix('}'))
        .is_some_and(|inside| inside.trim().is_empty())
}

/// The empty cells of a map column: the empty ones, and the maps with no key (`{}`).
pub fn empty_maps(series: &Series) -> usize {
    let empty = series
        .str()
        .map(|t| t.into_iter().flatten().filter(|v| is_empty_map(v)).count())
        .unwrap_or(0);
    series.null_count() + empty
}

/// Whether a column holds maps: a text column where nearly every value of a sample is a
/// JSON object with a key. The sample skips empty cells and empty maps (`{}`), so where
/// they stand in the column changes nothing; a column whose filled cells are all `{}`
/// holds maps.
pub fn is_map_column(column: &Column) -> bool {
    let series = column.as_materialized_series();
    let Ok(text) = series.str() else {
        return false;
    };
    let mut empty = false;
    let sample: Vec<&str> = text
        .into_iter()
        .flatten()
        .filter(|t| {
            let skip = is_empty_map(t);
            empty |= skip;
            !skip && !t.trim().is_empty()
        })
        .take(SAMPLE_ROWS)
        .collect();
    if sample.is_empty() {
        return empty;
    }
    let with_keys = sample.iter().filter(|t| preview(t, 1).is_some()).count();
    with_keys * 10 >= sample.len() * 9
}

/// What a text column holds, decided once over the loaded table
/// ([`crate::app::App::nested`]), so a sort or a filter of the view never changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nested {
    Map,
    List,
    Plain,
}

/// What `column` holds: maps ([`is_map_column`]), else lists
/// ([`list::is_list_series`]), else neither.
pub fn nested_of(column: &Column) -> Nested {
    if is_map_column(column) {
        Nested::Map
    } else if list::is_list_series(column.as_materialized_series()) {
        Nested::List
    } else {
        Nested::Plain
    }
}

/// The name of the column of `key` in the map `map`: `map.key`, or `map["key"]` when the
/// key is not a plain word (it is empty, or holds a dot, a blank, a slash, a quote or a
/// bracket, or it is `…`, which would be the name of the map's other keys), so that a
/// name always reads back as one path.
pub fn key_name(map: &str, key: &str) -> String {
    let odd = |c: char| matches!(c, '.' | '/' | '"' | '\'' | '[' | ']') || c.is_whitespace();
    if key.is_empty() || key == "…" || key.chars().any(odd) {
        quoted_key_name(map, key)
    } else {
        format!("{map}.{key}")
    }
}

/// The name of the column of the key at `path` below `map`, each step spelled as
/// [`key_name`] spells it: `details.shipping.method`.
pub fn key_path_shown(map: &str, path: &[String]) -> String {
    path.iter()
        .fold(map.to_string(), |name, key| key_name(&name, key))
}

/// `map["key"]`: the spelling of a key that is not a plain word, and of a key whose
/// plain name a column of the table already has.
pub fn quoted_key_name(map: &str, key: &str) -> String {
    let quoted = serde_json::to_string(key).unwrap_or_else(|_| format!("\"{key}\""));
    format!("{map}[{quoted}]")
}

/// The ways a key path can be split into a column and the keys below it, the longest
/// column first: `details.shipping.method` is `details.shipping` then `method`, or
/// `details` then `shipping`, `method`; `details["gift wrap"]` is `details` then
/// `gift wrap`. A key after a dot runs to the next dot or bracket; a key in brackets is
/// a JSON string, as [`key_name`] writes an odd key.
pub fn split_path(name: &str) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    for (at, c) in name.char_indices().rev() {
        if at == 0 || !matches!(c, '.' | '[') {
            continue;
        }
        if let Some(keys) = path_keys(&name[at..]) {
            found.push((name[..at].to_string(), keys));
        }
    }
    found
}

/// The keys of `.shipping.method` or `["gift wrap"].note`; `None` when the text is not
/// such a run of keys.
fn path_keys(mut rest: &str) -> Option<Vec<String>> {
    let mut keys = Vec::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            if end == 0 {
                return None;
            }
            keys.push(after[..end].to_string());
            rest = &after[end..];
        } else {
            // A JSON string in brackets.
            let after = rest.strip_prefix('[')?;
            let mut stream = serde_json::Deserializer::from_str(after).into_iter::<String>();
            let key = stream.next()?.ok()?;
            let used = stream.byte_offset();
            rest = after[used..].strip_prefix(']')?;
            keys.push(key);
        }
    }
    (!keys.is_empty()).then_some(keys)
}

/// Where a column comes from, as the query that sent the table has it: what `W` writes
/// for a filter on it, and what `D` looks for in another tab.
#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// A column of the query, by its name.
    Plain,
    /// A key of a map column of the query: the map, and the keys from it down to the
    /// value (`["shipping", "method"]`).
    Key { map: String, path: Vec<String> },
    /// Made here and held by no column of the query (a `map.…` column, a column `L`
    /// made, a key of one of those), and why.
    Made(String),
}

/// What a rows tab ([`rows`]) knows of a column it took from its source, or made: the
/// source's columns are plain columns of the new table, and only this says that one
/// was a key of a map, or made by hand.
#[derive(Debug, Clone, PartialEq)]
pub struct Carried {
    pub origin: Origin,
    /// It was a key column, so a filter on it says `has` and `no`.
    pub key: bool,
}

/// The name of the column holding the keys of `map` that `(` did not open.
pub fn rest_name(map: &str) -> String {
    format!("{map}.…")
}

/// One map opened as columns: the map's place in the table holds these instead.
#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    /// The column opened: a map column, a key column that holds maps, or a `map.…`
    /// column.
    pub map: String,
    /// The columns shown in its place, in order: its keys, then the `map.…` column
    /// when some keys were left in it.
    pub columns: Vec<String>,
    /// How many of `columns` are keys.
    pub keys: usize,
}

/// What a map is read for: what to do once its read is in.
#[derive(Debug, Clone, PartialEq)]
pub enum Then {
    /// `(`: open it.
    Open,
    /// `u`: show its keys.
    Keys,
    /// `c` in the value viewer: make the key at this path a column.
    Path(Vec<String>),
    /// The column list: draw its line. Never waits for its turn: the list asks again.
    List,
    /// `f`, `s`, `b` or `D` on the closed map: ask which key.
    Pick(Pick),
    /// `p` on the closed map: its keys as bars.
    Chart,
}

/// What a key is picked for: the column command pressed on a closed map, which then
/// runs on the key's column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// `f`: the filter prompt.
    Filter,
    /// `s`: sort by it.
    Sort,
    /// `b`: a key of the group-by.
    Group,
    /// `D`: compare with another tab.
    Compare,
}

impl Pick {
    /// What the list is for, in its title: `Filter on which key of details`.
    fn asks(self) -> &'static str {
        match self {
            Pick::Filter => "Filter on",
            Pick::Sort => "Sort by",
            Pick::Group => "Group by",
            Pick::Compare => "Compare on",
        }
    }

    /// What `Enter` does, for the key bar.
    pub fn verb(self) -> &'static str {
        match self {
            Pick::Filter => "Filter on it",
            Pick::Sort => "Sort by it",
            Pick::Group => "Group by it",
            Pick::Compare => "Compare on it",
        }
    }
}

/// A map being read off the screen's thread.
pub struct Job {
    /// The map column.
    pub name: String,
    pub rx: std::sync::mpsc::Receiver<read::MapRead>,
}

/// The maps of a table: what was read, what is open.
pub struct MapsState {
    /// What the reader found in each map column, by the column's name. Kept for the
    /// life of the tab, so opening, closing and undoing read nothing again.
    pub reads: HashMap<String, Arc<read::MapRead>>,
    /// The read running off the screen's thread, if any: one at a time.
    pub job: Option<Job>,
    /// What was asked of maps not read yet, by the map's name, in the order it was
    /// asked: done once its read is in, or dropped when the column is no longer drawn
    /// then.
    pub waiting: Vec<(String, Then)>,
    /// The maps open as columns, in the order they were opened.
    pub folders: Vec<Folder>,
    /// The `map.…` columns: name → the map and the keys it holds.
    pub rest: HashMap<String, (String, Vec<String>)>,
    /// A map whose text is longer than this is read off the screen's thread.
    pub background_from: usize,
}

impl Default for MapsState {
    fn default() -> Self {
        Self {
            reads: HashMap::new(),
            job: None,
            waiting: Vec::new(),
            folders: Vec::new(),
            rest: HashMap::new(),
            background_from: crate::config::MAP_READ_BACKGROUND_BYTES,
        }
    }
}

/// What the values under a key are: the type of the key's column, as the reader made
/// it, with a text column of maps or of lists named for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyType {
    Number,
    #[default]
    Text,
    Flag,
    Map,
    List,
}

impl KeyType {
    pub fn word(self) -> &'static str {
        match self {
            KeyType::Number => "number",
            KeyType::Text => "text",
            KeyType::Flag => "flag",
            KeyType::Map => "map",
            KeyType::List => "list",
        }
    }

    /// The type of a key column: numbers and flags by the column's type; a text
    /// column of maps as [`is_map_column`] (and the column list) sees one, and a text
    /// column whose values are JSON lists holds lists. Text in braces that is not
    /// JSON (`{template}`) is text.
    pub fn of(column: &Column) -> KeyType {
        let series = column.as_materialized_series();
        let dtype = series.dtype();
        if dtype.is_primitive_numeric() {
            return KeyType::Number;
        }
        if *dtype == DataType::Boolean {
            return KeyType::Flag;
        }
        let Ok(text) = series.str() else {
            return KeyType::Text;
        };
        if is_map_column(column) {
            return KeyType::Map;
        }
        let mut sample = text.into_iter().flatten().take(SAMPLE_ROWS).peekable();
        if sample.peek().is_some() && sample.all(is_list) {
            KeyType::List
        } else {
            KeyType::Text
        }
    }

    /// The type of one JSON value under a key, as the reader would type it: a
    /// number written as text is a number.
    pub(crate) fn of_value(value: &Value) -> Option<KeyType> {
        Some(match value {
            Value::Null => return None,
            Value::String(s) if s.is_empty() => return None,
            Value::Bool(_) => KeyType::Flag,
            Value::Number(_) => KeyType::Number,
            Value::Object(_) => KeyType::Map,
            Value::Array(_) => KeyType::List,
            Value::String(s) if s == "true" || s == "false" => KeyType::Flag,
            Value::String(s) if read::is_number_text(s) => KeyType::Number,
            Value::String(s) if pairs(s).is_some() || is_empty_map(s) => KeyType::Map,
            Value::String(s) if is_list(s) => KeyType::List,
            Value::String(_) => KeyType::Text,
        })
    }

    /// The type of a key over two sets of its values: the same, or text.
    fn and(seen: Option<KeyType>, other: KeyType) -> KeyType {
        match seen {
            None => other,
            Some(t) if t == other => t,
            Some(_) => KeyType::Text,
        }
    }
}

/// One key of a map column, over all the rows looked at.
#[derive(Debug, Clone, PartialEq)]
pub struct KeySummary {
    pub key: String,
    /// Rows whose map has a value under the key: not `null`, not an empty text. A key
    /// that is always `null` or empty is listed with 0.
    pub rows: usize,
    /// Different values under the key, counted up to [`MAX_DISTINCT`].
    pub distinct: usize,
    /// The value seen most often, and in how many rows.
    pub top: String,
    pub top_rows: usize,
    /// What its values are.
    pub kind: KeyType,
}

/// What [`summarize`] found in a column.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Summary {
    /// Most frequent key first; keys with the same count in alphabetical order.
    pub keys: Vec<KeySummary>,
    /// Rows looked at, empty ones included.
    pub rows: usize,
    /// Rows whose value is a map.
    pub maps: usize,
}

/// Count the keys of every map in a column: every key found, and under each the rows
/// with a value that is not `null` and not an empty text, as [`read::MapRead`] counts.
pub fn summarize<'a>(values: impl Iterator<Item = Option<&'a str>>) -> Summary {
    type Found = (usize, HashMap<String, usize>, Option<KeyType>);
    let mut found: HashMap<String, Found> = HashMap::new();
    let mut summary = Summary::default();
    for value in values {
        summary.rows += 1;
        let Some(map) = value.and_then(pairs) else {
            continue;
        };
        summary.maps += 1;
        for (key, value) in map {
            let (rows, values, kind) = found.entry(key).or_default();
            let Some(this) = KeyType::of_value(&value) else {
                continue;
            };
            *kind = Some(KeyType::and(*kind, this));
            *rows += 1;
            let text = value_text(&value);
            if values.len() < MAX_DISTINCT || values.contains_key(&text) {
                *values.entry(text).or_default() += 1;
            }
        }
    }
    summary.keys = found
        .into_iter()
        .map(|(key, (rows, values, kind))| {
            // The most common value; the smallest text among equals, so it is stable.
            let (top, top_rows) = values
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
                .map(|(v, n)| (v.clone(), *n))
                .unwrap_or_default();
            KeySummary {
                key,
                rows,
                distinct: values.len(),
                top,
                top_rows,
                kind: kind.unwrap_or_default(),
            }
        })
        .collect();
    summary
        .keys
        .sort_by(|a, b| b.rows.cmp(&a.rows).then_with(|| a.key.cmp(&b.key)));
    summary
}

/// What a key or a click in the key list asks of the caller.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    /// Add this key as a column and open its values to tick and filter by.
    Values(String),
    /// Add these keys as columns.
    AddColumns(Vec<String>),
    /// The key was picked for this command: run it on the key's column.
    Picked(Pick, String),
    /// Chart this key, as `p` charts its column.
    Chart(String),
    /// Copy the text; the words say what was copied.
    Copy(String, String),
    /// Say this in the bottom line.
    Say(String),
    /// Open the map as rows (`L`), in a new tab.
    Rows,
}

/// The keys of a map column: the popup `u` opens on such a column.
pub struct KeyList {
    /// The map column, as an index into the table's columns, and its name.
    pub column: usize,
    pub name: String,
    summary: Summary,
    /// Keys left after narrowing with `/`, as indexes into `summary.keys`.
    shown: Vec<usize>,
    pub query: String,
    pub searching: bool,
    cursor: usize,
    scroll: usize,
    /// Keys ticked with Space, to add several as columns at once.
    pub ticked: HashSet<String>,
    /// Opened by `f`, `s` or `b` on the closed map to pick one key: typing narrows,
    /// `Enter` picks, `Esc` leaves.
    pub pick: Option<Pick>,
    page: usize,
    /// Where the popup and its rows were drawn, for the mouse.
    pub popup: Rect,
    list: Rect,
}

impl KeyList {
    pub fn new(column: usize, name: String, summary: Summary) -> Self {
        let shown = (0..summary.keys.len()).collect();
        Self {
            column,
            name,
            summary,
            shown,
            query: String::new(),
            searching: false,
            cursor: 0,
            scroll: 0,
            ticked: HashSet::new(),
            pick: None,
            page: 1,
            popup: Rect::default(),
            list: Rect::default(),
        }
    }

    /// The list in pick-one mode, for `pick`: typed into at once.
    pub fn picking(column: usize, name: String, summary: Summary, pick: Pick) -> Self {
        Self {
            pick: Some(pick),
            searching: true,
            ..Self::new(column, name, summary)
        }
    }

    /// Keys in pick-one mode: every character narrows, `Enter` picks, `Esc` leaves.
    fn pick_key(&mut self, pick: Pick, key: &KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Esc => return Outcome::Close,
            KeyCode::Enter => {
                return match self.current() {
                    Some(k) => Outcome::Picked(pick, k.key.clone()),
                    None => Outcome::Say(format!(" ✗ No key of {} holds that ", self.name)),
                }
            }
            KeyCode::Down => self.move_by(1),
            KeyCode::Up => self.move_by(-1),
            KeyCode::PageDown => self.move_by(self.page.max(1) as isize),
            KeyCode::PageUp => self.move_by(-(self.page.max(1) as isize)),
            KeyCode::Backspace => {
                self.query.pop();
                self.narrow();
            }
            KeyCode::Char(c) => {
                self.query.push(c);
                self.narrow();
            }
            _ => {}
        }
        Outcome::Stay
    }

    /// The keys that hold the query: the key as typed first, then the keys that start
    /// with it, then the others, the most rows first in each.
    fn narrow(&mut self) {
        let keys = self.summary.keys.iter().map(|k| k.key.as_str());
        self.shown = crate::app::narrowed(keys, &self.query);
        self.cursor = 0;
        self.scroll = 0;
    }

    /// The key under the cursor.
    pub fn current(&self) -> Option<&KeySummary> {
        self.summary.keys.get(*self.shown.get(self.cursor)?)
    }

    fn move_by(&mut self, rows: isize) {
        let last = self.shown.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(rows).min(last);
    }

    /// Tick the key under the cursor, or untick it, and step down.
    fn tick(&mut self) {
        if let Some(key) = self.current().map(|k| k.key.clone()) {
            if !self.ticked.remove(&key) {
                self.ticked.insert(key);
            }
        }
    }

    /// Tick every key that is listed, or none when they all are.
    fn tick_all(&mut self) {
        let listed: Vec<String> = self
            .shown
            .iter()
            .map(|&i| self.summary.keys[i].key.clone())
            .collect();
        if listed.iter().all(|k| self.ticked.contains(k)) {
            for key in &listed {
                self.ticked.remove(key);
            }
        } else {
            self.ticked.extend(listed);
        }
    }

    /// The ticked keys in the order of the list, or the key under the cursor.
    fn chosen(&self) -> Vec<String> {
        let ticked: Vec<String> = self
            .summary
            .keys
            .iter()
            .filter(|k| self.ticked.contains(&k.key))
            .map(|k| k.key.clone())
            .collect();
        if ticked.is_empty() {
            self.current().map(|k| k.key.clone()).into_iter().collect()
        } else {
            ticked
        }
    }

    pub fn is_typing(&self) -> bool {
        self.searching
    }

    /// The keys as a Markdown table, with what the list shows of each: the ticked keys,
    /// else the ones listed. Returns the text and how many keys it holds.
    pub fn markdown(&self) -> (String, usize) {
        let picked: Vec<&KeySummary> = if self.ticked.is_empty() {
            self.shown.iter().map(|&i| &self.summary.keys[i]).collect()
        } else {
            self.summary
                .keys
                .iter()
                .filter(|k| self.ticked.contains(&k.key))
                .collect()
        };
        let clean = |s: &str| s.replace(['\n', '\r', '\t'], " ").replace('|', "\\|");
        let maps = self.summary.maps;
        let mut out = vec![
            format!(
                "| key of {} | type | rows | share of rows with a map | different values | most common |",
                clean(&self.name)
            ),
            "| --- | --- | ---: | ---: | ---: | --- |".to_string(),
        ];
        for key in &picked {
            let share = if maps == 0 {
                0.0
            } else {
                key.rows as f64 * 100.0 / maps as f64
            };
            let distinct = if key.distinct >= MAX_DISTINCT {
                format!("{MAX_DISTINCT}+")
            } else {
                key.distinct.to_string()
            };
            out.push(format!(
                "| {} | {} | {} | {share:.1}% | {distinct} | {} ({}) |",
                clean(&key.key),
                key.kind.word(),
                crate::app::group_digits(&key.rows.to_string()),
                clean(&key.top),
                key.top_rows
            ));
        }
        (out.join("\n"), picked.len())
    }

    /// `M`: the keys as a Markdown table, capped as the table's Markdown copy is.
    fn copy_markdown(&self) -> Outcome {
        let (text, n) = self.markdown();
        if n == 0 {
            return Outcome::Say(" ✗ Nothing to copy: no key is listed ".to_string());
        }
        if n > crate::config::MAX_MARKDOWN_ROWS {
            return Outcome::Say(format!(
                " ✗ {n} keys is too long for a note: tick the ones to copy, or narrow with / "
            ));
        }
        let keys = if n == 1 { "key" } else { "keys" };
        let what = if !self.ticked.is_empty() {
            format!("{n} ticked {keys} of {}", self.name)
        } else if !self.query.is_empty() {
            format!("{n} {keys} of {} holding “{}”", self.name, self.query)
        } else {
            format!("{n} {keys} of {}", self.name)
        };
        Outcome::Copy(text, format!("{what} as a Markdown table"))
    }

    pub fn handle_key(&mut self, key: &KeyEvent) -> Outcome {
        if let Some(pick) = self.pick {
            return self.pick_key(pick, key);
        }
        if self.searching {
            match key.code {
                KeyCode::Esc => {
                    self.searching = false;
                    self.query.clear();
                    self.narrow();
                }
                KeyCode::Enter => self.searching = false,
                // Space is a character here, so Tab ticks while typing.
                KeyCode::Tab => self.tick(),
                KeyCode::Down => self.move_by(1),
                KeyCode::Up => self.move_by(-1),
                KeyCode::Backspace => {
                    self.query.pop();
                    self.narrow();
                }
                KeyCode::Char(c) => {
                    self.query.push(c);
                    self.narrow();
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        let page = self.page.max(1) as isize;
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.move_by(isize::MAX),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char(' ') => self.tick(),
            KeyCode::Char('a') => self.tick_all(),
            KeyCode::Enter => {
                if let Some(key) = self.current() {
                    return Outcome::Values(key.key.clone());
                }
            }
            KeyCode::Char('y') => {
                if let Some(key) = self.current() {
                    let what = format!("{} — key of {}", key_shown(&key.key), self.name);
                    return Outcome::Copy(key.key.clone(), what);
                }
            }
            KeyCode::Char('M') => return self.copy_markdown(),
            KeyCode::Char('p') => {
                if let Some(key) = self.current() {
                    return Outcome::Chart(key.key.clone());
                }
            }
            KeyCode::Char('f') => {
                if let Some(key) = self.current() {
                    return Outcome::Picked(Pick::Filter, key.key.clone());
                }
            }
            KeyCode::Char('c') => {
                let keys = self.chosen();
                if !keys.is_empty() {
                    return Outcome::AddColumns(keys);
                }
            }
            KeyCode::Char('L') => return Outcome::Rows,
            // Esc (and q) first undoes the narrowing, then closes.
            KeyCode::Esc | KeyCode::Char('q') if !self.query.is_empty() => {
                self.query.clear();
                self.narrow();
            }
            KeyCode::Esc | KeyCode::Char('u') | KeyCode::Char('q') => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    /// Returns the outcome and whether anything changed on screen.
    pub fn handle_mouse(&mut self, mouse: &MouseEvent) -> (Outcome, bool) {
        let at = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollDown => self.move_by(WHEEL_ROWS),
            MouseEventKind::ScrollUp => self.move_by(-WHEEL_ROWS),
            MouseEventKind::Down(MouseButton::Left) if !self.popup.contains(at) => {
                return (Outcome::Close, true)
            }
            // A click ticks the key, as it ticks a value in the value list.
            MouseEventKind::Down(MouseButton::Left) if self.list.contains(at) => {
                let row = self.scroll + (mouse.row - self.list.y) as usize;
                // Picking one key: the click picks it.
                if let (Some(pick), true) = (self.pick, row < self.shown.len()) {
                    self.cursor = row;
                    let key = self.summary.keys[self.shown[row]].key.clone();
                    return (Outcome::Picked(pick, key), true);
                }
                if row < self.shown.len() {
                    self.cursor = row;
                    self.tick();
                    self.cursor = row;
                }
            }
            _ => return (Outcome::Stay, false),
        }
        (Outcome::Stay, true)
    }

    pub fn render(&mut self, frame: &mut Frame, theme: &Theme, area: Rect) {
        let width = area.width.saturating_sub(4).clamp(40, 110);
        // Borders, the column names, and one line of keys at the bottom.
        let height = (self.shown.len() as u16 + 4).clamp(6, area.height.saturating_sub(2).max(6));
        let popup = Rect {
            x: area.x + area.width.saturating_sub(width) / 2,
            y: area.y + area.height.saturating_sub(height) / 2,
            width: width.min(area.width),
            height: height.min(area.height),
        };
        self.popup = popup;
        self.page = popup.height.saturating_sub(4).max(1) as usize;
        self.list = Rect {
            x: popup.x + 1,
            y: popup.y + 2,
            width: popup.width.saturating_sub(2),
            height: self.page as u16,
        };
        self.cursor = self.cursor.min(self.shown.len().saturating_sub(1));
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + self.page {
            self.scroll = self.cursor + 1 - self.page;
        }

        frame.render_widget(Clear, popup);
        let maps = self.summary.maps;
        let digits = |n: usize| crate::app::group_digits(&n.to_string());
        let counted = if self.query.is_empty() {
            counted(self.summary.keys.len(), "key")
        } else {
            format!(
                "{} of {}",
                digits(self.shown.len()),
                counted(self.summary.keys.len(), "key")
            )
        };
        let title = match self.pick {
            Some(pick) => format!(
                " {} which key of {} · {} · {} with a map ",
                pick.asks(),
                self.name,
                counted,
                counted_rows(maps)
            ),
            None => format!(
                " Keys of {} · {} · {} with a map ",
                self.name,
                counted,
                counted_rows(maps)
            ),
        };
        let block = Block::default()
            .title(title)
            .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.info))
            .style(Style::default().bg(theme.bg_alt).fg(theme.fg));
        frame.render_widget(block, popup);

        let head = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);
        let header = Row::new([
            Cell::from(""),
            Cell::from("Key").style(head),
            Cell::from("Type").style(head),
            Cell::from(Line::from("Rows").right_aligned()).style(head),
            Cell::from(Line::from("Share").right_aligned()).style(head),
            Cell::from(Line::from("Values").right_aligned()).style(head),
            Cell::from("Most common").style(head),
        ]);
        let rows: Vec<Row> = self
            .shown
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(self.page)
            .map(|(i, &index)| {
                let key = &self.summary.keys[index];
                let share = if maps == 0 {
                    0.0
                } else {
                    key.rows as f64 * 100.0 / maps as f64
                };
                let distinct = if key.distinct >= MAX_DISTINCT {
                    format!("{}+", digits(MAX_DISTINCT))
                } else {
                    digits(key.distinct)
                };
                // Picking one key, there is nothing to tick.
                let mark = match (self.pick, self.ticked.contains(&key.key)) {
                    (Some(_), _) => "",
                    (None, true) => "[x]",
                    (None, false) => "[ ]",
                };
                let row = Row::new([
                    Cell::from(mark).style(Style::default().fg(theme.fg_dim)),
                    Cell::from(key_shown(&key.key).into_owned()),
                    Cell::from(key.kind.word()).style(Style::default().fg(theme.fg_dim)),
                    Cell::from(Line::from(digits(key.rows)).right_aligned()),
                    Cell::from(Line::from(format!("{share:.0}%")).right_aligned()),
                    Cell::from(Line::from(distinct).right_aligned()),
                    Cell::from(format!("{} ({})", key.top, digits(key.top_rows)))
                        .style(Style::default().fg(theme.fg_dim)),
                ]);
                if i == self.cursor {
                    row.style(Style::default().bg(theme.bg_sel))
                } else {
                    row
                }
            })
            .collect();
        let table = Table::new(
            rows,
            [
                Constraint::Length(3),
                Constraint::Min(16),
                Constraint::Length(6),
                Constraint::Length(10),
                Constraint::Length(6),
                Constraint::Length(7),
                Constraint::Min(20),
            ],
        )
        .header(header);
        let table_area = Rect {
            y: popup.y + 1,
            height: self.page as u16 + 1,
            ..self.list
        };
        frame.render_widget(table, table_area);

        // State only: the keys are in the key bar below.
        let hint = if self.pick.is_some() {
            format!(" type to narrow: {}_ ", self.query)
        } else if self.searching {
            format!(" / {}_ ", self.query)
        } else {
            match self.ticked.len() {
                0 => String::new(),
                n => format!(" {n} ticked "),
            }
        };
        let hint_area = Rect {
            x: popup.x + 1,
            y: popup.y + popup.height.saturating_sub(2),
            width: popup.width.saturating_sub(2),
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(hint).style(Style::default().fg(theme.fg_dim).bg(theme.bg_alt)),
            hint_area,
        );
    }
}

/// `1 row`, `2,000 rows`.
fn counted_rows(n: usize) -> String {
    counted(n, "row")
}

/// A key as it is drawn or listed: an empty key is `""`, so it is never taken for a
/// map with no entries or an empty cell.
pub fn key_shown(key: &str) -> std::borrow::Cow<'_, str> {
    match key {
        "" => std::borrow::Cow::Borrowed("\"\""),
        key => std::borrow::Cow::Borrowed(key),
    }
}

/// The spans of a map cell cut to `width` cells: `key: value · key: value …`, with the
/// keys dimmed. `None` when the text is not a map.
pub fn cell_line(text: &str, width: usize, theme: &Theme) -> Option<Line<'static>> {
    let (pairs, more) = read_pairs(text, width + 1)?;
    let key_style = Style::default().fg(theme.fg_dim);
    let last = pairs.len() - 1;
    let mut parts: Vec<(String, Style)> = Vec::new();
    for (i, (key, value)) in pairs.into_iter().enumerate() {
        parts.push((format!("{}: ", key_shown(&key)), key_style));
        parts.push((value, Style::default()));
        if i < last {
            parts.push((" · ".to_string(), key_style));
        }
    }
    let total: usize = parts.iter().map(|(text, _)| text.chars().count()).sum();
    if total <= width && !more {
        return Some(Line::from(
            parts
                .into_iter()
                .map(|(text, style)| Span::styled(text, style))
                .collect::<Vec<_>>(),
        ));
    }
    // What does not fit ends in the mark, as any cut value does: the mark takes the
    // last cell of the column.
    let keep = width.saturating_sub(1);
    let mut spans = Vec::new();
    let mut used = 0;
    for (text, style) in parts {
        let room = keep - used;
        if room == 0 {
            break;
        }
        let part: String = text.chars().take(room).collect();
        used += part.chars().count();
        spans.push(Span::styled(part, style));
    }
    if width > 0 {
        spans.push(Span::styled("…", key_style));
    }
    Some(Line::from(spans))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_path_splits_into_a_column_and_its_keys_longest_column_first() {
        let keys = |ks: &[&str]| ks.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        assert_eq!(
            split_path("details.shipping.method"),
            [
                ("details.shipping".to_string(), keys(&["method"])),
                ("details".to_string(), keys(&["shipping", "method"])),
            ]
        );
        assert_eq!(
            split_path(r#"details["gift wrap"]"#),
            [("details".to_string(), keys(&["gift wrap"]))]
        );
        // Every split is offered; only one whose column is in the table is used.
        let odd = split_path(r#"order details["a.b"].note"#);
        assert_eq!(
            odd[0],
            (r#"order details["a.b"]"#.to_string(), keys(&["note"]))
        );
        assert_eq!(
            odd.last().unwrap(),
            &("order details".to_string(), keys(&["a.b", "note"]))
        );
        assert_eq!(
            split_path(r#"d["say \"hi\""]"#),
            [("d".to_string(), keys(&["say \"hi\""]))]
        );
        // Not a run of keys: an empty key, an open bracket, a bracket not a JSON string.
        assert!(split_path("details.").is_empty());
        assert!(split_path("details..x")
            .iter()
            .all(|(m, _)| m == "details."));
        assert!(split_path("details[x]").is_empty());
        assert!(split_path(r#"details["x""#).is_empty());
        assert!(split_path("plain").is_empty());
        // Every name a key column gets reads back as its path.
        for key in ["total", "gift wrap", "a.b", "", "…", "x\"y", "P-0001"] {
            let name = key_name("details", key);
            assert!(
                split_path(&name).contains(&("details".to_string(), vec![key.to_string()])),
                "{name}"
            );
        }
        assert_eq!(
            key_path_shown("details", &keys(&["shipping", "the box"])),
            r#"details.shipping["the box"]"#
        );
    }
    use crossterm::event::KeyModifiers;
    use ratatui::{backend::TestBackend, Terminal};

    const MAPS: [Option<&str>; 6] = [
        Some(r#"{"plan":"pro","count":"1200","mode":"dark"}"#),
        Some(r#"{"plan":"pro","count":"80"}"#),
        Some(r#"{"plan":"basic","count":"80","extra":{"a":1}}"#),
        None,
        Some("not a map"),
        Some(r#"{"plan":"team"}"#),
    ];

    #[test]
    fn preview_reads_the_first_pairs_and_stops_when_it_has_enough() {
        let text =
            r#"{"plan":"pro","stats":{"a":1,"b":2},"tags":[1,2,3],"n":7,"ok":true,"none":null}"#;
        let all = preview(text, 1000).unwrap();
        let shown: Vec<(&str, &str)> = all.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(
            shown,
            [
                ("plan", "pro"),
                ("stats", "{2 keys}"),
                ("tags", "[3 items]"),
                ("n", "7"),
                ("ok", "true"),
                ("none", "null"),
            ]
        );
        // A small budget stops after the first pair, and never reads the broken end.
        let broken = r#"{"plan":"pro","x": <<<not json"#;
        assert_eq!(preview(broken, 5).unwrap().len(), 1);
        assert_eq!(preview(broken, 1000), None);
    }

    #[test]
    fn a_key_written_twice_is_drawn_once_with_its_last_value() {
        let text = r#"{"channel":"web","items":2,"channel":"app"}"#;
        let pairs = preview(text, 100).unwrap();
        assert_eq!(
            pairs,
            [
                ("channel".to_string(), "app".to_string()),
                ("items".to_string(), "2".to_string())
            ]
        );
        let read = read::read(&StringChunked::new("m".into(), [text]));
        let channel = read.column("channel").unwrap().str().unwrap().get(0);
        assert_eq!(channel, Some("app"));
    }

    #[test]
    fn only_a_json_object_with_keys_is_a_map() {
        for text in ["", "plain", "[1,2]", "{}", "{not json}", "42", r#""{}""#] {
            assert_eq!(preview(text, 100), None, "{text}");
        }
        assert!(preview(r#"  {"a":1}"#, 100).is_some());
    }

    #[test]
    fn a_column_is_a_map_column_when_nearly_all_its_values_are_maps() {
        let maps = Column::new("m".into(), [Some(r#"{"a":1}"#), None, Some(r#"{"b":2}"#)]);
        assert!(is_map_column(&maps));
        let mixed = Column::new("m".into(), [r#"{"a":1}"#, "text", "more text"]);
        assert!(!is_map_column(&mixed));
        let numbers = Column::new("n".into(), [1i64, 2]);
        assert!(!is_map_column(&numbers));
        let empty = Column::new("e".into(), [None::<&str>]);
        assert!(!is_map_column(&empty));
    }

    #[test]
    fn the_summary_counts_keys_over_the_rows_that_hold_a_map() {
        let summary = summarize(MAPS.into_iter());
        assert_eq!((summary.rows, summary.maps), (6, 4));
        let keys: Vec<(&str, usize, usize, &str, usize)> = summary
            .keys
            .iter()
            .map(|k| {
                (
                    k.key.as_str(),
                    k.rows,
                    k.distinct,
                    k.top.as_str(),
                    k.top_rows,
                )
            })
            .collect();
        assert_eq!(
            keys,
            [
                ("plan", 4, 3, "pro", 2),
                ("count", 3, 2, "80", 2),
                ("extra", 1, 1, r#"{"a":1}"#, 1),
                ("mode", 1, 1, "dark", 1),
            ]
        );
    }

    #[test]
    fn the_summary_counts_rows_with_a_value_as_the_reader_does() {
        let maps = [
            Some(r#"{"a":1,"coupon":null}"#),
            Some(r#"{"a":2,"coupon":""}"#),
            Some(r#"{"a":3,"coupon":"SPRING"}"#),
            Some(r#"{"a":4,"gift":null}"#),
        ];
        let rows = |summary: &Summary| -> Vec<(String, usize)> {
            summary
                .keys
                .iter()
                .map(|k| (k.key.clone(), k.rows))
                .collect()
        };
        let counted = summarize(maps.into_iter());
        let expected = [
            ("a".to_string(), 4),
            ("coupon".to_string(), 1),
            ("gift".to_string(), 0),
        ];
        assert_eq!(rows(&counted), expected);
        let read = read::read(&StringChunked::new("m".into(), maps));
        assert_eq!(rows(&read.summary(None).unwrap()), expected);
    }

    #[test]
    fn a_key_becomes_a_column_with_empty_cells_where_it_is_missing() {
        let text = StringChunked::new("attrs".into(), MAPS);
        let read = read::read(&text);
        let plan = read.column("plan").unwrap();
        assert_eq!(plan.dtype(), &DataType::String);
        let values: Vec<Option<&str>> = plan.str().unwrap().into_iter().collect();
        assert_eq!(
            values,
            [
                Some("pro"),
                Some("pro"),
                Some("basic"),
                None,
                None,
                Some("team")
            ]
        );
        // Text that is a whole number becomes a number column.
        let count = read.column("count").unwrap();
        assert_eq!(count.dtype(), &DataType::Int64);
        let values: Vec<Option<i64>> = count.i64().unwrap().into_iter().collect();
        assert_eq!(values, [Some(1200), Some(80), Some(80), None, None, None]);
    }

    #[test]
    fn numbers_keep_their_text_unless_they_are_written_as_numbers() {
        let column = |values: &[&str]| {
            let text = StringChunked::new("m".into(), values);
            read::read(&text).column("k").unwrap().dtype().clone()
        };
        assert_eq!(
            column(&[r#"{"k":"007"}"#, r#"{"k":"12"}"#]),
            DataType::String
        );
        assert_eq!(column(&[r#"{"k":"12.50"}"#]), DataType::Float64);
        assert_eq!(column(&[r#"{"k":12.5}"#, r#"{"k":3}"#]), DataType::Float64);
        assert_eq!(column(&[r#"{"k":12}"#, r#"{"k":"3"}"#]), DataType::Int64);
        assert_eq!(column(&[r#"{"k":true}"#]), DataType::Boolean);
    }

    #[test]
    fn an_empty_map_counts_as_a_map_and_a_key_is_named_by_its_path() {
        let half = Column::new(
            "extra".into(),
            [r#"{"note":"gift"}"#, "{}", "{}", r#"{"note":"rush"}"#],
        );
        assert!(is_map_column(&half));
        // Filled cells that are all empty maps: a map column, every row with none.
        let only_empty = Column::new("e".into(), ["{}", "{ }"]);
        assert!(is_map_column(&only_empty));
        // Empty maps first are skipped by the sample, however many.
        let mut late = vec!["{}"; 60];
        late.extend(vec![r#"{"note":"gift"}"#; 40]);
        assert!(is_map_column(&Column::new("e".into(), late)));
        assert_eq!(key_name("details", "total"), "details.total");
        assert_eq!(key_name("details", "gift wrap"), r#"details["gift wrap"]"#);
        assert_eq!(key_name("details", "a.b"), r#"details["a.b"]"#);
        assert_eq!(key_name("details", ""), r#"details[""]"#);
        assert_eq!(
            key_name("details", r#"say "hi""#),
            r#"details["say \"hi\""]"#
        );
        assert_eq!(key_name("details", "x/y"), r#"details["x/y"]"#);
        assert_eq!(key_name("details", "P-0015"), "details.P-0015");
        assert_eq!(rest_name("details"), "details.…");
        // A key named `…` never takes the name of the map's other keys.
        assert_eq!(key_name("details", "…"), r#"details["…"]"#);
    }

    #[test]
    fn a_json_list_too_long_for_its_width_is_said_by_its_items() {
        let tags = r#"["gift","rush","fragile"]"#;
        assert_eq!(list_line(tags, 40), None, "fits: drawn as it is");
        assert_eq!(list_line(tags, 12).as_deref(), Some("[3 items]"));
        assert_eq!(
            list_line(r#"["one long item"]"#, 10).as_deref(),
            Some("[1 item]")
        );
        assert_eq!(list_line(tags, 6).as_deref(), Some("[3 it…"));
        // A list some SQL engines write, elements not quoted, the same way.
        assert_eq!(
            list_line("[a, b, c, d, e, f]", 10).as_deref(),
            Some("[6 items]")
        );
        assert_eq!(list_line("plain text that is long", 8), None);
        assert_eq!(keys_count(1), "{1 key}");
        assert_eq!(keys_count(2_000), "{2,000 keys}");
    }

    #[test]
    fn a_keys_type_is_its_columns_type_and_a_text_of_maps_or_lists_is_named_for_them() {
        let read = read::read(&StringChunked::new(
            "m".into(),
            [
                r#"{"n":"412","t":"web","f":true,"m":{"a":1},"l":[1],"j":"{\"a\":1}","x":"[1]"}"#,
                r#"{"n":4.5,"t":"7","f":"false","m":{"b":2},"l":[],"x":"no"}"#,
            ],
        ));
        let kind = |key: &str| KeyType::of(read.column(key).unwrap()).word();
        assert_eq!(
            ["n", "t", "f", "m", "l", "j", "x"].map(kind),
            ["number", "text", "flag", "map", "list", "map", "text"]
        );
        // From the text, for a map keyed by data, the same way.
        let summary = summarize(
            [
                Some(r#"{"a":"12","b":"x","c":{"d":1}}"#),
                Some(r#"{"a":3,"b":"y","c":{}}"#),
            ]
            .into_iter(),
        );
        let kinds: Vec<(&str, &str)> = summary
            .keys
            .iter()
            .map(|k| (k.key.as_str(), k.kind.word()))
            .collect();
        assert_eq!(kinds, [("a", "number"), ("b", "text"), ("c", "map")]);
    }

    #[test]
    fn a_nested_map_of_one_key_says_key() {
        let pairs = preview(r#"{"shipping":{"city":"Lyon"},"tags":["gift"]}"#, 100).unwrap();
        assert_eq!(pairs[0].1, "{1 key}");
        assert_eq!(pairs[1].1, "[1 item]");
    }

    #[test]
    fn a_map_cell_is_drawn_as_pairs_and_cut_with_the_mark() {
        let theme = crate::theme::default_theme();
        let text = r#"{"plan":"pro","count":"1200","mode":"dark"}"#;
        let plain =
            |line: Line| -> String { line.spans.iter().map(|s| s.content.as_ref()).collect() };
        assert_eq!(
            plain(cell_line(text, 60, theme).unwrap()),
            "plan: pro · count: 1200 · mode: dark"
        );
        let cut = plain(cell_line(text, 20, theme).unwrap());
        assert_eq!(cut, "plan: pro · count: …");
        assert_eq!(cut.chars().count(), 20);
        // The mark has its cell even when the cut falls between two parts.
        for width in 1..36 {
            let cut = plain(cell_line(text, width, theme).unwrap());
            assert!(cut.chars().count() <= width, "{width}: {cut:?}");
            assert!(cut.ends_with('…'), "{width}: {cut:?}");
        }
        // A map that fits exactly has no mark, even when reading stopped on its last pair.
        assert_eq!(
            plain(cell_line(r#"{"plan":"pro"}"#, 9, theme).unwrap()),
            "plan: pro"
        );
        assert_eq!(plain(cell_line(text, 12, theme).unwrap()), "plan: pro ·…");
        assert!(cell_line("plain text", 20, theme).is_none());
    }

    #[test]
    fn y_copies_the_key_and_m_the_keys_as_a_markdown_table() {
        let mut list = list();
        assert_eq!(
            key(&mut list, KeyCode::Char('y')),
            Outcome::Copy("plan".to_string(), "plan — key of attrs".to_string())
        );
        // 4 of the 6 rows hold a map: plan in all 4 (pro twice, basic, team), count in
        // 3 (80 twice, 1200).
        let (text, n) = list.markdown();
        assert_eq!(n, 4);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[..4],
            [
                "| key of attrs | type | rows | share of rows with a map | different values | most common |",
                "| --- | --- | ---: | ---: | ---: | --- |",
                "| plan | text | 4 | 100.0% | 3 | pro (2) |",
                "| count | number | 3 | 75.0% | 2 | 80 (2) |",
            ]
        );
        let Outcome::Copy(_, what) = key(&mut list, KeyCode::Char('M')) else {
            panic!("M copies")
        };
        assert_eq!(what, "4 keys of attrs as a Markdown table");
        // Ticked: only those; narrowed: what is left.
        key(&mut list, KeyCode::Char('j'));
        key(&mut list, KeyCode::Char(' '));
        let Outcome::Copy(text, what) = key(&mut list, KeyCode::Char('M')) else {
            panic!("M copies")
        };
        assert_eq!(what, "1 ticked key of attrs as a Markdown table");
        assert!(text.ends_with("| count | number | 3 | 75.0% | 2 | 80 (2) |"));
        key(&mut list, KeyCode::Char(' '));
        key(&mut list, KeyCode::Char('/'));
        for c in "mo".chars() {
            key(&mut list, KeyCode::Char(c));
        }
        key(&mut list, KeyCode::Enter);
        let Outcome::Copy(_, what) = key(&mut list, KeyCode::Char('M')) else {
            panic!("M copies")
        };
        assert_eq!(what, "1 key of attrs holding “mo” as a Markdown table");
    }

    fn key(list: &mut KeyList, code: KeyCode) -> Outcome {
        list.handle_key(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn list() -> KeyList {
        KeyList::new(1, "attrs".to_string(), summarize(MAPS.into_iter()))
    }

    fn draw(list: &mut KeyList) -> String {
        let mut terminal = Terminal::new(TestBackend::new(110, 16)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                list.render(frame, crate::theme::default_theme(), area);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer.cell(Position::new(x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_key_list_writes_counts_with_thousands_separators() {
        let maps: Vec<String> = (0..2_000)
            .map(|i| format!(r#"{{"order":{i},"channel":"web"}}"#))
            .collect();
        let refs: Vec<Option<&str>> = maps.iter().map(|m| Some(m.as_str())).collect();
        // Counted as the app counts them: by the reader.
        let read = read::read(&StringChunked::new("details".into(), refs));
        let mut list = KeyList::new(0, "details".to_string(), read.summary(None).unwrap());
        let screen = draw(&mut list);
        assert!(
            screen.contains("Keys of details · 2 keys · 2,000 rows with a map"),
            "{screen}"
        );
        let order = screen.lines().find(|l| l.contains("order")).unwrap();
        assert!(order.contains("2,000"), "{order}");
        let channel = screen.lines().find(|l| l.contains("channel")).unwrap();
        assert!(channel.contains("web (2,000)"), "{channel}");
    }

    #[test]
    fn the_key_list_shows_each_key_with_its_share_of_rows() {
        let mut list = list();
        let screen = draw(&mut list);
        assert!(
            screen.contains("Keys of attrs · 4 keys · 4 rows with a map"),
            "{screen}"
        );
        let plan = screen.lines().find(|l| l.contains("plan")).unwrap();
        assert!(plan.contains("100%"), "{plan}");
        assert!(plan.contains("pro (2)"), "{plan}");
        let count = screen.lines().find(|l| l.contains("count")).unwrap();
        assert!(count.contains("75%"), "{count}");
    }

    #[test]
    fn enter_asks_for_the_values_of_the_key_and_c_for_columns() {
        let mut list = list();
        draw(&mut list);
        key(&mut list, KeyCode::Char('j'));
        assert_eq!(
            key(&mut list, KeyCode::Enter),
            Outcome::Values("count".to_string())
        );
        // c without ticks takes the key under the cursor.
        assert_eq!(
            key(&mut list, KeyCode::Char('c')),
            Outcome::AddColumns(vec!["count".to_string()])
        );
        // Space ticks in place; c then takes the ticked keys, in list order.
        key(&mut list, KeyCode::Char('g'));
        key(&mut list, KeyCode::Char(' '));
        key(&mut list, KeyCode::Char('j'));
        key(&mut list, KeyCode::Char('j'));
        key(&mut list, KeyCode::Char(' '));
        assert_eq!(
            key(&mut list, KeyCode::Char('c')),
            Outcome::AddColumns(vec!["plan".to_string(), "extra".to_string()])
        );
        // a ticks all, and again none.
        key(&mut list, KeyCode::Char('a'));
        assert_eq!(list.ticked.len(), 4);
        key(&mut list, KeyCode::Char('a'));
        assert!(list.ticked.is_empty());
    }

    #[test]
    fn slash_narrows_the_keys_and_tab_ticks_while_typing() {
        let mut list = list();
        draw(&mut list);
        key(&mut list, KeyCode::Char('/'));
        assert!(list.is_typing());
        for c in "MO".chars() {
            key(&mut list, KeyCode::Char(c));
        }
        let screen = draw(&mut list);
        assert!(screen.contains("1 of 4 keys"), "{screen}");
        assert_eq!(list.current().unwrap().key, "mode");
        key(&mut list, KeyCode::Tab);
        assert!(list.ticked.contains("mode"));
        key(&mut list, KeyCode::Enter);
        assert_eq!(key(&mut list, KeyCode::Esc), Outcome::Stay);
        assert_eq!(key(&mut list, KeyCode::Esc), Outcome::Close);
        // q does what Esc does: the narrowing first, then close.
        key(&mut list, KeyCode::Char('/'));
        key(&mut list, KeyCode::Char('m'));
        key(&mut list, KeyCode::Enter);
        assert_eq!(key(&mut list, KeyCode::Char('q')), Outcome::Stay);
        assert_eq!(key(&mut list, KeyCode::Char('q')), Outcome::Close);
    }

    #[test]
    fn a_click_ticks_a_key_and_a_click_outside_closes() {
        let mut list = list();
        draw(&mut list);
        let click = |x: u16, y: u16| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        let (x, y) = (list.list.x + 5, list.list.y + 1);
        assert_eq!(list.handle_mouse(&click(x, y)), (Outcome::Stay, true));
        assert!(list.ticked.contains("count"));
        assert_eq!(list.current().unwrap().key, "count");
        assert_eq!(list.handle_mouse(&click(0, 0)), (Outcome::Close, true));
    }
}
