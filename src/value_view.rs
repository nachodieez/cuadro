//! The value viewer: one cell, whole.
//!
//! A cell of the table shows as much of its value as fits the column. `Enter` (or a
//! double click) opens the value here, wrapped and scrollable. A JSON value — a map
//! column arrives as one long line of `{"k":"v",...}` — is shown as one line per key,
//! nested values indented, and `/` narrows the lines by key or value.
//!
//! The viewer owns its state, keys and drawing; `App` only holds it while it is open
//! and acts on the [`Outcome`] of a key or a click.

use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};
use serde_json::Value;

/// A map with more keys than this (nested ones included) is cut in the viewer; `Y`
/// still copies all of it.
const MAX_ENTRIES: usize = 5000;
/// Rows the wheel moves.
const WHEEL_LINES: usize = 3;

/// One line of the viewer before wrapping: a key of a map with its value, an item of a
/// list, or the whole of a plain value.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub depth: usize,
    /// `outer.inner` for a nested key; empty for a plain value.
    pub path: String,
    /// The last part of `path`.
    pub key: String,
    /// What is shown: the value, or `{3 keys}` / `[5 items]` for a nested one.
    pub value: String,
    /// What `y` copies: the value itself, or the JSON of a nested one.
    pub copy: String,
    /// Not a map or a list.
    pub leaf: bool,
}

/// What a key or a click asks of the caller.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    /// Put `text` on the clipboard and say `what` was copied.
    Copy {
        text: String,
        what: String,
    },
    /// Make this key of the map a column of the table.
    AsColumn(String),
    /// Say this in the status line.
    Say(String),
}

pub struct ValueView {
    /// Shown in the border: the column and the row.
    pub title: String,
    /// The value as it is in the table; empty for NULL.
    pub raw: String,
    pub null: bool,
    /// The value is a JSON map or list, shown key by key.
    pub structured: bool,
    /// The value is a map, not a list: its keys can become columns.
    pub map: bool,
    entries: Vec<Entry>,
    /// Entries left after narrowing with `/`, as indexes into `entries`.
    shown: Vec<usize>,
    pub query: String,
    pub searching: bool,
    /// The wrapped line under the cursor.
    cursor: usize,
    scroll: usize,
    /// For each wrapped line, the entry it belongs to (index into `shown`). Set while drawing.
    line_entry: Vec<usize>,
    /// Lines that fit the popup. Set while drawing.
    page: usize,
    /// Where the popup and its lines were drawn, for the mouse.
    pub popup: Rect,
    list: Rect,
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn walk(value: &Value, depth: usize, path: &str, out: &mut Vec<Entry>) {
    let children: Vec<(String, &Value)> = match value {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => return,
    };
    for (key, child) in children {
        if out.len() >= MAX_ENTRIES {
            return;
        }
        let child_path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let (shown, leaf) = match child {
            Value::Object(map) => (format!("{{{} keys}}", map.len()), false),
            Value::Array(items) => (format!("[{} items]", items.len()), false),
            scalar => (scalar_text(scalar), true),
        };
        out.push(Entry {
            depth,
            path: child_path.clone(),
            key,
            value: shown,
            copy: if leaf {
                scalar_text(child)
            } else {
                child.to_string()
            },
            leaf,
        });
        walk(child, depth + 1, &child_path, out);
    }
}

/// The entries of a value: one per key for a JSON map or list, a single one otherwise.
pub fn entries_of(value: Option<&str>) -> (Vec<Entry>, bool) {
    let plain = |text: &str| {
        vec![Entry {
            depth: 0,
            path: String::new(),
            key: String::new(),
            value: text.to_string(),
            copy: text.to_string(),
            leaf: true,
        }]
    };
    let Some(text) = value else {
        return (plain("∅  (NULL)"), false);
    };
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
            let mut out = Vec::new();
            walk(&parsed, 0, "", &mut out);
            if out.len() >= MAX_ENTRIES {
                out.push(Entry {
                    depth: 0,
                    path: String::new(),
                    key: String::new(),
                    value: format!("… only the first {MAX_ENTRIES} lines are shown; Y copies all"),
                    copy: String::new(),
                    leaf: true,
                });
            }
            if !out.is_empty() {
                return (out, true);
            }
        }
    }
    (plain(text), false)
}

/// `text` as lines of at most `width` characters. Line breaks in the text are kept.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for part in text.split('\n') {
        let part = part.replace(['\t', '\r'], " ");
        let chars: Vec<char> = part.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        }
        for chunk in chars.chunks(width) {
            lines.push(chunk.iter().collect());
        }
    }
    lines
}

impl ValueView {
    /// `value` is `None` for NULL.
    pub fn open(title: String, value: Option<&str>) -> Self {
        let (entries, structured) = entries_of(value);
        let shown = (0..entries.len()).collect();
        Self {
            title,
            raw: value.unwrap_or_default().to_string(),
            null: value.is_none(),
            map: structured && value.is_some_and(|v| v.trim_start().starts_with('{')),
            structured,
            entries,
            shown,
            query: String::new(),
            searching: false,
            cursor: 0,
            scroll: 0,
            line_entry: Vec::new(),
            page: 1,
            popup: Rect::default(),
            list: Rect::default(),
        }
    }

    /// Narrow the lines to those whose key (with the keys above it) or value holds the
    /// query, ignoring case.
    fn narrow(&mut self) {
        let query = self.query.to_lowercase();
        self.shown = (0..self.entries.len())
            .filter(|&i| {
                let entry = &self.entries[i];
                query.is_empty()
                    || entry.path.to_lowercase().contains(&query)
                    || (entry.leaf && entry.value.to_lowercase().contains(&query))
            })
            .collect();
        self.cursor = 0;
        self.scroll = 0;
    }

    /// The entry under the cursor.
    pub fn current(&self) -> Option<&Entry> {
        let shown = *self.line_entry.get(self.cursor)?;
        self.entries.get(*self.shown.get(shown)?)
    }

    fn move_by(&mut self, lines: isize) {
        let last = self.line_entry.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(lines).min(last);
    }

    fn copy_current(&self) -> Outcome {
        match self.current() {
            Some(entry) if self.structured && !entry.key.is_empty() => Outcome::Copy {
                text: entry.copy.clone(),
                what: entry.path.clone(),
            },
            _ => self.copy_all(),
        }
    }

    fn copy_all(&self) -> Outcome {
        Outcome::Copy {
            text: self.raw.clone(),
            what: "the value".to_string(),
        }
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
            KeyCode::Char('/') if self.structured => self.searching = true,
            KeyCode::Char('c') if self.map => {
                return match self.current() {
                    Some(entry) if entry.depth == 0 => Outcome::AsColumn(entry.key.clone()),
                    _ => Outcome::Say(
                        " ✗ Only a key of the map itself can become a column, not a nested one "
                            .to_string(),
                    ),
                }
            }
            KeyCode::Char('y') => return self.copy_current(),
            KeyCode::Char('Y') => return self.copy_all(),
            // Esc first undoes the narrowing, then closes.
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.narrow();
            }
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    /// Returns the outcome and whether anything changed on screen.
    pub fn handle_mouse(&mut self, mouse: &MouseEvent) -> (Outcome, bool) {
        let at = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollDown => self.move_by(WHEEL_LINES as isize),
            MouseEventKind::ScrollUp => self.move_by(-(WHEEL_LINES as isize)),
            MouseEventKind::Down(MouseButton::Left) if !self.popup.contains(at) => {
                return (Outcome::Close, true)
            }
            MouseEventKind::Down(MouseButton::Left) if self.list.contains(at) => {
                let line = self.scroll + (mouse.row - self.list.y) as usize;
                if line < self.line_entry.len() {
                    self.cursor = line;
                }
            }
            _ => return (Outcome::Stay, false),
        }
        (Outcome::Stay, true)
    }

    pub fn is_typing(&self) -> bool {
        self.searching
    }

    /// The wrapped lines for a list `width` cells wide, and the entry of each.
    fn lines(&self, width: usize, theme: &Theme) -> (Vec<Line<'static>>, Vec<usize>) {
        let narrowed = !self.query.is_empty();
        let mut lines = Vec::new();
        let mut owner = Vec::new();
        for (shown, &index) in self.shown.iter().enumerate() {
            let entry = &self.entries[index];
            // While narrowed, a line stands alone: it carries the keys above it.
            let (indent, name) = if narrowed {
                (0, entry.path.as_str())
            } else {
                (entry.depth * 2, entry.key.as_str())
            };
            let prefix = if name.is_empty() {
                " ".repeat(indent)
            } else {
                format!("{}{}: ", " ".repeat(indent), name)
            };
            let prefix_width = prefix.chars().count().min(width / 2);
            let prefix: String = prefix.chars().take(prefix_width).collect();
            let value_style = if entry.leaf {
                Style::default().fg(theme.fg)
            } else {
                Style::default().fg(theme.fg_muted)
            };
            for (i, part) in wrap(&entry.value, width - prefix_width)
                .into_iter()
                .enumerate()
            {
                let head = if i == 0 {
                    Span::styled(prefix.clone(), Style::default().fg(theme.info))
                } else {
                    Span::raw(" ".repeat(prefix_width))
                };
                lines.push(Line::from(vec![head, Span::styled(part, value_style)]));
                owner.push(shown);
            }
        }
        (lines, owner)
    }

    /// Draw the popup over `area`, as large as the value needs and no larger than fits.
    pub fn render(&mut self, frame: &mut Frame, theme: &Theme, area: Rect) {
        let width = (area.width.saturating_sub(4))
            .min((area.width * 4 / 5).max(60))
            .max(20);
        let inner_width = width.saturating_sub(2) as usize;
        let (lines, owner) = self.lines(inner_width, theme);
        // Borders, and one line of keys at the bottom.
        let height = (lines.len() as u16 + 3).clamp(5, area.height.saturating_sub(2).max(5));
        let popup = Rect {
            x: area.x + area.width.saturating_sub(width) / 2,
            y: area.y + area.height.saturating_sub(height) / 2,
            width: width.min(area.width),
            height: height.min(area.height),
        };
        let page = popup.height.saturating_sub(3) as usize;
        self.line_entry = owner;
        self.page = page.max(1);
        self.popup = popup;
        self.list = Rect {
            x: popup.x + 1,
            y: popup.y + 1,
            width: popup.width.saturating_sub(2),
            height: page as u16,
        };
        self.cursor = self.cursor.min(self.line_entry.len().saturating_sub(1));
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + self.page {
            self.scroll = self.cursor + 1 - self.page;
        }

        frame.render_widget(Clear, popup);
        let count = if self.structured {
            let keys = self.entries.iter().filter(|e| e.depth == 0).count();
            if self.query.is_empty() {
                format!(" · {keys} {}", if self.map { "keys" } else { "items" })
            } else {
                format!(" · {} of {} lines", self.shown.len(), self.entries.len())
            }
        } else if self.null {
            String::new()
        } else {
            format!(" · {} characters", self.raw.chars().count())
        };
        let block = Block::default()
            .title(format!(" {}{} ", self.title, count))
            .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.info))
            .style(Style::default().bg(theme.bg_alt).fg(theme.fg));
        frame.render_widget(block, popup);

        let cursor = self.cursor;
        let structured = self.structured;
        let visible: Vec<Line> = lines
            .into_iter()
            .enumerate()
            .skip(self.scroll)
            .take(self.page)
            .map(|(i, line)| {
                // The cursor marks a key of a map; a plain text only scrolls.
                if structured && i == cursor {
                    line.style(Style::default().bg(theme.bg_sel))
                } else {
                    line
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(visible), self.list);

        let hint = if self.searching {
            format!(" / {}_   Enter keeps · Esc clears ", self.query)
        } else if self.structured {
            let narrowed = if self.query.is_empty() {
                String::new()
            } else {
                format!("/{} · ", self.query)
            };
            {
                let column = if self.map { " · c as a column" } else { "" };
                format!(
                    " {narrowed}j/k move · / narrow · y copy this value · Y copy all{column} · Esc close "
                )
            }
        } else {
            " j/k scroll · y copy · Esc close ".to_string()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use ratatui::{backend::TestBackend, Terminal};

    const MAP: &str =
        r#"{"plan":"pro","stats":{"count":1200,"tries":[3,4]},"flag":null,"note":"a b"}"#;

    fn key(view: &mut ValueView, code: KeyCode) -> Outcome {
        view.handle_key(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn typed(view: &mut ValueView, text: &str) {
        for c in text.chars() {
            key(view, KeyCode::Char(c));
        }
    }

    /// Draw once, so the lines and the page exist, and return the screen as text.
    fn draw(view: &mut ValueView) -> String {
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                view.render(frame, crate::theme::default_theme(), area);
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
    fn a_map_is_one_line_per_key_sorted_with_nested_keys_indented() {
        let (entries, structured) = entries_of(Some(MAP));
        assert!(structured);
        let lines: Vec<(usize, &str, &str)> = entries
            .iter()
            .map(|e| (e.depth, e.path.as_str(), e.value.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (0, "flag", "null"),
                (0, "note", "a b"),
                (0, "plan", "pro"),
                (0, "stats", "{2 keys}"),
                (1, "stats.count", "1200"),
                (1, "stats.tries", "[2 items]"),
                (2, "stats.tries.0", "3"),
                (2, "stats.tries.1", "4"),
            ]
        );
    }

    #[test]
    fn text_that_is_not_json_and_null_are_a_single_entry() {
        for text in ["plain text", "{not json", "[1, 2", "42"] {
            let (entries, structured) = entries_of(Some(text));
            assert!(!structured, "{text}");
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].copy, text);
        }
        let (entries, structured) = entries_of(None);
        assert!(!structured);
        assert!(entries[0].value.contains("NULL"));
        // An empty map has nothing to list: it is shown as it is written.
        assert!(!entries_of(Some("{}")).1);
    }

    #[test]
    fn wrap_keeps_line_breaks_and_cuts_long_lines() {
        assert_eq!(wrap("abcdefg", 3), ["abc", "def", "g"]);
        assert_eq!(wrap("ab\n\ncd", 5), ["ab", "", "cd"]);
        assert_eq!(wrap("", 5), [""]);
    }

    #[test]
    fn the_screen_shows_keys_and_values_and_the_cursor_moves_by_line() {
        let mut view = ValueView::open("attrs · row 3".to_string(), Some(MAP));
        let screen = draw(&mut view);
        assert!(screen.contains("attrs · row 3 · 4 keys"), "{screen}");
        assert!(screen.contains("plan: pro"), "{screen}");
        assert!(screen.contains("  count: 1200"), "{screen}");
        assert_eq!(view.current().unwrap().path, "flag");
        typed(&mut view, "jj");
        assert_eq!(view.current().unwrap().path, "plan");
        key(&mut view, KeyCode::Char('G'));
        assert_eq!(view.current().unwrap().path, "stats.tries.1");
        key(&mut view, KeyCode::Char('g'));
        assert_eq!(view.current().unwrap().path, "flag");
    }

    #[test]
    fn y_copies_the_value_under_the_cursor_and_capital_y_the_whole_value() {
        let mut view = ValueView::open("attrs".to_string(), Some(MAP));
        draw(&mut view);
        typed(&mut view, "jj");
        assert_eq!(
            key(&mut view, KeyCode::Char('y')),
            Outcome::Copy {
                text: "pro".to_string(),
                what: "plan".to_string()
            }
        );
        // A nested value is copied as JSON.
        key(&mut view, KeyCode::Char('j'));
        assert_eq!(
            key(&mut view, KeyCode::Char('y')),
            Outcome::Copy {
                text: r#"{"count":1200,"tries":[3,4]}"#.to_string(),
                what: "stats".to_string()
            }
        );
        let Outcome::Copy { text, .. } = key(&mut view, KeyCode::Char('Y')) else {
            panic!("Y should copy");
        };
        assert_eq!(text, MAP);
    }

    #[test]
    fn slash_narrows_by_key_or_value_and_esc_undoes_it_before_closing() {
        let mut view = ValueView::open("attrs".to_string(), Some(MAP));
        draw(&mut view);
        key(&mut view, KeyCode::Char('/'));
        assert!(view.is_typing());
        typed(&mut view, "coun");
        let screen = draw(&mut view);
        // The line stands alone, so it carries the key above it.
        assert!(screen.contains("stats.count: 1200"), "{screen}");
        assert!(!screen.contains("plan"), "{screen}");
        key(&mut view, KeyCode::Enter);
        assert!(!view.is_typing());
        assert_eq!(view.current().unwrap().path, "stats.count");
        // By value, any case.
        key(&mut view, KeyCode::Esc);
        key(&mut view, KeyCode::Char('/'));
        typed(&mut view, "PRO");
        draw(&mut view);
        assert_eq!(view.current().unwrap().path, "plan");
        key(&mut view, KeyCode::Enter);
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Stay);
        assert!(view.query.is_empty());
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Close);
    }

    #[test]
    fn a_long_plain_text_wraps_and_scrolls_and_y_copies_it_whole() {
        let text = "word ".repeat(400);
        let mut view = ValueView::open("note".to_string(), Some(&text));
        let screen = draw(&mut view);
        assert!(screen.contains("2000 characters"), "{screen}");
        assert!(!view.structured);
        key(&mut view, KeyCode::PageDown);
        draw(&mut view);
        assert!(view.scroll > 0);
        // `/` has nothing to narrow in a plain text.
        key(&mut view, KeyCode::Char('/'));
        assert!(!view.is_typing());
        let Outcome::Copy { text: copied, .. } = key(&mut view, KeyCode::Char('y')) else {
            panic!("y should copy");
        };
        assert_eq!(copied, text);
    }

    #[test]
    fn a_click_outside_closes_and_a_click_on_a_line_moves_the_cursor() {
        let mut view = ValueView::open("attrs".to_string(), Some(MAP));
        draw(&mut view);
        let click = |x: u16, y: u16| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        let (x, y) = (view.list.x + 2, view.list.y + 2);
        assert_eq!(view.handle_mouse(&click(x, y)), (Outcome::Stay, true));
        assert_eq!(view.current().unwrap().path, "plan");
        assert_eq!(view.handle_mouse(&click(0, 0)), (Outcome::Close, true));
    }
}
