//! The row card: the row under the cursor as a vertical list of column and value.
//!
//! A wide result does not fit the screen, so reading one row means scrolling sideways.
//! The card shows every field of the row at once, in a panel at the right of the table
//! (or as a popup when the pane is narrow), and follows the cursor.
//!
//! A map column is shown as one line per key, indented under the map's name, in the
//! order of the map's keys in the table (the most common first); a map inside a key
//! is indented once more, down to [`MAX_DEPTH`] levels. `Enter` on a key's line goes to
//! that key's column, which is shown beside the map when it is not on screen.
//!
//! The card owns its state, keys and drawing. `App` holds it while it is open and acts
//! on the [`Outcome`] of a key.

use crate::app::ColumnLayout;
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};
use serde_json::Value;
use std::collections::HashMap;

/// A pane narrower than this has no room for the card beside the table: it is drawn
/// over the table, as a popup, while it has the focus.
pub const SIDE_MIN_WIDTH: u16 = 90;
/// The widest the column of field names gets.
const MAX_NAME_WIDTH: usize = 28;
/// Fields the wheel moves.
const WHEEL_FIELDS: isize = 3;
/// Levels of keys shown under a map: a map deeper than this is one line, `{3 keys}`.
pub const MAX_DEPTH: usize = 3;
/// The indent of each level of keys.
const INDENT: &str = "  ";

/// What a line of the card is.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Column(usize),
    /// A key of the map column `map`, by its path from the map down.
    Key {
        map: usize,
        path: Vec<String>,
    },
}

/// One line of the card.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub target: Target,
    /// As it is drawn: a column's name, or a key indented under its map.
    pub label: String,
    /// What `/` looks in: the column's name, or the key's path (`details.shipping.method`).
    pub path: String,
    /// The value; `None` is NULL.
    pub value: Option<String>,
    /// A map shown key by key: its own line says how many keys it has.
    pub opened: bool,
    /// The line above that this one is a key of, as an index into the fields.
    parent: Option<usize>,
}

/// What a key asks of the caller. A `usize` is the column of the field under the cursor.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    /// Close the card.
    Close,
    /// Give the keys back to the table; the card stays and follows the cursor.
    Leave,
    /// Put the table's cursor on this column.
    GoTo(usize),
    /// Open the whole value of this field in the value viewer.
    OpenValue(usize),
    /// Copy the value of this field.
    Copy(usize),
    /// Put the table's cursor on the column of this key, made and shown beside the map
    /// when it is not on screen.
    GoToKey(usize, Vec<String>),
    /// Open the value of this key (of the map `usize`) in the value viewer.
    OpenKey(usize, Vec<String>, Option<String>),
    /// Copy this text; the words say what it is.
    CopyText(String, String),
}

#[derive(Default)]
pub struct RowCard {
    pub query: String,
    pub searching: bool,
    /// The field under the cursor, as an index into `fields`.
    cursor: usize,
    /// The query changed: the next draw puts the cursor on the line that answers it best.
    jump: bool,
    scroll: usize,
    /// The lines listed, after narrowing with `/`: the columns that are drawn in the
    /// table, in that order, then the hidden ones, a map's keys under it. Set while
    /// drawing.
    fields: Vec<Field>,
    page: usize,
    /// Where the card and its fields were drawn, for the mouse.
    pub area: Rect,
    list: Rect,
    /// Drawn over the table, not beside it.
    pub popup: bool,
}

impl RowCard {
    /// The column of the field under the cursor (for a key, its map).
    pub fn current(&self) -> Option<usize> {
        self.fields.get(self.cursor).map(|f| match f.target {
            Target::Column(col) | Target::Key { map: col, .. } => col,
        })
    }

    /// The field under the cursor.
    pub fn current_field(&self) -> Option<&Field> {
        self.fields.get(self.cursor)
    }

    fn move_by(&mut self, fields: isize) {
        let last = self.fields.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(fields).min(last);
    }

    pub fn is_typing(&self) -> bool {
        self.searching
    }

    pub fn handle_key(&mut self, key: &KeyEvent) -> Outcome {
        if self.searching {
            match key.code {
                KeyCode::Esc => {
                    self.searching = false;
                    self.query.clear();
                    self.cursor = 0;
                }
                KeyCode::Enter => self.searching = false,
                KeyCode::Down => self.move_by(1),
                KeyCode::Up => self.move_by(-1),
                KeyCode::Backspace => {
                    self.query.pop();
                    self.cursor = 0;
                    self.jump = true;
                }
                KeyCode::Char(c) => {
                    self.query.push(c);
                    self.cursor = 0;
                    self.jump = true;
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        let page = self.page.max(1) as isize;
        let current = self.current();
        let on = |outcome: fn(usize) -> Outcome| current.map_or(Outcome::Stay, outcome);
        // A key's line: its column, its value.
        if let Some(Field {
            target: Target::Key { map, path },
            value,
            ..
        }) = self.current_field().cloned()
        {
            match key.code {
                KeyCode::Enter => return Outcome::GoToKey(map, path),
                KeyCode::Char('l') | KeyCode::Right | KeyCode::Char(' ') => {
                    return Outcome::OpenKey(map, path, value)
                }
                KeyCode::Char('y') => {
                    let what = path.join(".");
                    return Outcome::CopyText(value.unwrap_or_default(), what);
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.move_by(isize::MAX),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Enter => return on(Outcome::GoTo),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Char(' ') => {
                return on(Outcome::OpenValue)
            }
            KeyCode::Char('y') => return on(Outcome::Copy),
            // Esc first undoes the narrowing, then gives the keys back to the table.
            // q does what Esc does.
            KeyCode::Esc | KeyCode::Char('q') if !self.query.is_empty() => {
                self.query.clear();
                self.cursor = 0;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('h') | KeyCode::Left => {
                return Outcome::Leave
            }
            KeyCode::Char('K') => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    /// Whether `(x, y)` is on the card, and on which field: `Some(None)` is the card
    /// outside its fields.
    pub fn hit(&self, x: u16, y: u16) -> Option<Option<usize>> {
        let at = Position::new(x, y);
        if !self.area.contains(at) {
            return None;
        }
        if !self.list.contains(at) {
            return Some(None);
        }
        let field = self.scroll + (y - self.list.y) as usize;
        Some((field < self.fields.len()).then_some(field))
    }

    /// Put the cursor on a field, as a click does.
    pub fn select(&mut self, field: usize) {
        self.cursor = field.min(self.fields.len().saturating_sub(1));
    }

    /// One notch of the wheel over the card.
    pub fn wheel(&mut self, down: bool) {
        self.move_by(if down { WHEEL_FIELDS } else { -WHEEL_FIELDS });
    }

    /// Draw the card in `area`. `values` holds the row's value per column (`None` is
    /// NULL), `table_column` the table's cursor column: without the focus, the card
    /// keeps its cursor on that field, so the two move together.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        theme: &Theme,
        area: Rect,
        focused: bool,
        title: String,
        headers: &[String],
        layout: &ColumnLayout,
        values: &[Option<String>],
        maps: &HashMap<usize, Vec<String>>,
        table_column: Option<usize>,
    ) {
        let query = self.query.to_lowercase();
        let hidden =
            (0..headers.len()).filter(|c| layout.hidden.contains(c) && !layout.folded.contains(c));
        let columns: Vec<usize> = layout.display().iter().copied().chain(hidden).collect();
        self.fields = narrow(fields(&columns, headers, values, maps), &query);
        if !focused {
            let on_column = |f: &Field| table_column.is_some_and(|c| f.target == Target::Column(c));
            if let Some(at) = self.fields.iter().position(on_column) {
                self.cursor = at;
            }
        }
        if std::mem::take(&mut self.jump) {
            if let Some(at) = best_field(&self.fields, &query) {
                self.cursor = at;
            }
        }
        self.cursor = self.cursor.min(self.fields.len().saturating_sub(1));

        // Borders, and one line of keys at the bottom.
        self.area = area;
        self.page = area.height.saturating_sub(3).max(1) as usize;
        self.list = Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(3),
        };
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + self.page {
            self.scroll = self.cursor + 1 - self.page;
        }

        frame.render_widget(Clear, area);
        let border = if focused {
            theme.info
        } else {
            theme.border_idle
        };
        let narrowed = if self.query.is_empty() {
            String::new()
        } else {
            format!(" · {} of {} fields", self.fields.len(), headers.len())
        };
        let block = Block::default()
            .title(format!(" {title}{narrowed} "))
            .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border))
            .style(Style::default().bg(theme.bg).fg(theme.fg));
        frame.render_widget(block, area);

        let width = self.list.width as usize;
        let name_width = self
            .fields
            .iter()
            .map(|f| f.label.chars().count())
            .max()
            .unwrap_or(0)
            .min(MAX_NAME_WIDTH)
            .min(width / 2);
        let value_width = width.saturating_sub(name_width + 2);
        let lines: Vec<Line> = self
            .fields
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(self.page)
            .map(|(i, field)| {
                let name: String = field.label.chars().take(name_width).collect();
                let hidden = match field.target {
                    Target::Column(col) | Target::Key { map: col, .. } => {
                        layout.hidden.contains(&col)
                    }
                };
                let name_style = match (&field.target, hidden) {
                    (_, true) => Style::default().fg(theme.fg_muted),
                    (Target::Key { .. }, false) => Style::default().fg(theme.fg_dim),
                    (Target::Column(_), false) => Style::default().fg(theme.info),
                };
                let mut spans = vec![Span::styled(format!("{name:<name_width$}  "), name_style)];
                let dim = Style::default().fg(theme.fg_dim);
                match field.value.as_deref() {
                    None => spans.push(Span::styled("∅", Style::default().fg(theme.fg_muted))),
                    // A map shown key by key says how many keys it has.
                    Some(text) if field.opened => {
                        let n = crate::maps::pairs(text).map_or(0, |p| p.len());
                        spans.push(Span::styled(crate::maps::keys_count(n), dim));
                    }
                    // A map reads as pairs here too; the value viewer has every key.
                    Some(text) => match crate::maps::cell_line(text, value_width, theme) {
                        Some(pairs) => spans.extend(pairs.spans),
                        None => match crate::maps::list_line(text, value_width) {
                            Some(items) => spans.push(Span::styled(items, dim)),
                            None => spans.push(Span::raw(one_line(text, value_width))),
                        },
                    },
                }
                let line = Line::from(spans);
                if i == self.cursor {
                    line.style(Style::default().bg(theme.bg_sel))
                } else {
                    line
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), self.list);

        // State only: the keys are in the key bar below.
        let hint = if self.searching {
            format!(" / {}_ ", self.query)
        } else if !self.query.is_empty() {
            format!(" /{} ", self.query)
        } else if focused {
            String::new()
        } else {
            " K closes the card ".to_string()
        };
        let hint_area = Rect {
            x: area.x + 1,
            y: area.y + area.height.saturating_sub(2),
            width: area.width.saturating_sub(2),
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(hint).style(Style::default().fg(theme.fg_dim).bg(theme.bg)),
            hint_area,
        );
    }
}

/// The lines of the card for `columns` (in that order) of a row whose values are
/// `values`: a column each, and under each map column of `maps` its keys in this row, in
/// the order given there (the order of the map's keys in the table; the others after
/// them, as written), a map inside a key indented once more.
pub fn fields(
    columns: &[usize],
    headers: &[String],
    values: &[Option<String>],
    maps: &HashMap<usize, Vec<String>>,
) -> Vec<Field> {
    let mut out = Vec::new();
    for &col in columns {
        let value = values.get(col).cloned().flatten();
        let pairs = maps
            .get(&col)
            .and_then(|_| value.as_deref().and_then(crate::maps::pairs));
        out.push(Field {
            target: Target::Column(col),
            label: headers[col].clone(),
            path: headers[col].clone(),
            value,
            opened: pairs.is_some(),
            parent: None,
        });
        if let Some(mut pairs) = pairs {
            let order = &maps[&col];
            pairs.sort_by_key(|(k, _)| order.iter().position(|o| o == k).unwrap_or(usize::MAX));
            let at = out.len() - 1;
            key_fields(&mut out, col, at, &headers[col], &[], pairs, 1);
        }
    }
    out
}

/// The lines of the keys of one map, `depth` levels under the map column `map`.
fn key_fields(
    out: &mut Vec<Field>,
    map: usize,
    parent: usize,
    name: &str,
    path: &[String],
    pairs: Vec<(String, Value)>,
    depth: usize,
) {
    for (key, value) in pairs {
        let mut here = path.to_vec();
        here.push(key.clone());
        let full = crate::maps::key_name(name, &key);
        let text = match &value {
            Value::Null => None,
            other => Some(crate::maps::value_text(other)),
        };
        let inner = match (depth < MAX_DEPTH, &text) {
            (true, Some(t)) => crate::maps::pairs(t),
            _ => None,
        };
        out.push(Field {
            target: Target::Key {
                map,
                path: here.clone(),
            },
            label: format!("{}{}", INDENT.repeat(depth), crate::maps::key_shown(&key)),
            path: full.clone(),
            value: text,
            opened: inner.is_some(),
            parent: Some(parent),
        });
        if let Some(inner) = inner {
            let at = out.len() - 1;
            key_fields(out, map, at, &full, &here, inner, depth + 1);
        }
    }
}

/// The fields whose name or path holds `query` (lower case), with the lines they are
/// keys of, so a key is never shown without its map.
fn narrow(fields: Vec<Field>, query: &str) -> Vec<Field> {
    if query.is_empty() {
        return fields;
    }
    let mut keep = vec![false; fields.len()];
    for (i, field) in fields.iter().enumerate() {
        if field.path.to_lowercase().contains(query) {
            let mut at = Some(i);
            while let Some(j) = at {
                keep[j] = true;
                at = fields[j].parent;
            }
        }
    }
    fields
        .into_iter()
        .zip(keep)
        .filter_map(|(f, k)| k.then_some(f))
        .collect()
}

/// The line that answers `query` best ([`crate::app::name_match`]): a key by its own
/// name or its path, a column by its name; the first among equals. Not a map that is
/// only kept above its keys.
fn best_field(fields: &[Field], query: &str) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    let rank = |field: &Field| {
        let own = match &field.target {
            Target::Key { path, .. } => path.last().map(String::as_str),
            Target::Column(_) => None,
        };
        let path = crate::app::name_match(&field.path, query);
        own.and_then(|name| crate::app::name_match(name, query))
            .into_iter()
            .chain(path)
            .min()
    };
    let (_, at) = fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| Some((rank(f)?, i)))
        .min()?;
    Some(at)
}

/// A value on one line of `width` cells: line breaks become spaces, and a value that is
/// longer ends in `…` (the value viewer shows the rest).
fn one_line(text: &str, width: usize) -> String {
    let flat = text.replace(['\n', '\r', '\t'], " ");
    if flat.chars().count() <= width {
        return flat;
    }
    let mut cut: String = flat.chars().take(width.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Where the card goes in a table area of this size: beside the table when there is
/// room, else `None` (it is then drawn over the table while it has the focus).
pub fn side_split(area: Rect) -> Option<(Rect, Rect)> {
    if area.width < SIDE_MIN_WIDTH {
        return None;
    }
    let card = (area.width * 35 / 100).clamp(30, 60);
    let table = Rect {
        width: area.width - card,
        ..area
    };
    let card = Rect {
        x: area.x + table.width,
        width: card,
        ..area
    };
    Some((table, card))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use ratatui::{backend::TestBackend, Terminal};

    fn key(card: &mut RowCard, code: KeyCode) -> Outcome {
        card.handle_key(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn headers() -> Vec<String> {
        ["id", "plan", "count", "attrs"].map(String::from).to_vec()
    }

    fn draw(
        card: &mut RowCard,
        layout: &ColumnLayout,
        focused: bool,
        table_column: usize,
    ) -> String {
        let values = vec![
            Some("7".to_string()),
            Some("pro".to_string()),
            None,
            Some("a long value ".repeat(20)),
        ];
        let mut terminal = Terminal::new(TestBackend::new(50, 12)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                card.render(
                    frame,
                    crate::theme::default_theme(),
                    area,
                    focused,
                    "Row 3/100".to_string(),
                    &headers(),
                    layout,
                    &values,
                    &HashMap::new(),
                    Some(table_column),
                );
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

    fn layout() -> ColumnLayout {
        let mut layout = ColumnLayout::default();
        layout.rebuild(4);
        layout
    }

    #[test]
    fn the_card_lists_every_field_with_its_value_on_one_line() {
        let mut card = RowCard::default();
        let screen = draw(&mut card, &layout(), true, 0);
        assert!(screen.contains("Row 3/100"), "{screen}");
        assert!(screen.contains("id     7"), "{screen}");
        assert!(screen.contains("plan   pro"), "{screen}");
        assert!(screen.contains("count  ∅"), "{screen}");
        // The long value is cut to the line, with the mark.
        let attrs = screen.lines().find(|l| l.contains("attrs")).unwrap();
        assert!(attrs.contains("a long value a long"), "{attrs}");
        assert!(attrs.contains('…'), "{attrs}");
    }

    #[test]
    fn hidden_columns_come_last_and_pinned_ones_first() {
        let mut layout = layout();
        layout.hidden.insert(0);
        layout.pinned.push(2);
        layout.rebuild(4);
        let mut card = RowCard::default();
        draw(&mut card, &layout, true, 0);
        let order: Vec<Option<usize>> = (0..4)
            .map(|i| {
                card.select(i);
                card.current()
            })
            .collect();
        assert_eq!(order, [Some(2), Some(1), Some(3), Some(0)]);
    }

    #[test]
    fn without_the_focus_the_card_follows_the_table_cursor() {
        let mut card = RowCard::default();
        draw(&mut card, &layout(), false, 2);
        assert_eq!(card.current(), Some(2));
        draw(&mut card, &layout(), false, 1);
        assert_eq!(card.current(), Some(1));
        // With the focus it keeps its own.
        key(&mut card, KeyCode::Char('G'));
        draw(&mut card, &layout(), true, 0);
        assert_eq!(card.current(), Some(3));
    }

    #[test]
    fn keys_move_narrow_and_ask_for_the_field_under_the_cursor() {
        let mut card = RowCard::default();
        draw(&mut card, &layout(), true, 0);
        key(&mut card, KeyCode::Char('j'));
        assert_eq!(key(&mut card, KeyCode::Enter), Outcome::GoTo(1));
        assert_eq!(key(&mut card, KeyCode::Char('l')), Outcome::OpenValue(1));
        assert_eq!(key(&mut card, KeyCode::Char('y')), Outcome::Copy(1));
        // `/` narrows by name, any case.
        key(&mut card, KeyCode::Char('/'));
        assert!(card.is_typing());
        for c in "ATT".chars() {
            key(&mut card, KeyCode::Char(c));
        }
        let screen = draw(&mut card, &layout(), true, 0);
        assert!(screen.contains("1 of 4 fields"), "{screen}");
        assert_eq!(card.current(), Some(3));
        key(&mut card, KeyCode::Enter);
        assert!(!card.is_typing());
        // Esc undoes the narrowing, then leaves; K closes.
        assert_eq!(key(&mut card, KeyCode::Esc), Outcome::Stay);
        assert!(card.query.is_empty());
        assert_eq!(key(&mut card, KeyCode::Esc), Outcome::Leave);
        // q does the same, step by step.
        key(&mut card, KeyCode::Char('/'));
        key(&mut card, KeyCode::Char('a'));
        key(&mut card, KeyCode::Enter);
        assert_eq!(key(&mut card, KeyCode::Char('q')), Outcome::Stay);
        assert!(card.query.is_empty());
        assert_eq!(key(&mut card, KeyCode::Char('q')), Outcome::Leave);
        assert_eq!(key(&mut card, KeyCode::Char('K')), Outcome::Close);
    }

    #[test]
    fn a_click_is_resolved_to_the_field_under_it() {
        let mut card = RowCard::default();
        draw(&mut card, &layout(), true, 0);
        assert_eq!(card.hit(card.list.x + 1, card.list.y + 2), Some(Some(2)));
        // On the card, below its last field.
        assert_eq!(card.hit(card.list.x + 1, card.list.y + 6), Some(None));
        assert_eq!(card.hit(card.area.x, card.area.y), Some(None));
        // The card fills this test screen, so only a point past it is outside.
        assert_eq!(card.hit(60, 3), None);
    }

    #[test]
    fn the_card_goes_beside_the_table_only_in_a_wide_pane() {
        assert_eq!(side_split(Rect::new(0, 0, 89, 20)), None);
        let (table, card) = side_split(Rect::new(0, 0, 200, 20)).unwrap();
        assert_eq!((table.width, card.x, card.width), (140, 140, 60));
        let (table, card) = side_split(Rect::new(0, 0, 90, 20)).unwrap();
        assert_eq!((table.width, card.width), (59, 31));
    }

    fn labels(fields: &[Field]) -> Vec<String> {
        fields
            .iter()
            .map(|f| format!("{}={}", f.label, f.value.as_deref().unwrap_or("∅")))
            .collect()
    }

    #[test]
    fn a_map_is_a_line_per_key_in_the_order_of_the_table_and_a_nested_map_indents_again() {
        let headers = ["id", "details"].map(String::from).to_vec();
        let values = vec![
            Some("7".to_string()),
            Some(
                r#"{"total":"12.50","shipping":{"method":"post","days":2},"channel":"web","tags":["a","b"],"none":null}"#
                    .to_string(),
            ),
        ];
        let order = ["channel", "total", "shipping"].map(String::from).to_vec();
        let maps = HashMap::from([(1, order)]);
        let fields = fields(&[0, 1], &headers, &values, &maps);
        assert_eq!(
            labels(&fields),
            [
                "id=7".to_string(),
                "details=".to_string() + values[1].as_deref().unwrap(),
                "  channel=web".to_string(),
                "  total=12.50".to_string(),
                r#"  shipping={"days":2,"method":"post"}"#.to_string(),
                "    days=2".to_string(),
                "    method=post".to_string(),
                "  none=∅".to_string(),
                r#"  tags=["a","b"]"#.to_string(),
            ]
        );
        assert!(fields[1].opened && fields[4].opened && !fields[2].opened);
        assert_eq!(
            fields[6].target,
            Target::Key {
                map: 1,
                path: vec!["shipping".to_string(), "method".to_string()]
            }
        );
        assert_eq!(fields[6].path, "details.shipping.method");
        // Not a map column: one line, as before.
        let fields_plain = fields_of_plain(&headers, &values);
        assert_eq!(fields_plain.len(), 2);
    }

    fn fields_of_plain(headers: &[String], values: &[Option<String>]) -> Vec<Field> {
        fields(&[0, 1], headers, values, &HashMap::new())
    }

    #[test]
    fn maps_deeper_than_three_levels_stay_one_line() {
        let headers = vec!["m".to_string()];
        let deep = r#"{"a":{"b":{"c":{"d":1}}}}"#.to_string();
        let maps = HashMap::from([(0, Vec::new())]);
        let fields = fields(&[0], &headers, &[Some(deep)], &maps);
        assert_eq!(
            labels(&fields),
            [
                r#"m={"a":{"b":{"c":{"d":1}}}}"#,
                r#"  a={"b":{"c":{"d":1}}}"#,
                r#"    b={"c":{"d":1}}"#,
                r#"      c={"d":1}"#,
            ]
        );
        assert!(!fields[3].opened);
    }

    #[test]
    fn narrowing_finds_a_key_by_its_path_and_keeps_its_map_and_enter_asks_for_its_column() {
        let headers = ["id", "details"].map(String::from).to_vec();
        let values = vec![
            Some("7".to_string()),
            Some(r#"{"channel":"web","shipping":{"method":"post"}}"#.to_string()),
        ];
        let maps = HashMap::from([(1, Vec::new())]);
        let found = narrow(fields(&[0, 1], &headers, &values, &maps), "meth");
        assert_eq!(
            labels(&found),
            [
                "details=".to_string() + values[1].as_deref().unwrap(),
                r#"  shipping={"method":"post"}"#.to_string(),
                "    method=post".to_string(),
            ]
        );
        let mut card = RowCard {
            fields: found,
            cursor: 2,
            ..RowCard::default()
        };
        let path = vec!["shipping".to_string(), "method".to_string()];
        assert_eq!(
            key(&mut card, KeyCode::Enter),
            Outcome::GoToKey(1, path.clone())
        );
        assert_eq!(
            key(&mut card, KeyCode::Char('l')),
            Outcome::OpenKey(1, path, Some("post".to_string()))
        );
        assert_eq!(
            key(&mut card, KeyCode::Char('y')),
            Outcome::CopyText("post".to_string(), "shipping.method".to_string())
        );
    }
}
