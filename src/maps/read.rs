//! The reader of a map column: every map parsed once, every key made a typed column.
//!
//! One pass over the rows, split over the cores, parses each cell once and fills, for
//! every key, the rows that have it and a column of its values. What a key holds is
//! decided over every row, never a sample:
//!
//! | Values under the key | Column |
//! |---|---|
//! | whole numbers, also written as text (`"412"`) | whole numbers |
//! | whole numbers of which some are past the signed 64-bit range, none below zero | whole numbers from 0 up |
//! | numbers with decimals among them, also as text (`"4.1"`) | decimal numbers |
//! | `true` and `false` (or the text `"true"`, `"false"`) | true/false, a flag |
//! | anything else: words, a mix, a nested map or list | text |
//!
//! No digit is ever lost. Text with a leading zero (`"007"`), a plus sign or an
//! exponent is not a number. A whole number that no 64-bit column holds, or that a
//! decimal column would round (past 2^53), makes the key text. A missing key, a JSON
//! `null` and an empty text are an empty cell. A nested map or list is its JSON text,
//! and a text that holds JSON is kept as it is, so both read as a map again one level
//! down. In a text column a value that was text keeps its spelling (`"1.10"` stays
//! `1.10`), and a JSON number is written as JSON writes it (`4.10` as `4.1`).
//!
//! The parsed maps are not kept: only the columns are. A map keyed by data (more than
//! [`config::MAP_OPEN_MAX`] keys, and more than [`config::MAP_DATA_KEYS`] or mostly
//! numbers, dates or ids) keeps its key counts only; [`read_one`] makes one of its keys
//! a column on demand.

use super::{KeySummary, Summary, MAX_DISTINCT};
use crate::config;
use polars::prelude::*;
use rayon::prelude::*;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Rows one task of the pass reads.
const CHUNK_ROWS: usize = 4_096;

/// The largest whole number a decimal column holds exactly: 2^53.
const EXACT_IN_DECIMAL: u64 = 1 << 53;

/// What sorts of value were found under a key, over some rows. The key's column type
/// follows from it ([`Kinds::dtype`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Kinds {
    /// A whole number.
    whole: bool,
    /// A whole number below zero.
    negative: bool,
    /// A whole number past the signed 64-bit range (it fits an unsigned one).
    unsigned: bool,
    /// A whole number a decimal column would round: past 2^53 either way.
    long: bool,
    decimal: bool,
    flag: bool,
    text: bool,
}

impl Kinds {
    fn and(self, other: Kinds) -> Kinds {
        Kinds {
            whole: self.whole || other.whole,
            negative: self.negative || other.negative,
            unsigned: self.unsigned || other.unsigned,
            long: self.long || other.long,
            decimal: self.decimal || other.decimal,
            flag: self.flag || other.flag,
            text: self.text || other.text,
        }
    }

    /// The narrowest type that holds every value found without changing it.
    fn dtype(self) -> DataType {
        let number = self.whole || self.decimal;
        if self.text || (self.flag && number) {
            DataType::String
        } else if self.flag {
            DataType::Boolean
        } else if self.decimal {
            if self.long {
                DataType::String
            } else {
                DataType::Float64
            }
        } else if self.unsigned {
            if self.negative {
                DataType::String
            } else {
                DataType::UInt64
            }
        } else if self.whole {
            DataType::Int64
        } else {
            // Nothing but empty cells.
            DataType::String
        }
    }
}

/// A map column read whole.
pub struct MapRead {
    /// Rows read: every row of the table.
    pub rows: usize,
    /// Rows whose value is a map, an empty one (`{}`) included.
    pub maps: usize,
    /// Every key found, with the rows that have a value under it (not `null`, not an
    /// empty text): the most common first and keys with the same count by name. A key
    /// that is always `null` or empty is here with 0.
    pub keys: Vec<(String, usize)>,
    /// The column of each key, in the order of `keys`, named by the key. Empty for a
    /// map keyed by data.
    pub columns: Vec<Column>,
    /// More than [`config::MAP_OPEN_MAX`] keys, and more than [`config::MAP_DATA_KEYS`]
    /// or mostly numbers, dates or ids: such a map is never made wide.
    pub by_data: bool,
    /// Which rows hold a map, for the key list of a filtered view.
    map_rows: Vec<bool>,
    /// For each key of `keys`, the rows where it is written with `null` or an empty
    /// text, for the key list of a filtered view.
    blanks: Vec<Vec<IdxSize>>,
    /// The key list's numbers over every row, made the first time they are asked for.
    full: OnceLock<Summary>,
}

impl MapRead {
    /// The column of `key`, when the map is not keyed by data.
    pub fn column(&self, key: &str) -> Option<&Column> {
        let at = self.keys.iter().position(|(k, _)| k == key)?;
        self.columns.get(at)
    }

    /// Whether row `row` of the table holds a map, an empty one (`{}`) included.
    pub fn holds_map(&self, row: usize) -> bool {
        self.map_rows.get(row) == Some(&true)
    }

    /// For each of `rows` of the table that holds a map, how many keys it has with a
    /// value (not `null`, not an empty text), in that order. Empty for a map keyed by
    /// data, whose values are not kept.
    pub fn keys_per_map(&self, rows: &[IdxSize]) -> Vec<usize> {
        let idx = IdxCa::from_vec("rows".into(), rows.to_vec());
        let mut counts = vec![0usize; rows.len()];
        for column in &self.columns {
            let Ok(taken) = column.take(&idx) else {
                continue;
            };
            let present = taken.as_materialized_series().is_not_null();
            for (n, has) in counts.iter_mut().zip(&present) {
                *n += usize::from(has == Some(true));
            }
        }
        rows.iter()
            .zip(counts)
            .filter(|(&row, _)| self.holds_map(row as usize))
            .map(|(_, n)| n)
            .collect()
    }

    /// What the key list shows, over `rows` of the table (all of them for `None`):
    /// every key found there, with its rows, different values and most common value.
    /// `None` for a map keyed by data, whose values are not kept.
    pub fn summary(&self, rows: Option<&[IdxSize]>) -> Option<Summary> {
        if self.by_data {
            return None;
        }
        match rows {
            None => Some(self.full.get_or_init(|| self.summarize(None)).clone()),
            Some(ids) => Some(self.summarize(Some(ids))),
        }
    }

    fn summarize(&self, rows: Option<&[IdxSize]>) -> Summary {
        let idx = rows.map(|ids| IdxCa::from_vec("rows".into(), ids.to_vec()));
        // A key is listed when it is written in one of the rows: with a value, or
        // with `null` or an empty text.
        let in_view: Option<Vec<bool>> = rows.map(|ids| {
            let mut marks = vec![false; self.rows];
            for &i in ids {
                if let Some(mark) = marks.get_mut(i as usize) {
                    *mark = true;
                }
            }
            marks
        });
        let written = |at: usize| match &in_view {
            None => true,
            Some(marks) => self.blanks[at]
                .iter()
                .any(|&i| marks.get(i as usize) == Some(&true)),
        };
        let mut keys: Vec<KeySummary> = self
            .keys
            .par_iter()
            .zip(self.columns.par_iter())
            .enumerate()
            .map(|(at, ((key, _), column))| (at, key_summary(key, column, idx.as_ref())))
            .filter(|(at, k)| k.rows > 0 || written(*at))
            .map(|(_, k)| k)
            .collect();
        keys.sort_by(|a, b| b.rows.cmp(&a.rows).then_with(|| a.key.cmp(&b.key)));
        let (rows, maps) = match rows {
            None => (self.rows, self.maps),
            Some(ids) => (
                ids.len(),
                ids.iter()
                    .filter(|&&i| self.map_rows.get(i as usize) == Some(&true))
                    .count(),
            ),
        };
        Summary { keys, rows, maps }
    }
}

/// The key list's numbers for one key over the rows `idx` names (all for `None`).
fn key_summary(key: &str, column: &Column, idx: Option<&IdxCa>) -> KeySummary {
    let taken;
    let column = match idx {
        Some(idx) => {
            taken = column.take(idx).unwrap_or_else(|_| column.clone());
            &taken
        }
        None => column,
    };
    let text = column
        .as_materialized_series()
        .cast(&DataType::String)
        .unwrap_or_else(|_| Series::new_null(key.into(), column.len()));
    let mut values: HashMap<&str, usize> = HashMap::new();
    let mut rows = 0;
    if let Ok(text) = text.str() {
        for value in text.into_iter().flatten() {
            rows += 1;
            if values.len() < MAX_DISTINCT || values.contains_key(value) {
                *values.entry(value).or_default() += 1;
            }
        }
    }
    // The most common value; the smallest text among equals, so it is stable.
    let (top, top_rows) = values
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(v, n)| (v.to_string(), *n))
        .unwrap_or_default();
    KeySummary {
        key: key.to_string(),
        rows,
        distinct: values.len(),
        top,
        top_rows,
        kind: super::KeyType::of(column),
    }
}

/// Whether a text is a number as the reader reads one: `"412"`, `"4.1"`, not `"007"`.
pub fn is_number_text(s: &str) -> bool {
    whole_text::<i64>(s).is_some() || whole_text::<u64>(s).is_some() || decimal_text(s).is_some()
}

/// Reads every map of a column: see the module's notes.
pub fn read(text: &StringChunked) -> MapRead {
    read_keys(text, None)
}

/// One key of a map column as a column named by the key: what `c` makes of a key of a
/// map keyed by data, whose columns the reader does not keep.
pub fn read_one(text: &StringChunked, key: &str) -> Column {
    let read = read_keys(text, Some(key));
    read.columns
        .into_iter()
        .next()
        .unwrap_or_else(|| Column::full_null(key.into(), text.len(), &DataType::String))
}

/// Whether a key looks like data rather than a name: a number, a date, a code or an id,
/// that is, more digits than letters (`1024`, `2026-03-02`, `P-0015`; not `utm_2`).
pub fn data_like(key: &str) -> bool {
    let digits = key.chars().filter(char::is_ascii_digit).count();
    let letters = key.chars().filter(|c| c.is_alphabetic()).count();
    digits > letters
}

/// Whether a map with these keys is keyed by data: more keys than `(` opens at once,
/// and on top of that more than [`config::MAP_DATA_KEYS`] of them, or more than half
/// of them looking like data ([`data_like`]). A map with few keys always opens.
fn keyed_by_data(keys: &[(String, usize)]) -> bool {
    let data_keys = keys.iter().filter(|(k, _)| data_like(k)).count();
    keys.len() > config::MAP_OPEN_MAX
        && (keys.len() > config::MAP_DATA_KEYS || data_keys * 2 > keys.len())
}

fn read_keys(text: &StringChunked, only: Option<&str>) -> MapRead {
    let cells: Vec<Option<&str>> = text.into_iter().collect();
    let chunks: Vec<Chunk> = cells
        .par_chunks(CHUNK_ROWS)
        .map(|part| read_chunk(part, only))
        .collect();

    // Every key, with its rows over all the chunks.
    let mut found: HashMap<&str, usize> = HashMap::new();
    for chunk in &chunks {
        for gathered in &chunk.keys {
            *found.entry(gathered.key.as_str()).or_default() += gathered.rows;
        }
    }
    let mut keys: Vec<(String, usize)> =
        found.into_iter().map(|(k, n)| (k.to_string(), n)).collect();
    keys.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let overflow = chunks.iter().any(|c| c.overflow);
    let by_data = only.is_none() && (overflow || keyed_by_data(&keys));
    let columns = if by_data {
        Vec::new()
    } else {
        keys.par_iter()
            .map(|(key, _)| merge(key, &chunks))
            .collect()
    };
    // The rows where each key is written blank, numbered over the whole table. A map
    // keyed by data has no key list of its own: it needs none.
    let mut blank_rows: HashMap<&str, Vec<IdxSize>> = HashMap::new();
    if !by_data {
        let mut start = 0;
        for chunk in &chunks {
            for gathered in chunk.keys.iter().filter(|g| !g.blanks.is_empty()) {
                let rows = blank_rows.entry(gathered.key.as_str()).or_default();
                rows.extend(gathered.blanks.iter().map(|&r| (start + r) as IdxSize));
            }
            start += chunk.len;
        }
    }
    let blanks = keys
        .iter()
        .map(|(key, _)| blank_rows.remove(key.as_str()).unwrap_or_default())
        .collect();
    let map_rows = chunks
        .iter()
        .flat_map(|c| c.map_rows.iter().copied())
        .collect();
    MapRead {
        rows: cells.len(),
        maps: chunks.iter().map(|c| c.maps).sum(),
        keys,
        columns,
        by_data,
        map_rows,
        blanks,
        full: OnceLock::new(),
    }
}

/// What one task found in its rows.
struct Chunk {
    len: usize,
    maps: usize,
    map_rows: Vec<bool>,
    /// The keys in the order they were first seen.
    keys: Vec<Gathered>,
    /// More keys than a map not keyed by data has: the values were let go.
    overflow: bool,
}

struct Gathered {
    key: String,
    /// Rows with a value under the key: not `null`, not an empty text.
    rows: usize,
    /// The rows of the chunk with `null` or an empty text under the key.
    blanks: Vec<usize>,
    kinds: Kinds,
    /// The values, each with its row in the chunk; empty once let go.
    items: Vec<(u32, Item)>,
    /// The values as a column of the chunk's rows, once the chunk is read.
    series: Option<Series>,
}

/// One value under a key, as the reader takes it.
enum Item {
    Whole(i64),
    /// A whole number past the signed 64-bit range.
    Unsigned(u64),
    Decimal(f64),
    /// A decimal number written as text in a spelling JSON would not give it (`"1.10"`,
    /// `"12.50"`): a number in a decimal column, this very text in a text column.
    Spelled(Box<str>),
    Flag(bool),
    Text(Box<str>),
}

impl Item {
    /// `None` for an empty cell: `null` or an empty text.
    fn of(value: Value) -> Option<Item> {
        Some(match value {
            Value::Null => return None,
            Value::Bool(b) => Item::Flag(b),
            Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => Item::Whole(i),
                (None, Some(u)) => Item::Unsigned(u),
                _ => Item::Decimal(n.as_f64()?),
            },
            Value::String(s) if s.is_empty() => return None,
            Value::String(s) => {
                if let Some(n) = whole_text::<i64>(&s) {
                    Item::Whole(n)
                } else if let Some(n) = whole_text::<u64>(&s) {
                    Item::Unsigned(n)
                } else if let Some(x) = decimal_text(&s) {
                    if float_text(x) == s {
                        Item::Decimal(x)
                    } else {
                        Item::Spelled(s.into_boxed_str())
                    }
                } else if s == "true" || s == "false" {
                    Item::Flag(s == "true")
                } else {
                    Item::Text(s.into_boxed_str())
                }
            }
            nested => Item::Text(nested.to_string().into_boxed_str()),
        })
    }

    fn kinds(&self) -> Kinds {
        let mut kinds = Kinds::default();
        match self {
            Item::Whole(n) => {
                kinds.whole = true;
                kinds.negative = *n < 0;
                kinds.long = n.unsigned_abs() > EXACT_IN_DECIMAL;
            }
            Item::Unsigned(_) => {
                kinds.whole = true;
                kinds.unsigned = true;
                kinds.long = true;
            }
            Item::Decimal(_) | Item::Spelled(_) => kinds.decimal = true,
            Item::Flag(_) => kinds.flag = true,
            Item::Text(_) => kinds.text = true,
        }
        kinds
    }

    /// The value as it reads in a text column: a text as it was written, a number
    /// as JSON writes it.
    fn text(self) -> String {
        match self {
            Item::Whole(n) => n.to_string(),
            Item::Unsigned(n) => n.to_string(),
            Item::Decimal(x) => float_text(x),
            Item::Flag(b) => b.to_string(),
            Item::Spelled(s) | Item::Text(s) => s.into_string(),
        }
    }
}

/// A whole number written as text: only when writing it back gives the same text, so
/// `007`, `+5` and `-0` stay text.
fn whole_text<N: std::str::FromStr + ToString>(s: &str) -> Option<N> {
    s.parse::<N>().ok().filter(|n| n.to_string() == s)
}

/// A decimal number written as text: digits, a point and digits, with a minus sign or
/// not, and no leading zero before the point unless it is the only digit there.
fn decimal_text(s: &str) -> Option<f64> {
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    let (whole, fraction) = unsigned.split_once('.')?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let plain = digits(whole) && digits(fraction) && (whole == "0" || !whole.starts_with('0'));
    if plain {
        s.parse::<f64>().ok()
    } else {
        None
    }
}

/// A decimal number as JSON writes it.
pub fn float_text(x: f64) -> String {
    serde_json::Number::from_f64(x).map_or_else(|| x.to_string(), |n| n.to_string())
}

/// The map's JSON with every whole number too long for 64 bits written as a text, so
/// the parser, which would round it to a decimal, keeps every digit. Most maps have no
/// run of 19 digits and are passed on as they are.
pub(crate) fn long_numbers_as_text(json: &str) -> Cow<'_, str> {
    let bytes = json.as_bytes();
    if !bytes
        .split(|b| !b.is_ascii_digit())
        .any(|run| run.len() >= 19)
    {
        return Cow::Borrowed(json);
    }
    let mut out = String::with_capacity(json.len() + 8);
    let (mut i, mut copied) = (0, 0);
    let (mut in_text, mut escaped) = (false, false);
    while i < bytes.len() {
        let b = bytes[i];
        if in_text {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_text = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_text = true;
            i += 1;
            continue;
        }
        if b != b'-' && !b.is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && matches!(bytes[i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
        {
            i += 1;
        }
        let token = &json[start..i];
        let digits = token.strip_prefix('-').unwrap_or(token);
        let whole = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        if whole && token.parse::<i64>().is_err() && token.parse::<u64>().is_err() {
            out.push_str(&json[copied..start]);
            out.push('"');
            out.push_str(token);
            out.push('"');
            copied = i;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(json);
    }
    out.push_str(&json[copied..]);
    Cow::Owned(out)
}

/// The values of a chunk as a column of its `len` rows, in the narrowest type that
/// holds them. A decimal column whose text would not read back as it was written (a
/// whole number among decimals, `"1.10"`) is kept as that text until the type over
/// every chunk is known: [`fit`] then reads it as numbers, or keeps it.
fn chunk_series(name: &str, items: Vec<(u32, Item)>, kinds: Kinds, len: usize) -> Series {
    fn fill<T: Clone>(
        len: usize,
        items: Vec<(u32, Item)>,
        value: impl Fn(Item) -> Option<T>,
    ) -> Vec<Option<T>> {
        let mut out = vec![None; len];
        for (row, item) in items {
            out[row as usize] = value(item);
        }
        out
    }
    let name: PlSmallStr = name.into();
    match kinds.dtype() {
        DataType::Int64 => Series::new(
            name,
            fill(len, items, |item| match item {
                Item::Whole(n) => Some(n),
                _ => None,
            }),
        ),
        DataType::UInt64 => Series::new(
            name,
            fill(len, items, |item| match item {
                Item::Whole(n) => u64::try_from(n).ok(),
                Item::Unsigned(n) => Some(n),
                _ => None,
            }),
        ),
        DataType::Float64 if items.iter().all(|(_, i)| matches!(i, Item::Decimal(_))) => {
            Series::new(
                name,
                fill(len, items, |item| match item {
                    Item::Decimal(x) => Some(x),
                    _ => None,
                }),
            )
        }
        DataType::Boolean => Series::new(
            name,
            fill(len, items, |item| match item {
                Item::Flag(b) => Some(b),
                _ => None,
            }),
        ),
        _ => Series::new(name, fill(len, items, |item| Some(item.text()))),
    }
}

fn read_chunk(cells: &[Option<&str>], only: Option<&str>) -> Chunk {
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut keys: Vec<Gathered> = Vec::new();
    let (mut maps, mut overflow) = (0, false);
    let mut map_rows = vec![false; cells.len()];
    for (row, cell) in cells.iter().enumerate() {
        let Some(text) = cell else {
            continue;
        };
        let parsed = if text.trim_start().starts_with('{') {
            serde_json::from_str::<Value>(&long_numbers_as_text(text)).ok()
        } else {
            None
        };
        let Some(Value::Object(map)) = parsed else {
            continue;
        };
        maps += 1;
        map_rows[row] = true;
        for (key, value) in map {
            if only.is_some_and(|k| k != key) {
                continue;
            }
            let at = match index.get(&key) {
                Some(&at) => at,
                None => {
                    index.insert(key.clone(), keys.len());
                    keys.push(Gathered {
                        key,
                        rows: 0,
                        blanks: Vec::new(),
                        kinds: Kinds::default(),
                        items: Vec::new(),
                        series: None,
                    });
                    keys.len() - 1
                }
            };
            let gathered = &mut keys[at];
            let Some(item) = Item::of(value) else {
                if !overflow {
                    gathered.blanks.push(row);
                }
                continue;
            };
            gathered.rows += 1;
            if !overflow {
                gathered.kinds = gathered.kinds.and(item.kinds());
                gathered.items.push((row as u32, item));
            }
        }
        if !overflow && keys.len() > config::MAP_DATA_KEYS {
            // Keyed by data: count the keys, let the values go.
            overflow = true;
            for gathered in &mut keys {
                gathered.items = Vec::new();
                gathered.blanks = Vec::new();
            }
        }
    }
    if !overflow {
        for gathered in &mut keys {
            let items = std::mem::take(&mut gathered.items);
            gathered.series = Some(chunk_series(
                &gathered.key,
                items,
                gathered.kinds,
                cells.len(),
            ));
        }
    }
    Chunk {
        len: cells.len(),
        maps,
        map_rows,
        keys,
        overflow,
    }
}

/// A column of `values`, one per row, typed by the rule of the module's notes (whole
/// numbers, then decimals, then text; numbers written as text count; `null` and an
/// empty text are empty cells; a nested map or list is its JSON text). The rows view
/// (`L`) types a map's keys and values, and a list's items, with it.
pub fn typed(name: &str, values: Vec<Option<Value>>) -> Series {
    let len = values.len();
    let items: Vec<(u32, Item)> = values
        .into_iter()
        .enumerate()
        .filter_map(|(row, v)| Some((row as u32, Item::of(v?)?)))
        .collect();
    let kinds = items
        .iter()
        .fold(Kinds::default(), |kinds, (_, item)| kinds.and(item.kinds()));
    let series = chunk_series(name, items, kinds, len);
    fit(&series, &kinds.dtype())
}

/// A chunk's column in the type of the key over every chunk, `to`. No value changes:
/// [`Kinds::dtype`] chose `to` so that each one fits.
fn fit(series: &Series, to: &DataType) -> Series {
    if series.dtype() == to {
        return series.clone();
    }
    let name = series.name().clone();
    let cast = match (series.dtype(), to) {
        // A number in a text column, as JSON writes it.
        (DataType::Float64, DataType::String) => series.f64().map(|ca| {
            let texts: Vec<Option<String>> = ca.into_iter().map(|x| x.map(float_text)).collect();
            Series::new(name.clone(), texts)
        }),
        _ => series.cast(to),
    };
    cast.unwrap_or_else(|_| Series::full_null(name, series.len(), to))
}

/// One key's column over every chunk, in the type that holds all its values.
fn merge(key: &str, chunks: &[Chunk]) -> Column {
    let parts: Vec<Option<&Gathered>> = chunks
        .iter()
        .map(|c| c.keys.iter().find(|g| g.key == key))
        .collect();
    let dtype = parts
        .iter()
        .flatten()
        .fold(Kinds::default(), |kinds, g| kinds.and(g.kinds))
        .dtype();
    let mut out = Series::new_empty(key.into(), &dtype);
    for (chunk, part) in chunks.iter().zip(parts) {
        let piece = match part.and_then(|g| g.series.as_ref()) {
            Some(series) => fit(series, &dtype),
            None => Series::full_null(key.into(), chunk.len, &dtype),
        };
        // Every piece has the same type, so this does not fail; if it did, the rows
        // stay in step with empty cells.
        if out.append(&piece).is_err() {
            let _ = out.append(&Series::full_null(key.into(), chunk.len, &dtype));
        }
    }
    out.rechunk().with_name(key.into()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(values: &[Option<&str>]) -> StringChunked {
        StringChunked::new("m".into(), values)
    }

    fn of(values: &[&str]) -> MapRead {
        let cells: Vec<Option<&str>> = values.iter().map(|v| Some(*v)).collect();
        read(&text(&cells))
    }

    fn dtype(read: &MapRead, key: &str) -> DataType {
        read.column(key).unwrap().dtype().clone()
    }

    fn texts(read: &MapRead, key: &str) -> Vec<Option<String>> {
        let column = read.column(key).unwrap();
        let cast = column.cast(&DataType::String).unwrap();
        cast.str()
            .unwrap()
            .into_iter()
            .map(|v| v.map(str::to_string))
            .collect()
    }

    #[test]
    fn numbers_written_as_text_are_numbers() {
        let read = of(&[
            r#"{"qty":"412","price":"4.1","code":"007","sku":"A-1"}"#,
            r#"{"qty":3,"price":12,"code":"12","sku":"B-2"}"#,
            r#"{"qty":"18","price":"0.50","code":"5","sku":"C-3"}"#,
        ]);
        assert_eq!(dtype(&read, "qty"), DataType::Int64);
        assert_eq!(dtype(&read, "price"), DataType::Float64);
        let prices: Vec<Option<f64>> = read
            .column("price")
            .unwrap()
            .f64()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(prices, [Some(4.1), Some(12.0), Some(0.5)]);
        // A leading zero keeps the whole key as text: no digit is lost.
        assert_eq!(dtype(&read, "code"), DataType::String);
        assert_eq!(texts(&read, "code")[0].as_deref(), Some("007"));
        assert_eq!(dtype(&read, "sku"), DataType::String);
    }

    #[test]
    fn a_mix_of_values_is_text_and_true_false_is_a_flag() {
        let read = of(&[
            r#"{"gift":true,"rush":"false","size":"12","note":1.5}"#,
            r#"{"gift":false,"rush":"true","size":"large","note":"fragile"}"#,
            r#"{"gift":null,"note":2}"#,
        ]);
        assert_eq!(dtype(&read, "gift"), DataType::Boolean);
        assert_eq!(dtype(&read, "rush"), DataType::Boolean);
        assert_eq!(
            texts(&read, "gift"),
            [Some("true".into()), Some("false".into()), None]
        );
        // Numbers and words together are text; the numbers keep their JSON spelling.
        assert_eq!(dtype(&read, "size"), DataType::String);
        assert_eq!(
            texts(&read, "note"),
            [Some("1.5".into()), Some("fragile".into()), Some("2".into())]
        );
        // A null is an empty cell, and does not count as having the key.
        assert_eq!(read.keys.iter().find(|(k, _)| k == "gift").unwrap().1, 2);
    }

    #[test]
    fn whole_and_decimal_numbers_together_are_decimal_and_text_is_never_a_number_by_shape() {
        let read = of(&[
            r#"{"a":3,"b":"1e5","c":"+5","d":"5."}"#,
            r#"{"a":"2.25","b":"7","c":"6","d":"6"}"#,
        ]);
        assert_eq!(dtype(&read, "a"), DataType::Float64);
        for key in ["b", "c", "d"] {
            assert_eq!(dtype(&read, key), DataType::String, "{key}");
        }
    }

    #[test]
    fn a_key_first_seen_in_the_last_row_has_empty_cells_above() {
        let mut rows: Vec<String> = (0..CHUNK_ROWS * 2 + 7)
            .map(|i| format!(r#"{{"order":{i}}}"#))
            .collect();
        rows.push(r#"{"order":1,"coupon":"SPRING"}"#.to_string());
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        let read = of(&refs);
        let coupon = texts(&read, "coupon");
        assert_eq!(coupon.len(), rows.len());
        assert_eq!(coupon.iter().flatten().count(), 1);
        assert_eq!(coupon.last().unwrap().as_deref(), Some("SPRING"));
        assert_eq!(read.keys[0], ("order".to_string(), rows.len()));
        assert_eq!(read.keys[1], ("coupon".to_string(), 1));
        assert_eq!(dtype(&read, "order"), DataType::Int64);
    }

    #[test]
    fn a_number_key_that_turns_to_text_in_another_chunk_is_text_everywhere() {
        let mut rows: Vec<String> = (0..CHUNK_ROWS + 3)
            .map(|i| format!(r#"{{"weight":"{}.5"}}"#, i % 10))
            .collect();
        rows.push(r#"{"weight":"heavy"}"#.to_string());
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        let read = of(&refs);
        let weight = texts(&read, "weight");
        assert_eq!(dtype(&read, "weight"), DataType::String);
        assert_eq!(weight[1].as_deref(), Some("1.5"));
        assert_eq!(weight.last().unwrap().as_deref(), Some("heavy"));
    }

    #[test]
    fn rows_that_are_not_maps_are_empty_and_counted() {
        let read = read(&text(&[
            Some(r#"{"city":"Lyon"}"#),
            Some("not json at all"),
            Some(r#"{"city": broken"#),
            None,
            Some("{}"),
            Some("[1, 2]"),
        ]));
        assert_eq!((read.rows, read.maps), (6, 2));
        assert_eq!(
            texts(&read, "city"),
            [Some("Lyon".into()), None, None, None, None, None]
        );
    }

    #[test]
    fn an_empty_map_is_a_map_with_no_keys() {
        let read = of(&["{}", "{ }", r#"{"a":1}"#]);
        assert_eq!(read.maps, 3);
        assert_eq!(read.keys, [("a".to_string(), 1)]);
    }

    #[test]
    fn a_nested_map_or_list_is_its_json_text_and_json_inside_text_is_kept() {
        let read = of(&[
            r#"{"shipping":{"method":"post","days":2},"tags":["gift","rush"],"meta":"{\"src\":\"web\"}"}"#,
            r#"{"shipping":{"method":"pickup","days":0}}"#,
        ]);
        assert_eq!(
            texts(&read, "shipping")[0].as_deref(),
            Some(r#"{"days":2,"method":"post"}"#)
        );
        assert_eq!(
            texts(&read, "tags")[0].as_deref(),
            Some(r#"["gift","rush"]"#)
        );
        assert_eq!(texts(&read, "meta")[0].as_deref(), Some(r#"{"src":"web"}"#));
        // Read again, the nested column is a map of its own.
        let shipping = read.column("shipping").unwrap().str().unwrap().clone();
        let inner = super::read(&shipping);
        assert_eq!(inner.keys.len(), 2);
        assert_eq!(dtype(&inner, "days"), DataType::Int64);
        let meta = read.column("meta").unwrap().str().unwrap().clone();
        assert_eq!(super::read(&meta).keys, [("src".to_string(), 1)]);
    }

    #[test]
    fn odd_key_names_are_read_as_they_are() {
        let read = of(&[r#"{"gift wrap":"yes","a.b":1,"":"blank","say \"hi\"":2,"x/y":3}"#]);
        for key in ["gift wrap", "a.b", "", "say \"hi\"", "x/y"] {
            assert!(read.column(key).is_some(), "{key:?}");
        }
    }

    #[test]
    fn more_than_two_hundred_keys_is_a_map_keyed_by_data() {
        let rows: Vec<String> = (0..50)
            .map(|i| {
                let pairs: Vec<String> = (0..6)
                    .map(|j| format!(r#""item_{}":{}"#, (i * 7 + j * 11) % 260, j))
                    .collect();
                format!("{{{}}}", pairs.join(","))
            })
            .collect();
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        let read = of(&refs);
        assert!(read.keys.len() > config::MAP_DATA_KEYS);
        assert!(read.by_data);
        assert!(read.columns.is_empty());
        assert!(read.summary(None).is_none());
        // One key is still a column on demand.
        let key = read.keys[0].0.clone();
        let cells: Vec<Option<&str>> = refs.iter().map(|r| Some(*r)).collect();
        let one = read_one(&text(&cells), &key);
        assert_eq!(one.len(), 50);
        assert_eq!(one.len() - one.null_count(), read.keys[0].1);
    }

    /// One map per row with `keys` keys, all of them in every row.
    fn with_keys(keys: &[String]) -> MapRead {
        let pairs: Vec<String> = keys.iter().map(|k| format!(r#""{k}":1"#)).collect();
        let row = format!("{{{}}}", pairs.join(","));
        of(&[row.as_str(), row.as_str()])
    }

    #[test]
    fn keys_that_are_mostly_ids_or_dates_are_keyed_by_data_when_there_are_many() {
        let codes: Vec<String> = (0..40).map(|i| format!("P-{i:04}")).collect();
        assert!(with_keys(&codes).by_data);
        // Thirty keys or fewer always open, whatever they look like: a record of
        // percentiles is not data.
        assert!(!with_keys(&codes[..config::MAP_OPEN_MAX]).by_data);
        let read = of(&[
            r#"{"p50":12,"p90":40,"p99":95}"#,
            r#"{"p50":10,"p90":33,"p99":80}"#,
        ]);
        assert!(!read.by_data);
        assert_eq!(dtype(&read, "p90"), DataType::Int64);
        // Forty plain names are a record; two hundred and one keys of any kind are not.
        let names: Vec<String> = (0..40).map(|i| format!("field_{i}")).collect();
        assert!(!with_keys(&names).by_data);
        let many: Vec<String> = (0..=config::MAP_DATA_KEYS)
            .map(|i| format!("field_{i}"))
            .collect();
        assert!(with_keys(&many).by_data);
        assert!(data_like("1024") && data_like("2026-03-02") && data_like("P-0015"));
        assert!(!data_like("utm_2") && !data_like("total"));
    }

    #[test]
    fn a_text_value_keeps_its_spelling_in_a_text_column() {
        let read = of(&[
            r#"{"ver":"1.10","price":"12.50"}"#,
            r#"{"ver":"1.9","price":2}"#,
            r#"{"ver":"2.0-beta","price":"ask"}"#,
            r#"{"ver":"1.1","price":1.50}"#,
        ]);
        assert_eq!(dtype(&read, "ver"), DataType::String);
        assert_eq!(
            texts(&read, "ver"),
            [
                Some("1.10".into()),
                Some("1.9".into()),
                Some("2.0-beta".into()),
                Some("1.1".into())
            ]
        );
        // A value that was text keeps its spelling; a JSON number is written as JSON
        // writes it.
        assert_eq!(
            texts(&read, "price"),
            [
                Some("12.50".into()),
                Some("2".into()),
                Some("ask".into()),
                Some("1.5".into())
            ]
        );
        // The same when the word is in another chunk of rows.
        let mut rows: Vec<String> = (0..CHUNK_ROWS)
            .map(|i| format!(r#"{{"weight":"{}.50","qty":{}}}"#, i % 10, i % 3))
            .collect();
        rows.push(r#"{"weight":"heavy","qty":1.25}"#.to_string());
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        let read = of(&refs);
        assert_eq!(texts(&read, "weight")[1].as_deref(), Some("1.50"));
        assert_eq!(
            texts(&read, "weight").last().unwrap().as_deref(),
            Some("heavy")
        );
        // Whole numbers among decimals make a decimal column, and stay whole as text.
        assert_eq!(dtype(&read, "qty"), DataType::Float64);
        // Without a word, decimal text is still a number.
        let read = of(&[r#"{"ver":"1.10"}"#, r#"{"ver":"1.9"}"#]);
        assert_eq!(dtype(&read, "ver"), DataType::Float64);
    }

    #[test]
    fn a_whole_number_past_the_signed_range_never_loses_a_digit() {
        let ids = |read: &MapRead| -> Vec<Option<u64>> {
            read.column("id")
                .unwrap()
                .u64()
                .unwrap()
                .into_iter()
                .collect()
        };
        // Past the signed range, none below zero: unsigned whole numbers, as JSON
        // numbers or as text.
        let read = of(&[
            r#"{"id":18446744073709551615}"#,
            r#"{"id":12345678901234567}"#,
            r#"{"id":"18446744073709551614"}"#,
        ]);
        assert_eq!(dtype(&read, "id"), DataType::UInt64);
        assert_eq!(
            ids(&read),
            [
                Some(18446744073709551615),
                Some(12345678901234567),
                Some(18446744073709551614)
            ]
        );
        // The same over two chunks, the small ones first.
        let mut rows: Vec<String> = (0..CHUNK_ROWS)
            .map(|i| format!(r#"{{"id":{i}}}"#))
            .collect();
        rows.push(r#"{"id":9223372036854775808}"#.to_string());
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        let read = of(&refs);
        assert_eq!(ids(&read)[CHUNK_ROWS], Some(9223372036854775808));
        assert_eq!(ids(&read)[7], Some(7));
        // A number below zero too, or one too long for 64 bits: text, every digit kept.
        let read = of(&[
            r#"{"id":18446744073709551615,"big":123456789012345678901,"neg":-99999999999999999999}"#,
            r#"{"id":-3,"big":"123456789012345678902","neg":"-1"}"#,
        ]);
        let all = |key| texts(&read, key);
        assert_eq!(
            all("id"),
            [Some("18446744073709551615".into()), Some("-3".into())]
        );
        assert_eq!(
            all("big"),
            [
                Some("123456789012345678901".into()),
                Some("123456789012345678902".into())
            ]
        );
        assert_eq!(
            all("neg"),
            [Some("-99999999999999999999".into()), Some("-1".into())]
        );
        // A whole number a decimal column would round makes the key text.
        let read = of(&[r#"{"id":9007199254740993}"#, r#"{"id":1.5}"#]);
        assert_eq!(
            texts(&read, "id"),
            [Some("9007199254740993".into()), Some("1.5".into())]
        );
        // Long digits inside a text are left alone.
        let read =
            of(&[r#"{"note":"parcel 123456789012345678901234 sent","n":-12345678901234567890}"#]);
        assert_eq!(
            texts(&read, "note")[0].as_deref(),
            Some("parcel 123456789012345678901234 sent")
        );
        assert_eq!(
            texts(&read, "n")[0].as_deref(),
            Some("-12345678901234567890")
        );
    }

    #[test]
    fn a_key_that_is_always_null_or_empty_is_listed_with_no_rows() {
        let read = of(&[
            r#"{"a":1,"coupon":null}"#,
            r#"{"a":2,"coupon":""}"#,
            r#"{"a":3,"note":"rush","coupon":null}"#,
            r#"{"a":4,"note":""}"#,
        ]);
        assert_eq!(
            read.keys,
            [
                ("a".to_string(), 4),
                ("note".to_string(), 1),
                ("coupon".to_string(), 0)
            ]
        );
        let all = read.summary(None).unwrap();
        let listed: Vec<(&str, usize)> =
            all.keys.iter().map(|k| (k.key.as_str(), k.rows)).collect();
        assert_eq!(listed, [("a", 4), ("note", 1), ("coupon", 0)]);
        // Over some rows: the keys written there, with a value or blank.
        let some = read.summary(Some(&[1, 3])).unwrap();
        let listed: Vec<(&str, usize)> =
            some.keys.iter().map(|k| (k.key.as_str(), k.rows)).collect();
        assert_eq!(listed, [("a", 2), ("coupon", 0), ("note", 0)]);
        let some = read.summary(Some(&[3])).unwrap();
        let listed: Vec<&str> = some.keys.iter().map(|k| k.key.as_str()).collect();
        assert_eq!(listed, ["a", "note"]);
    }

    #[test]
    fn the_key_list_numbers_come_from_the_columns_over_all_rows_or_some() {
        let read = of(&[
            r#"{"plan":"pro","count":"1200"}"#,
            r#"{"plan":"pro","count":"80"}"#,
            r#"{"plan":"basic","count":"80"}"#,
            r#"{"plan":"team"}"#,
        ]);
        let all = read.summary(None).unwrap();
        assert_eq!((all.rows, all.maps), (4, 4));
        let plan = &all.keys[0];
        assert_eq!(
            (
                plan.key.as_str(),
                plan.rows,
                plan.distinct,
                plan.top.as_str(),
                plan.top_rows
            ),
            ("plan", 4, 3, "pro", 2)
        );
        let some = read.summary(Some(&[2, 3])).unwrap();
        assert_eq!((some.rows, some.maps), (2, 2));
        assert_eq!(some.keys[0].key, "plan");
        assert_eq!(some.keys[1].rows, 1);
    }
}
