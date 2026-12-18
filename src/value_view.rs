//! The value viewer: one cell, whole.
//!
//! A cell of the table shows as much of its value as fits the column. `Enter` (or a
//! double click) opens the value here, wrapped and scrollable. A JSON value — a map
//! column arrives as one long line of `{"k":"v",...}` — is shown as one line per key,
//! nested values indented, and `/` narrows the lines by key or value. Any other value
//! has a cursor that moves with Vim's keys ([`text`]): by character, wrapped line, item
//! (a run of characters between separators) and word, `f` `t`, `/` `?` `*` `#` search,
//! `v` to select.
//!
//! The viewer owns its state, keys and drawing; `App` only holds it while it is open
//! and acts on the [`Outcome`] of a key or a click.

mod text;

use crate::app::group_digits;
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

/// A map with more keys than this (nested ones included) is cut in the viewer; `Y`
/// still copies all of it.
const MAX_ENTRIES: usize = 5000;
/// Rows the wheel moves.
const WHEEL_LINES: usize = 3;
/// The largest count typed before a key.
const MAX_COUNT: usize = 99_999;
/// An item longer than this is cut in the message that says it was copied.
const COPIED_ITEM_CHARS: usize = 24;

/// One line of the viewer before wrapping: a key of a map with its value, an item of a
/// list, or the whole of a plain value.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub depth: usize,
    /// `outer.inner` for a nested key; empty for a plain value.
    pub path: String,
    /// The last part of `path`.
    pub key: String,
    /// The keys from the top of the value down to this line: what `path` says, with no
    /// doubt about a key that holds a dot.
    pub trail: Vec<String>,
    /// The line is an item of a list, or inside one.
    pub in_list: bool,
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
    /// Make the key at this path of the map a column of the table: one key for a key
    /// of the map itself, more for a nested one.
    AsColumn(Vec<String>),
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
    /// A count typed before a key (`5j`).
    count: Option<usize>,
    /// The last key was `g`, which waits for the next one as in Vim (`gg`, `ge`, `gj`…);
    /// a key that makes no `g` motion with it does nothing.
    after_g: bool,
    /// A plain value as characters (not NULL, a map or a list); the cursor is in it.
    /// Each is the stand-in of a character the eye sees as one ([`text::units`]).
    text: Vec<char>,
    /// Where each character of `text` starts in `raw`, with the end of `raw` last.
    starts: Vec<usize>,
    /// The cells each character of `text` takes on screen.
    cells: Vec<usize>,
    /// The items of `text`: runs of characters between separators, as `(first, last)`.
    items: Vec<(usize, usize)>,
    /// The cursor, an index into `text`.
    pos: usize,
    /// The column `j` and `k` keep; `usize::MAX` after `$`.
    want: usize,
    /// Where `v` (or a drag) started the selection.
    anchor: Option<usize>,
    /// `f` `F` `t` `T` wait for their character.
    finding: Option<text::Find>,
    /// The last `f` `F` `t` `T` and its character, for `;` and `,`.
    last_find: Option<(text::Find, char)>,
    /// The search kept with `Enter`: highlighted, and what `n` / `N` look for.
    pattern: String,
    /// The search kept goes back (`?`, `#`): `n` goes back and `N` forward.
    back: bool,
    /// The search being typed goes back: it was opened with `?`.
    typing_back: bool,
    /// The search kept matches whole items only (`*`, `#`), case and all.
    whole: bool,
    /// Where the matches of the search on screen start (the one typed, else `pattern`).
    matches: Vec<usize>,
    /// Where the cursor was when `/` was pressed: `Esc` goes back there.
    search_from: usize,
    /// Where the left button went down, for a drag.
    press: Option<usize>,
    /// The width of the lines, in cells. Set while drawing.
    width: usize,
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Where a line sits in the value: its keys from the top, and whether a list is on the way.
struct Place<'a> {
    depth: usize,
    path: &'a str,
    trail: &'a [String],
    in_list: bool,
}

fn walk(value: &Value, at: Place, out: &mut Vec<Entry>) {
    let Place {
        depth,
        path,
        trail,
        in_list,
    } = at;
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
            Value::Object(map) => (format!("{{{}}}", counted(map.len(), "key")), false),
            Value::Array(items) => (format!("[{}]", counted(items.len(), "item")), false),
            scalar => (scalar_text(scalar), true),
        };
        let mut child_trail = trail.to_vec();
        child_trail.push(key.clone());
        let child_in_list = in_list || value.is_array();
        out.push(Entry {
            depth,
            path: child_path.clone(),
            key,
            trail: child_trail.clone(),
            in_list: child_in_list,
            value: shown,
            copy: if leaf {
                scalar_text(child)
            } else {
                child.to_string()
            },
            leaf,
        });
        walk(
            child,
            Place {
                depth: depth + 1,
                path: &child_path,
                trail: &child_trail,
                in_list: child_in_list,
            },
            out,
        );
    }
}

/// The entries of a value: one per key for a JSON map or list, a single one otherwise.
pub fn entries_of(value: Option<&str>) -> (Vec<Entry>, bool) {
    let plain = |text: &str| {
        vec![Entry {
            depth: 0,
            path: String::new(),
            key: String::new(),
            trail: Vec::new(),
            in_list: false,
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
            let top = Place {
                depth: 0,
                path: "",
                trail: &[],
                in_list: parsed.is_array(),
            };
            walk(&parsed, top, &mut out);
            if out.len() >= MAX_ENTRIES {
                out.push(Entry {
                    depth: 0,
                    path: String::new(),
                    key: String::new(),
                    trail: Vec::new(),
                    in_list: false,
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

/// `1 character`, `1,040 characters`, `1 match`, `3 matches`.
fn counted(n: usize, what: &str) -> String {
    let s = match n {
        1 => "",
        _ if what.ends_with("ch") || what.ends_with("sh") || what.ends_with(['s', 'x']) => "es",
        _ => "s",
    };
    format!("{} {what}{s}", group_digits(&n.to_string()))
}

/// The cells `text` takes on screen.
fn cells(text: &str) -> usize {
    Span::raw(text).width()
}

/// The first characters of `text` that fit in `width` cells.
fn fit(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for g in text.graphemes(true) {
        used += cells(g);
        if used > width {
            break;
        }
        out.push_str(g);
    }
    out
}

/// `text` as lines of at most `width` cells. Line breaks in the text are kept, and a
/// character is never cut in two.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for part in text.split('\n') {
        let mut line = String::new();
        let mut used = 0;
        for g in part.graphemes(true) {
            let g = text::shown(g);
            if used + cells(g) > width && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push_str(g);
            used += cells(g);
        }
        if !line.is_empty() || part.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// What a key did to a search prompt.
enum Prompt {
    Changed,
    /// Backspace on an empty prompt: leave it, as Vim's command line does.
    Leave,
    Same,
}

/// Edit a search prompt as Vim's command line: a letter is typed, Backspace (or Ctrl-h)
/// takes one back, Ctrl-u clears the prompt, Ctrl-w takes back the last word (an item,
/// or a run of separators, with the blanks after it). Other keys with Ctrl do nothing.
fn edit_prompt(query: &mut String, key: &KeyEvent) -> Prompt {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match (key.code, ctrl) {
        (KeyCode::Backspace, _) | (KeyCode::Char('h'), true) => {
            if query.pop().is_none() {
                return Prompt::Leave;
            }
        }
        (KeyCode::Char('u'), true) => query.clear(),
        (KeyCode::Char('w'), true) => {
            query.truncate(query.trim_end().len());
            let item = query.chars().last().is_some_and(|c| !text::is_separator(c));
            while let Some(c) = query.chars().last() {
                if c.is_whitespace() || text::is_separator(c) == item {
                    break;
                }
                query.pop();
            }
        }
        (KeyCode::Char(c), false) => query.push(c),
        _ => return Prompt::Same,
    }
    Prompt::Changed
}

impl ValueView {
    /// `value` is `None` for NULL.
    pub fn open(title: String, value: Option<&str>) -> Self {
        let (entries, structured) = entries_of(value);
        let shown = (0..entries.len()).collect();
        let (text, starts, cells) = match value {
            Some(value) if !structured => text::units(value),
            _ => (Vec::new(), vec![0], Vec::new()),
        };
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
            count: None,
            after_g: false,
            items: text::items(&text),
            text,
            starts,
            cells,
            pos: 0,
            want: 0,
            anchor: None,
            finding: None,
            last_find: None,
            pattern: String::new(),
            back: false,
            typing_back: false,
            whole: false,
            matches: Vec::new(),
            search_from: 0,
            press: None,
            width: 76,
        }
    }

    /// The value has a cursor that moves by character: it is not NULL, a map or a list.
    pub fn is_text(&self) -> bool {
        !self.structured && !self.null
    }

    /// Part of the value is selected (`v`).
    pub fn is_selecting(&self) -> bool {
        self.anchor.is_some()
    }

    /// A search is kept: its matches are highlighted and `n` / `N` go to them.
    pub fn has_search(&self) -> bool {
        !self.pattern.is_empty()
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

    /// A digit that adds to the count: `0` only after another digit, as in Vim.
    fn add_digit(&mut self, key: &KeyEvent) -> bool {
        let KeyCode::Char(c) = key.code else {
            return false;
        };
        let Some(digit) = c.to_digit(10) else {
            return false;
        };
        if key.modifiers.contains(KeyModifiers::CONTROL) || (digit == 0 && self.count.is_none()) {
            return false;
        }
        let count = self.count.unwrap_or(0) * 10 + digit as usize;
        self.count = Some(count.min(MAX_COUNT));
        true
    }

    /// Move the lines on screen by `lines`, as `Ctrl-d` and `Ctrl-u` do with the cursor.
    fn scroll_by(&mut self, lines: isize, total: usize) {
        let most = total.saturating_sub(self.page);
        self.scroll = self.scroll.saturating_add_signed(lines).min(most);
    }

    pub fn handle_key(&mut self, key: &KeyEvent) -> Outcome {
        if self.is_text() {
            return self.text_key(key);
        }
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
                _ => match edit_prompt(&mut self.query, key) {
                    Prompt::Changed => self.narrow(),
                    Prompt::Leave => self.searching = false,
                    Prompt::Same => {}
                },
            }
            return Outcome::Stay;
        }
        let last = self.line_entry.len().saturating_sub(1);
        // After `g`: `gg` (or `5gg`), `gj`, `gk`; any other key does nothing.
        if std::mem::take(&mut self.after_g) {
            let count = self.count.take();
            let n = count.unwrap_or(1) as isize;
            match key.code {
                _ if key.modifiers.contains(KeyModifiers::CONTROL) => {}
                KeyCode::Char('g') => self.cursor = count.map_or(0, |c| c - 1).min(last),
                KeyCode::Char('j') | KeyCode::Down => self.move_by(n),
                KeyCode::Char('k') | KeyCode::Up => self.move_by(-n),
                _ => {}
            }
            return Outcome::Stay;
        }
        if self.add_digit(key) {
            return Outcome::Stay;
        }
        let count = self.count.take();
        let n = count.unwrap_or(1) as isize;
        let page = self.page.max(1) as isize;
        let half = count.unwrap_or(self.page / 2).max(1) as isize;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('d') if ctrl => {
                self.scroll_by(half, self.line_entry.len());
                self.move_by(half);
            }
            KeyCode::Char('u') if ctrl => {
                self.scroll_by(-half, self.line_entry.len());
                self.move_by(-half);
            }
            _ if ctrl => {}
            KeyCode::Char('j') | KeyCode::Down => self.move_by(n),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-n),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::Char('g') => {
                self.after_g = true;
                self.count = count;
            }
            KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => {
                self.cursor = count.map_or(last, |c| c - 1).min(last);
            }
            KeyCode::Char('/') if self.structured => self.searching = true,
            KeyCode::Char('c') if self.map => {
                return match self.current() {
                    Some(entry) if entry.in_list => Outcome::Say(
                        " ✗ An item of a list cannot become a column: only a key of a map can "
                            .to_string(),
                    ),
                    Some(entry) if !entry.trail.is_empty() => {
                        Outcome::AsColumn(entry.trail.clone())
                    }
                    _ => Outcome::Stay,
                }
            }
            KeyCode::Char('y') => return self.copy_current(),
            KeyCode::Char('Y') => return self.copy_all(),
            // Esc (and q) first drops a count, then undoes the narrowing, then closes.
            KeyCode::Esc | KeyCode::Char('q') if count.is_some() => {}
            KeyCode::Esc | KeyCode::Char('q') if !self.query.is_empty() => {
                self.query.clear();
                self.narrow();
            }
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    /// The wrapped lines of the plain value at the width it was last drawn.
    fn segments(&self) -> Vec<(usize, usize)> {
        text::segments(&self.text, &self.cells, self.width)
    }

    /// Character `i` of the plain value, as it is in the value.
    fn unit(&self, i: usize) -> &str {
        &self.raw[self.starts[i]..self.starts[i + 1]]
    }

    /// Characters `from..=to` of the plain value, as they are in the value.
    fn slice(&self, from: usize, to: usize) -> &str {
        &self.raw[self.starts[from]..self.starts[to + 1]]
    }

    /// Put the cursor at `pos`; `j` and `k` keep its column (in cells) from now on.
    fn set(&mut self, segs: &[(usize, usize)], pos: usize) {
        self.pos = pos;
        self.want = text::column_of(segs, &self.cells, pos);
    }

    /// Put the cursor on wrapped line `line`, at the column `j` and `k` keep.
    fn go_line(&mut self, segs: &[(usize, usize)], line: usize) {
        self.pos = text::at_column(segs, &self.cells, line.min(segs.len() - 1), self.want);
    }

    /// A word motion `n` times over.
    fn repeat(
        &mut self,
        segs: &[(usize, usize)],
        n: usize,
        step: fn(&[char], usize, text::Class) -> usize,
        class: text::Class,
    ) {
        let pos = (0..n).fold(self.pos, |pos, _| step(&self.text, pos, class));
        self.set(segs, pos);
    }

    /// A key on a plain value: Vim's motions, search, selection and copies.
    fn text_key(&mut self, key: &KeyEvent) -> Outcome {
        use text::Class;
        if self.searching {
            return self.search_key(key);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let segs = self.segments();
        // `f` `F` `t` `T` take the next key as the character to find.
        if let Some(find) = self.finding.take() {
            let count = self.count.take().unwrap_or(1);
            if let (KeyCode::Char(c), false) = (key.code, ctrl) {
                self.last_find = Some((find, c));
                if let Some(pos) = text::find(&self.text, self.pos, find, c, count, false) {
                    self.set(&segs, pos);
                }
            }
            return Outcome::Stay;
        }
        if std::mem::take(&mut self.after_g) {
            let count = self.count.take();
            self.g_key(key, &segs, count);
            return Outcome::Stay;
        }
        if self.add_digit(key) {
            return Outcome::Stay;
        }
        let count = self.count.take();
        let n = count.unwrap_or(1);
        let line = text::line_of(&segs, self.pos);
        let last_line = segs.len() - 1;
        let half = count.unwrap_or(self.page / 2).max(1);
        match key.code {
            KeyCode::Char('d') if ctrl => {
                self.scroll_by(half as isize, segs.len());
                self.go_line(&segs, line + half);
            }
            KeyCode::Char('u') if ctrl => {
                self.scroll_by(-(half as isize), segs.len());
                self.go_line(&segs, line.saturating_sub(half));
            }
            _ if ctrl => {}
            KeyCode::Char('h') | KeyCode::Left => {
                let start = text::line_start(&self.text, self.pos);
                self.set(&segs, self.pos.saturating_sub(n).max(start));
            }
            KeyCode::Char('l') | KeyCode::Right => {
                let last = text::line_last(&self.text, self.pos);
                self.set(&segs, (self.pos + n).min(last));
            }
            KeyCode::Char('j') | KeyCode::Down => self.go_line(&segs, line + n),
            KeyCode::Char('k') | KeyCode::Up => self.go_line(&segs, line.saturating_sub(n)),
            KeyCode::PageDown => self.go_line(&segs, line + self.page * n),
            KeyCode::PageUp => self.go_line(&segs, line.saturating_sub(self.page * n)),
            KeyCode::Char('0') | KeyCode::Home => {
                self.set(&segs, text::line_start(&self.text, self.pos));
            }
            KeyCode::Char('^') => self.set(&segs, text::first_non_blank(&self.text, self.pos)),
            // `2$` is the end of the next line, as in Vim.
            KeyCode::Char('$') | KeyCode::End => {
                let below = text::line_below(&self.text, self.pos, n - 1);
                self.pos = text::line_last(&self.text, below);
                self.want = usize::MAX;
            }
            // `g` waits for the next key: `gg`, `ge`, `gj`… (see `g_key`).
            KeyCode::Char('g') => {
                self.after_g = true;
                self.count = count;
            }
            KeyCode::Char('G') => self.go_line(&segs, count.map_or(last_line, |c| c - 1)),
            KeyCode::Char('w') => self.repeat(&segs, n, text::next_start, Class::Item),
            KeyCode::Char('W') => self.repeat(&segs, n, text::next_start, Class::Word),
            KeyCode::Char('b') => self.repeat(&segs, n, text::prev_start, Class::Item),
            KeyCode::Char('B') => self.repeat(&segs, n, text::prev_start, Class::Word),
            KeyCode::Char('e') => self.repeat(&segs, n, text::next_end, Class::Item),
            KeyCode::Char('E') => self.repeat(&segs, n, text::next_end, Class::Word),
            KeyCode::Char(c @ ('f' | 'F' | 't' | 'T')) => {
                self.finding = text::Find::of(c);
                self.count = count;
            }
            KeyCode::Char(c @ (';' | ',')) => {
                if let Some((find, target)) = self.last_find {
                    let find = if c == ',' { find.reversed() } else { find };
                    if let Some(pos) = text::find(&self.text, self.pos, find, target, n, true) {
                        self.set(&segs, pos);
                    }
                }
            }
            KeyCode::Char(c @ ('/' | '?')) => {
                self.searching = true;
                self.typing_back = c == '?';
                self.query.clear();
                self.search_from = self.pos;
            }
            KeyCode::Char('n') => return self.jump(&segs, !self.back, n),
            KeyCode::Char('N') => return self.jump(&segs, self.back, n),
            KeyCode::Char(c @ ('*' | '#')) => return self.search_item(&segs, c == '#', n),
            // Nothing to select in an empty value.
            KeyCode::Char('v') if self.text.is_empty() => {}
            KeyCode::Char('v') => {
                self.anchor = match self.anchor {
                    Some(_) => None,
                    None => Some(self.pos),
                }
            }
            KeyCode::Char('y') => return self.copy_text(&segs),
            KeyCode::Char('Y') => return self.copy_all(),
            // Esc (and q) backs out one step: a count, the selection, the search, then the
            // viewer.
            KeyCode::Esc | KeyCode::Char('q') if count.is_some() => {}
            KeyCode::Esc | KeyCode::Char('q') if self.anchor.is_some() => self.anchor = None,
            KeyCode::Esc | KeyCode::Char('q') if self.has_search() => {
                self.pattern.clear();
                self.matches.clear();
            }
            // In a selection Enter moves as in Vim: the first letter of the next line.
            KeyCode::Enter if self.anchor.is_some() => {
                if text::line_end(&self.text, self.pos) < self.text.len() {
                    let below = text::line_below(&self.text, self.pos, n);
                    self.set(&segs, text::first_non_blank(&self.text, below));
                }
            }
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    /// The key after `g`, as in Vim: `gg` the first line (`5gg` line 5), `ge` / `gE` back
    /// to the end of an item / a word, `gj` / `gk` a wrapped line down / up, `g0` `g^`
    /// `g$` the start, first letter and end of the wrapped line, `g_` the last letter of
    /// the line. Any other key does nothing.
    fn g_key(&mut self, key: &KeyEvent, segs: &[(usize, usize)], count: Option<usize>) {
        use text::Class;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return;
        }
        let n = count.unwrap_or(1);
        let line = text::line_of(segs, self.pos);
        let (start, len) = segs[line];
        let end = (start + len).saturating_sub(1).max(start);
        match key.code {
            KeyCode::Char('g') => self.go_line(segs, count.map_or(0, |c| c - 1)),
            KeyCode::Char('e') => self.repeat(segs, n, text::prev_end, Class::Item),
            KeyCode::Char('E') => self.repeat(segs, n, text::prev_end, Class::Word),
            KeyCode::Char('j') | KeyCode::Down => self.go_line(segs, line + n),
            KeyCode::Char('k') | KeyCode::Up => self.go_line(segs, line.saturating_sub(n)),
            KeyCode::Char('0') | KeyCode::Home => self.set(segs, start),
            KeyCode::Char('^') => {
                let first = (start..start + len).find(|&i| !self.text[i].is_whitespace());
                self.set(segs, first.unwrap_or(start));
            }
            KeyCode::Char('$') | KeyCode::End => self.set(segs, end),
            KeyCode::Char('_') => {
                let below = text::line_below(&self.text, self.pos, n - 1);
                self.set(segs, text::last_non_blank(&self.text, below));
            }
            _ => {}
        }
    }

    /// A key while the search is typed: the cursor goes to the first match as it is
    /// typed (Vim's `incsearch`), `Enter` keeps it, `Esc` goes back. The prompt edits as
    /// Vim's command line ([`edit_prompt`]).
    fn search_key(&mut self, key: &KeyEvent) -> Outcome {
        let segs = self.segments();
        match key.code {
            KeyCode::Enter => {
                self.searching = false;
                // An empty search looks for the last one again, in the new direction.
                if !self.query.is_empty() {
                    self.pattern = std::mem::take(&mut self.query);
                    self.whole = false;
                }
                self.back = self.typing_back;
                self.matches = self.matches_of(&self.pattern, self.whole);
                self.pos = self.search_from;
                return self.jump(&segs, !self.back, 1);
            }
            KeyCode::Esc => self.cancel_search(),
            _ => match edit_prompt(&mut self.query, key) {
                Prompt::Changed => self.preview(),
                Prompt::Leave => self.cancel_search(),
                Prompt::Same => {}
            },
        }
        Outcome::Stay
    }

    fn cancel_search(&mut self) {
        self.searching = false;
        self.query.clear();
        self.pos = self.search_from;
        self.matches = self.matches_of(&self.pattern, self.whole);
    }

    /// Where `pattern` starts in the value: as plain text, smartcase; or, for `*` and
    /// `#`, only where it is a whole item, case and all.
    fn matches_of(&self, pattern: &str, whole: bool) -> Vec<usize> {
        let ignore_case = !whole && text::smartcase(pattern);
        let mut found = text::find_all(&self.raw, &self.starts, pattern, ignore_case);
        if whole {
            let len = pattern.graphemes(true).count();
            found.retain(|&m| self.items.binary_search(&(m, m + len - 1)).is_ok());
        }
        found
    }

    /// While the search is typed: its matches, and the cursor on the first after (or,
    /// for `?`, before) where the search started.
    fn preview(&mut self) {
        self.matches = self.matches_of(&self.query, false);
        self.pos = text::next_match(&self.matches, self.search_from, !self.typing_back, 1)
            .map_or(self.search_from, |(at, _)| at);
    }

    /// `*` / `#`: search for the item under the cursor (or the next one on the line),
    /// as a whole item, forward / back.
    fn search_item(&mut self, segs: &[(usize, usize)], back: bool, count: usize) -> Outcome {
        let line_end = text::line_end(&self.text, self.pos);
        let index = match text::item_at(&self.items, self.pos) {
            Ok(i) => i,
            Err(i) if i < self.items.len() && self.items[i].0 < line_end => i,
            Err(_) => return Outcome::Say(" ✗ No item under the cursor or after it ".to_string()),
        };
        let (start, end) = self.items[index];
        self.pattern = self.slice(start, end).to_string();
        self.whole = true;
        self.back = back;
        self.matches = self.matches_of(&self.pattern, true);
        self.pos = start;
        self.jump(segs, !back, count)
    }

    /// `n` / `N`: the `count`th match after or before the cursor, round the ends as Vim
    /// goes, saying so.
    fn jump(&mut self, segs: &[(usize, usize)], forward: bool, count: usize) -> Outcome {
        if self.pattern.is_empty() {
            return Outcome::Stay;
        }
        match text::next_match(&self.matches, self.pos, forward, count) {
            None => Outcome::Say(format!(" ✗ Pattern not found: {} ", self.pattern)),
            Some((at, wrapped)) => {
                self.set(segs, at);
                match (wrapped, forward) {
                    (false, _) => Outcome::Stay,
                    (true, true) => Outcome::Say(" search hit BOTTOM, continuing at TOP ".into()),
                    (true, false) => Outcome::Say(" search hit TOP, continuing at BOTTOM ".into()),
                }
            }
        }
    }

    /// The selection, as its first and last character.
    fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        let last = self.text.len().checked_sub(1)?;
        Some((
            anchor.min(self.pos).min(last),
            anchor.max(self.pos).min(last),
        ))
    }

    /// How many items the characters `from..=to` reach into.
    fn items_in(&self, from: usize, to: usize) -> usize {
        self.items
            .iter()
            .filter(|&&(start, end)| start <= to && end >= from)
            .count()
    }

    /// `y`: the selection, else the item under the cursor (or the next one).
    fn copy_text(&mut self, segs: &[(usize, usize)]) -> Outcome {
        if let Some((from, to)) = self.selection() {
            self.anchor = None;
            self.set(segs, from);
            return Outcome::Copy {
                text: self.slice(from, to).to_string(),
                what: format!(
                    "{} · {}",
                    counted(to - from + 1, "character"),
                    counted(self.items_in(from, to), "item")
                ),
            };
        }
        let index = match text::item_at(&self.items, self.pos) {
            Ok(i) => i,
            Err(i) if i < self.items.len() => i,
            Err(_) => return Outcome::Say(" ✗ No item under the cursor or after it ".to_string()),
        };
        let (start, end) = self.items[index];
        let item = self.slice(start, end).to_string();
        // Cut by characters as the eye sees them, never inside one.
        let shown = if end - start + 1 > COPIED_ITEM_CHARS {
            format!("{}…", self.slice(start, start + COPIED_ITEM_CHARS - 2))
        } else {
            item.clone()
        };
        Outcome::Copy {
            text: item,
            what: format!(
                "{shown} — item {} of {}",
                group_digits(&(index + 1).to_string()),
                group_digits(&self.items.len().to_string())
            ),
        }
    }

    /// Where the cursor stands: `item 14 of 230 · character 52 of 1,040`.
    fn position(&self) -> String {
        match self.position_parts() {
            (Some(item), chars) => format!("{item} · {chars}"),
            (None, chars) => chars,
        }
    }

    /// The item and the character of [`Self::position`].
    fn position_parts(&self) -> (Option<String>, String) {
        let total = self.text.len();
        if total == 0 {
            return (None, "0 characters".to_string());
        }
        let chars = format!(
            "character {} of {}",
            group_digits(&(self.pos + 1).min(total).to_string()),
            group_digits(&total.to_string())
        );
        let items = group_digits(&self.items.len().to_string());
        let item = match text::item_at(&self.items, self.pos) {
            _ if self.items.is_empty() => return (None, chars),
            Ok(i) => format!("item {} of {items}", group_digits(&(i + 1).to_string())),
            Err(0) => format!("before item 1 of {items}"),
            Err(i) => format!("after item {} of {items}", group_digits(&i.to_string())),
        };
        (Some(item), chars)
    }

    /// A place in the lines on screen, kept inside them, for the mouse.
    fn text_at(&self, column: u16, row: u16) -> usize {
        let segs = self.segments();
        let row = row.clamp(
            self.list.y,
            self.list.y + self.list.height.saturating_sub(1),
        );
        let line = (self.scroll + (row - self.list.y) as usize).min(segs.len() - 1);
        let column = column.saturating_sub(self.list.x) as usize;
        text::at_column(&segs, &self.cells, line, column)
    }

    /// The mouse on a plain value: a click places the cursor, a drag selects.
    fn text_mouse(&mut self, mouse: &MouseEvent) -> (Outcome, bool) {
        let at = Position::new(mouse.column, mouse.row);
        let segs = self.segments();
        let line = text::line_of(&segs, self.pos);
        match mouse.kind {
            MouseEventKind::ScrollDown => self.go_line(&segs, line + WHEEL_LINES),
            MouseEventKind::ScrollUp => self.go_line(&segs, line.saturating_sub(WHEEL_LINES)),
            MouseEventKind::Down(MouseButton::Left) if !self.popup.contains(at) => {
                return (Outcome::Close, true)
            }
            MouseEventKind::Down(MouseButton::Left) if self.list.contains(at) => {
                let pos = self.text_at(mouse.column, mouse.row);
                self.anchor = None;
                self.set(&segs, pos);
                self.press = Some(pos);
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let Some(press) = self.press else {
                    return (Outcome::Stay, false);
                };
                let pos = self.text_at(mouse.column, mouse.row);
                if pos == self.pos && self.anchor.is_some() {
                    return (Outcome::Stay, false);
                }
                self.anchor = Some(press);
                self.set(&segs, pos);
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.press = None;
                return (Outcome::Stay, false);
            }
            _ => return (Outcome::Stay, false),
        }
        (Outcome::Stay, true)
    }

    /// Returns the outcome and whether anything changed on screen.
    pub fn handle_mouse(&mut self, mouse: &MouseEvent) -> (Outcome, bool) {
        if self.is_text() {
            return self.text_mouse(mouse);
        }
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
            // A map's empty key is `""`; a value that is no map has no key at all.
            let name = match entry.trail.is_empty() {
                true => name,
                false => &crate::maps::key_shown(name),
            };
            let prefix = if name.is_empty() {
                " ".repeat(indent)
            } else {
                format!("{}{}: ", " ".repeat(indent), name)
            };
            let prefix = fit(&prefix, width / 2);
            let prefix_width = cells(&prefix);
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
        self.width = inner_width;
        let segs = self.segments();
        let (lines, owner) = if self.is_text() {
            (Vec::new(), vec![0; segs.len()])
        } else {
            self.lines(inner_width, theme)
        };
        // Borders, and one line of keys at the bottom.
        let height = (owner.len() as u16 + 3).clamp(5, area.height.saturating_sub(2).max(5));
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
        if self.is_text() {
            self.cursor = text::line_of(&segs, self.pos);
        }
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
                format!(
                    " · {}",
                    counted(keys, if self.map { "key" } else { "item" })
                )
            } else {
                format!(
                    " · {} of {}",
                    group_digits(&self.shown.len().to_string()),
                    counted(self.entries.len(), "line")
                )
            }
        } else {
            // A plain value counts its characters in the position line.
            String::new()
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
        let visible: Vec<Line> = if self.is_text() {
            segs.iter()
                .skip(self.scroll)
                .take(self.page)
                .map(|&seg| self.text_line(seg, theme))
                .collect()
        } else {
            lines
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
                .collect()
        };
        frame.render_widget(Paragraph::new(visible), self.list);

        // State only: the keys are in the key bar below.
        let hint = if self.is_text() {
            self.text_bottom(popup.width.saturating_sub(2) as usize)
        } else if self.searching {
            format!(" / {}_ ", self.query)
        } else if !self.query.is_empty() {
            format!(" /{} ", self.query)
        } else {
            String::new()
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

    /// The bottom line of a plain value, `width` cells wide: the search, the selection
    /// or the search kept at the left; where the cursor stands at the right, after a
    /// count, a `g` or an `f` waiting for their next key (Vim's `showcmd`). The left
    /// gives way first, to a shorter form and then cut, so the position does not change
    /// when a selection or a search starts; only when even the shortest left part does
    /// not fit beside it does the position lose its item.
    fn text_bottom(&self, width: usize) -> String {
        let mut pending = self.count.map_or(String::new(), |c| c.to_string());
        if self.after_g {
            pending.push('g');
        }
        if let Some(find) = self.finding {
            pending.push(match find {
                text::Find::To => 'f',
                text::Find::Back => 'F',
                text::Find::Till => 't',
                text::Find::BackTill => 'T',
            });
        }
        let forms = self.text_hint();
        let shortest = forms.last().map_or(0, |f| cells(f));
        let full = format!("{pending}   {} ", self.position());
        let right = if shortest + cells(&full) <= width {
            full
        } else {
            format!("{pending}   {} ", self.position_parts().1)
        };
        let room = width.saturating_sub(cells(&right));
        let mut left = match forms.iter().find(|f| cells(f) <= room) {
            Some(form) => form.clone(),
            None => forms.last().map_or(String::new(), |f| {
                format!("{}… ", fit(f, room.saturating_sub(2)))
            }),
        };
        let pad = room.saturating_sub(cells(&left));
        left.push_str(&" ".repeat(pad));
        left + &right
    }

    /// The search kept as Vim shows it: `/205`, `?205`, or `/\<205\>` for a whole item.
    fn shown_pattern(&self) -> String {
        let dir = if self.back { '?' } else { '/' };
        if self.whole {
            format!("{dir}\\<{}\\>", self.pattern)
        } else {
            format!("{dir}{}", self.pattern)
        }
    }

    /// The left of the bottom line of a plain value, longest form first: the search
    /// being typed, the selection, or the search kept with its count of matches.
    fn text_hint(&self) -> Vec<String> {
        if self.searching {
            let dir = if self.typing_back { '?' } else { '/' };
            return vec![format!(" {dir}{}_ ", self.query)];
        }
        if let Some((from, to)) = self.selection() {
            let chars = counted(to - from + 1, "character");
            let items = counted(self.items_in(from, to), "item");
            // Short of room the label goes first: the colour and the key bar say it.
            return vec![
                format!(" -- VISUAL --  {chars} · {items} "),
                format!(" {chars} · {items} "),
                format!(" {chars} "),
            ];
        }
        if self.has_search() {
            let pattern = self.shown_pattern();
            let total = self.matches.len();
            let full = match self.matches.binary_search(&self.pos) {
                Ok(i) => format!(
                    " {pattern}  match {} of {} ",
                    group_digits(&(i + 1).to_string()),
                    group_digits(&total.to_string())
                ),
                Err(_) => format!(" {pattern}  {} ", counted(total, "match")),
            };
            return vec![full, format!(" {pattern} ")];
        }
        Vec::new()
    }

    /// One wrapped line of a plain value, with the cursor, the selection and the
    /// matches of the search.
    fn text_line(&self, (start, len): (usize, usize), theme: &Theme) -> Line<'static> {
        let base = Style::default().fg(theme.fg);
        let cursor = Style::default()
            .bg(theme.accent)
            .fg(theme.bg)
            .add_modifier(Modifier::BOLD);
        let selected = Style::default().bg(theme.bg_sel).fg(theme.fg);
        let found = Style::default().bg(theme.warn).fg(theme.bg);
        let selection = self.selection();
        let match_len = if self.searching {
            self.query.graphemes(true).count()
        } else {
            self.pattern.graphemes(true).count()
        };
        let style_of = |i: usize| {
            if i == self.pos {
                cursor
            } else if selection.is_some_and(|(from, to)| (from..=to).contains(&i)) {
                selected
            } else if self.matches[..self.matches.partition_point(|&m| m <= i)]
                .last()
                .is_some_and(|&m| m + match_len > i)
            {
                found
            } else {
                base
            }
        };
        // An empty line still shows the cursor.
        if len == 0 {
            return if self.pos == start {
                Line::from(Span::styled(" ", cursor))
            } else {
                Line::default()
            };
        }
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut run = String::new();
        let mut run_style = style_of(start);
        for i in start..start + len {
            let style = style_of(i);
            if style != run_style {
                spans.push(Span::styled(std::mem::take(&mut run), run_style));
                run_style = style;
            }
            run.push_str(text::shown(self.unit(i)));
        }
        spans.push(Span::styled(run, run_style));
        Line::from(spans)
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
        draw_at(view, 80, 20)
    }

    fn draw_at(view: &mut ValueView, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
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
        // g waits for the next key, as in Vim: gg is the top, gk a line up.
        key(&mut view, KeyCode::Char('g'));
        assert_eq!(view.current().unwrap().path, "stats.tries.1");
        key(&mut view, KeyCode::Char('k'));
        assert_eq!(view.current().unwrap().path, "stats.tries.0");
        typed(&mut view, "gx");
        assert_eq!(view.current().unwrap().path, "stats.tries.0");
        typed(&mut view, "2gj");
        assert_eq!(view.current().unwrap().path, "stats.tries.1");
        typed(&mut view, "gg");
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
    fn a_long_plain_text_wraps_and_scrolls_and_capital_y_copies_it_whole() {
        let text = "word ".repeat(400);
        let mut view = ValueView::open("note".to_string(), Some(&text));
        let screen = draw(&mut view);
        // The count of characters is in the position line, not in the title.
        assert!(screen.contains("of 2,000"), "{screen}");
        assert!(!screen.contains("note · 2000"), "{screen}");
        assert!(!view.structured);
        key(&mut view, KeyCode::PageDown);
        draw(&mut view);
        assert!(view.scroll > 0);
        let Outcome::Copy { text: copied, .. } = key(&mut view, KeyCode::Char('Y')) else {
            panic!("Y should copy");
        };
        assert_eq!(copied, text);
    }

    fn ctrl(view: &mut ValueView, c: char) -> Outcome {
        view.handle_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }

    /// The bottom line of the popup on the last screen.
    fn bottom(screen: &str) -> String {
        let lines: Vec<&str> = screen.lines().collect();
        lines
            .iter()
            .rev()
            .find(|l| l.contains("character"))
            .map_or(String::new(), |l| l.to_string())
    }

    /// 200 characters, `abcdefghij` ten times over and again: in the 80-cell test
    /// screen the popup is 64 wide, so the lines hold 62 characters and the value
    /// wraps into lines of 62, 62, 62 and 14.
    fn letters() -> ValueView {
        let text = "abcdefghij".repeat(20);
        let mut view = ValueView::open("note".to_string(), Some(&text));
        draw(&mut view);
        assert_eq!(view.width, 62);
        view
    }

    #[test]
    fn h_and_l_move_by_character_with_a_count_and_stop_at_the_ends() {
        let mut view = letters();
        key(&mut view, KeyCode::Char('l'));
        assert_eq!(view.pos, 1);
        typed(&mut view, "5l");
        assert_eq!(view.pos, 6);
        typed(&mut view, "2h");
        assert_eq!(view.pos, 4);
        typed(&mut view, "9h");
        assert_eq!(view.pos, 0);
        // l crosses a wrap, since the wrapped lines are one line of the value.
        typed(&mut view, "70l");
        assert_eq!(view.pos, 70);
        typed(&mut view, "999l");
        assert_eq!(view.pos, 199);
        key(&mut view, KeyCode::Left);
        key(&mut view, KeyCode::Right);
        assert_eq!(view.pos, 199);
    }

    #[test]
    fn j_and_k_move_by_wrapped_line_and_keep_the_column() {
        let mut view = letters();
        typed(&mut view, "10l");
        key(&mut view, KeyCode::Char('j'));
        assert_eq!(view.pos, 62 + 10);
        typed(&mut view, "2j");
        // The last line has 14 characters: column 10 is still there.
        assert_eq!(view.pos, 186 + 10);
        key(&mut view, KeyCode::Char('j'));
        assert_eq!(view.pos, 196);
        key(&mut view, KeyCode::Char('k'));
        assert_eq!(view.pos, 124 + 10);
        // A column the short line lacks is kept for the lines after it.
        typed(&mut view, "40l");
        assert_eq!(view.pos, 124 + 50);
        typed(&mut view, "j");
        assert_eq!(view.pos, 186 + 13);
        typed(&mut view, "k");
        assert_eq!(view.pos, 124 + 50);
        typed(&mut view, "9k");
        assert_eq!(view.pos, 50);
    }

    #[test]
    fn zero_caret_and_dollar_go_to_the_ends_of_the_line_between_line_breaks() {
        let mut view = ValueView::open("note".to_string(), Some("  ab cd\n  ef gh"));
        draw(&mut view);
        key(&mut view, KeyCode::Char('$'));
        assert_eq!(view.pos, 6);
        key(&mut view, KeyCode::Char('0'));
        assert_eq!(view.pos, 0);
        key(&mut view, KeyCode::Char('^'));
        assert_eq!(view.pos, 2);
        // After $, j goes to the end of the next line.
        typed(&mut view, "$j");
        assert_eq!(view.pos, 14);
        key(&mut view, KeyCode::Char('0'));
        assert_eq!(view.pos, 8);
        key(&mut view, KeyCode::Char('^'));
        assert_eq!(view.pos, 10);
        // A long line: $ is its last character, wraps or not.
        let mut view = letters();
        key(&mut view, KeyCode::End);
        assert_eq!(view.pos, 199);
        key(&mut view, KeyCode::Home);
        assert_eq!(view.pos, 0);
    }

    #[test]
    fn gg_and_capital_g_go_to_the_first_and_last_line_keeping_the_column() {
        let mut view = letters();
        typed(&mut view, "5lG");
        assert_eq!(view.pos, 186 + 5);
        typed(&mut view, "gg");
        assert_eq!(view.pos, 5);
        // A count is a line: 2G and 3gg.
        typed(&mut view, "2G");
        assert_eq!(view.pos, 62 + 5);
        typed(&mut view, "3gg");
        assert_eq!(view.pos, 124 + 5);
        // A single g waits for the next key; one that makes no g motion with it does
        // nothing, and never jumps to the top.
        typed(&mut view, "gz");
        assert_eq!(view.pos, 124 + 5);
        typed(&mut view, "g");
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Stay);
        assert_eq!(view.pos, 124 + 5);
        typed(&mut view, "Ggg");
        assert_eq!(view.pos, 5);
    }

    #[test]
    fn ctrl_d_and_ctrl_u_move_half_a_page_and_the_lines_with_it() {
        // 2,000 characters are 33 lines of 62; the popup is 18 high, so 15 lines show
        // and half a page is 7.
        let text = "0123456789".repeat(200);
        let mut view = ValueView::open("note".to_string(), Some(&text));
        draw(&mut view);
        assert_eq!(view.page, 15);
        typed(&mut view, "3l");
        ctrl(&mut view, 'd');
        assert_eq!(view.pos, 7 * 62 + 3);
        assert_eq!(view.scroll, 7);
        draw(&mut view);
        ctrl(&mut view, 'd');
        assert_eq!(view.pos, 14 * 62 + 3);
        assert_eq!(view.scroll, 14);
        ctrl(&mut view, 'u');
        assert_eq!(view.pos, 7 * 62 + 3);
        assert_eq!(view.scroll, 7);
        // A count is the number of lines.
        typed(&mut view, "2");
        ctrl(&mut view, 'u');
        assert_eq!(view.pos, 5 * 62 + 3);
        assert_eq!(view.scroll, 5);
        // The lines stop at the end; the cursor goes on to the last line.
        for _ in 0..10 {
            ctrl(&mut view, 'd');
        }
        assert_eq!(view.scroll, 33 - 15);
        assert_eq!(view.pos, 32 * 62 + 3);
    }

    #[test]
    fn w_b_e_stop_at_each_item_and_skip_the_separators() {
        let mut view = ValueView::open("ids".to_string(), Some("12|75|3|48"));
        draw(&mut view);
        key(&mut view, KeyCode::Char('w'));
        assert_eq!(view.pos, 3);
        key(&mut view, KeyCode::Char('w'));
        assert_eq!(view.pos, 6);
        key(&mut view, KeyCode::Char('e'));
        assert_eq!(view.pos, 9);
        key(&mut view, KeyCode::Char('b'));
        assert_eq!(view.pos, 8);
        typed(&mut view, "2b");
        assert_eq!(view.pos, 3);
        typed(&mut view, "2w");
        assert_eq!(view.pos, 8);
        typed(&mut view, "3b");
        assert_eq!(view.pos, 0);
        typed(&mut view, "2e");
        assert_eq!(view.pos, 4);
    }

    #[test]
    fn capital_w_b_e_stop_at_words_between_blanks() {
        let mut view = ValueView::open("note".to_string(), Some("plan=pro, city=Lyon  ok"));
        draw(&mut view);
        key(&mut view, KeyCode::Char('W'));
        assert_eq!(view.pos, 10);
        key(&mut view, KeyCode::Char('W'));
        assert_eq!(view.pos, 21);
        key(&mut view, KeyCode::Char('B'));
        assert_eq!(view.pos, 10);
        key(&mut view, KeyCode::Char('E'));
        assert_eq!(view.pos, 18);
        typed(&mut view, "2B");
        assert_eq!(view.pos, 0);
        typed(&mut view, "2E");
        assert_eq!(view.pos, 18);
        // w on the same text stops at every item.
        typed(&mut view, "0w");
        assert_eq!(view.pos, 5);
    }

    #[test]
    fn f_t_capital_f_capital_t_find_a_character_and_semicolon_comma_repeat() {
        let mut view = ValueView::open("ids".to_string(), Some("12|75|3|48|64"));
        draw(&mut view);
        typed(&mut view, "f|");
        assert_eq!(view.pos, 2);
        key(&mut view, KeyCode::Char(';'));
        assert_eq!(view.pos, 5);
        key(&mut view, KeyCode::Char(','));
        assert_eq!(view.pos, 2);
        typed(&mut view, "2f|");
        assert_eq!(view.pos, 7);
        typed(&mut view, "t|");
        assert_eq!(view.pos, 9);
        // ; after t goes on to before the next one, not stuck before this one.
        key(&mut view, KeyCode::Char(';'));
        assert_eq!(view.pos, 9);
        typed(&mut view, "F4");
        assert_eq!(view.pos, 8);
        typed(&mut view, "T|");
        assert_eq!(view.pos, 8);
        typed(&mut view, "0t7");
        assert_eq!(view.pos, 2);
        // A character not there leaves the cursor where it is.
        typed(&mut view, "fx");
        assert_eq!(view.pos, 2);
        // Esc gives up on the f without closing.
        key(&mut view, KeyCode::Char('f'));
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Stay);
        assert_eq!(view.pos, 2);
        typed(&mut view, "3f|");
        assert_eq!(view.pos, 10);
    }

    #[test]
    fn slash_searches_n_and_capital_n_go_round_and_say_so() {
        let mut view = ValueView::open("ids".to_string(), Some("12|75|12|3|120"));
        draw(&mut view);
        typed(&mut view, "l/");
        assert!(view.is_typing());
        // The cursor goes to the first match after it as the search is typed.
        typed(&mut view, "12");
        assert_eq!(view.pos, 6);
        let screen = draw(&mut view);
        assert!(bottom(&screen).contains("/12_"), "{screen}");
        assert_eq!(key(&mut view, KeyCode::Enter), Outcome::Stay);
        assert!(!view.is_typing());
        assert_eq!(view.pos, 6);
        assert!(bottom(&draw(&mut view)).contains("/12  match 2 of 3"));
        assert_eq!(key(&mut view, KeyCode::Char('n')), Outcome::Stay);
        assert_eq!(view.pos, 11);
        assert_eq!(
            key(&mut view, KeyCode::Char('n')),
            Outcome::Say(" search hit BOTTOM, continuing at TOP ".to_string())
        );
        assert_eq!(view.pos, 0);
        assert_eq!(
            key(&mut view, KeyCode::Char('N')),
            Outcome::Say(" search hit TOP, continuing at BOTTOM ".to_string())
        );
        assert_eq!(view.pos, 11);
        typed(&mut view, "2N");
        assert_eq!(view.pos, 0);
        // Not there: the cursor stays and the status line says so.
        typed(&mut view, "/99");
        assert_eq!(view.pos, 0);
        assert_eq!(
            key(&mut view, KeyCode::Enter),
            Outcome::Say(" ✗ Pattern not found: 99 ".to_string())
        );
        // Esc while typing goes back to where the search started and keeps the last one.
        typed(&mut view, "w/2");
        assert_eq!(view.pos, 7);
        key(&mut view, KeyCode::Esc);
        assert_eq!(view.pos, 3);
        assert_eq!(view.pattern, "99");
    }

    #[test]
    fn the_matches_are_highlighted_and_esc_clears_the_search_before_closing() {
        let mut view = ValueView::open("ids".to_string(), Some("12|75|12"));
        draw(&mut view);
        typed(&mut view, "/12");
        key(&mut view, KeyCode::Enter);
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let theme = crate::theme::default_theme();
        terminal
            .draw(|frame| view.render(frame, theme, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let (x, y) = (view.list.x, view.list.y);
        let bg = |dx: u16| buffer.cell(Position::new(x + dx, y)).unwrap().bg;
        // The cursor is on the second match; the first is highlighted, 67 is not.
        assert_eq!(view.pos, 6);
        assert_eq!(bg(0), theme.warn);
        assert_eq!(bg(1), theme.warn);
        assert_eq!(bg(3), theme.bg_alt);
        assert_eq!(bg(6), theme.accent);
        assert_eq!(bg(7), theme.warn);
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Stay);
        assert!(!view.has_search());
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Close);
    }

    #[test]
    fn v_selects_with_the_motions_and_y_copies_the_selection() {
        let mut view = ValueView::open("ids".to_string(), Some("12|75|3|48"));
        draw(&mut view);
        typed(&mut view, "wv");
        assert!(view.is_selecting());
        typed(&mut view, "2e");
        let screen = draw(&mut view);
        // 75|3 is four characters and two items. The popup is too narrow for the label
        // beside the whole position, so the label goes and the position stays as it was.
        let line = bottom(&screen);
        assert!(line.contains(" 4 characters · 2 items "), "{screen}");
        assert!(line.contains("item 3 of 4 · character 7 of 10"), "{screen}");
        assert!(!line.contains("VISUAL"), "{screen}");
        // In a wider popup the label shows too.
        let screen = draw_at(&mut view, 120, 20);
        assert!(
            bottom(&screen).contains("-- VISUAL --  4 characters · 2 items"),
            "{screen}"
        );
        assert_eq!(
            key(&mut view, KeyCode::Char('y')),
            Outcome::Copy {
                text: "75|3".to_string(),
                what: "4 characters · 2 items".to_string()
            }
        );
        // The copy ends the selection and leaves the cursor at its start, as in Vim.
        assert!(!view.is_selecting());
        assert_eq!(view.pos, 3);
        // Backwards works too, and Esc leaves the selection before closing.
        typed(&mut view, "vb");
        assert_eq!(view.selection(), Some((0, 3)));
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Stay);
        assert!(!view.is_selecting());
        // v again leaves it too.
        typed(&mut view, "vv");
        assert!(!view.is_selecting());
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Close);
    }

    #[test]
    fn y_copies_the_item_under_the_cursor_and_capital_y_the_whole_value() {
        let mut view = ValueView::open("ids".to_string(), Some("12|75|3|48"));
        draw(&mut view);
        typed(&mut view, "wl");
        assert_eq!(
            key(&mut view, KeyCode::Char('y')),
            Outcome::Copy {
                text: "75".to_string(),
                what: "75 — item 2 of 4".to_string()
            }
        );
        // On a separator, the item after it.
        typed(&mut view, "l");
        assert_eq!(
            key(&mut view, KeyCode::Char('y')),
            Outcome::Copy {
                text: "3".to_string(),
                what: "3 — item 3 of 4".to_string()
            }
        );
        assert_eq!(
            key(&mut view, KeyCode::Char('Y')),
            Outcome::Copy {
                text: "12|75|3|48".to_string(),
                what: "the value".to_string()
            }
        );
        // Nothing after the last separator.
        let mut view = ValueView::open("ids".to_string(), Some("12|"));
        draw(&mut view);
        key(&mut view, KeyCode::Char('$'));
        assert!(matches!(
            key(&mut view, KeyCode::Char('y')),
            Outcome::Say(_)
        ));
        // A long item is cut in the message, never in the copy.
        let long = "x".repeat(30);
        let mut view = ValueView::open("ids".to_string(), Some(&long));
        draw(&mut view);
        let Outcome::Copy { text, what } = key(&mut view, KeyCode::Char('y')) else {
            panic!("y should copy");
        };
        assert_eq!(text, long);
        assert_eq!(what, format!("{}… — item 1 of 1", "x".repeat(23)));
    }

    #[test]
    fn the_position_line_says_the_item_and_the_character() {
        // 230 items: 121 of four digits, then 109 of three, joined by `|`: 484 + 327
        // digits and 229 separators, 1,040 characters. Item 14 is 65..=68.
        let mut items: Vec<String> = (0..121).map(|i| format!("{:04}", 1000 + i)).collect();
        items.extend((0..109).map(|i| format!("{:03}", 100 + i)));
        let value = items.join("|");
        assert_eq!(value.chars().count(), 1040);
        let mut view = ValueView::open("ids".to_string(), Some(&value));
        draw(&mut view);
        typed(&mut view, "13w2l");
        assert_eq!(view.pos, 67);
        let screen = draw(&mut view);
        assert!(
            bottom(&screen).contains("item 14 of 230 · character 68 of 1,040"),
            "{screen}"
        );
        typed(&mut view, "2l");
        assert_eq!(
            view.position(),
            "after item 14 of 230 · character 70 of 1,040"
        );
        let mut view = ValueView::open("ids".to_string(), Some("|4"));
        assert_eq!(view.position(), "before item 1 of 1 · character 1 of 2");
        key(&mut view, KeyCode::Char('l'));
        assert_eq!(view.position(), "item 1 of 1 · character 2 of 2");
        let view = ValueView::open("ids".to_string(), Some("| |"));
        assert_eq!(view.position(), "character 1 of 3");
        let view = ValueView::open("ids".to_string(), Some(""));
        assert_eq!(view.position(), "0 characters");
    }

    #[test]
    fn a_count_is_shown_while_it_is_typed_and_esc_drops_it() {
        let mut view = letters();
        typed(&mut view, "12");
        assert!(bottom(&draw(&mut view)).contains("12   item 1 of 1 · character 1 of 200"));
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Stay);
        key(&mut view, KeyCode::Char('l'));
        assert_eq!(view.pos, 1);
        // A count past the largest is held there.
        typed(&mut view, "9999999");
        assert_eq!(view.count, Some(MAX_COUNT));
    }

    #[test]
    fn a_click_places_the_cursor_and_a_drag_selects() {
        let mut view = letters();
        let event = |kind, x: u16, y: u16| MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        let (x, y) = (view.list.x, view.list.y);
        let down = MouseEventKind::Down(MouseButton::Left);
        let drag = MouseEventKind::Drag(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);
        assert_eq!(
            view.handle_mouse(&event(down, x + 4, y + 1)),
            (Outcome::Stay, true)
        );
        assert_eq!(view.pos, 62 + 4);
        // Past the end of the short last line: its last character.
        view.handle_mouse(&event(down, x + 40, y + 3));
        assert_eq!(view.pos, 199);
        view.handle_mouse(&event(down, x + 2, y));
        assert_eq!(
            view.handle_mouse(&event(drag, x + 6, y)),
            (Outcome::Stay, true)
        );
        assert_eq!(view.selection(), Some((2, 6)));
        view.handle_mouse(&event(up, x + 6, y));
        // A click ends the selection.
        view.handle_mouse(&event(down, x + 1, y));
        assert!(!view.is_selecting());
        // The wheel moves the cursor three lines.
        view.handle_mouse(&event(MouseEventKind::ScrollDown, x, y));
        assert_eq!(view.pos, 186 + 1);
        assert_eq!(
            view.handle_mouse(&event(down, 0, 0)),
            (Outcome::Close, true)
        );
    }

    #[test]
    fn the_map_view_takes_counts_and_ctrl_d_ctrl_u() {
        let mut view = ValueView::open("attrs".to_string(), Some(MAP));
        draw(&mut view);
        typed(&mut view, "3j");
        assert_eq!(view.current().unwrap().path, "stats");
        typed(&mut view, "2k");
        assert_eq!(view.current().unwrap().path, "note");
        typed(&mut view, "5G");
        assert_eq!(view.current().unwrap().path, "stats.count");
        typed(&mut view, "gg");
        assert_eq!(view.current().unwrap().path, "flag");
        typed(&mut view, "3gg");
        assert_eq!(view.current().unwrap().path, "plan");
        // Eight lines in a popup that fits them: half a page is 4.
        assert_eq!(view.page, 8);
        ctrl(&mut view, 'u');
        assert_eq!(view.current().unwrap().path, "flag");
        ctrl(&mut view, 'd');
        assert_eq!(view.current().unwrap().path, "stats.count");
        typed(&mut view, "3");
        ctrl(&mut view, 'u');
        assert_eq!(view.current().unwrap().path, "note");
    }

    #[test]
    fn null_and_empty_values_take_the_keys_without_a_cursor_to_lose() {
        let mut view = ValueView::open("note".to_string(), None);
        draw(&mut view);
        assert!(!view.is_text());
        typed(&mut view, "wbejkhl$0Gv");
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Close);
        let mut view = ValueView::open("note".to_string(), Some(""));
        draw(&mut view);
        typed(&mut view, "wbejkhl$0GggvW/x");
        key(&mut view, KeyCode::Enter);
        typed(&mut view, "nNfx;");
        assert_eq!(view.pos, 0);
        assert!(matches!(
            key(&mut view, KeyCode::Char('y')),
            Outcome::Say(_)
        ));
        draw(&mut view);
    }

    #[test]
    fn enter_and_q_close_a_plain_value() {
        let mut view = letters();
        assert_eq!(key(&mut view, KeyCode::Enter), Outcome::Close);
        let mut view = letters();
        assert_eq!(key(&mut view, KeyCode::Char('q')), Outcome::Close);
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

    fn copied(outcome: Outcome) -> String {
        match outcome {
            Outcome::Copy { text, .. } => text,
            other => panic!("not a copy: {other:?}"),
        }
    }

    #[test]
    fn an_item_runs_to_a_separator_so_decimals_signs_and_ids_are_whole() {
        let mut view = ValueView::open(
            "ids".to_string(),
            Some("6.34|3.32|-3|ord_12|a.b@c, 2025-03-01"),
        );
        draw(&mut view);
        assert_eq!(view.position(), "item 1 of 6 · character 1 of 37");
        assert_eq!(copied(key(&mut view, KeyCode::Char('y'))), "6.34");
        let mut copies = Vec::new();
        for _ in 0..5 {
            key(&mut view, KeyCode::Char('w'));
            copies.push(copied(key(&mut view, KeyCode::Char('y'))));
        }
        assert_eq!(copies, ["3.32", "-3", "ord_12", "a.b@c", "2025-03-01"]);
    }

    /// The cell of the list at `(dx, dy)` from its corner: its symbol and background.
    fn cell_at(view: &mut ValueView, dx: u16, dy: u16) -> (String, ratatui::style::Color) {
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let theme = crate::theme::default_theme();
        terminal
            .draw(|frame| view.render(frame, theme, frame.area()))
            .unwrap();
        let cell = terminal
            .backend()
            .buffer()
            .cell(Position::new(view.list.x + dx, view.list.y + dy))
            .unwrap()
            .clone();
        (cell.symbol().to_string(), cell.bg)
    }

    #[test]
    fn wide_characters_wrap_by_their_cells_and_the_cursor_stays_on_screen() {
        // Twelve characters of two cells, twelve times: the 62 cells of a line hold 31.
        let value = "東京の注文は遅れました。".repeat(12);
        let chars: Vec<char> = value.chars().collect();
        let mut view = ValueView::open("note".to_string(), Some(&value));
        let screen = draw(&mut view);
        let first: String = chars[..31].iter().collect();
        let second: String = chars[31..62].iter().collect();
        let lines: Vec<String> = screen.lines().map(|l| l.replace(' ', "")).collect();
        assert!(lines.iter().any(|l| l.contains(&first)), "{screen}");
        assert!(lines.iter().any(|l| l.contains(&second)), "{screen}");
        // Character 80 is the 18th of the third line: cells 34 and 35 of it.
        typed(&mut view, "79l");
        assert_eq!(view.pos, 79);
        let theme = crate::theme::default_theme();
        let (symbol, bg) = cell_at(&mut view, 34, 2);
        assert_eq!(symbol, chars[79].to_string());
        assert_eq!(bg, theme.accent);
        // k keeps the cell column; a click on the right half of a character is on it.
        key(&mut view, KeyCode::Char('k'));
        assert_eq!(view.pos, 79 - 31);
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: view.list.x + 35,
            row: view.list.y + 2,
            modifiers: KeyModifiers::NONE,
        };
        view.handle_mouse(&click);
        assert_eq!(view.pos, 79);
        // Mixed with letters, the column is kept in cells: from b (cell 1) down to the
        // line of wide characters, the cursor lands on the one that covers cell 1.
        let mut view = ValueView::open("note".to_string(), Some("ab\n東京"));
        draw(&mut view);
        typed(&mut view, "lj");
        assert_eq!(view.pos, 3);
    }

    #[test]
    fn an_emoji_or_an_accent_of_several_code_points_is_one_character() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let value = format!("e\u{301}{family}x");
        let mut view = ValueView::open("note".to_string(), Some(&value));
        draw(&mut view);
        assert_eq!(view.position(), "item 1 of 1 · character 1 of 3");
        typed(&mut view, "lv");
        assert_eq!(copied(key(&mut view, KeyCode::Char('y'))), family);
        typed(&mut view, "$");
        assert_eq!(view.pos, 2);
        // The family takes two cells; the x after it is drawn in the third.
        assert_eq!(cell_at(&mut view, 3, 0).0, "x");
    }

    #[test]
    fn g_waits_for_the_next_key_as_in_vim() {
        let mut view = ValueView::open("ids".to_string(), Some("12|7|305 ab.cd ef"));
        draw(&mut view);
        // ge: the end of the item before; gE: the end of the word before.
        typed(&mut view, "$ge");
        assert_eq!(view.pos, 13);
        typed(&mut view, "ge");
        assert_eq!(view.pos, 7);
        typed(&mut view, "2ge");
        assert_eq!(view.pos, 1);
        typed(&mut view, "$gE");
        assert_eq!(view.pos, 13);
        typed(&mut view, "gE");
        assert_eq!(view.pos, 7);
        // g_ the last letter of the line, g0 g^ g$ the wrapped line.
        let mut view = ValueView::open("note".to_string(), Some("  ab  \ncd"));
        draw(&mut view);
        typed(&mut view, "g_");
        assert_eq!(view.pos, 3);
        typed(&mut view, "g0");
        assert_eq!(view.pos, 0);
        typed(&mut view, "g^");
        assert_eq!(view.pos, 2);
        typed(&mut view, "g$");
        assert_eq!(view.pos, 5);
        typed(&mut view, "2g_");
        assert_eq!(view.pos, 8);
        // gj / gk move by wrapped line, as j / k do here.
        let mut view = letters();
        typed(&mut view, "3l2gj");
        assert_eq!(view.pos, 124 + 3);
        typed(&mut view, "gk");
        assert_eq!(view.pos, 62 + 3);
        // The pending g shows with the count, as Vim's showcmd.
        typed(&mut view, "3g");
        assert!(bottom(&draw(&mut view)).contains("3g   item"));
        // A key that makes no g motion does nothing, and does not jump to the top.
        typed(&mut view, "x");
        assert_eq!(view.pos, 62 + 3);
        typed(&mut view, "gw");
        assert_eq!(view.pos, 62 + 3);
    }

    fn ctrl_key(view: &mut ValueView, c: char) {
        view.handle_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    }

    #[test]
    fn the_search_prompt_edits_as_vims_command_line() {
        let mut view = ValueView::open("note".to_string(), Some("order 12 of order 7"));
        draw(&mut view);
        typed(&mut view, "/order 12");
        // Ctrl-w takes back the last word, then the one before with its blank.
        ctrl_key(&mut view, 'w');
        assert_eq!(view.query, "order ");
        ctrl_key(&mut view, 'w');
        assert_eq!(view.query, "");
        // Other keys with Ctrl are not typed.
        typed(&mut view, "of");
        ctrl_key(&mut view, 'x');
        assert_eq!(view.query, "of");
        assert_eq!(view.pos, 9);
        // Ctrl-h is Backspace; Ctrl-u clears and the prompt stays.
        ctrl_key(&mut view, 'h');
        assert_eq!(view.query, "o");
        ctrl_key(&mut view, 'u');
        assert_eq!(view.query, "");
        assert!(view.is_typing());
        // Backspace on the empty prompt leaves it, back where the search started.
        key(&mut view, KeyCode::Backspace);
        assert!(!view.is_typing());
        assert_eq!(view.pos, 0);
        // The map view's prompt edits the same way.
        let mut view = ValueView::open("attrs".to_string(), Some(MAP));
        draw(&mut view);
        typed(&mut view, "/stats");
        ctrl_key(&mut view, 'w');
        assert_eq!(view.query, "");
        typed(&mut view, "pl");
        ctrl_key(&mut view, 'u');
        assert_eq!(view.query, "");
        key(&mut view, KeyCode::Backspace);
        assert!(!view.is_typing());
    }

    #[test]
    fn counts_of_matches_keys_and_lines_say_one_or_many_rightly() {
        assert_eq!(counted(0, "match"), "0 matches");
        assert_eq!(counted(1, "match"), "1 match");
        assert_eq!(counted(3, "match"), "3 matches");
        assert_eq!(counted(1, "character"), "1 character");
        assert_eq!(counted(1_040, "character"), "1,040 characters");
        let mut view = ValueView::open("ids".to_string(), Some("12|75|3"));
        draw(&mut view);
        typed(&mut view, "/9");
        key(&mut view, KeyCode::Enter);
        assert!(bottom(&draw(&mut view)).contains("/9  0 matches"));
        typed(&mut view, "/75");
        key(&mut view, KeyCode::Enter);
        key(&mut view, KeyCode::Char('l'));
        assert!(bottom(&draw(&mut view)).contains("/75  1 match "));
        // A map of one key, a nested list of one item.
        let mut view = ValueView::open("attrs".to_string(), Some(r#"{"tags":[3]}"#));
        let screen = draw(&mut view);
        assert!(screen.contains("attrs · 1 key "), "{screen}");
        assert!(screen.contains("tags: [1 item]"), "{screen}");
        typed(&mut view, "/0");
        let screen = draw(&mut view);
        assert!(screen.contains("· 1 of 2 lines"), "{screen}");
    }

    #[test]
    fn v_on_an_empty_value_does_nothing() {
        let mut view = ValueView::open("note".to_string(), Some(""));
        draw(&mut view);
        key(&mut view, KeyCode::Char('v'));
        assert!(!view.is_selecting());
        assert_eq!(key(&mut view, KeyCode::Esc), Outcome::Close);
    }

    #[test]
    fn a_count_before_dollar_and_enter_in_a_selection_go_down_lines_as_in_vim() {
        let mut view = ValueView::open("note".to_string(), Some("ab\ncde\n  fg"));
        draw(&mut view);
        typed(&mut view, "2$");
        assert_eq!(view.pos, 5);
        typed(&mut view, "9$");
        assert_eq!(view.pos, 10);
        // In a selection Enter goes to the first letter of the next line and keeps the
        // selection; outside one it closes.
        typed(&mut view, "ggv");
        assert_eq!(key(&mut view, KeyCode::Enter), Outcome::Stay);
        assert_eq!(view.pos, 3);
        assert!(view.is_selecting());
        assert_eq!(key(&mut view, KeyCode::Enter), Outcome::Stay);
        assert_eq!(view.pos, 9);
        // No line after the last: it stays.
        assert_eq!(key(&mut view, KeyCode::Enter), Outcome::Stay);
        assert_eq!(view.pos, 9);
        key(&mut view, KeyCode::Esc);
        assert_eq!(key(&mut view, KeyCode::Enter), Outcome::Close);
    }

    #[test]
    fn question_mark_searches_back_and_star_and_hash_search_the_item() {
        // 12 is a whole item at 0, 7 and 12; 120 holds 12 but is not it.
        let mut view = ValueView::open("ids".to_string(), Some("12|120|12|3|12"));
        draw(&mut view);
        typed(&mut view, "$?12");
        assert_eq!(view.pos, 12);
        assert!(bottom(&draw(&mut view)).contains("?12_"));
        key(&mut view, KeyCode::Enter);
        assert_eq!(view.pos, 12);
        // n goes on back, N forward.
        key(&mut view, KeyCode::Char('n'));
        assert_eq!(view.pos, 7);
        key(&mut view, KeyCode::Char('n'));
        assert_eq!(view.pos, 3);
        key(&mut view, KeyCode::Char('N'));
        assert_eq!(view.pos, 7);
        // *: the item under the cursor, whole, forward.
        key(&mut view, KeyCode::Esc);
        typed(&mut view, "0");
        assert_eq!(key(&mut view, KeyCode::Char('*')), Outcome::Stay);
        assert_eq!(view.pos, 7);
        assert!(bottom(&draw(&mut view)).contains("/\\<12\\>  match 2 of 3"));
        key(&mut view, KeyCode::Char('n'));
        assert_eq!(view.pos, 12);
        assert_eq!(
            key(&mut view, KeyCode::Char('n')),
            Outcome::Say(" search hit BOTTOM, continuing at TOP ".to_string())
        );
        assert_eq!(view.pos, 0);
        // #: back, and n goes on back.
        assert_eq!(
            key(&mut view, KeyCode::Char('#')),
            Outcome::Say(" search hit TOP, continuing at BOTTOM ".to_string())
        );
        assert_eq!(view.pos, 12);
        key(&mut view, KeyCode::Char('n'));
        assert_eq!(view.pos, 7);
        assert!(bottom(&draw(&mut view)).contains("?\\<12\\>  match 2 of 3"));
        // On a separator, * takes the item after it.
        typed(&mut view, "0f|*");
        assert_eq!(view.pattern, "120");
        assert_eq!(view.pos, 3);
    }
}
