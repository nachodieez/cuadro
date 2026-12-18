//! Map columns: text columns whose values are JSON objects.
//!
//! A result often carries a column of key and value pairs, so that one column can hold
//! what would otherwise be many. In the file such a value is one long line of
//! `{"k":"v",...}`. This module makes it readable at three distances:
//!
//! - one cell in the table: [`preview`] gives the first pairs, drawn as `k: v · k: v`;
//! - one map: the value viewer ([`crate::value_view`]) lists every key;
//! - every map of a column: [`summarize`] counts the keys over all rows, shown by the
//!   [`KeyList`] popup, and [`key_column`] turns one key into a column of its own.
//!
//! Only the top level of a map is taken apart: a nested map or list is treated as one
//! value, written as JSON.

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
                    Value::Object(inner) => format!("{{{} keys}}", inner.len()),
                    Value::Array(items) => format!("[{} items]", items.len()),
                    scalar => value_text(&scalar),
                };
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

/// Whether a column holds maps: a text column where nearly every value of a sample is a
/// JSON object with at least one key.
pub fn is_map_column(column: &Column) -> bool {
    let series = column.as_materialized_series();
    let Ok(text) = series.str() else {
        return false;
    };
    let sample: Vec<&str> = text.into_iter().flatten().take(SAMPLE_ROWS).collect();
    let maps = sample.iter().filter(|t| preview(t, 1).is_some()).count();
    !sample.is_empty() && maps * 10 >= sample.len() * 9
}

/// One key of a map column, over all the rows looked at.
#[derive(Debug, Clone, PartialEq)]
pub struct KeySummary {
    pub key: String,
    /// Rows whose map has the key.
    pub rows: usize,
    /// Different values under the key, counted up to [`MAX_DISTINCT`].
    pub distinct: usize,
    /// The value seen most often, and in how many rows.
    pub top: String,
    pub top_rows: usize,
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

/// Count the keys of every map in a column.
pub fn summarize<'a>(values: impl Iterator<Item = Option<&'a str>>) -> Summary {
    let mut found: HashMap<String, (usize, HashMap<String, usize>)> = HashMap::new();
    let mut summary = Summary::default();
    for value in values {
        summary.rows += 1;
        let Some(map) = value.and_then(pairs) else {
            continue;
        };
        summary.maps += 1;
        for (key, value) in map {
            let (rows, values) = found.entry(key).or_default();
            *rows += 1;
            let text = value_text(&value);
            if values.len() < MAX_DISTINCT || values.contains_key(&text) {
                *values.entry(text).or_default() += 1;
            }
        }
    }
    summary.keys = found
        .into_iter()
        .map(|(key, (rows, values))| {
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
            }
        })
        .collect();
    summary
        .keys
        .sort_by(|a, b| b.rows.cmp(&a.rows).then_with(|| a.key.cmp(&b.key)));
    summary
}

/// The values of one key over a column of maps, as a column named `name`: empty where
/// the row has no map or the map has no such key.
///
/// The column is whole numbers when every value is one, decimal numbers when every
/// value is a JSON number, and text otherwise. Text that only looks like a number
/// becomes one when writing it back gives the same text, so `"007"` stays `007`.
pub fn key_column<'a>(
    name: &str,
    key: &str,
    values: impl Iterator<Item = Option<&'a str>>,
) -> Column {
    let found: Vec<Option<Value>> = values
        .map(|value| {
            value
                .and_then(pairs)?
                .into_iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .filter(|v| !v.is_null())
        })
        .collect();
    let present = || found.iter().flatten();
    let whole = |v: &Value| match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse::<i64>().ok().filter(|n| n.to_string() == *s),
        _ => None,
    };
    if present().next().is_some() && present().all(|v| whole(v).is_some()) {
        let numbers: Vec<Option<i64>> = found.iter().map(|v| v.as_ref().and_then(whole)).collect();
        return Column::new(name.into(), numbers);
    }
    if present().next().is_some() && present().all(Value::is_number) {
        let numbers: Vec<Option<f64>> = found
            .iter()
            .map(|v| v.as_ref().and_then(Value::as_f64))
            .collect();
        return Column::new(name.into(), numbers);
    }
    let texts: Vec<Option<String>> = found.iter().map(|v| v.as_ref().map(value_text)).collect();
    Column::new(name.into(), texts)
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
    /// Copy the text; the words say what was copied.
    Copy(String, String),
    /// Say this in the bottom line.
    Say(String),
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
            page: 1,
            popup: Rect::default(),
            list: Rect::default(),
        }
    }

    fn narrow(&mut self) {
        let query = self.query.to_lowercase();
        self.shown = (0..self.summary.keys.len())
            .filter(|&i| {
                query.is_empty() || self.summary.keys[i].key.to_lowercase().contains(&query)
            })
            .collect();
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
                "| key of {} | rows | share of rows with a map | different values | most common |",
                clean(&self.name)
            ),
            "| --- | ---: | ---: | ---: | --- |".to_string(),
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
                "| {} | {} | {share:.1}% | {distinct} | {} ({}) |",
                clean(&key.key),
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
                    let what = format!("{} — key of {}", key.key, self.name);
                    return Outcome::Copy(key.key.clone(), what);
                }
            }
            KeyCode::Char('M') => return self.copy_markdown(),
            KeyCode::Char('c') => {
                let keys = self.chosen();
                if !keys.is_empty() {
                    return Outcome::AddColumns(keys);
                }
            }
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
        let counted = if self.query.is_empty() {
            format!("{} keys", self.summary.keys.len())
        } else {
            format!("{} of {} keys", self.shown.len(), self.summary.keys.len())
        };
        let block = Block::default()
            .title(format!(
                " Keys of {} · {} · {} rows with a map ",
                self.name, counted, maps
            ))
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
                    format!("{MAX_DISTINCT}+")
                } else {
                    key.distinct.to_string()
                };
                let mark = if self.ticked.contains(&key.key) {
                    "[x]"
                } else {
                    "[ ]"
                };
                let row = Row::new([
                    Cell::from(mark).style(Style::default().fg(theme.fg_dim)),
                    Cell::from(key.key.clone()),
                    Cell::from(Line::from(key.rows.to_string()).right_aligned()),
                    Cell::from(Line::from(format!("{share:.0}%")).right_aligned()),
                    Cell::from(Line::from(distinct).right_aligned()),
                    Cell::from(format!("{} ({})", key.top, key.top_rows))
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
                Constraint::Length(8),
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
        let hint = if self.searching {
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

/// The spans of a map cell cut to `width` cells: `key: value · key: value …`, with the
/// keys dimmed. `None` when the text is not a map.
pub fn cell_line(text: &str, width: usize, theme: &Theme) -> Option<Line<'static>> {
    let (pairs, more) = read_pairs(text, width + 1)?;
    let key_style = Style::default().fg(theme.fg_dim);
    let last = pairs.len() - 1;
    let mut parts: Vec<(String, Style)> = Vec::new();
    for (i, (key, value)) in pairs.into_iter().enumerate() {
        parts.push((format!("{key}: "), key_style));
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
    fn a_key_becomes_a_column_with_empty_cells_where_it_is_missing() {
        let plan = key_column("attrs.plan", "plan", MAPS.into_iter());
        assert_eq!(plan.name().as_str(), "attrs.plan");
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
        let count = key_column("attrs.count", "count", MAPS.into_iter());
        assert_eq!(count.dtype(), &DataType::Int64);
        let values: Vec<Option<i64>> = count.i64().unwrap().into_iter().collect();
        assert_eq!(values, [Some(1200), Some(80), Some(80), None, None, None]);
    }

    #[test]
    fn numbers_keep_their_text_unless_it_survives_the_round_trip() {
        let column = |values: &[&str]| {
            key_column("k", "k", values.iter().map(|v| Some(*v)))
                .dtype()
                .clone()
        };
        assert_eq!(
            column(&[r#"{"k":"007"}"#, r#"{"k":"12"}"#]),
            DataType::String
        );
        assert_eq!(column(&[r#"{"k":"12.50"}"#]), DataType::String);
        assert_eq!(column(&[r#"{"k":12.5}"#, r#"{"k":3}"#]), DataType::Float64);
        assert_eq!(column(&[r#"{"k":12}"#, r#"{"k":"3"}"#]), DataType::Int64);
        assert_eq!(column(&[r#"{"k":true}"#]), DataType::String);
        // A key that no row has is an empty text column.
        assert_eq!(column(&[r#"{"other":1}"#]), DataType::String);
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
                "| key of attrs | rows | share of rows with a map | different values | most common |",
                "| --- | ---: | ---: | ---: | --- |",
                "| plan | 4 | 100.0% | 3 | pro (2) |",
                "| count | 3 | 75.0% | 2 | 80 (2) |",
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
        assert!(text.ends_with("| count | 3 | 75.0% | 2 | 80 (2) |"));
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
