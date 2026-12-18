//! Tabs: several tables in one viewer, each with its own filters, sorts and cursor.
//!
//! A viewer starts with one tab and looks exactly as it did without tabs. More arrive
//! through `cuadro ctl open`, which an editor uses to send each new query result to
//! the viewer it already has. The rule for where a new table goes:
//!
//! - A tab is either pinned or not. The newest tab that is not pinned is the *live* one,
//!   and a new table replaces it. A pinned tab is never replaced and never closed by `q`.
//! - When every tab is pinned, or the user is typing in the live tab, the new table
//!   opens as a new tab on the right.
//! - A rows tab (`L` on a map or a list, [`crate::maps::rows`]) opens right after the
//!   tab it was made from and takes the screen. It is a table made by hand from another,
//!   so a new result never replaces it, though it is not pinned: `q` closes it. At
//!   [`MAX_TABS`] it is refused, as a new result is.
//!
//! Each [`Tab`] owns a whole [`App`], so nothing in `app.rs` knows about tabs. The strip
//! is one row above the table, drawn only when there is something to tell apart: two or
//! more tabs, or a pin.

use crate::app::{App, Mode};
use crate::theme::Theme;
use crossterm::event;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

/// More than this and the labels in the strip are too short to read.
pub const MAX_TABS: usize = 9;

/// The shortest a label is cut to when the strip does not fit.
const MIN_LABEL: usize = 6;

/// The longest name a tab can be given.
pub const MAX_TITLE: usize = 40;

pub struct Tab {
    pub app: App,
    /// The label in the strip: what the opener called it, else the file's name.
    pub title: String,
    /// When the table was made, as the opener said it ("14:55:02"). Shown once the tab
    /// is pinned, to tell two runs of the same query apart.
    pub at: Option<String>,
    pub pinned: bool,
    /// Made with `L` from another tab: never the live tab a new result replaces.
    pub rows: bool,
}

impl Tab {
    fn label(&self) -> String {
        match (&self.at, self.pinned) {
            (Some(at), true) => format!("● {} · {}", self.title, at),
            (None, true) => format!("● {}", self.title),
            _ => self.title.clone(),
        }
    }

    /// The characters at the end of a rows tab's label that say its column (` ▸ tags`):
    /// a narrow strip cuts the source's name before them. Nothing for another tab.
    fn tail(&self) -> usize {
        let label = self.label();
        match (self.rows, label.rfind(" ▸ ")) {
            (true, Some(at)) => label[at..].chars().count(),
            _ => 0,
        }
    }
}

pub struct Tabs {
    /// Never empty: closing the last tab quits.
    tabs: Vec<Tab>,
    active: usize,
    /// Where the last frame drew each label: first column, one past the last, tab index.
    strip: Vec<(u16, u16, usize)>,
    strip_row: Option<u16>,
    /// The name being typed for the active tab, while `R` has its prompt open.
    rename: Option<String>,
    /// The tab the active one is being compared with, while `D` has its prompt open.
    compare: Option<usize>,
    pub should_quit: bool,
    /// The themes for the light and the dark screen, when cuadro follows the system.
    pub follow: Option<crate::theme::Follow>,
    /// When `q` was pressed over the plain table: a second `q` within
    /// [`crate::config::QUIT_AGAIN`] closes the tab, any other key forgets it.
    quit_asked: Option<std::time::Instant>,
}

/// What `q` says on a pinned tab, which it never closes.
const PINNED_NOTICE: &str = " This tab is pinned: P unpins it, Q closes every tab ";

/// The name of a file without its folders, for a tab that was given no title.
pub fn title_of(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string()
}

impl Tabs {
    pub fn new(app: App, title: String, at: Option<String>) -> Self {
        Tabs {
            tabs: vec![Tab {
                app,
                title,
                at,
                pinned: false,
                rows: false,
            }],
            active: 0,
            strip: Vec::new(),
            strip_row: None,
            rename: None,
            compare: None,
            should_quit: false,
            follow: None,
            quit_asked: None,
        }
    }

    /// Follow the system's light or dark setting with these themes.
    pub fn follow_appearance(&mut self, follow: crate::theme::Follow) {
        let (theme, now) = (follow.theme(), follow.now);
        for tab in &mut self.tabs {
            tab.app.theme = theme;
            tab.app.appearance = Some(now);
        }
        self.follow = Some(follow);
    }

    /// Look at the system's light or dark setting now and then, and switch every tab
    /// to the theme for it when it changed. Returns whether it did.
    pub fn check_appearance(&mut self) -> bool {
        let Some(follow) = self.follow.as_mut() else {
            return false;
        };
        let Some(theme) = follow.check(
            crate::config::APPEARANCE_CHECK,
            crate::theme::system_appearance,
        ) else {
            return false;
        };
        let now = follow.now;
        for tab in &mut self.tabs {
            tab.app.theme = theme;
            tab.app.appearance = Some(now);
        }
        true
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// The table that has the screen.
    pub fn app(&mut self) -> &mut App {
        &mut self.tabs[self.active].app
    }

    pub fn theme(&self) -> &'static Theme {
        self.tabs[self.active].app.theme
    }

    /// One tab that is not pinned shows nothing new, so the strip stays away and the
    /// viewer looks as it does without tabs.
    pub fn strip_visible(&self) -> bool {
        self.tabs.len() > 1
            || self.tabs.iter().any(|t| t.pinned)
            || self.rename.is_some()
            || self.compare.is_some()
    }

    /// The user is typing: in a prompt of the active table, a new name for its tab, or
    /// the compare prompt.
    pub fn is_typing(&self) -> bool {
        self.rename.is_some() || self.compare.is_some() || self.tabs[self.active].app.is_typing()
    }

    /// Give a tab another name. An empty name, or a tab that is not there, changes nothing.
    pub fn rename(&mut self, index: usize, title: &str) -> bool {
        let title: String = title.trim().chars().take(MAX_TITLE).collect();
        match self.tabs.get_mut(index) {
            Some(tab) if !title.is_empty() => {
                tab.app.title = Some(title.clone());
                tab.title = title;
                true
            }
            _ => false,
        }
    }

    /// Put a new table in the viewer and return the index of its tab. It replaces the
    /// live tab, or becomes a new tab when there is none or the user is typing in it.
    /// It takes the screen unless the user is typing somewhere.
    pub fn open(
        &mut self,
        mut app: App,
        title: String,
        at: Option<String>,
    ) -> Result<usize, String> {
        app.theme = self.theme();
        app.appearance = self.tabs[self.active].app.appearance;
        let typing = self.is_typing();
        let live = self.tabs.iter().rposition(|t| !t.pinned && !t.rows);
        let tab = Tab {
            app,
            title,
            at,
            pinned: false,
            rows: false,
        };
        let index = match live {
            Some(i) if !(typing && i == self.active) => {
                self.tabs[i] = tab;
                i
            }
            _ => {
                if self.tabs.len() >= MAX_TABS {
                    return Err(format!(
                        "{MAX_TABS} tabs are open: close one first (q closes a tab, P unpins it)"
                    ));
                }
                self.tabs.push(tab);
                self.tabs.len() - 1
            }
        };
        if typing {
            self.tabs[self.active].app.status =
                Some(format!(" ✓ a new table opened in tab {} ", index + 1));
        } else {
            self.active = index;
        }
        Ok(index)
    }

    /// A rows tab made with `L` in the active tab: put right after it, named
    /// `<tab> ▸ <column>`, and shown. Refused at [`MAX_TABS`], with the reason in the
    /// active tab's status line.
    pub fn open_rows(&mut self, new: crate::maps::rows::NewTab) {
        if self.tabs.len() >= MAX_TABS {
            self.app().status = Some(format!(
                " ✗ {MAX_TABS} tabs are open: close one first (q closes a tab, P unpins it) "
            ));
            return;
        }
        let crate::maps::rows::NewTab { mut app, column } = new;
        let source = &self.tabs[self.active];
        let title = format!("{} ▸ {column}", source.title);
        app.theme = source.app.theme;
        app.appearance = source.app.appearance;
        app.title = Some(title.clone());
        let at = self.active + 1;
        self.tabs.insert(
            at,
            Tab {
                app,
                title,
                at: None,
                pinned: false,
                rows: true,
            },
        );
        self.active = at;
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        self.active = index;
        true
    }

    /// Go `by` tabs to the right (negative: left), around the ends.
    pub fn step(&mut self, by: isize) {
        let n = self.tabs.len() as isize;
        self.active = (self.active as isize + by).rem_euclid(n) as usize;
    }

    /// Pin or unpin a tab; `None` flips it. Returns the new state.
    pub fn set_pinned(&mut self, index: usize, pinned: Option<bool>) -> Option<bool> {
        let tab = self.tabs.get_mut(index)?;
        tab.pinned = pinned.unwrap_or(!tab.pinned);
        Some(tab.pinned)
    }

    /// Close a tab, pinned or not, and show its left neighbour. The last one quits.
    pub fn close(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        if self.tabs.len() == 1 {
            self.should_quit = true;
            return true;
        }
        self.tabs.remove(index);
        if index < self.active || (index == self.active && index > 0) {
            self.active -= 1;
        }
        true
    }

    /// Whether the rename prompt is open: it takes every key.
    pub fn renaming(&self) -> bool {
        self.rename.is_some()
    }

    /// Whether the compare prompt is open: it takes every key.
    pub fn comparing(&self) -> bool {
        self.compare.is_some()
    }

    /// The tab before `from` (`step` -1) or after it (1), skipping the active one.
    fn other_tab(&self, from: usize, step: isize) -> usize {
        let n = self.tabs.len() as isize;
        let mut i = from as isize;
        loop {
            i = (i + step).rem_euclid(n);
            if i as usize != self.active {
                return i as usize;
            }
        }
    }

    /// `D`: compare the cursor's column with the column of the same name in another tab.
    fn open_compare(&mut self) {
        if self.tabs.len() < 2 {
            self.app().status = Some(
                " ✗ Comparing needs a second tab: send another table, or pin this one ".into(),
            );
            return;
        }
        self.app().status = None;
        self.compare = Some(self.other_tab(self.active, -1));
    }

    /// A key while the compare prompt is open.
    fn compare_key(&mut self, key: &event::KeyEvent) {
        let Some(other) = self.compare else {
            return;
        };
        match key.code {
            event::KeyCode::Esc | event::KeyCode::Char('q') => self.compare = None,
            event::KeyCode::Char(']') => self.compare = Some(self.other_tab(other, 1)),
            event::KeyCode::Char('[') => self.compare = Some(self.other_tab(other, -1)),
            event::KeyCode::Char(c @ ('o' | 'b')) => {
                self.compare = None;
                self.compare_with(other, c == 'o');
            }
            _ => {}
        }
    }

    /// Keep the rows of the active tab whose value in the cursor's column is in the
    /// same column of tab `other` (as that tab shows it, its filters applied), or with
    /// `only_here` the rows whose value is not.
    pub fn compare_with(&mut self, other: usize, only_here: bool) {
        let active = self.active;
        let Some(name) = self.tabs[active]
            .app
            .state
            .selected_column()
            .and_then(|c| self.tabs[active].app.headers.get(c).cloned())
        else {
            return;
        };
        let title = self.tabs[other].title.clone();
        let values: Option<Vec<Option<String>>> = (|| {
            let column = self.tabs[other].app.view.column(&name).ok()?;
            let text = column
                .as_materialized_series()
                .cast(&polars::prelude::DataType::String)
                .ok()?;
            let mut seen = std::collections::HashSet::new();
            Some(
                text.str()
                    .ok()?
                    .into_iter()
                    .filter(|v| seen.insert(v.map(str::to_string)))
                    .map(|v| v.map(str::to_string))
                    .collect(),
            )
        })();
        let app = &mut self.tabs[active].app;
        let Some(values) = values else {
            app.status = Some(format!(" ✗ {title} has no column {name} "));
            return;
        };
        let list: Vec<Option<&str>> = values.iter().map(|v| v.as_deref()).collect();
        let query = crate::app::value_list_query(&list, only_here);
        match app.add_filter(&name, &query) {
            Ok(()) => {
                let rows = match app.view.height() {
                    1 => "1 row".to_string(),
                    n => format!("{} rows", crate::app::group_digits(&n.to_string())),
                };
                app.status = Some(if only_here {
                    format!(" ✓ {rows} whose {name} is not in {title} ")
                } else {
                    format!(" ✓ {rows} whose {name} is in {title} too ")
                });
            }
            Err(e) => app.status = Some(format!(" ✗ {e} ")),
        }
    }

    /// The keys that belong to the tabs. They act only over the plain table, so every
    /// prompt, popup and picker keeps its own keys. Returns whether the key was one.
    pub fn handle_key(&mut self, key: &event::KeyEvent) -> bool {
        // A `q` waits for the next key only: any other one forgets it and its notice.
        let asked = self.quit_asked.take();
        if asked.is_some() {
            self.app().status = None;
        }
        let again = asked.is_some_and(|at| at.elapsed() < crate::config::QUIT_AGAIN);
        if self.rename.is_some() {
            self.rename_key(key);
            return true;
        }
        if self.compare.is_some() {
            self.compare_key(key);
            return true;
        }
        let app = &self.tabs[self.active].app;
        if app.mode != Mode::Normal || app.show_help {
            return false;
        }
        match key.code {
            event::KeyCode::Char('R') => {
                self.app().status = None;
                self.rename = Some(self.tabs[self.active].title.clone());
            }
            event::KeyCode::Char(']') => self.step(1),
            event::KeyCode::Char('[') => self.step(-1),
            event::KeyCode::Char('P') => {
                let pinned = self.set_pinned(self.active, None).unwrap_or(false);
                self.app().status = Some(if pinned {
                    " ✓ pinned: new tables leave this tab alone ".to_string()
                } else {
                    " ✓ unpinned ".to_string()
                });
            }
            event::KeyCode::Char('Q') => self.should_quit = true,
            // With a grouping on, q ends it (the table's own key); else it asks first.
            event::KeyCode::Char('q') if !app.groupby.active => self.ask_to_close(again),
            event::KeyCode::Char('D') => self.open_compare(),
            _ => return false,
        }
        true
    }

    /// `q` over the plain table: the first one only says what a second one does, the
    /// second (within [`crate::config::QUIT_AGAIN`]) closes the tab, or quits on the
    /// last one. A pinned tab is never closed.
    fn ask_to_close(&mut self, again: bool) {
        if self.tabs[self.active].pinned {
            self.app().status = Some(PINNED_NOTICE.to_string());
        } else if again {
            self.close(self.active);
        } else {
            self.quit_asked = Some(std::time::Instant::now());
            let notice = if self.tabs.len() == 1 {
                " q again quits "
            } else {
                " q again closes this tab "
            };
            self.app().status = Some(notice.to_string());
        }
    }

    /// The notice of a first `q` goes away when a second one would no longer close.
    /// Returns whether the screen changed.
    pub fn quit_tick(&mut self) -> bool {
        match self.quit_asked {
            Some(at) if at.elapsed() >= crate::config::QUIT_AGAIN => {
                self.quit_asked = None;
                self.app().status = None;
                true
            }
            _ => false,
        }
    }

    /// A key while the rename prompt is open: the prompt takes every key, as the
    /// table's own prompts do. It opens holding the present name, ready to be edited.
    fn rename_key(&mut self, key: &event::KeyEvent) {
        let Some(name) = self.rename.as_mut() else {
            return;
        };
        let control = key.modifiers.contains(event::KeyModifiers::CONTROL);
        match key.code {
            event::KeyCode::Esc => self.rename = None,
            event::KeyCode::Enter => {
                let name = self.rename.take().unwrap_or_default();
                if self.rename(self.active, &name) {
                    self.app().status = Some(" ✓ tab renamed ".to_string());
                }
            }
            event::KeyCode::Backspace => {
                name.pop();
            }
            event::KeyCode::Char('u') if control => name.clear(),
            event::KeyCode::Char(c) if !control && name.chars().count() < MAX_TITLE => name.push(c),
            _ => {}
        }
    }

    /// Run after every key the table itself handled: `q` there asks to quit, which with
    /// tabs means closing this one, and a theme picked in one tab is the theme of all.
    pub fn after_key(&mut self) {
        let theme = self.theme();
        for tab in &mut self.tabs {
            tab.app.theme = theme;
        }
        if let Some(new) = self.tabs[self.active].app.new_tab.take() {
            self.open_rows(*new);
        }
        if let Some(follow) = self.follow.as_mut() {
            follow.keep(theme);
        }
        if !self.tabs[self.active].app.should_quit {
            return;
        }
        self.tabs[self.active].app.should_quit = false;
        if self.tabs[self.active].pinned {
            self.tabs[self.active].app.status = Some(PINNED_NOTICE.to_string());
        } else {
            self.close(self.active);
        }
    }

    /// A left click on a label in the strip shows that tab. Returns whether the event
    /// was on the strip, so the table below does not also get it.
    pub fn handle_mouse(&mut self, mouse: &event::MouseEvent) -> bool {
        if self.strip_row != Some(mouse.row) {
            return false;
        }
        if self.rename.is_some() {
            return true; // the row is a prompt now, not a row of tabs
        }
        if mouse.kind == event::MouseEventKind::Down(event::MouseButton::Left) {
            if let Some(index) = self.hit(mouse.column, mouse.row) {
                self.active = index;
            }
        }
        true
    }

    /// The tab whose label is at this position on the last frame.
    pub fn hit(&self, x: u16, y: u16) -> Option<usize> {
        if self.strip_row != Some(y) {
            return None;
        }
        self.strip
            .iter()
            .find(|(from, to, _)| (*from..*to).contains(&x))
            .map(|(_, _, index)| *index)
    }

    /// Draw the strip, when there is one, and the active table in the rest of `area`.
    pub fn render(&mut self, frame: &mut Frame, area: Rect) {
        let table_area = if self.strip_visible() && area.height > 1 {
            let [strip, rest] =
                Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
            self.render_strip(frame, strip);
            rest
        } else {
            self.strip.clear();
            self.strip_row = None;
            area
        };
        crate::ui::ui(frame, &mut self.tabs[self.active].app, table_area);
    }

    fn render_strip(&mut self, frame: &mut Frame, area: Rect) {
        let theme = self.theme();
        if let Some(name) = &self.rename {
            self.strip.clear();
            self.strip_row = Some(area.y);
            let prompt = Line::from(vec![
                Span::styled(
                    " Tab name: ",
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{name}_"), Style::default().fg(theme.fg)),
                Span::styled(
                    "   Enter keeps it, Esc cancels",
                    Style::default().fg(theme.fg_dim),
                ),
            ]);
            frame.render_widget(
                Paragraph::new(prompt).style(Style::default().bg(theme.bg_alt)),
                area,
            );
            return;
        }
        if let Some(other) = self.compare {
            self.strip.clear();
            self.strip_row = Some(area.y);
            let name = {
                let app = &self.tabs[self.active].app;
                app.state
                    .selected_column()
                    .and_then(|c| app.headers.get(c))
                    .cloned()
                    .unwrap_or_default()
            };
            let key = |k: &'static str| {
                Span::styled(
                    format!(" {k} "),
                    Style::default()
                        .bg(theme.accent)
                        .fg(theme.bg)
                        .add_modifier(Modifier::BOLD),
                )
            };
            let text = |t: &'static str| Span::styled(t, Style::default().fg(theme.fg));
            let prompt = Line::from(vec![
                Span::styled(
                    format!(" Compare {name} with "),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    self.tabs[other].title.clone(),
                    Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                ),
                text("   "),
                key("o"),
                text(" only here  "),
                key("b"),
                text(" in both  "),
                key("[ ]"),
                text(" other tab  "),
                key("Esc"),
            ]);
            frame.render_widget(
                Paragraph::new(prompt).style(Style::default().bg(theme.bg_alt)),
                area,
            );
            return;
        }
        let labels = fit_labels_keeping(
            self.tabs.iter().map(|t| (t.label(), t.tail())).collect(),
            area.width as usize,
        );
        let mut spans = Vec::new();
        let mut x = area.x;
        self.strip.clear();
        self.strip_row = Some(area.y);
        for (index, label) in labels.into_iter().enumerate() {
            let text = format!(" {label} ");
            let width = text.chars().count() as u16;
            let style = if index == self.active {
                Style::default()
                    .fg(theme.bg)
                    .bg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg_dim).bg(theme.bg_sel)
            };
            self.strip.push((x, x.saturating_add(width), index));
            spans.push(Span::styled(text, style));
            spans.push(Span::raw(" "));
            x = x.saturating_add(width + 1);
        }
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(Style::default().bg(theme.bg_alt)),
            area,
        );
    }
}

/// Cut labels so that all of them fit in `width` columns (each takes two spaces of
/// padding and one of gap). The longest ones give way first, and a cut label ends in `…`.
#[cfg(test)]
fn fit_labels(labels: Vec<String>, width: usize) -> Vec<String> {
    fit_labels_keeping(labels.into_iter().map(|l| (l, 0)).collect(), width)
}

/// [`fit_labels`] for labels that keep their last characters (a rows tab's ` ▸ tags`):
/// such a label is cut in its first part (`shop_ro… ▸ tags`), and when even its last
/// part does not fit, it keeps the end of it (`…ty_by_store`). Two labels that would
/// read the same though they differ are given the room to tell them apart.
fn fit_labels_keeping(labels: Vec<(String, usize)>, width: usize) -> Vec<String> {
    let room = width.saturating_sub(labels.len() * 3);
    let length = |l: &(String, usize)| l.0.chars().count();
    // A label's room under the limit for all and the one for the parts kept: a part
    // kept gives way only once every other part is as short as it goes.
    let fitted = |l: &(String, usize), all: usize, kept: usize| -> usize {
        match l.1 {
            0 => length(l).min(all),
            keep => length(l).min(all.max((keep + 2).min(kept))),
        }
    };
    let total =
        |all: usize, kept: usize| -> usize { labels.iter().map(|l| fitted(l, all, kept)).sum() };
    let longest = labels.iter().map(length).max().unwrap_or(0);
    let (mut all, mut kept) = (longest, longest);
    while all > MIN_LABEL && total(all, kept) > room {
        all -= 1;
    }
    while kept > MIN_LABEL && total(all, kept) > room {
        kept -= 1;
    }
    let mut limits: Vec<usize> = labels.iter().map(|l| fitted(l, all, kept)).collect();
    loop {
        let cut: Vec<String> = labels
            .iter()
            .zip(&limits)
            .map(|((label, keep), &limit)| cut_label(label, *keep, limit))
            .collect();
        // Labels that read the same though they differ: each gets one more character.
        let mut grown = false;
        for i in 0..labels.len() {
            let twin =
                (0..labels.len()).any(|j| j != i && cut[j] == cut[i] && labels[j].0 != labels[i].0);
            if twin && limits[i] < length(&labels[i]) {
                limits[i] += 1;
                grown = true;
            }
        }
        if !grown {
            return cut;
        }
    }
}

/// `label` in `limit` characters, keeping its last `keep` whole while the first part
/// has a character to show, else the end of them.
fn cut_label(label: &str, keep: usize, limit: usize) -> String {
    let chars: Vec<char> = label.chars().collect();
    if chars.len() <= limit {
        return label.to_string();
    }
    let tail = |n: usize| -> String { chars[chars.len() - n..].iter().collect() };
    if keep > 0 && limit > keep + 1 {
        let head: String = chars[..limit - keep - 1].iter().collect();
        return format!("{head}…{}", tail(keep));
    }
    if keep > 0 {
        // The column's own end: ` ▸ ` is the first to go.
        let column = keep.saturating_sub(3).max(1);
        return format!("…{}", tail(column.min(limit.saturating_sub(1)).max(1)));
    }
    let head: String = chars[..limit.saturating_sub(1)].iter().collect();
    head + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    use polars::prelude::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn app(name: &str) -> App {
        let df = df! { "dept" => ["eng", "eng", "hr"], "sal" => [100i64, 120, 150] }.unwrap();
        App::new(df, name.to_string(), crate::theme::default_theme())
    }

    fn tabs() -> Tabs {
        Tabs::new(app("/tmp/first.csv"), "first".to_string(), None)
    }

    #[test]
    fn capital_d_keeps_the_rows_only_here_or_in_both_by_the_column_of_another_tab() {
        let mut tabs = tabs();
        // Alone, there is nothing to compare with.
        tabs.handle_key(&key('D'));
        assert!(!tabs.comparing());
        assert!(tabs.app().status.as_deref().unwrap().contains("second tab"));
        tabs.set_pinned(0, Some(true));
        let df = df! { "dept" => ["eng", "ops"], "sal" => [1i64, 2] }.unwrap();
        let second = App::new(
            df,
            "/tmp/second.csv".to_string(),
            crate::theme::default_theme(),
        );
        tabs.open(second, "second".to_string(), None).unwrap();
        assert_eq!(tabs.active, 1);
        // In the second tab, on dept: ops is only here, eng is in both.
        tabs.handle_key(&key('D'));
        assert!(tabs.comparing());
        assert!(tabs.is_typing());
        // q closes the prompt as Esc does, and closes nothing else.
        assert!(tabs.handle_key(&key('q')));
        assert!(!tabs.comparing() && !tabs.should_quit && tabs.len() == 2);
        tabs.handle_key(&key('D'));
        tabs.handle_key(&key('o'));
        assert!(!tabs.comparing());
        let app = tabs.app();
        assert_eq!(app.view.height(), 1);
        assert_eq!(app.cell_value(0, 0), Some(Some("ops".to_string())));
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("1 row whose dept is not in first"));
        app.filter.filters.clear();
        app.update_filter();
        tabs.handle_key(&key('D'));
        tabs.handle_key(&key('b'));
        assert_eq!(tabs.app().view.height(), 1);
        assert_eq!(tabs.app().cell_value(0, 0), Some(Some("eng".to_string())));
        // A column the other tab does not have is said so, and Esc closes the prompt.
        tabs.app().filter.filters.clear();
        tabs.app().update_filter();
        tabs.app().state.select_column(Some(1));
        tabs.app().headers[1] = "pay".to_string();
        tabs.handle_key(&key('D'));
        tabs.handle_key(&key('o'));
        assert!(tabs
            .app()
            .status
            .as_deref()
            .unwrap()
            .contains("first has no column pay"));
        tabs.handle_key(&key('D'));
        tabs.handle_key(&event::KeyEvent::new(
            event::KeyCode::Esc,
            event::KeyModifiers::NONE,
        ));
        assert!(!tabs.comparing());
    }

    fn key(c: char) -> event::KeyEvent {
        event::KeyEvent::new(event::KeyCode::Char(c), event::KeyModifiers::NONE)
    }

    fn titles(tabs: &Tabs) -> Vec<&str> {
        tabs.tabs().iter().map(|t| t.title.as_str()).collect()
    }

    fn draw(tabs: &mut Tabs, width: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, 12)).unwrap();
        terminal
            .draw(|frame| tabs.render(frame, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..width)
            .map(|x| buffer[(x, 0)].symbol().to_string())
            .collect()
    }

    #[test]
    fn a_new_table_replaces_the_live_tab() {
        let mut tabs = tabs();
        assert_eq!(
            tabs.open(app("/tmp/second.csv"), "second".into(), None),
            Ok(0)
        );
        assert_eq!(titles(&tabs), ["second"]);
        assert!(!tabs.strip_visible());
    }

    #[test]
    fn a_pinned_tab_is_not_replaced() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        assert_eq!(
            tabs.open(app("/tmp/second.csv"), "second".into(), None),
            Ok(1)
        );
        assert_eq!(
            tabs.open(app("/tmp/third.csv"), "third".into(), None),
            Ok(1)
        );
        assert_eq!(titles(&tabs), ["first", "third"]);
        assert_eq!(tabs.active(), 1);
    }

    #[test]
    fn a_rerun_of_a_pinned_table_sits_beside_it() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(
            app("/tmp/first.csv"),
            "first".into(),
            Some("10:00:05".into()),
        )
        .unwrap();
        assert_eq!(titles(&tabs), ["first", "first"]);
        assert!(tabs.tabs()[0].pinned && !tabs.tabs()[1].pinned);
    }

    #[test]
    fn the_newest_unpinned_tab_is_the_live_one() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        tabs.set_pinned(1, Some(true));
        tabs.open(app("/tmp/c.csv"), "c".into(), None).unwrap();
        tabs.set_pinned(0, Some(false)); // two unpinned now: first and c
        assert_eq!(tabs.open(app("/tmp/d.csv"), "d".into(), None), Ok(2));
        assert_eq!(titles(&tabs), ["first", "b", "d"]);
    }

    #[test]
    fn typing_in_the_live_tab_sends_the_table_to_a_new_tab_without_focus() {
        let mut tabs = tabs();
        tabs.app().mode = Mode::Filter;
        assert_eq!(
            tabs.open(app("/tmp/second.csv"), "second".into(), None),
            Ok(1)
        );
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.app().mode, Mode::Filter);
        assert!(tabs.app().status.as_deref().unwrap().contains("tab 2"));
    }

    #[test]
    fn typing_in_a_pinned_tab_keeps_the_focus_and_still_replaces_the_live_tab() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        tabs.select(0);
        tabs.app().mode = Mode::Search;
        assert_eq!(tabs.open(app("/tmp/c.csv"), "c".into(), None), Ok(1));
        assert_eq!(titles(&tabs), ["first", "c"]);
        assert_eq!(tabs.active(), 0);
    }

    #[test]
    fn open_is_refused_when_every_tab_is_pinned_and_the_strip_is_full() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        for i in 1..MAX_TABS {
            tabs.open(app("/tmp/x.csv"), format!("t{i}"), None).unwrap();
            tabs.set_pinned(i, Some(true));
        }
        assert_eq!(tabs.len(), MAX_TABS);
        let refused = tabs.open(app("/tmp/y.csv"), "y".into(), None);
        assert!(refused.unwrap_err().contains("close one first"));
        assert_eq!(tabs.len(), MAX_TABS);
    }

    #[test]
    fn a_new_table_takes_the_theme_of_the_viewer() {
        let mut tabs = tabs();
        let latte = crate::theme::list_themes()
            .iter()
            .find(|t| t.name == "latte")
            .unwrap();
        tabs.app().theme = latte;
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        assert_eq!(tabs.app().theme.name, "latte");
    }

    #[test]
    fn brackets_walk_the_tabs_and_wrap() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        assert_eq!(tabs.active(), 1);
        assert!(tabs.handle_key(&key(']')));
        assert_eq!(tabs.active(), 0);
        assert!(tabs.handle_key(&key('[')));
        assert_eq!(tabs.active(), 1);
    }

    #[test]
    fn tab_keys_are_left_to_prompts_popups_and_help() {
        let mut tabs = tabs();
        tabs.app().mode = Mode::Filter;
        assert!(!tabs.handle_key(&key(']')));
        assert!(!tabs.handle_key(&key('P')));
        assert!(!tabs.handle_key(&key('Q')));
        tabs.app().mode = Mode::UniqueValues;
        assert!(!tabs.handle_key(&key('[')));
        tabs.app().mode = Mode::Normal;
        tabs.app().show_help = true;
        assert!(!tabs.handle_key(&key('P')));
        assert!(!tabs.tabs()[0].pinned && !tabs.should_quit);
    }

    #[test]
    fn capital_p_pins_and_unpins_and_shows_the_strip() {
        let mut tabs = tabs();
        assert!(!tabs.strip_visible());
        assert!(tabs.handle_key(&key('P')));
        assert!(tabs.tabs()[0].pinned && tabs.strip_visible());
        assert!(tabs.handle_key(&key('P')));
        assert!(!tabs.tabs()[0].pinned && !tabs.strip_visible());
    }

    #[test]
    fn q_closes_an_unpinned_tab_and_quits_on_the_last() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        tabs.set_pinned(0, Some(false));
        tabs.app().should_quit = true; // what `q` does to the table
        tabs.after_key();
        assert_eq!(titles(&tabs), ["first"]);
        assert!(!tabs.should_quit && !tabs.app().should_quit);
        tabs.app().should_quit = true;
        tabs.after_key();
        assert!(tabs.should_quit);
    }

    /// What the event loop does with a key: the tabs first, then the table.
    fn press_through(tabs: &mut Tabs, c: char) {
        if !tabs.handle_key(&key(c)) {
            crate::events::dispatch_viewer_key(tabs.app(), &key(c));
            tabs.after_key();
        }
        tabs.app().checkpoint();
    }

    #[test]
    fn the_first_q_only_says_that_a_second_one_quits() {
        let mut tabs = tabs();
        press_through(&mut tabs, 'q');
        assert!(!tabs.should_quit);
        assert_eq!(tabs.app().status.as_deref(), Some(" q again quits "));
        press_through(&mut tabs, 'q');
        assert!(tabs.should_quit);
    }

    #[test]
    fn with_several_tabs_q_twice_closes_this_one() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        press_through(&mut tabs, 'q');
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" q again closes this tab ")
        );
        assert_eq!(tabs.len(), 2);
        press_through(&mut tabs, 'q');
        assert_eq!(titles(&tabs), ["first"]);
        assert!(!tabs.should_quit);
    }

    #[test]
    fn another_key_between_the_two_q_forgets_the_first() {
        let mut tabs = tabs();
        press_through(&mut tabs, 'q');
        press_through(&mut tabs, 'j');
        assert_eq!(tabs.app().status, None);
        press_through(&mut tabs, 'q');
        assert!(!tabs.should_quit);
        assert_eq!(tabs.app().status.as_deref(), Some(" q again quits "));
        // A tab key forgets it too.
        press_through(&mut tabs, 'P');
        press_through(&mut tabs, 'P');
        press_through(&mut tabs, 'q');
        assert!(!tabs.should_quit);
    }

    #[test]
    fn a_second_q_too_late_asks_again_and_the_notice_goes_away_by_itself() {
        let mut tabs = tabs();
        press_through(&mut tabs, 'q');
        assert!(!tabs.quit_tick());
        let late = std::time::Instant::now() - crate::config::QUIT_AGAIN;
        tabs.quit_asked = Some(late);
        assert!(tabs.quit_tick());
        assert_eq!(tabs.app().status, None);
        tabs.quit_asked = Some(late);
        press_through(&mut tabs, 'q');
        assert!(!tabs.should_quit);
        assert_eq!(tabs.app().status.as_deref(), Some(" q again quits "));
    }

    #[test]
    fn q_on_a_grouped_table_ungroups_and_capital_u_groups_again() {
        let mut tabs = tabs();
        tabs.app().state.select_column(Some(0));
        tabs.app().toggle_groupby_key();
        tabs.app().state.select_column(Some(1));
        tabs.app().cycle_groupby_agg();
        tabs.app().apply_groupby();
        tabs.app().checkpoint();
        assert!(tabs.app().groupby.active);
        assert_eq!(tabs.app().view.height(), 2);
        press_through(&mut tabs, 'q');
        assert!(!tabs.app().groupby.active);
        assert_eq!(tabs.app().view.height(), 3);
        assert!(!tabs.should_quit && tabs.app().status.is_none());
        press_through(&mut tabs, 'U');
        assert!(tabs.app().groupby.active);
        assert_eq!(tabs.app().view.height(), 2);
    }

    #[test]
    fn q_never_closes_a_pinned_tab_and_says_so_at_once() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        press_through(&mut tabs, 'q');
        press_through(&mut tabs, 'q');
        assert!(!tabs.should_quit);
        assert_eq!(tabs.app().status.as_deref(), Some(PINNED_NOTICE));
    }

    #[test]
    fn q_never_closes_a_pinned_tab() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.app().should_quit = true;
        tabs.after_key();
        assert!(!tabs.should_quit && !tabs.app().should_quit);
        assert_eq!(tabs.len(), 1);
        assert!(tabs.app().status.as_deref().unwrap().contains("pinned"));
        assert!(tabs.handle_key(&key('Q')));
        assert!(tabs.should_quit);
    }

    #[test]
    fn closing_a_tab_shows_its_left_neighbour() {
        let mut tabs = tabs();
        for name in ["b", "c"] {
            let last = tabs.len() - 1;
            tabs.set_pinned(last, Some(true));
            tabs.open(app("/tmp/x.csv"), name.into(), None).unwrap();
        }
        tabs.select(1);
        assert!(tabs.close(1));
        assert_eq!((titles(&tabs), tabs.active()), (vec!["first", "c"], 0));
        tabs.select(1);
        assert!(tabs.close(0));
        assert_eq!((titles(&tabs), tabs.active()), (vec!["c"], 0));
        assert!(!tabs.close(5));
    }

    #[test]
    fn a_theme_picked_in_one_tab_reaches_the_others() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        let nord = crate::theme::list_themes()
            .iter()
            .find(|t| t.name == "nord")
            .unwrap();
        tabs.app().theme = nord;
        tabs.after_key();
        assert!(tabs.tabs().iter().all(|t| t.app.theme.name == "nord"));
    }

    #[test]
    fn one_unpinned_tab_draws_no_strip() {
        let mut tabs = tabs();
        let top = draw(&mut tabs, 60);
        assert!(
            top.contains("first.csv"),
            "the table title is the top row: {top}"
        );
        assert_eq!(tabs.hit(2, 0), None);
    }

    #[test]
    fn the_strip_names_the_tabs_and_marks_pins_with_their_time() {
        let at = Some("10:00:05".to_string());
        let mut tabs = Tabs::new(app("/tmp/first.csv"), "first".to_string(), at);
        tabs.set_pinned(0, Some(true));
        tabs.open(
            app("/tmp/b.csv"),
            "orders__q2".into(),
            Some("10:01:00".into()),
        )
        .unwrap();
        let top = draw(&mut tabs, 60);
        assert!(
            top.starts_with(" ● first · 10:00:05   orders__q2 "),
            "{top:?}"
        );
    }

    #[test]
    fn a_click_on_a_label_shows_that_tab() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "second".into(), None).unwrap();
        draw(&mut tabs, 60);
        // " ● first " is 9 columns, then a gap, then " second ".
        assert_eq!(tabs.hit(3, 0), Some(0));
        assert_eq!(tabs.hit(9, 0), None);
        assert_eq!(tabs.hit(12, 0), Some(1));
        assert_eq!(tabs.hit(12, 1), None);
        let click = event::MouseEvent {
            kind: event::MouseEventKind::Down(event::MouseButton::Left),
            column: 3,
            row: 0,
            modifiers: event::KeyModifiers::NONE,
        };
        assert!(tabs.handle_mouse(&click));
        assert_eq!(tabs.active(), 0);
        let below = event::MouseEvent { row: 4, ..click };
        assert!(
            !tabs.handle_mouse(&below),
            "the table gets clicks below the strip"
        );
    }

    fn press(tabs: &mut Tabs, code: event::KeyCode) -> bool {
        tabs.handle_key(&event::KeyEvent::new(code, event::KeyModifiers::NONE))
    }

    #[test]
    fn capital_r_renames_the_tab_from_a_prompt_that_holds_the_old_name() {
        let mut tabs = tabs();
        assert!(tabs.handle_key(&key('R')));
        assert!(tabs.is_typing() && tabs.strip_visible());
        assert!(draw(&mut tabs, 60).starts_with(" Tab name: first_"));
        for _ in 0..5 {
            press(&mut tabs, event::KeyCode::Backspace);
        }
        for c in "large orders".chars() {
            assert!(
                tabs.handle_key(&key(c)),
                "the prompt takes every key, {c:?} too"
            );
        }
        // q, P, [ and ] were typed, not acted on.
        assert!(tabs.handle_key(&key('q')) && tabs.handle_key(&key('P')));
        press(&mut tabs, event::KeyCode::Backspace);
        press(&mut tabs, event::KeyCode::Backspace);
        assert!(!tabs.should_quit && !tabs.tabs()[0].pinned);
        press(&mut tabs, event::KeyCode::Enter);
        assert_eq!(titles(&tabs), ["large orders"]);
        assert!(!tabs.is_typing() && !tabs.strip_visible());
    }

    #[test]
    fn esc_and_an_empty_name_keep_the_old_name() {
        let mut tabs = tabs();
        tabs.handle_key(&key('R'));
        tabs.handle_key(&key('x'));
        press(&mut tabs, event::KeyCode::Esc);
        assert_eq!(titles(&tabs), ["first"]);
        tabs.handle_key(&key('R'));
        let clear = event::KeyEvent::new(event::KeyCode::Char('u'), event::KeyModifiers::CONTROL);
        tabs.handle_key(&clear);
        press(&mut tabs, event::KeyCode::Enter);
        assert_eq!(titles(&tabs), ["first"]);
        assert!(!tabs.is_typing());
    }

    #[test]
    fn a_name_is_trimmed_and_capped_and_a_missing_tab_is_refused() {
        let mut tabs = tabs();
        assert!(tabs.rename(0, "  orders by day  "));
        assert_eq!(titles(&tabs), ["orders by day"]);
        assert!(tabs.rename(0, &"x".repeat(MAX_TITLE + 20)));
        assert_eq!(tabs.tabs()[0].title.chars().count(), MAX_TITLE);
        assert!(!tabs.rename(0, "   ") && !tabs.rename(4, "name"));
    }

    #[test]
    fn a_table_that_arrives_during_a_rename_does_not_take_the_tab_or_the_screen() {
        let mut tabs = tabs();
        tabs.handle_key(&key('R'));
        assert_eq!(tabs.open(app("/tmp/b.csv"), "b".into(), None), Ok(1));
        assert_eq!(tabs.active(), 0);
        tabs.handle_key(&key('!'));
        press(&mut tabs, event::KeyCode::Enter);
        assert_eq!(titles(&tabs), ["first!", "b"]);
    }

    #[test]
    fn a_click_on_the_rename_prompt_does_nothing() {
        let mut tabs = tabs();
        tabs.set_pinned(0, Some(true));
        tabs.open(app("/tmp/b.csv"), "second".into(), None).unwrap();
        tabs.handle_key(&key('R'));
        draw(&mut tabs, 60);
        let click = event::MouseEvent {
            kind: event::MouseEventKind::Down(event::MouseButton::Left),
            column: 3,
            row: 0,
            modifiers: event::KeyModifiers::NONE,
        };
        assert!(tabs.handle_mouse(&click));
        assert_eq!(tabs.active(), 1);
    }

    #[test]
    fn long_labels_are_cut_to_fit() {
        let labels = fit_labels(
            vec![
                "a_very_long_query_name".into(),
                "short".into(),
                "another_long_name".into(),
            ],
            30,
        );
        let used: usize = labels.iter().map(|l| l.chars().count() + 3).sum();
        assert!(used <= 30, "{labels:?} takes {used}");
        assert_eq!(labels[1], "short");
        assert!(labels[0].ends_with('…'));
        // Nothing is cut when there is room.
        assert_eq!(fit_labels(vec!["a".into(), "b".into()], 30), ["a", "b"]);
    }

    #[test]
    fn title_of_is_the_file_name() {
        assert_eq!(title_of("/tmp/results/orders.csv"), "orders.csv");
        assert_eq!(title_of("orders.csv"), "orders.csv");
        assert_eq!(title_of("<stdin>"), "<stdin>");
    }
}
