//! List columns: a list in each cell.
//!
//! Three spellings are lists:
//!
//! - a JSON array: `[1, 2]`, `["gift", "rush"]`, `[{"sku": "A"}]`;
//! - the bracketed list some SQL engines write, elements not quoted: `[gift, rush]`,
//!   `[, rush]` for an empty first element;
//! - with the kind chosen by hand (`t` in the info box), text split at a separator:
//!   `gift|rush`.
//!
//! The first two are seen by themselves ([`is_list_series`]): nearly every filled cell
//! of a sample is in brackets, and at least one has an element (`[]` is an empty list).
//! A text with `|`, `,` or `;` is never taken for a list by itself, as such columns are
//! often compound labels (`north|retail`); `t` makes it one, with the separator
//! [`propose_separator`] finds most often.
//!
//! An element reads as its text: a JSON string without its quotes, a number as JSON
//! writes it, a nested map or list as its JSON text, `null` as an empty element. The
//! filter `holds` ([`parse_holds`]) keeps the rows whose list has one of some elements,
//! compared whole: `ab` never matches a list holding only `abc`.

use crate::maps::read;
use polars::prelude::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Cells looked at to decide whether a column holds lists.
const SAMPLE_ROWS: usize = 50;
/// Cells looked at to propose a separator.
const SEPARATOR_SAMPLE: usize = 2_000;
/// The separators `t` proposes, in the order a tie goes.
pub const SEPARATORS: [char; 3] = ['|', ',', ';'];

/// How the cells of a list column are written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ListForm {
    /// In brackets: a JSON array, or elements between commas (`[a, b]`).
    Brackets,
    /// Text split at this separator, chosen with `t` (`a|b`). A cell in brackets is
    /// still read as a list in brackets.
    Split(String),
}

impl ListForm {
    /// The separator of a list chosen by hand.
    pub fn separator(&self) -> Option<&str> {
        match self {
            ListForm::Brackets => None,
            ListForm::Split(sep) => Some(sep),
        }
    }
}

/// The elements of a cell, as values: `None` when the cell is not a list in this form
/// (an empty list is `Some` of nothing).
pub fn values(text: &str, form: &ListForm) -> Option<Vec<Value>> {
    let trimmed = text.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        if let Ok(Value::Array(items)) =
            serde_json::from_str::<Value>(&read::long_numbers_as_text(trimmed))
        {
            return Some(items);
        }
        let sep = form.separator().unwrap_or(",");
        return Some(split_quoted(inner, sep));
    }
    match form {
        ListForm::Brackets => None,
        ListForm::Split(sep) => Some(split(trimmed, sep)),
    }
}

/// Elements between separators, each without the blanks around it; nothing for an
/// empty text.
fn split(inner: &str, sep: &str) -> Vec<Value> {
    if inner.trim().is_empty() || sep.is_empty() {
        return Vec::new();
    }
    inner
        .split(sep)
        .map(|e| Value::String(e.trim().to_string()))
        .collect()
}

/// Elements between separators in brackets, as [`split`], where an element written in
/// double quotes is whole whatever it holds (`[a, "b,c"]` is `a` and `b,c`), its quotes
/// taken off and `\"` read as `"`. A quote anywhere else is part of the text (`5" pipe`).
fn split_quoted(inner: &str, sep: &str) -> Vec<Value> {
    if inner.trim().is_empty() || sep.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut rest = inner;
    loop {
        if let Some((text, after)) = quoted(rest.trim_start()) {
            let after = after.trim_start();
            if after.is_empty() {
                out.push(Value::String(text));
                break;
            }
            if let Some(next) = after.strip_prefix(sep) {
                out.push(Value::String(text));
                rest = next;
                continue;
            }
        }
        match rest.find(sep) {
            Some(i) => {
                out.push(Value::String(rest[..i].trim().to_string()));
                rest = &rest[i + sep.len()..];
            }
            None => {
                out.push(Value::String(rest.trim().to_string()));
                break;
            }
        }
    }
    out
}

/// A text that starts with an element in double quotes: the element without them, and
/// what follows the closing quote. `None` when it does not start with a quote or the
/// quote is never closed.
fn quoted(text: &str) -> Option<(String, &str)> {
    let body = text.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => out.push(chars.next().map_or('\\', |(_, next)| next)),
            '"' => return Some((out, &body[i + 1..])),
            c => out.push(c),
        }
    }
    None
}

/// An element as it reads and is compared: a text without its quotes, a number as
/// JSON writes it, a nested map or list as its JSON text, `null` as an empty element.
pub fn element_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        other => crate::maps::value_text(other),
    }
}

/// The elements of a cell as text: [`values`], each read by [`element_text`].
pub fn elements(text: &str, form: &ListForm) -> Option<Vec<String>> {
    values(text, form).map(|items| items.iter().map(element_text).collect())
}

/// A cell in brackets that is a list: a JSON array, or any text in `[` `]`.
fn in_brackets(text: &str) -> bool {
    let t = text.trim();
    t.starts_with('[') && t.ends_with(']') && t.len() >= 2
}

/// An empty list in brackets: `[]`, `[ ]`.
fn is_empty_list(text: &str) -> bool {
    text.trim()
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .is_some_and(|inside| inside.trim().is_empty())
}

/// Whether a column holds lists by itself: a text column where nearly every value of a
/// sample is in brackets. The sample skips empty cells and empty lists (`[]`), so where
/// they stand in the column changes nothing; a column whose filled cells are all `[]`
/// holds lists. The app decides it once over the loaded table
/// ([`crate::app::App::nested`]).
pub fn is_list_series(series: &Series) -> bool {
    let Ok(text) = series.str() else {
        return false;
    };
    let mut empty = false;
    let sample: Vec<&str> = text
        .into_iter()
        .flatten()
        .filter(|t| {
            let skip = is_empty_list(t);
            empty |= skip;
            !skip && !t.trim().is_empty()
        })
        .take(SAMPLE_ROWS)
        .collect();
    if sample.is_empty() {
        return empty;
    }
    let lists = sample.iter().filter(|t| in_brackets(t)).count();
    lists * 10 >= sample.len() * 9
}

/// The separator found most often in a sample of the column, among `|`, `,` and `;`
/// (a tie goes in that order); `,` when there is none.
pub fn propose_separator(series: &Series) -> String {
    let Ok(text) = series.cast(&DataType::String) else {
        return ",".to_string();
    };
    let Ok(text) = text.str() else {
        return ",".to_string();
    };
    let mut counts = [0usize; 3];
    for value in text.into_iter().flatten().take(SEPARATOR_SAMPLE) {
        for c in value.chars() {
            if let Some(i) = SEPARATORS.iter().position(|s| *s == c) {
                counts[i] += 1;
            }
        }
    }
    let best = (0..3).max_by_key(|&i| (counts[i], 3 - i)).unwrap_or(1);
    if counts[best] == 0 {
        ",".to_string()
    } else {
        SEPARATORS[best].to_string()
    }
}

/// A list too long for `width` cells, said by how many items it has: `[3 items]` (cut
/// with `…` when even that does not fit). `None` when the text is not a list in this
/// form, or fits as it is, flat on one line.
pub fn list_line(text: &str, width: usize, form: &ListForm) -> Option<String> {
    let flat = text.replace(['\n', '\r', '\t'], " ");
    if flat.chars().count() <= width {
        return None;
    }
    let items = values(text, form)?;
    let n = items.len();
    let said = format!(
        "[{} {}]",
        crate::app::group_digits(&n.to_string()),
        if n == 1 { "item" } else { "items" }
    );
    if said.chars().count() <= width {
        return Some(said);
    }
    let mut cut: String = said.chars().take(width.saturating_sub(1)).collect();
    if width > 0 {
        cut.push('…');
    }
    Some(cut)
}

/// What the elements of a list column are, over some rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Elements {
    /// Every element with the rows that hold it (a list holding it twice counts once),
    /// the most rows first, then by text.
    pub counts: Vec<(String, usize)>,
    /// Rows counted.
    pub rows: usize,
    /// Rows with no element: an empty cell, an empty list, a cell that is not a list.
    pub empty: usize,
    /// Empty lists (`[]`), among `empty`.
    pub empty_lists: usize,
    /// Items in each list (cells that are lists), in row order.
    pub per_list: Vec<usize>,
    /// The first row (of the rows counted) that holds each element.
    pub first: HashMap<String, usize>,
}

impl Elements {
    /// The median and the largest count of items per list.
    pub fn median_most(&self) -> Option<(usize, usize)> {
        let mut sorted = self.per_list.clone();
        sorted.sort_unstable();
        let i = crate::app::nearest_rank(sorted.len(), 0.5)?;
        Some((sorted[i], *sorted.last()?))
    }
}

/// Counts the elements of every cell of `series`.
pub fn count(series: &Series, form: &ListForm) -> Elements {
    let mut out = Elements {
        rows: series.len(),
        ..Elements::default()
    };
    let text = series.cast(&DataType::String).ok();
    let Some(text) = text.as_ref().and_then(|t| t.str().ok()) else {
        out.empty = series.len();
        return out;
    };
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (row, cell) in text.into_iter().enumerate() {
        let Some(items) = cell.and_then(|c| elements(c, form)) else {
            out.empty += 1;
            continue;
        };
        out.per_list.push(items.len());
        if items.is_empty() {
            out.empty += 1;
            out.empty_lists += 1;
            continue;
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for item in &items {
            if seen.insert(item.as_str()) {
                *counts.entry(item.clone()).or_default() += 1;
                out.first.entry(item.clone()).or_insert(row);
            }
        }
    }
    let mut counts: Vec<(String, usize)> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out.counts = counts;
    out
}

/// A filter that keeps the rows whose list holds one of `values` (`None`: the rows
/// with no element), for a list in `form`; with `negate`, the rows whose list holds
/// none of them (`holds none of`).
#[derive(Debug, Clone, PartialEq)]
pub struct Holds {
    pub values: Vec<Option<String>>,
    pub form: ListForm,
    pub negate: bool,
}

/// `holds ["gift","rush"]`, and `holds ["a","b"] split "|"` for a list split at a
/// separator chosen with `t`. The elements are a JSON array, as in `in [...]`, so any
/// element survives being stored and shown; `null` is the rows with no element.
pub fn holds_query(values: &[Option<&str>], form: &ListForm) -> String {
    holds_query_of(values, form, false)
}

/// [`holds_query`], or with `negate` the rows holding none of them:
/// `holds none of ["gift"]`, as `not in [...]` is to `in [...]`.
pub fn holds_query_of(values: &[Option<&str>], form: &ListForm, negate: bool) -> String {
    let list = serde_json::to_string(values).unwrap_or_else(|_| "[]".to_string());
    let word = if negate { "holds none of" } else { "holds" };
    match form {
        ListForm::Brackets => format!("{word} {list}"),
        ListForm::Split(sep) => format!(
            "{word} {list} split {}",
            serde_json::to_string(sep).unwrap_or_default()
        ),
    }
}

/// The filter `holds [...]` or `holds none of [...]`, as [`holds_query_of`] writes it.
/// `None` for anything else, which stays what it was (a pattern: `holds` alone looks
/// for the word).
pub fn parse_holds(query: &str) -> Option<Holds> {
    let rest = query.trim().strip_prefix("holds")?.trim_start();
    let (negate, rest) = match rest.strip_prefix("none of") {
        Some(after) => (true, after.trim_start()),
        None => (false, rest),
    };
    if !rest.starts_with('[') {
        return None;
    }
    let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Vec<Option<String>>>();
    let values = stream.next()?.ok()?;
    let tail = rest[stream.byte_offset()..].trim();
    let form = if tail.is_empty() {
        ListForm::Brackets
    } else {
        let sep = tail.strip_prefix("split")?.trim();
        let sep: String = serde_json::from_str(sep).ok()?;
        if sep.is_empty() {
            return None;
        }
        ListForm::Split(sep)
    };
    Some(Holds {
        values,
        form,
        negate,
    })
}

impl Holds {
    /// Whether a cell's list holds one of the elements (before `negate`).
    pub fn holds(&self, cell: Option<&str>, wanted: &HashSet<&str>, empty: bool) -> bool {
        match cell.and_then(|c| elements(c, &self.form)) {
            Some(items) if !items.is_empty() => items.iter().any(|e| wanted.contains(e.as_str())),
            _ => empty,
        }
    }

    /// Which cells of a column the filter keeps.
    pub fn mask(&self, column: &Column) -> PolarsResult<Column> {
        let text = column.as_materialized_series().cast(&DataType::String)?;
        let text = text.str()?;
        let wanted: HashSet<&str> = self.values.iter().flatten().map(String::as_str).collect();
        let empty = self.values.iter().any(Option::is_none);
        let kept: BooleanChunked = text
            .into_iter()
            .map(|cell| Some(self.holds(cell, &wanted, empty) != self.negate))
            .collect();
        Ok(kept.with_name(column.name().clone()).into_series().into())
    }

    /// The filter as the bar says it: the elements spelled out up to three, else
    /// counted.
    pub fn label(&self) -> String {
        let split = match &self.form {
            ListForm::Brackets => String::new(),
            ListForm::Split(sep) => format!(" split {sep}"),
        };
        let word = if self.negate {
            "holds none of"
        } else {
            "holds"
        };
        if self.values.len() > 3 {
            return format!("{word} ({} elements){split}", self.values.len());
        }
        let list = serde_json::to_string(&self.values).unwrap_or_default();
        format!("{word} {list}{split}")
    }
}

/// What the elements of a list column are in SQL, for `W`: an `ARRAY` of numbers (with
/// the spellings of each value found in the column, as cuadro compares their text) or
/// of texts; a list split at a separator is always texts.
#[derive(Debug, Clone, PartialEq)]
pub enum SqlElements {
    /// Number value ([`number_key`]) → the spellings of it found in the column.
    Numbers(HashMap<String, Vec<String>>),
    Texts,
}

/// A number's value as a text two spellings of it share: `1`, `1.0` and `1e0` read
/// `1`. Whole numbers keep every digit. `None` when `text` is not a number.
fn number_key(text: &str) -> Option<String> {
    if let Ok(whole) = text.parse::<i128>() {
        return Some(whole.to_string());
    }
    let x: f64 = text.parse().ok().filter(|x: &f64| x.is_finite())?;
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return Some((x as i128).to_string());
    }
    Some(format!("{x:e}"))
}

/// The kind of the elements of a list column, over every cell (a JSON number is a
/// number, a JSON text a text; elements written without quotes are numbers when every
/// one is; a list split at a separator holds texts). `Err` when no SQL array holds them
/// as cuadro reads them: maps or lists as elements, true/false, numbers and texts
/// together in JSON, or for a split list, cells in brackets that `split` would not read
/// the way cuadro does.
pub fn sql_elements(series: &Series, form: &ListForm) -> Result<SqlElements, String> {
    let text = series.cast(&DataType::String).map_err(|e| e.to_string())?;
    let text = text.str().map_err(|e| e.to_string())?;
    let split = form.separator().is_some();
    let (mut numbers, mut texts, mut bare_numbers, mut bare_texts) = (false, false, false, false);
    let mut spelled: HashMap<String, Vec<String>> = HashMap::new();
    let mut spell = |value: &str| {
        if let Some(key) = number_key(value) {
            let spellings = spelled.entry(key).or_default();
            if !spellings.iter().any(|s| s == value) {
                spellings.push(value.to_string());
            }
        }
    };
    for cell in text.into_iter().flatten() {
        let trimmed = cell.trim();
        if split && in_brackets(trimmed) {
            return Err(
                "some of its cells are in brackets, which split would not read as cuadro does"
                    .to_string(),
            );
        }
        let json = in_brackets(trimmed)
            && matches!(
                serde_json::from_str::<Value>(&read::long_numbers_as_text(trimmed)),
                Ok(Value::Array(_))
            );
        let Some(items) = values(cell, form) else {
            continue;
        };
        for item in items {
            match item {
                Value::Object(_) | Value::Array(_) => {
                    return Err("its elements are maps or lists".to_string())
                }
                Value::Bool(_) => return Err("its elements are true or false".to_string()),
                Value::Null => {}
                Value::Number(n) => {
                    numbers = true;
                    spell(&n.to_string());
                }
                Value::String(_) if json => texts = true,
                Value::String(s) if s.is_empty() => {}
                Value::String(s) if !split && read::is_number_text(&s) => {
                    bare_numbers = true;
                    spell(&s);
                }
                Value::String(_) => bare_texts = true,
            }
        }
    }
    if numbers && (texts || bare_texts) {
        return Err("its elements are numbers and texts together".to_string());
    }
    Ok(if numbers || (bare_numbers && !bare_texts && !texts) {
        SqlElements::Numbers(spelled)
    } else {
        SqlElements::Texts
    })
}

/// The condition that keeps the rows a `holds` filter keeps, for a column written
/// `column` in SQL that is an `ARRAY` there of the elements' type (a list split at a
/// separator is a text there, split the same way). Elements go as numbers into a
/// number array and quoted into any other; "no element" is an empty array or `NULL`
/// (for a split text, `NULL` or blank text); the empty element (`""`, which is also
/// how cuadro reads a `null` element) is tested apart, as `NULL` or `''`. `holds none
/// of` is the opposite, with `NULL` read as false first so a row SQL cannot decide on
/// is kept as cuadro keeps it. `Err` when a number is written two ways in the column
/// (`1` and `1.0`): cuadro tells them apart, an array of numbers cannot.
pub fn holds_sql(column: &str, holds: &Holds, elements: &SqlElements) -> Result<String, String> {
    let split = holds.form.separator();
    let array = match split {
        None => column.to_string(),
        Some(sep) => format!(
            "transform(split({column}, {}), x -> trim(x))",
            crate::sql::literal(sep, false)
        ),
    };
    let mut literals = Vec::new();
    for value in holds.values.iter().flatten().filter(|v| !v.is_empty()) {
        match elements {
            SqlElements::Numbers(spelled) if split.is_none() => {
                // A text no element is written as keeps no row: it is left out.
                let Some(spellings) = number_key(value).and_then(|k| spelled.get(&k)) else {
                    continue;
                };
                if spellings.len() > 1 {
                    return Err(format!(
                        "its number {value} is written {}",
                        spellings.join(" and ")
                    ));
                }
                if spellings[0] == *value {
                    literals.push(value.clone());
                }
            }
            _ => literals.push(crate::sql::literal(value, false)),
        }
    }
    let numbers = matches!(elements, SqlElements::Numbers(_)) && split.is_none();
    let mut parts = Vec::new();
    if !literals.is_empty() {
        parts.push(format!(
            "arrays_overlap({array}, ARRAY[{}])",
            literals.join(", ")
        ));
    }
    if holds.values.iter().flatten().any(|v| v.is_empty()) {
        parts.push(match (split, numbers) {
            (Some(_), _) => format!("(trim({column}) <> '' AND any_match({array}, x -> x = ''))"),
            (None, true) => format!("any_match({column}, x -> x IS NULL)"),
            (None, false) => format!("any_match({column}, x -> x IS NULL OR x = '')"),
        });
    }
    if holds.values.iter().any(Option::is_none) {
        parts.push(format!("{column} IS NULL"));
        parts.push(match split {
            Some(_) => format!("trim({column}) = ''"),
            None => format!("cardinality({column}) = 0"),
        });
    }
    let holding = match parts.len() {
        0 => "FALSE".to_string(),
        1 => parts.remove(0),
        _ => format!("({})", parts.join(" OR ")),
    };
    Ok(match (holds.negate, holding.as_str()) {
        (false, _) => holding,
        (true, "FALSE") => "TRUE".to_string(),
        (true, _) => format!("NOT coalesce({holding}, false)"),
    })
}

impl crate::app::App {
    /// How the list column `name` is written: split at the separator chosen with `t`,
    /// or in brackets.
    pub fn form_of(&self, name: &str) -> ListForm {
        match (self.info.chosen.get(name), self.info.separators.get(name)) {
            (Some(crate::kind::Kind::List), Some(sep)) => ListForm::Split(sep.clone()),
            _ => ListForm::Brackets,
        }
    }

    /// The form of the column `col` when it is a list column: chosen with `t`, or in
    /// brackets by itself, as decided once over the loaded table ([`App::nested`]),
    /// unless `t` chose another kind. `None` for any other column, and on a grouped
    /// table.
    pub fn list_form(&self, col: usize) -> Option<ListForm> {
        if self.groupby.active {
            return None;
        }
        let name = self.headers.get(col)?;
        let column = self.view.column(name).ok()?;
        if column.dtype() != &DataType::String {
            return None;
        }
        match self.info.chosen.get(name) {
            Some(crate::kind::Kind::List) => Some(self.form_of(name)),
            Some(_) => None,
            None => (self.nested(col) == crate::maps::Nested::List).then_some(ListForm::Brackets),
        }
    }

    /// `u` on a list column: its elements with the rows of the view that hold each (and
    /// `(null)`, the rows with none), the most rows first. When the column already has
    /// a `holds` filter, the elements are counted without it, its own show ticked (for
    /// `holds none of`, every other one), and `Enter` replaces it, as the value list
    /// does with a list of values.
    pub fn build_list_values(&mut self, form: ListForm) {
        let col = self.state.selected_column().unwrap_or(0);
        let uv = &mut self.unique_values;
        uv.col = col;
        uv.query.clear();
        uv.searching = false;
        uv.all_but = false;
        let Some(name) = self.headers.get(col).cloned() else {
            return;
        };
        let kept = self
            .filter
            .filters
            .iter()
            .rposition(|(c, q)| *c == name && parse_holds(q).is_some());
        let count_view = |app: &Self| {
            app.view
                .column(&name)
                .map(|c| count(c.as_materialized_series(), &form))
                .unwrap_or_default()
        };
        let (elements, replaces) = match kept {
            Some(i) => {
                let row = self.viewport.row;
                let removed = self.filter.filters.remove(i);
                self.update_filter();
                let elements = count_view(self);
                self.filter.filters.insert(i, removed.clone());
                self.update_filter();
                self.viewport.row = row;
                (elements, Some(removed))
            }
            None => (count_view(self), None),
        };
        let mut values = elements.counts.clone();
        if elements.empty > 0 {
            values.push(("(null)".to_string(), elements.empty));
            values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        let uv = &mut self.unique_values;
        uv.truncated = values.len() > crate::config::MAX_UNIQUE;
        values.truncate(crate::config::MAX_UNIQUE);
        uv.total = elements.rows;
        uv.sums = None;
        let kept = replaces.as_ref().and_then(|(_, q)| parse_holds(q));
        uv.all_but = kept.as_ref().is_some_and(|h| h.negate);
        uv.checked = match kept {
            Some(holds) => {
                let named: HashSet<String> = holds
                    .values
                    .iter()
                    .map(|v| v.clone().unwrap_or_else(|| "(null)".to_string()))
                    .collect();
                values
                    .iter()
                    .filter(|(v, _)| named.contains(v) != holds.negate)
                    .map(|(v, _)| v.clone())
                    .collect()
            }
            None => HashSet::new(),
        };
        uv.replaces = replaces;
        uv.values = values;
        uv.filtered = uv.values.clone();
        uv.list = Some(form);
        let first = uv
            .filtered
            .iter()
            .position(|(v, _)| uv.checked.contains(v))
            .unwrap_or(0);
        uv.state = ratatui::widgets::TableState::default();
        if !uv.filtered.is_empty() {
            uv.state.select(Some(first));
        }
    }
}

/// The filter the value list of a list column stands for: the rows holding any ticked
/// element (`(null)` is the rows with none), or the element under the cursor when none
/// is ticked. `None` when it would keep every row: every line ticked.
pub fn checklist_query(uv: &crate::app::UniqueValuesState, form: &ListForm) -> Option<String> {
    let cell = |v: &str| (v != "(null)").then(|| v.to_string());
    if uv.checked.is_empty() {
        let (value, _) = uv.filtered.get(uv.state.selected()?)?;
        let one = cell(value);
        return Some(holds_query(&[one.as_deref()], form));
    }
    let (ticked, unticked): (Vec<_>, Vec<_>) =
        uv.values.iter().partition(|(v, _)| uv.checked.contains(v));
    if unticked.is_empty() && !uv.truncated {
        return None;
    }
    // Every element ticked, then a few unticked: the rows holding none of those few,
    // as the value list of any column writes `not in`.
    let (named, negate) = match uv.all_but && !uv.truncated {
        true => (unticked, true),
        false => (ticked, false),
    };
    let named: Vec<Option<String>> = named.iter().map(|(v, _)| cell(v)).collect();
    let refs: Vec<Option<&str>> = named.iter().map(|v| v.as_deref()).collect();
    Some(holds_query_of(&refs, form, negate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(cells: &[Option<&str>]) -> Series {
        Series::new("tags".into(), cells)
    }

    fn el(text: &str) -> Option<Vec<String>> {
        elements(text, &ListForm::Brackets)
    }

    #[test]
    fn json_arrays_and_bracketed_text_are_lists_and_a_label_with_bars_is_not() {
        assert_eq!(el(r#"[1, 2]"#), Some(vec!["1".into(), "2".into()]));
        assert_eq!(
            el(r#"["gift","rush"]"#),
            Some(vec!["gift".into(), "rush".into()])
        );
        assert_eq!(
            el(r#"[{"sku":"A","qty":2}]"#),
            Some(vec![r#"{"qty":2,"sku":"A"}"#.into()])
        );
        assert_eq!(el("[gift, rush]"), Some(vec!["gift".into(), "rush".into()]));
        assert_eq!(el("[, rush]"), Some(vec!["".into(), "rush".into()]));
        assert_eq!(el("[]"), Some(vec![]));
        assert_eq!(el("[ ]"), Some(vec![]));
        assert_eq!(el(r#"[null, "a"]"#), Some(vec!["".into(), "a".into()]));
        // Elements with spaces and quotes keep them.
        assert_eq!(
            el(r#"["gift wrap", "say \"hi\""]"#),
            Some(vec!["gift wrap".into(), r#"say "hi""#.into()])
        );
        assert_eq!(
            el("[gift wrap, next day]"),
            Some(vec!["gift wrap".into(), "next day".into()])
        );
        // Not in brackets: not a list, whatever it holds.
        assert_eq!(el("north|retail"), None);
        assert_eq!(el("a, b"), None);
        // Chosen by hand with a separator, it is.
        let bar = ListForm::Split("|".into());
        assert_eq!(
            elements("north| retail |", &bar),
            Some(vec!["north".into(), "retail".into(), "".into()])
        );
        assert_eq!(elements("", &bar), Some(vec![]));
        assert_eq!(elements("[a|b]", &bar), Some(vec!["a".into(), "b".into()]));
        assert_eq!(
            elements(r#"["a","b"]"#, &bar),
            Some(vec!["a".into(), "b".into()])
        );
        // A whole number too long for 64 bits keeps every digit.
        assert_eq!(
            el("[123456789012345678901234]"),
            Some(vec!["123456789012345678901234".into()])
        );
    }

    #[test]
    fn an_element_in_double_quotes_is_whole_in_bracketed_text() {
        assert_eq!(el(r#"[a, "b,c"]"#), Some(vec!["a".into(), "b,c".into()]));
        assert_eq!(
            el(r#"["say \"hi\", then go" , x]"#),
            Some(vec![r#"say "hi", then go"#.into(), "x".into()])
        );
        // A quote that does not open an element is part of its text.
        assert_eq!(
            el(r#"[5" pipe, 3" pipe]"#),
            Some(vec![r#"5" pipe"#.into(), r#"3" pipe"#.into()])
        );
        // A quote never closed: split as before.
        assert_eq!(el(r#"["a, b]"#), Some(vec![r#""a"#.into(), "b".into()]));
        let s = texts(&[Some(r#"[a, "b,c"]"#), Some("[b, c]")]);
        let kept = parse_holds(r#"holds ["b,c"]"#)
            .unwrap()
            .mask(&s.into())
            .unwrap();
        let kept: Vec<Option<bool>> = kept
            .as_materialized_series()
            .bool()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(kept, [Some(true), Some(false)]);
    }

    #[test]
    fn a_column_is_a_list_column_when_nearly_every_filled_value_is_in_brackets() {
        let json = texts(&[Some(r#"["a"]"#), None, Some("[]"), Some(r#"["b","c"]"#)]);
        assert!(is_list_series(&json));
        let bracketed = texts(&[Some("[a, b]"), Some("[, x]"), Some("[c]")]);
        assert!(is_list_series(&bracketed));
        let labels = texts(&[Some("north|retail"), Some("south|web"), Some("a,b;c")]);
        assert!(!is_list_series(&labels));
        // Filled cells that are all empty lists: a list column, every row with none.
        let only_empty = texts(&[Some("[]"), None, Some("[ ]")]);
        assert!(is_list_series(&only_empty));
        // Empty lists first are skipped by the sample, however many.
        let mut late: Vec<Option<&str>> = vec![Some("[]"); 60];
        late.extend(vec![Some("[gift, rush]"); 40]);
        assert!(is_list_series(&texts(&late)));
        let none = texts(&[None, None]);
        assert!(!is_list_series(&none));
        let mixed = texts(&[Some("[a]"), Some("plain"), Some("more")]);
        assert!(!is_list_series(&mixed));
        let numbers = Series::new("n".into(), [1i64, 2]);
        assert!(!is_list_series(&numbers));
    }

    #[test]
    fn the_separator_proposed_is_the_one_found_most_often() {
        let s = texts(&[Some("a|b|c"), Some("d,e"), Some("f|g")]);
        assert_eq!(propose_separator(&s), "|");
        let s = texts(&[Some("a;b;c"), Some("d,e")]);
        assert_eq!(propose_separator(&s), ";");
        let s = texts(&[Some("a,b"), Some("c;d")]);
        assert_eq!(propose_separator(&s), ",", "a tie goes in the order | , ;");
        let s = texts(&[Some("plain"), None]);
        assert_eq!(propose_separator(&s), ",");
    }

    #[test]
    fn elements_are_counted_by_the_rows_that_hold_them() {
        let s = texts(&[
            Some(r#"["gift","rush","gift"]"#),
            Some(r#"["rush"]"#),
            Some("[]"),
            None,
            Some("not a list"),
            Some(r#"["ab"]"#),
        ]);
        let e = count(&s, &ListForm::Brackets);
        assert_eq!(
            e.counts,
            [
                ("rush".to_string(), 2),
                ("ab".to_string(), 1),
                ("gift".to_string(), 1)
            ]
        );
        assert_eq!((e.rows, e.empty, e.empty_lists), (6, 3, 1));
        assert_eq!(e.per_list, [3, 1, 0, 1]);
        assert_eq!(e.median_most(), Some((1, 3)));
        assert_eq!(e.first["rush"], 0);
        assert_eq!(e.first["ab"], 5);
    }

    #[test]
    fn holds_is_exact_on_elements_and_reads_back_as_written() {
        let s = texts(&[
            Some(r#"["abc"]"#),
            Some(r#"["ab","x"]"#),
            Some("[]"),
            None,
            Some("[ab c, abc]"),
        ]);
        let query = holds_query(&[Some("ab")], &ListForm::Brackets);
        assert_eq!(query, r#"holds ["ab"]"#);
        let holds = parse_holds(&query).unwrap();
        let kept: Vec<Option<bool>> = holds
            .mask(&s.clone().into())
            .unwrap()
            .as_materialized_series()
            .bool()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(
            kept,
            [
                Some(false),
                Some(true),
                Some(false),
                Some(false),
                Some(false)
            ]
        );
        // `null` keeps the rows with no element.
        let none = parse_holds(r#"holds [null]"#).unwrap();
        let kept: Vec<bool> = none
            .mask(&s.into())
            .unwrap()
            .as_materialized_series()
            .bool()
            .unwrap()
            .into_iter()
            .map(|v| v.unwrap())
            .collect();
        assert_eq!(kept, [false, false, true, true, false]);
        // With a separator.
        let q = holds_query(&[Some("a b"), Some("\"q\"")], &ListForm::Split("|".into()));
        assert_eq!(q, r#"holds ["a b","\"q\""] split "|""#);
        let back = parse_holds(&q).unwrap();
        assert_eq!(back.form, ListForm::Split("|".into()));
        assert_eq!(back.values, [Some("a b".into()), Some("\"q\"".into())]);
        // Anything else is not this filter.
        assert!(parse_holds("holds").is_none());
        assert!(parse_holds("holds gift").is_none());
        assert!(parse_holds(r#"holds ["a"] spilt "|""#).is_none());
        assert_eq!(back.label(), r#"holds ["a b","\"q\""] split |"#);
        let many = parse_holds(r#"holds ["a","b","c","d"]"#).unwrap();
        assert_eq!(many.label(), "holds (4 elements)");
    }

    /// The SQL `W` writes for `query` on a column of `cells` in `form`, or why not.
    fn sql_of(cells: &[Option<&str>], query: &str) -> Result<String, String> {
        let holds = parse_holds(query).unwrap();
        let kind = sql_elements(&texts(cells), &holds.form)?;
        holds_sql("c", &holds, &kind)
    }

    #[test]
    fn holds_is_written_as_sql_for_arrays_and_refused_for_lists_of_maps() {
        let json = texts(&[Some(r#"["gift","O'Neil"]"#), Some("[]")]);
        let holds = parse_holds(r#"holds ["gift","O'Neil"]"#).unwrap();
        let kind = sql_elements(&json, &ListForm::Brackets).unwrap();
        assert_eq!(kind, SqlElements::Texts);
        assert_eq!(
            holds_sql("tags", &holds, &kind).unwrap(),
            "arrays_overlap(tags, ARRAY['gift', 'O''Neil'])"
        );
        let numbers = texts(&[Some("[1, 2]"), Some("[3]")]);
        let kind = sql_elements(&numbers, &ListForm::Brackets).unwrap();
        assert!(matches!(kind, SqlElements::Numbers(_)));
        let holds = parse_holds(r#"holds ["2",null]"#).unwrap();
        assert_eq!(
            holds_sql("qty", &holds, &kind).unwrap(),
            "(arrays_overlap(qty, ARRAY[2]) OR qty IS NULL OR cardinality(qty) = 0)"
        );
        // JSON texts that look like numbers are texts.
        let quoted = texts(&[Some(r#"["1","2"]"#)]);
        assert_eq!(
            sql_elements(&quoted, &ListForm::Brackets).unwrap(),
            SqlElements::Texts
        );
        let maps = texts(&[Some(r#"[{"sku":"A"}]"#)]);
        assert!(sql_elements(&maps, &ListForm::Brackets).is_err());
        let mixed = texts(&[Some(r#"[1, "a"]"#)]);
        assert!(sql_elements(&mixed, &ListForm::Brackets).is_err());
        let holds = parse_holds(r#"holds ["a"] split "|""#).unwrap();
        assert_eq!(
            holds_sql("labels", &holds, &SqlElements::Texts).unwrap(),
            "arrays_overlap(transform(split(labels, '|'), x -> trim(x)), ARRAY['a'])"
        );
    }

    #[test]
    fn the_empty_element_is_written_as_null_or_empty_text_by_the_elements_type() {
        // [null, "a"] holds the empty element, as cuadro reads a null one: SQL tests
        // NULL and '' apart, never ARRAY[''] (NULL never equals '').
        let cells = [
            Some(r#"[null, "a"]"#),
            Some(r#"["b"]"#),
            Some(r#"["", "c"]"#),
        ];
        assert_eq!(
            sql_of(&cells, r#"holds [""]"#).unwrap(),
            "any_match(c, x -> x IS NULL OR x = '')"
        );
        // In a number array the empty element can only be NULL: no '' against numbers.
        let numbers = [Some("[null, 1]"), Some("[2]")];
        assert_eq!(
            sql_of(&numbers, r#"holds ["", "2"]"#).unwrap(),
            "(arrays_overlap(c, ARRAY[2]) OR any_match(c, x -> x IS NULL))"
        );
        // Split text: '' is an element only of a text that is not blank.
        let split = [Some("a||b"), Some(""), Some("c")];
        assert_eq!(
            sql_of(&split, r#"holds [""] split "|""#).unwrap(),
            "(trim(c) <> '' AND any_match(transform(split(c, '|'), x -> trim(x)), x -> x = ''))"
        );
    }

    #[test]
    fn a_split_list_is_texts_whatever_its_elements_look_like() {
        let ids = [Some("101|202"), Some("303")];
        assert_eq!(
            sql_of(&ids, r#"holds ["101"] split "|""#).unwrap(),
            "arrays_overlap(transform(split(c, '|'), x -> trim(x)), ARRAY['101'])"
        );
        // Cells in brackets in a split list: split would cut them elsewhere.
        let bracketed = [Some("101|202"), Some("[303|404]")];
        assert!(sql_of(&bracketed, r#"holds ["101"] split "|""#)
            .unwrap_err()
            .contains("brackets"));
    }

    #[test]
    fn no_element_is_written_as_null_or_empty_for_arrays_and_null_or_blank_for_split_text() {
        let tags = [Some(r#"["a"]"#), Some("[]"), None];
        assert_eq!(
            sql_of(&tags, "holds [null]").unwrap(),
            "(c IS NULL OR cardinality(c) = 0)"
        );
        // split('', '|') is [''], whose cardinality is 1: blank text is tested as such.
        let split = [Some("a|b"), Some("  "), None];
        assert_eq!(
            sql_of(&split, r#"holds [null] split "|""#).unwrap(),
            "(c IS NULL OR trim(c) = '')"
        );
    }

    #[test]
    fn holds_none_of_is_written_as_the_opposite_with_null_read_as_false() {
        let tags = [Some(r#"["gift","rush"]"#), Some(r#"[null, "a"]"#), None];
        assert_eq!(
            sql_of(&tags, r#"holds none of ["gift"]"#).unwrap(),
            "NOT coalesce(arrays_overlap(c, ARRAY['gift']), false)"
        );
        assert_eq!(
            sql_of(&tags, r#"holds none of ["gift",null]"#).unwrap(),
            "NOT coalesce((arrays_overlap(c, ARRAY['gift']) OR c IS NULL OR cardinality(c) = 0), false)"
        );
    }

    #[test]
    fn numbers_written_two_ways_true_or_false_and_texts_no_element_has_are_handled() {
        // 1 and 1.0 are one value in a number array, two elements in cuadro.
        let two = [Some("[1, 2]"), Some("[1.0]")];
        let why = sql_of(&two, r#"holds ["1"]"#).unwrap_err();
        assert_eq!(why, "its number 1 is written 1 and 1.0");
        // A number written one way only is fine; one no element has keeps no row.
        assert_eq!(
            sql_of(&two, r#"holds ["2", "7"]"#).unwrap(),
            "arrays_overlap(c, ARRAY[2])"
        );
        assert_eq!(sql_of(&two, r#"holds ["7"]"#).unwrap(), "FALSE");
        // Written 2.0 in the column, asked as 2: cuadro keeps no row, nor does SQL.
        let decimal = [Some("[2.0]")];
        assert_eq!(sql_of(&decimal, r#"holds ["2"]"#).unwrap(), "FALSE");
        let flags = [Some("[true, false]")];
        assert_eq!(
            sql_of(&flags, r#"holds ["true"]"#).unwrap_err(),
            "its elements are true or false"
        );
    }

    #[test]
    fn a_list_too_long_for_its_column_is_said_by_its_items_in_every_form() {
        let b = ListForm::Brackets;
        assert_eq!(list_line("[gift, rush, fragile]", 40, &b), None);
        assert_eq!(
            list_line("[gift, rush, fragile]", 12, &b).as_deref(),
            Some("[3 items]")
        );
        assert_eq!(list_line("[, x]", 3, &b).as_deref(), Some("[2…"));
        assert_eq!(list_line("not a list at all", 5, &b), None);
        let bar = ListForm::Split("|".into());
        assert_eq!(list_line("a|b|c|d|e", 6, &bar).as_deref(), Some("[5 it…"));
        assert_eq!(
            list_line("one long item", 10, &bar).as_deref(),
            Some("[1 item]")
        );
    }

    // --- Lists in the app ---

    use crate::app::{App, Mode};
    use crate::maps::closed::tests::draw;
    use crate::maps::fold::tests::{go_to, press};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(app: &mut App, code: KeyCode) {
        crate::events::dispatch_viewer_key(app, &KeyEvent::new(code, KeyModifiers::NONE));
        app.checkpoint();
    }

    fn type_in(app: &mut App, text: &str) {
        for c in text.chars() {
            key(app, KeyCode::Char(c));
        }
    }

    /// Orders with tags (a JSON list), sizes (the bracketed list some engines write), a
    /// segment of two words joined by `|` (a label, not a list by itself) and lines (a
    /// list of maps).
    fn tagged() -> App {
        let df = df! {
            "order" => [1i64, 2, 3, 4, 5, 6, 7, 8],
            "tags" => [
                Some(r#"["gift","rush"]"#),
                Some(r#"["ab"]"#),
                Some(r#"["abc"]"#),
                Some("[]"),
                None,
                Some(r#"["gift wrap","say \"hi\"","gift wrap"]"#),
                Some(r#"["rush"]"#),
                Some(r#"["ab","abc"]"#),
            ],
            "sizes" => ["[S, M]", "[M]", "[, XL]", "[]", "[S]", "[L, M]", "[M]", "[S, L]"],
            "segment" => [
                "north|retail", "south|web", "north|web", "east|retail",
                "south|retail", "north|retail", "east|web", "south|web",
            ],
            "lines" => [
                r#"[{"sku":"A-1"}]"#, r#"[{"sku":"B-2"},{"sku":"A-1"}]"#, "[]", r#"[{"sku":"C-3"}]"#,
                r#"[{"sku":"A-1"}]"#, "[]", r#"[{"sku":"B-2"}]"#, r#"[{"sku":"A-1"}]"#,
            ],
            "amount" => [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0],
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(1));
        app
    }

    #[test]
    fn lists_are_seen_by_themselves_and_a_label_with_bars_only_by_hand() {
        let mut app = tagged();
        for name in ["tags", "sizes", "lines"] {
            let col = app.headers.iter().position(|h| h == name).unwrap();
            assert_eq!(app.list_form(col), Some(ListForm::Brackets), "{name}");
            assert_eq!(app.column_kind(col), crate::kind::Kind::List, "{name}");
        }
        assert_eq!(app.list_form(3), None, "segment is a label");
        assert_eq!(app.column_kind(3), crate::kind::Kind::Category);
        // Grouped, a list is a value of its group like any text.
        press(&mut app, 'b');
        go_to(&mut app, "amount");
        press(&mut app, 'a');
        press(&mut app, 'B');
        assert!(app.groupby.active);
        assert_eq!(app.list_form(0), None);
    }

    /// 300 orders with sizes written as some engines write lists: `[]` sorts before
    /// `[l]` and `[s, m]` (`]` comes before the letters).
    fn sized() -> App {
        let sizes: Vec<&str> = (0..300).map(|i| ["[s, m]", "[]", "[l]"][i % 3]).collect();
        let extra: Vec<&str> = (0..300)
            .map(|i| [r#"{"note":"gift"}"#, "{}", r#"{"rush":1}"#][i % 3])
            .collect();
        let df = df! {
            "order" => (1..=300i64).collect::<Vec<_>>(),
            "sizes" => sizes,
            "extra" => extra,
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(1));
        app
    }

    #[test]
    fn a_list_stays_a_list_whatever_the_view_sorts_or_filters_first() {
        let mut app = sized();
        // Sorted, the first 100 rows are `[]`: still a list.
        press(&mut app, 's');
        let first = app.view.column("sizes").unwrap().str().unwrap().get(0);
        assert_eq!(first, Some("[]"));
        assert_eq!(app.list_form(1), Some(ListForm::Brackets));
        assert_eq!(app.column_kind(1), crate::kind::Kind::List);
        press(&mut app, 'u');
        assert!(app.unique_values.list.is_some());
        assert!(app.unique_values.values.iter().any(|(v, _)| v == "m"));
        key(&mut app, KeyCode::Esc);
        press(&mut app, 'L');
        assert!(app.new_tab.take().is_some(), "{:?}", app.status);
        press(&mut app, 'S');
        // Only the rows with none left: u still lists elements, with (no items)
        // ticked, and Enter replaces the filter.
        app.add_filter("sizes", "holds [null]").unwrap();
        assert_eq!(app.view.height(), 100);
        assert_eq!(app.list_form(1), Some(ListForm::Brackets));
        press(&mut app, 'u');
        assert!(app.unique_values.list.is_some());
        assert!(app.unique_values.checked.contains("(null)"));
        assert!(app.unique_values.replaces.is_some());
        let s = app
            .unique_values
            .filtered
            .iter()
            .position(|(v, _)| v == "s")
            .unwrap();
        app.unique_values.state.select(Some(s));
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.filters.len(), 1, "{:?}", app.filter.filters);
        assert_eq!(app.view.height(), 200);
        // No rows in view: the column is still a list.
        app.add_filter("order", "> 1000").unwrap();
        assert_eq!(app.view.height(), 0);
        assert_eq!(app.list_form(1), Some(ListForm::Brackets));
        assert_eq!(app.column_kind(1), crate::kind::Kind::List);
    }

    #[test]
    fn a_map_stays_a_map_whatever_the_view_sorts_or_filters_first() {
        let mut app = sized();
        go_to(&mut app, "extra");
        // Sorted by its text high to low, the first 100 rows are `{}`.
        app.sort_by_column();
        app.sort_by_column();
        let first = app.view.column("extra").unwrap().str().unwrap().get(0);
        assert_eq!(first, Some("{}"));
        assert!(app.is_map_column(2));
        assert_eq!(app.column_kind(2), crate::kind::Kind::Map);
        app.sort_by_column();
        app.add_filter("extra", "= {}").unwrap();
        assert_eq!(app.view.height(), 100);
        assert!(app.is_map_column(2));
        assert_eq!(app.column_kind(2), crate::kind::Kind::Map);
        app.add_filter("order", "> 1000").unwrap();
        assert!(app.is_map_column(2));
        assert_eq!(app.column_kind(2), crate::kind::Kind::Map);
    }

    #[test]
    fn t_offers_list_proposes_the_separator_and_keeps_it_for_the_column() {
        let mut app = tagged();
        go_to(&mut app, "segment");
        press(&mut app, 'e');
        // category → list: the separator found most often, ready to change.
        press(&mut app, 't');
        let ask = app.info.asking.clone().unwrap();
        assert_eq!((ask.name.as_str(), ask.text.as_str()), ("segment", "|"));
        assert!(app.is_typing(), "the prompt takes every key");
        let screen = draw(&mut app, 120, 30);
        assert!(screen.contains("List: split segment at |_"), "{screen}");
        assert!(screen.contains("Enter  Split at it"), "{screen}");
        // Esc: the kind stays, and the next t goes past list.
        key(&mut app, KeyCode::Esc);
        assert!(app.info.asking.is_none());
        assert_eq!(
            app.info.open.as_ref().unwrap().kind,
            crate::kind::Kind::Category
        );
        press(&mut app, 't');
        assert!(app.info.asking.is_none());
        assert_eq!(
            app.info.open.as_ref().unwrap().kind,
            crate::kind::Kind::Other
        );
        // Round again to list (id, category, list); the separator can be changed.
        press(&mut app, 't');
        press(&mut app, 't');
        press(&mut app, 't');
        assert!(app.info.asking.is_some());
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.info.asking.as_ref().unwrap().text, "");
        key(&mut app, KeyCode::Enter);
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("Type the separator"));
        type_in(&mut app, "|");
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ segment is a list split at | ")
        );
        let info = app.info.open.as_ref().unwrap();
        assert_eq!(info.kind, crate::kind::Kind::List);
        assert!(
            info.lines.iter().any(|l| l.fact.label == "retail"),
            "split at |"
        );
        key(&mut app, KeyCode::Esc);
        // The choice holds for the column: u, p and L read it as a list.
        assert_eq!(app.list_form(3), Some(ListForm::Split("|".into())));
        press(&mut app, 'u');
        assert_eq!(app.unique_values.values[0], ("retail".to_string(), 4));
        key(&mut app, KeyCode::Esc);
        press(&mut app, 'L');
        let tab = app.new_tab.take().unwrap();
        assert_eq!(tab.app.view.height(), 16);
        assert!(tab.app.headers.contains(&"segment.item".to_string()));
    }

    #[test]
    fn the_mouse_waits_while_the_separator_prompt_is_open() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let mut app = tagged();
        go_to(&mut app, "segment");
        press(&mut app, 'e');
        press(&mut app, 't');
        assert!(app.info.asking.is_some());
        draw(&mut app, 120, 30);
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::ScrollDown,
        ] {
            let click = MouseEvent {
                kind,
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            };
            crate::events::dispatch_viewer_mouse(&mut app, &click);
        }
        assert_eq!(app.mode, Mode::Info);
        assert!(app.info.open.is_some(), "the box stays under the prompt");
        assert_eq!(app.info.open.as_ref().unwrap().name, "segment");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.list_form(3), Some(ListForm::Split("|".into())));
    }

    #[test]
    fn u_counts_each_element_and_enter_keeps_the_rows_holding_any_exactly() {
        let mut app = tagged();
        press(&mut app, 'u');
        assert_eq!(app.mode, Mode::UniqueValues);
        let uv = &app.unique_values;
        assert!(uv.list.is_some());
        assert_eq!(
            uv.values,
            [
                ("(null)".to_string(), 2),
                ("ab".to_string(), 2),
                ("abc".to_string(), 2),
                ("gift".to_string(), 1),
                ("gift wrap".to_string(), 1),
                ("rush".to_string(), 2),
                ("say \"hi\"".to_string(), 1),
            ]
            .into_iter()
            .collect::<Vec<_>>()
            .tap_sorted()
        );
        assert_eq!(uv.total, 8);
        let screen = draw(&mut app, 120, 30);
        assert!(screen.contains("Elements: tags"), "{screen}");
        assert!(screen.contains("(no items)"), "{screen}");
        assert!(!screen.contains("Sum a column"), "{screen}");
        // Tick ab alone: the row holding only abc is not kept.
        let ab = app
            .unique_values
            .filtered
            .iter()
            .position(|(v, _)| v == "ab")
            .unwrap();
        app.unique_values.state.select(Some(ab));
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            app.filter.filters,
            [("tags".to_string(), r#"holds ["ab"]"#.to_string())]
        );
        let orders: Vec<Option<i64>> = app
            .view
            .column("order")
            .unwrap()
            .i64()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(orders, [Some(2), Some(8)]);
        let screen = draw(&mut app, 150, 30);
        assert!(screen.contains(r#"Filter tags: holds ["ab"]"#), "{screen}");
        // Reopened: ab ticked; tick rush too, and Enter replaces the filter.
        press(&mut app, 'u');
        assert!(app.unique_values.checked.contains("ab"));
        let rush = app
            .unique_values
            .filtered
            .iter()
            .position(|(v, _)| v == "rush")
            .unwrap();
        app.unique_values.state.select(Some(rush));
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.filters.len(), 1);
        assert_eq!(app.filter.filters[0].1, r#"holds ["ab","rush"]"#);
        assert_eq!(app.view.height(), 4);
        // U takes it back to ab alone, then none.
        press(&mut app, 'U');
        assert_eq!(app.view.height(), 2);
        press(&mut app, 'U');
        assert_eq!(app.view.height(), 8);
        press(&mut app, 'r');
        assert_eq!(app.view.height(), 2);
        // m sums a column per value: not for elements, which share their rows.
        press(&mut app, 'u');
        key(&mut app, KeyCode::Char('m'));
        assert!(app.status.as_deref().unwrap().contains("share their rows"));
        // (no items) keeps the empty cell and the empty list.
        key(&mut app, KeyCode::Esc);
        press(&mut app, 'F');
        press(&mut app, 'u');
        app.unique_values.state.select(Some(0));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.filters[0].1, "holds [null]");
        assert_eq!(app.view.height(), 2);
    }

    #[test]
    fn all_but_a_few_elements_ticked_keeps_the_rows_holding_none_of_them() {
        let df = df! {
            "order" => [1i64, 2, 3, 4],
            "tags" => [r#"["gift","rush"]"#, r#"["gift"]"#, r#"["rush"]"#, r#"["fragile"]"#],
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(1));
        press(&mut app, 'u');
        key(&mut app, KeyCode::Char('a'));
        let gift = app
            .unique_values
            .filtered
            .iter()
            .position(|(v, _)| v == "gift")
            .unwrap();
        app.unique_values.state.select(Some(gift));
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.filters[0].1, r#"holds none of ["gift"]"#);
        let orders: Vec<Option<i64>> = app
            .view
            .column("order")
            .unwrap()
            .i64()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(orders, [Some(3), Some(4)], "never a row holding gift");
        let screen = draw(&mut app, 150, 30);
        assert!(
            screen.contains(r#"Filter tags: holds none of ["gift"]"#),
            "{screen}"
        );
        // Reopened: every element ticked but gift, and Enter keeps it as it was.
        press(&mut app, 'u');
        let uv = &app.unique_values;
        assert!(uv.all_but && !uv.checked.contains("gift"));
        assert!(uv.checked.contains("rush") && uv.checked.contains("fragile"));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.filters.len(), 1);
        assert_eq!(app.filter.filters[0].1, r#"holds none of ["gift"]"#);
        // U takes it back.
        press(&mut app, 'U');
        assert!(app.filter.filters.is_empty());
        assert_eq!(app.view.height(), 4);
        // Typed after f, with the rows with none of any element too.
        app.add_filter("tags", r#"holds none of ["rush","fragile"]"#)
            .unwrap();
        assert_eq!(app.view.height(), 1);
    }

    trait Sorted {
        fn tap_sorted(self) -> Self;
    }
    impl Sorted for Vec<(String, usize)> {
        fn tap_sorted(mut self) -> Self {
            self.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            self
        }
    }

    #[test]
    fn the_column_list_and_the_info_box_say_list_with_its_items_and_elements() {
        let mut app = tagged();
        press(&mut app, 'i');
        let screen = draw(&mut app, 150, 30);
        let line = screen.lines().find(|l| l.contains("│ tags ")).unwrap();
        assert!(line.contains("list"), "{line}");
        assert!(line.contains("1 per list · most 3"), "{line}");
        assert!(line.contains("ab 25%"), "{line}");
        let sizes = screen.lines().find(|l| l.contains("│ sizes ")).unwrap();
        assert!(sizes.contains("M 50%"), "{sizes}");
        key(&mut app, KeyCode::Esc);
        press(&mut app, 'e');
        let info = app.info.open.as_ref().unwrap();
        let labels: Vec<(&str, &str)> = info
            .lines
            .iter()
            .map(|l| (l.fact.label.as_str(), l.fact.value.as_str()))
            .collect();
        assert_eq!(labels[0], ("Empty or []", "2"));
        assert_eq!(labels[1], ("Different elements", "6"));
        assert_eq!(labels[2], ("Items per list", "median 1 · most 3"));
        assert!(labels.contains(&("say \"hi\"", "1")), "{labels:?}");
        // Enter on an element keeps the rows holding it.
        let at = info
            .lines
            .iter()
            .position(|l| l.fact.label == "abc")
            .unwrap();
        app.info.open.as_mut().unwrap().cursor = at;
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.filters[0].1, r#"holds ["abc"]"#);
        assert_eq!(app.view.height(), 2);
        // Beside all rows while the filter is on.
        press(&mut app, 'e');
        let screen = draw(&mut app, 150, 30);
        assert!(screen.contains("all rows"), "{screen}");
    }

    #[test]
    fn p_draws_the_elements_by_the_rows_that_hold_them_and_enter_keeps_them() {
        let mut app = tagged();
        go_to(&mut app, "sizes");
        press(&mut app, 'p');
        assert_eq!(app.mode, Mode::Plot);
        let screen = draw(&mut app, 120, 30);
        assert!(
            screen.contains("elements of sizes · rows holding each · 8 rows · 5 elements"),
            "{screen}"
        );
        assert!(screen.contains("(empty"), "{screen}");
        let first = screen.lines().nth(1).unwrap();
        assert!(first.contains(" M ") && first.contains("50.0%"), "{first}");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.filter.filters,
            [("sizes".to_string(), r#"holds ["M"]"#.to_string())]
        );
        assert_eq!(app.view.height(), 4);
        assert_eq!(
            app.status.as_deref(),
            Some(r#" ✓ sizes holds ["M"]: 4 rows "#)
        );
        // o goes to the first row holding it.
        press(&mut app, 'F');
        press(&mut app, 'p');
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Char('o'));
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.state.selected(), Some(0));
        // No rows in view: nothing to chart, nothing to open.
        app.add_filter("segment", "nowhere").unwrap();
        press(&mut app, 'p');
        assert_eq!(app.status.as_deref(), Some(" ✗ No rows to chart "));
        press(&mut app, 'u');
        assert_eq!(app.mode, Mode::UniqueValues);
        assert!(app.unique_values.values.is_empty());
    }

    #[test]
    fn w_writes_holds_for_an_array_and_says_why_not_for_a_list_of_maps() {
        let app = tagged();
        let kind_of = |name: &str| Some(crate::sql::Kind::of(app.df.column(name).ok()?.dtype()));
        let elements_of = |name: &str, form: &ListForm| {
            sql_elements(app.df.column(name).unwrap().as_materialized_series(), form)
        };
        let filters = vec![
            (
                "tags".to_string(),
                r#"holds ["ab","say \"hi\""]"#.to_string(),
            ),
            ("amount".to_string(), "> 10".to_string()),
        ];
        let (text, left_out) =
            crate::sql::where_lists(&filters, kind_of, |n| app.sql_column(n), elements_of).unwrap();
        assert_eq!(
            text,
            "WHERE arrays_overlap(tags, ARRAY['ab', 'say \"hi\"'])\n  AND amount > 10"
        );
        assert_eq!(left_out, 0);
        let filters = vec![(
            "lines".to_string(),
            r#"holds ["{\"sku\":\"A-1\"}"]"#.to_string(),
        )];
        let why = crate::sql::where_lists(&filters, kind_of, |n| app.sql_column(n), elements_of)
            .unwrap_err();
        assert_eq!(
            why,
            r#"No SQL keeps the rows of lines holds ["{\"sku\":\"A-1\"}"]: its elements are maps or lists"#
        );
        let mut app = tagged();
        app.add_filter("lines", r#"holds ["{\"sku\":\"A-1\"}"]"#)
            .unwrap();
        assert_eq!(app.view.height(), 4);
        press(&mut app, 'W');
        // What happened comes first, so a narrow pane never cuts it off.
        assert!(
            app.status
                .as_deref()
                .unwrap()
                .starts_with(" ✗ Nothing copied: no SQL keeps the rows of lines holds"),
            "{:?}",
            app.status
        );
    }

    #[test]
    fn sort_group_and_compare_on_a_list_keep_the_whole_text() {
        let mut app = tagged();
        press(&mut app, 's');
        assert_eq!(app.sort.sorts.len(), 1, "s sorts by the text, as before");
        // The empty cell first, then by the text: `["` before `[]`.
        let tags = app.view.column("tags").unwrap().str().unwrap().clone();
        assert_eq!(tags.get(0), None);
        assert_eq!(tags.get(1), Some(r#"["ab","abc"]"#));
        press(&mut app, 'S');
        go_to(&mut app, "sizes");
        press(&mut app, 'b');
        go_to(&mut app, "amount");
        press(&mut app, 'a');
        press(&mut app, 'B');
        assert!(app.groupby.active);
        // [M] twice, the rest once: seven groups of whole texts.
        assert_eq!(app.view.height(), 7);
        // * keeps the rows whose whole list is the one under the cursor.
        press(&mut app, 'B');
        go_to(&mut app, "sizes");
        app.state.select(Some(1));
        press(&mut app, '*');
        assert_eq!(app.view.height(), 2);
        assert_eq!(app.filter.filters[0].1, "= [M]");
    }

    #[test]
    fn a_cut_list_cell_is_said_by_its_items_in_every_form_and_enter_opens_it() {
        let mut app = tagged();
        for name in ["tags", "sizes", "segment"] {
            go_to(&mut app, name);
            for _ in 0..12 {
                press(&mut app, '-');
            }
        }
        go_to(&mut app, "segment");
        press(&mut app, 'e');
        press(&mut app, 't');
        key(&mut app, KeyCode::Enter);
        key(&mut app, KeyCode::Esc);
        let screen = draw(&mut app, 120, 20);
        let row6 = screen.lines().find(|l| l.contains("     6 ")).unwrap();
        assert!(row6.contains("[3 it…"), "{row6}");
        assert!(row6.contains("[2 it…"), "{row6}");
        // Enter on a list cell opens it, a line per item.
        go_to(&mut app, "tags");
        app.state.select(Some(5));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::ValueView);
        let screen = draw(&mut app, 120, 20);
        assert!(screen.contains("gift wrap"), "{screen}");
    }
}
