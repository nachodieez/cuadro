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

/// A tab's name without its control characters (a line break, a tab, an escape): the
/// screen drops them but counts their cells, so they would move the text after them.
fn clean_title(title: &str) -> String {
    title.chars().filter(|c| !c.is_control()).collect()
}

/// The title a table opens with (`--title`, ctl `open`), cleaned; none when nothing
/// but blanks is left, so the file names the tab.
pub fn given_title(title: Option<&str>) -> Option<String> {
    title.map(clean_title).filter(|t| !t.trim().is_empty())
}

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
        self.prompt_open() || self.tabs[self.active].app.is_typing()
    }

    /// A prompt of the tabs is open (a new name, the compare line): it names a tab, so
    /// nothing may change the tabs under it.
    pub fn prompt_open(&self) -> bool {
        self.rename.is_some() || self.compare.is_some()
    }

    /// The tabs change under the prompts of the tabs: they close, a compare line with
    /// what its pick made, so none is left naming another tab than it did.
    fn drop_prompts(&mut self) {
        self.rename = None;
        if self.compare.take().is_some() {
            self.end_compare(false);
        }
    }

    /// Give a tab another name. An empty name, or a tab that is not there, changes nothing.
    pub fn rename(&mut self, index: usize, title: &str) -> bool {
        let title: String = clean_title(title).trim().chars().take(MAX_TITLE).collect();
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
        self.drop_prompts();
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
        if index != self.active {
            self.drop_prompts();
        }
        self.active = index;
        true
    }

    /// Go `by` tabs to the right (negative: left), around the ends.
    pub fn step(&mut self, by: isize) {
        self.drop_prompts();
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
        self.drop_prompts();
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

    /// The tab before `from` (`step` -1) or after it (1), skipping the active one;
    /// `from` itself when there is no other.
    fn other_tab(&self, from: usize, step: isize) -> usize {
        let n = self.tabs.len() as isize;
        if n < 2 {
            return from;
        }
        let mut i = from as isize;
        loop {
            i = (i + step).rem_euclid(n);
            if i as usize != self.active {
                return i as usize;
            }
        }
    }

    /// `D`: compare the cursor's column with the column of the same name in another tab.
    /// On a closed map the key list opens first, to pick the key compared on.
    fn open_compare(&mut self) {
        if self.tabs.len() < 2 {
            self.app().ask_compare = false;
            self.app().status = Some(
                " ✗ Comparing needs a second tab: send another table, or pin this one ".into(),
            );
            return;
        }
        self.app().status = None;
        if !self.app().ask_compare && self.app().pick_on_map(crate::maps::Pick::Compare) {
            return;
        }
        self.compare = Some(self.other_tab(self.active, -1));
    }

    /// The compare prompt was left: a key column made by a pick for it goes with the
    /// pick's step when nothing was kept, or joins the filter's step. Every other tab
    /// forgets a pick for it too, so no compare line opens there by itself later.
    fn end_compare(&mut self, kept: bool) {
        let active = self.active;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let app = &mut tab.app;
            if !std::mem::take(&mut app.ask_compare) {
                continue;
            }
            if kept && i == active {
                app.join_pick();
            } else {
                app.drop_pick();
            }
        }
    }

    /// The tab the compare line names, or `None` when it names no other tab any more:
    /// then the line closes and says so.
    fn compared(&mut self) -> Option<usize> {
        let other = self.compare?;
        if other < self.tabs.len() && other != self.active {
            return Some(other);
        }
        self.compare = None;
        self.end_compare(false);
        self.app().status = Some(" ✗ The tab compared with is gone: D compares again ".into());
        None
    }

    /// A key while the compare prompt is open.
    fn compare_key(&mut self, key: &event::KeyEvent) {
        let Some(other) = self.compared() else {
            return;
        };
        match key.code {
            event::KeyCode::Esc | event::KeyCode::Char('q') => {
                self.compare = None;
                self.end_compare(false);
            }
            event::KeyCode::Char(']') => self.compare = Some(self.other_tab(other, 1)),
            event::KeyCode::Char('[') => self.compare = Some(self.other_tab(other, -1)),
            event::KeyCode::Char(c @ ('o' | 'b')) => {
                self.compare = None;
                let before = self.app().filter.filters.len();
                self.compare_with(other, c == 'o');
                let kept = self.app().filter.filters.len() > before;
                self.end_compare(kept);
            }
            _ => {}
        }
    }

    /// Keep the rows of the active tab whose value in the cursor's column is in the
    /// same column of tab `other` (as that tab shows it, its filters applied), or with
    /// `only_here` the rows whose value is not. A key column of a map is found in the
    /// other tab by its path ([`App::path_values`]): the same key of the same map,
    /// whether that tab shows it as a column, has it folded or never made it.
    pub fn compare_with(&mut self, other: usize, only_here: bool) {
        let active = self.active;
        if other >= self.tabs.len() || other == active {
            self.app().status = Some(" ✗ The tab compared with is gone: D compares again ".into());
            return;
        }
        let Some(name) = self.tabs[active]
            .app
            .state
            .selected_column()
            .and_then(|c| self.tabs[active].app.headers.get(c).cloned())
        else {
            return;
        };
        let title = self.tabs[other].title.clone();
        let here = &self.tabs[active].app;
        let found = match here.origin(&name) {
            crate::maps::Origin::Key { map, path } if here.is_key_column(&name) => {
                let dtype = here.df.column(&name).map(|c| c.dtype().clone()).ok();
                let there = &self.tabs[other].app;
                there
                    .path_values(&map, &path)
                    // A file saved with `w` holds the key as a column of that name.
                    .or_else(|why| {
                        there
                            .view
                            .column(&name)
                            .map(|c| c.as_materialized_series().clone())
                            .map_err(|_| why)
                    })
                    .map(|values| match dtype {
                        Some(dtype) => spelled_as(&values, &dtype),
                        None => values,
                    })
                    .map_err(|why| format!(" ✗ {title} {why} "))
            }
            _ => self.tabs[other]
                .app
                .view
                .column(&name)
                .map(|c| c.as_materialized_series().clone())
                .map_err(|_| format!(" ✗ {title} has no column {name} ")),
        };
        let values: Result<Vec<Option<String>>, String> = found.and_then(|column| {
            let text = column
                .cast(&polars::prelude::DataType::String)
                .map_err(|e| format!(" ✗ {e} "))?;
            let text = text.str().map_err(|e| format!(" ✗ {e} "))?;
            let mut seen = std::collections::HashSet::new();
            Ok(text
                .into_iter()
                .filter(|v| seen.insert(v.map(str::to_string)))
                .map(|v| v.map(str::to_string))
                .collect())
        });
        let app = &mut self.tabs[active].app;
        let values = match values {
            Ok(values) => values,
            Err(why) => {
                app.status = Some(why);
                return;
            }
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
            event::KeyCode::Char(c)
                if !control && !c.is_control() && name.chars().count() < MAX_TITLE =>
            {
                name.push(c)
            }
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
        // A key was picked for `D` on a closed map: compare on its column now.
        if self.tabs[self.active].app.ask_compare && self.compare.is_none() {
            self.open_compare();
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
        let strip = self.strip_visible() && area.height > 1;
        let table_area = if strip {
            let [strip, rest] =
                Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
            self.render_strip(frame, strip);
            rest
        } else {
            self.strip.clear();
            self.strip_row = None;
            area
        };
        // Without a strip the tab's name is said by the table's frame, or by a chart.
        let tab = &mut self.tabs[self.active];
        let name = (!strip).then_some(tab.title.as_str());
        crate::ui::ui_named(frame, &mut tab.app, table_area, name);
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
        if let Some(other) = self.compared() {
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

/// The values of a key from another tab, written as a column of `dtype` writes them,
/// so a key that holds whole numbers in one result and decimals in another still
/// matches (`8` and `8.0`); a value such a column cannot hold (`8.5` for whole numbers,
/// a number past the type's range) is left out, since no row here has it. Whole numbers
/// go to whole numbers directly, every digit kept, whatever type each tab gave them.
/// Text is compared as it is spelled, on either side.
fn spelled_as(
    values: &polars::prelude::Series,
    dtype: &polars::prelude::DataType,
) -> polars::prelude::Series {
    use polars::prelude::*;
    let numeric = |d: &DataType| d.is_primitive_numeric();
    if values.dtype() == dtype || !numeric(values.dtype()) || !numeric(dtype) {
        return values.clone();
    }
    if values.dtype().is_integer() && dtype.is_integer() {
        // A cast that does not fit gives an empty cell: such a value is left out.
        let whole = (|| {
            let cast = values.cast(dtype).ok()?;
            let keep: BooleanChunked = values
                .is_null()
                .into_iter()
                .zip(&cast.is_not_null())
                .map(|(was_empty, fits)| was_empty == Some(true) || fits == Some(true))
                .collect();
            cast.filter(&keep).ok()
        })();
        return whole.unwrap_or_else(|| values.clone());
    }
    let spelled = (|| {
        let wide = values.cast(&DataType::Float64).ok()?;
        let cast = wide.cast(dtype).ok()?;
        let back = cast.cast(&DataType::Float64).ok()?;
        let keep: BooleanChunked = wide
            .f64()
            .ok()?
            .into_iter()
            .zip(back.f64().ok()?)
            .map(|(a, b)| a.is_none() || a == b)
            .collect();
        cast.filter(&keep).ok()
    })();
    spelled.unwrap_or_else(|| values.clone())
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

    /// A key as the event loop takes it: the tabs first, then the table, then the step.
    fn hit(tabs: &mut Tabs, code: event::KeyCode) {
        let key = event::KeyEvent::new(code, event::KeyModifiers::NONE);
        if !tabs.handle_key(&key) {
            crate::events::dispatch_viewer_key(tabs.app(), &key);
            tabs.after_key();
        }
        tabs.app().checkpoint();
    }

    fn typed(tabs: &mut Tabs, keys: &str) {
        for c in keys.chars() {
            hit(tabs, event::KeyCode::Char(c));
        }
    }

    /// Orders of a made-up shop in two results: the second has other orders, its
    /// totals all whole (so a column of whole numbers there, of decimals here), no
    /// coupon, and no `extra` map.
    fn two_results() -> Tabs {
        let first = crate::maps::fold::tests::shop();
        let df = df! {
            "order" => [20i64, 21, 22],
            "details" => [
                r#"{"channel":"web","items":2,"total":"8","shipping":{"method":"post"}}"#,
                r#"{"channel":"app","items":1,"total":41}"#,
                r#"{"channel":"web","items":7,"total":"500","shipping":{"method":"drone"}}"#,
            ],
        }
        .unwrap();
        let second = App::new(
            df,
            "/tmp/second.csv".to_string(),
            crate::theme::default_theme(),
        );
        let mut tabs = Tabs::new(second, "second".to_string(), None);
        tabs.set_pinned(0, Some(true));
        tabs.open(first, "orders".to_string(), None).unwrap();
        tabs
    }

    #[test]
    fn d_on_a_key_column_finds_the_same_key_in_the_other_tab_made_or_not() {
        let mut tabs = two_results();
        assert_eq!(tabs.active, 1);
        let second_headers = tabs.tabs[0].app.headers.clone();
        let app = tabs.app();
        app.state.select_column(Some(1));
        hit(&mut tabs, event::KeyCode::Char('('));
        let col = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "details.channel")
            .unwrap();
        tabs.app().state.select_column(Some(col));
        typed(&mut tabs, "Db");
        // web and app are in the second result; store is not.
        assert_eq!(tabs.app().view.height(), 9);
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✓ 9 rows whose details.channel is in second too ")
        );
        assert_eq!(
            tabs.tabs[0].app.headers, second_headers,
            "nothing is made there"
        );
        // Whole numbers there, decimals here: 8 and 41 still match.
        tabs.app().filter.filters.clear();
        tabs.app().update_filter();
        let col = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "details.total")
            .unwrap();
        tabs.app().state.select_column(Some(col));
        typed(&mut tabs, "Db");
        assert_eq!(tabs.app().view.height(), 2, "{:?}", tabs.app().status);
        tabs.app().filter.filters.clear();
        tabs.app().update_filter();
        // A nested key, by its path.
        let details = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "details")
            .unwrap();
        let path = vec!["shipping".to_string(), "method".to_string()];
        let col = tabs.app().key_path_column(details, &path).unwrap();
        tabs.app().state.select_column(Some(col));
        typed(&mut tabs, "Do");
        // drone is only there; courier and pickup only here. An order there has no
        // shipping, so the rows here without one are in both.
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✓ 5 rows whose details.shipping.method is not in second ")
        );
        // A key the other tab made a column of is read from that column.
        tabs.app().filter.filters.clear();
        tabs.app().update_filter();
        tabs.select(0);
        tabs.app().open_map(1);
        tabs.select(1);
        let col = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "details.items")
            .unwrap();
        tabs.app().state.select_column(Some(col));
        typed(&mut tabs, "Db");
        assert_eq!(
            tabs.app().view.height(),
            6,
            "items 1 and 2 are there, 7 is not here"
        );
    }

    #[test]
    fn d_says_when_the_other_tab_has_no_such_map_or_key() {
        let mut tabs = two_results();
        tabs.app().state.select_column(Some(1));
        hit(&mut tabs, event::KeyCode::Char('('));
        hit(&mut tabs, event::KeyCode::Char('$'));
        // The rare coupon: open the rest column, then compare on the key.
        let rest = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "details.…")
            .unwrap();
        tabs.app().state.select_column(Some(rest));
        hit(&mut tabs, event::KeyCode::Char('('));
        let col = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "details.coupon")
            .unwrap();
        tabs.app().state.select_column(Some(col));
        typed(&mut tabs, "Db");
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✗ second has no key details.coupon ")
        );
        assert!(tabs.app().filter.filters.is_empty());
        // A map the other tab does not have.
        let mut other = App::new(
            df! { "order" => [1i64] }.unwrap(),
            "/tmp/third.csv".to_string(),
            crate::theme::default_theme(),
        );
        other.autofit_all_columns();
        tabs.tabs[0].app = other;
        typed(&mut tabs, "Db");
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✗ second has no map details ")
        );
        // An ordinary column the other tab lacks is said as before.
        let customer = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "customer")
            .unwrap();
        tabs.app().state.select_column(Some(customer));
        typed(&mut tabs, "Db");
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✗ second has no column customer ")
        );
    }

    #[test]
    fn d_on_a_closed_map_asks_which_key_then_compares_in_one_step() {
        let mut tabs = two_results();
        tabs.app().state.select_column(Some(1));
        hit(&mut tabs, event::KeyCode::Char('D'));
        assert_eq!(tabs.app().mode, Mode::MapKeys);
        assert_eq!(
            tabs.app().map_keys.as_ref().and_then(|k| k.pick),
            Some(crate::maps::Pick::Compare)
        );
        typed(&mut tabs, "chan");
        hit(&mut tabs, event::KeyCode::Enter);
        assert!(tabs.comparing(), "the compare prompt opens on the key");
        let name = |tabs: &mut Tabs| {
            let app = tabs.app();
            app.headers[app.state.selected_column().unwrap()].clone()
        };
        assert_eq!(name(&mut tabs), "details.channel");
        hit(&mut tabs, event::KeyCode::Char('o'));
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✓ 3 rows whose details.channel is not in second ")
        );
        // One step: U takes back the filter and the column the pick made.
        hit(&mut tabs, event::KeyCode::Char('U'));
        assert!(tabs.app().filter.filters.is_empty());
        assert!(!tabs.app().headers.contains(&"details.channel".to_string()));
        // Esc at the prompt drops the column the pick made, and the cursor is on the map.
        tabs.app().state.select_column(Some(1));
        hit(&mut tabs, event::KeyCode::Char('D'));
        typed(&mut tabs, "items");
        hit(&mut tabs, event::KeyCode::Enter);
        assert!(tabs.comparing());
        hit(&mut tabs, event::KeyCode::Esc);
        assert!(!tabs.comparing());
        assert!(!tabs.app().headers.contains(&"details.items".to_string()));
        assert_eq!(name(&mut tabs), "details");
        hit(&mut tabs, event::KeyCode::Char('U'));
        assert_eq!(tabs.app().status.as_deref(), Some(" ✗ Nothing to undo "));
        // Esc in the key list leaves the map as it was.
        hit(&mut tabs, event::KeyCode::Char('D'));
        hit(&mut tabs, event::KeyCode::Esc);
        assert_eq!(tabs.app().mode, Mode::Normal);
        assert!(!tabs.comparing());
    }

    #[test]
    fn the_compare_line_closes_when_the_tabs_change_and_leaves_no_pick_behind() {
        // A key picked for D on a closed map, then the tabs change under the line.
        let mut tabs = two_results();
        tabs.app().state.select_column(Some(1));
        hit(&mut tabs, event::KeyCode::Char('D'));
        typed(&mut tabs, "chan");
        hit(&mut tabs, event::KeyCode::Enter);
        assert!(tabs.comparing() && tabs.app().ask_compare);
        assert!(tabs.select(0));
        assert!(
            !tabs.comparing(),
            "the line goes with the tab it was opened in"
        );
        assert!(tabs.tabs.iter().all(|t| !t.app.ask_compare));
        assert!(
            !tabs.tabs[1]
                .app
                .headers
                .contains(&"details.channel".to_string()),
            "the column the pick made goes too"
        );
        // Back there, a key opens no compare line by itself.
        tabs.select(1);
        hit(&mut tabs, event::KeyCode::Char('j'));
        assert!(!tabs.comparing());

        // A tab closed under the line: no frame or key panics on the index.
        tabs.app().state.select_column(Some(0));
        hit(&mut tabs, event::KeyCode::Char('D'));
        assert!(tabs.comparing());
        assert!(tabs.close(0));
        assert!(!tabs.comparing());
        draw(&mut tabs, 100);
        // Whatever the order of events: a line that names a tab no longer there closes
        // and says so.
        tabs.open(app("/tmp/b.csv"), "b".into(), None).unwrap();
        tabs.compare = Some(7);
        let strip = draw(&mut tabs, 100);
        assert!(!tabs.comparing());
        assert!(strip.contains(" b "), "the strip again: {strip}");
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✗ The tab compared with is gone: D compares again ")
        );
        for c in ['b', ']'] {
            tabs.compare = Some(7);
            hit(&mut tabs, event::KeyCode::Char(c));
            assert!(!tabs.comparing());
        }
        tabs.compare_with(7, false);
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✗ The tab compared with is gone: D compares again ")
        );
        // The rename prompt goes with a change of tab too.
        hit(&mut tabs, event::KeyCode::Char('R'));
        assert!(tabs.renaming());
        tabs.step(1);
        assert!(!tabs.renaming());
    }

    #[test]
    fn d_matches_long_whole_numbers_digit_for_digit_whatever_their_type() {
        // Here the parcels are past a signed 64-bit integer (unsigned); there they fit.
        let here = df! {
            "order" => [1i64, 2, 3],
            "m" => [
                r#"{"parcel":9007199254740993}"#,
                r#"{"parcel":18446744073709551615}"#,
                r#"{"parcel":9007199254740992}"#,
            ],
        }
        .unwrap();
        let there = df! {
            "order" => [7i64, 8],
            "m" => [r#"{"parcel":9007199254740993}"#, r#"{"parcel":-4}"#],
        }
        .unwrap();
        let theme = crate::theme::default_theme();
        let mut tabs = Tabs::new(
            App::new(there, "/tmp/b.csv".into(), theme),
            "b".into(),
            None,
        );
        tabs.set_pinned(0, Some(true));
        tabs.open(App::new(here, "/tmp/a.csv".into(), theme), "a".into(), None)
            .unwrap();
        tabs.app().state.select_column(Some(1));
        hit(&mut tabs, event::KeyCode::Char('('));
        let col = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "m.parcel")
            .unwrap();
        assert_eq!(
            tabs.app().df.column("m.parcel").unwrap().dtype(),
            &polars::prelude::DataType::UInt64
        );
        tabs.app().state.select_column(Some(col));
        typed(&mut tabs, "Db");
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✓ 1 row whose m.parcel is in b too ")
        );
        assert_eq!(
            tabs.app().filter.filters[0].1,
            r#"in ["9007199254740993"]"#,
            "-4 cannot be a parcel here: left out"
        );
        // The other way round: unsigned there, signed here.
        let values = polars::prelude::Series::new(
            "v".into(),
            [Some(9007199254740993u64), None, Some(u64::MAX)],
        );
        let spelled = spelled_as(&values, &polars::prelude::DataType::Int64);
        assert_eq!(
            spelled.i64().unwrap().into_iter().collect::<Vec<_>>(),
            [Some(9007199254740993), None]
        );
    }

    #[test]
    fn d_falls_back_to_a_column_of_the_keys_name_and_says_when_the_other_is_grouped() {
        let mut tabs = two_results();
        // There: a file saved with w, where the open key is a column of that name.
        let saved = df! {
            "order" => [20i64, 21],
            "details.channel" => ["web", "fax"],
        }
        .unwrap();
        tabs.tabs[0].app = App::new(
            saved,
            "/tmp/saved.csv".into(),
            crate::theme::default_theme(),
        );
        tabs.app().state.select_column(Some(1));
        hit(&mut tabs, event::KeyCode::Char('('));
        let col = tabs
            .app()
            .headers
            .iter()
            .position(|h| h == "details.channel")
            .unwrap();
        tabs.app().state.select_column(Some(col));
        typed(&mut tabs, "Db");
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✓ 6 rows whose details.channel is in second too ")
        );
        // There grouped by another column: the map is in its rows, not its groups.
        tabs.app().filter.filters.clear();
        tabs.app().update_filter();
        let mut grouped = two_results().tabs.remove(0).app;
        grouped.state.select_column(Some(0));
        grouped.toggle_groupby_key();
        grouped.state.select_column(Some(1));
        grouped.cycle_groupby_agg();
        grouped.apply_groupby();
        assert!(grouped.groupby.active);
        tabs.tabs[0].app = grouped;
        typed(&mut tabs, "Db");
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✗ second is grouped: its maps are in its rows, not in its groups (q ungroups) ")
        );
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

    /// Every line of the screen as the viewer draws it in a pane of `w` × `h`.
    fn screen(tabs: &mut Tabs, w: u16, h: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|frame| tabs.render(frame, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..h)
            .map(|y| (0..w).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    /// The bars of `dept` in the active tab: a chart, which covers the table's frame.
    fn chart(tabs: &mut Tabs) {
        let p = event::KeyEvent::new(event::KeyCode::Char('p'), event::KeyModifiers::NONE);
        crate::events::dispatch_viewer_key(tabs.app(), &p);
        assert_eq!(tabs.app().mode, Mode::Plot);
    }

    const SIZES: [(u16, u16); 4] = [(220, 50), (150, 30), (100, 25), (80, 24)];

    #[test]
    fn one_tab_names_itself_in_the_frame_and_at_the_right_of_a_charts_status_line() {
        let mut tabs = Tabs::new(app("/tmp/r7.csv"), "r7 · buyers".to_string(), None);
        tabs.app().title = Some("r7 · buyers".to_string());
        // Over the table the frame says the name, and the bottom lines do not repeat it.
        for (w, h) in SIZES {
            let lines = screen(&mut tabs, w, h);
            assert!(lines[0].starts_with("╭ r7 · buyers ─"), "{w}: {}", lines[0]);
            let bottom = lines[h as usize - 2..].join("\n");
            assert!(!bottom.contains("r7 · buyers"), "{w}: {bottom}");
        }
        // A chart takes the frame: its status line says the name at the right.
        chart(&mut tabs);
        for (w, h) in SIZES {
            let lines = screen(&mut tabs, w, h);
            let status = &lines[h as usize - 2];
            assert!(
                status.starts_with(" Bars · sorted by rows "),
                "{w}: {status}"
            );
            assert!(status.ends_with("  r7 · buyers "), "{w}: {status:?}");
        }
        // A cut result keeps its notice in the parts, before the name.
        tabs.app().partial = true;
        let status = screen(&mut tabs, 80, 24)[22].clone();
        assert!(
            status.contains(" | first 3 rows only ") && status.ends_with("  r7 · buyers "),
            "{status:?}"
        );
        // A status message is in the keys' line, not in this one.
        tabs.app().status = Some(" ✓ copied ".to_string());
        let lines = screen(&mut tabs, 80, 24);
        assert!(lines[22].ends_with("  r7 · buyers ") && lines[23].contains("copied"));
    }

    #[test]
    fn a_new_name_shows_at_once_and_a_strip_takes_the_names_over() {
        let mut tabs = tabs();
        chart(&mut tabs);
        assert!(screen(&mut tabs, 80, 24)[22].ends_with("  first "));
        // A rename, by R or by ctl, is drawn in the next frame.
        assert!(tabs.rename(0, "r9 · the buyers of march by store and day"));
        let status = screen(&mut tabs, 80, 24)[22].clone();
        assert!(
            status.ends_with("  r9 · the buyers of march by store and da "),
            "{status:?}"
        );
        let status = screen(&mut tabs, 60, 24)[22].clone();
        assert!(
            status.ends_with("  r9 · the buyers of march by store… "),
            "{status:?}"
        );
        // A pin shows the strip, which names the tab: the status line no longer does.
        tabs.set_pinned(0, Some(true));
        let lines = screen(&mut tabs, 80, 24);
        assert!(lines[0].starts_with(" ● r9 · the buyers"), "{}", lines[0]);
        assert!(!lines[22].contains("r9"), "{}", lines[22]);
        // Two tabs: the strip names both, and no chart repeats them.
        tabs.open(app("/tmp/b.csv"), "second".into(), None).unwrap();
        tabs.set_pinned(0, Some(false));
        chart(&mut tabs);
        for (w, h) in SIZES {
            let lines = screen(&mut tabs, w, h);
            assert!(lines[0].contains(" second "), "{w}: {}", lines[0]);
            let status = &lines[h as usize - 2];
            assert!(
                !status.contains("second") && !status.contains("r9"),
                "{w}: {status}"
            );
        }
    }

    #[test]
    fn a_charts_name_goes_before_any_part_of_its_status_line() {
        // The histogram of the amounts: its line has parts of several ranks to leave out.
        let amounts: Vec<i64> = (1..=40).map(|i| i * i).collect();
        let df = df! { "amount" => amounts }.unwrap();
        let shop = App::new(df, "/tmp/r7.csv".into(), crate::theme::default_theme());
        let mut tabs = Tabs::new(shop, "r7 · buyers".to_string(), None);
        chart(&mut tabs);
        let wide = screen(&mut tabs, 220, 24)[22].clone();
        let parts = wide.trim_end().strip_suffix("r7 · buyers").unwrap();
        let parts = parts.trim_end().to_string();
        assert!(
            parts.starts_with(" Histogram") && parts.contains("p90"),
            "{wide}"
        );
        let (mut whole, mut cut, mut out, mut dropped) = (false, false, false, false);
        for w in 30..=120 {
            let status = screen(&mut tabs, w, 24)[22].clone();
            let all = status.starts_with(&parts);
            let named = status.contains("r7");
            // While the name, or any piece of it, is on the line, every part is too.
            assert!(
                all || !named,
                "{w}: a part went before the name: {status:?}"
            );
            whole |= status.ends_with("  r7 · buyers ");
            cut |= all && named && status.ends_with("… ");
            out |= all && !named;
            dropped |= !all;
        }
        // Between the widest and the narrowest: whole, then cut, then left out, and only
        // then a part.
        assert!(whole && cut && out && dropped);
    }

    #[test]
    fn an_untitled_tab_is_named_in_a_chart_by_its_files_name() {
        let path = "/tmp/shop/orders.csv";
        let mut tabs = Tabs::new(app(path), title_of(path), None);
        // The frame shows the file as it was opened, the chart the file's name only.
        assert!(screen(&mut tabs, 80, 24)[0].starts_with("╭ /tmp/shop/orders.csv ─"));
        chart(&mut tabs);
        let status = screen(&mut tabs, 80, 24)[22].clone();
        assert!(status.ends_with("  orders.csv ") && !status.contains("/tmp"));
    }

    #[test]
    fn control_characters_are_taken_out_of_a_title_wherever_it_comes_in() {
        let raw = "ab\ncd\tef\u{1b}[31mred";
        assert_eq!(given_title(Some(raw)).as_deref(), Some("abcdef[31mred"));
        assert_eq!(given_title(Some(" \n\t")), None);
        assert_eq!(given_title(None), None);
        // A rename, by ctl or by R: one space after the name, as after any other.
        let mut tabs = tabs();
        assert!(tabs.rename(0, raw));
        assert_eq!(tabs.tabs()[0].title, "abcdef[31mred");
        assert_eq!(tabs.app().title.as_deref(), Some("abcdef[31mred"));
        chart(&mut tabs);
        let status = screen(&mut tabs, 80, 24)[22].clone();
        assert!(status.ends_with("  abcdef[31mred "), "{status:?}");
        assert!(!tabs.rename(0, "\n\u{1b}"));
        // The R prompt takes no control character as it is typed.
        tabs.app().mode = Mode::Normal;
        hit(&mut tabs, event::KeyCode::Char('R'));
        assert!(tabs.renaming());
        tabs.handle_key(&event::KeyEvent::new(
            event::KeyCode::Char('u'),
            event::KeyModifiers::CONTROL,
        ));
        for c in ['x', '\u{1b}', '\t', 'y'] {
            hit(&mut tabs, event::KeyCode::Char(c));
        }
        assert_eq!(tabs.rename.as_deref(), Some("xy"));
    }

    #[test]
    fn title_of_is_the_file_name() {
        assert_eq!(title_of("/tmp/results/orders.csv"), "orders.csv");
        assert_eq!(title_of("orders.csv"), "orders.csv");
        assert_eq!(title_of("<stdin>"), "<stdin>");
    }
}
