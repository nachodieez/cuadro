//! The rows view: `L` on a map or a list column opens a new tab with one row per entry.
//!
//! The new tab holds every column of the view as it is shown (hidden columns left
//! out), in the order shown, with the map's place taken by `<map>.key` and
//! `<map>.value`, or the list's by `<list>.n` (the position, from 1) and `<list>.item`.
//! Its rows are the rows of the view, in the view's order, each repeated once per entry
//! in the order the map or the list writes them; a row with none (an empty cell, `{}`,
//! `[]`, a cell that is not a map or a list) is kept once with those columns empty.
//! Keys, values and items are typed as the reader types a key ([`read::typed`]): a
//! number written as text is a number, a nested map or list stays its JSON text, which
//! `(` or `L` opens again in the new tab.
//!
//! The new table is a snapshot: it is an ordinary table of its own, and what is done
//! to the source tab afterwards does not reach it. [`crate::tabs::Tabs`] puts it in a
//! tab right after the source.

use super::list::{self, ListForm};
use super::read;
use crate::app::{group_digits, App};
use polars::prelude::*;
use rayon::prelude::*;
use serde_json::Value;

/// What a column is opened as rows from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Map,
    List(ListForm),
}

/// The rows view of a column, made by [`long`].
pub struct Long {
    pub df: DataFrame,
    /// Rows of the view read.
    pub rows: usize,
    /// Entries found (keys of the maps, items of the lists).
    pub entries: usize,
    /// Rows with no entry, kept once each.
    pub empty: usize,
    /// The first column made in the map's or the list's place.
    pub first: String,
}

/// A table that asks to be put in a new tab (made by `L`): the app knows nothing of
/// tabs, so [`crate::tabs::Tabs::after_key`] takes it from [`App::new_tab`].
pub struct NewTab {
    pub app: App,
    /// The column it was made from, for the tab's name.
    pub column: String,
}

/// One row's entries: (key or position, value or item).
type Entries = Vec<(Option<Value>, Option<Value>)>;

/// A name for a made column that no column of `taken` has: `name`, else `name 2`, …
fn free_name(name: String, taken: &[String]) -> String {
    if !taken.contains(&name) {
        return name;
    }
    (2..)
        .map(|n| format!("{name} {n}"))
        .find(|n| !taken.contains(n))
        .unwrap_or(name)
}

/// The entries of one cell.
fn entries_of(cell: Option<&str>, source: &Source) -> Entries {
    let found: Entries = match (cell, source) {
        (Some(text), Source::Map) => crate::maps::ordered_pairs(text)
            .unwrap_or_default()
            .into_iter()
            // An empty key reads `""`, as everywhere a key is drawn: an empty cell
            // here is a row with no entry.
            .map(|(k, v)| {
                let key = crate::maps::key_shown(&k).into_owned();
                (Some(Value::String(key)), Some(v))
            })
            .collect(),
        (Some(text), Source::List(form)) => list::values(text, form)
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(i, v)| (Some(Value::from(i as i64 + 1)), Some(v)))
            .collect(),
        (None, _) => Vec::new(),
    };
    if found.is_empty() {
        vec![(None, None)]
    } else {
        found
    }
}

/// The rows view of the column `at` of `view`: see the module's notes. `shown` is the
/// columns of the view as they are drawn, `at` among them.
pub fn long(view: &DataFrame, shown: &[String], at: &str, source: &Source) -> Result<Long, String> {
    let text = view
        .column(at)
        .map_err(|e| e.to_string())?
        .as_materialized_series()
        .cast(&DataType::String)
        .map_err(|e| e.to_string())?;
    let text = text.str().map_err(|e| e.to_string())?;
    let cells: Vec<Option<&str>> = text.into_iter().collect();
    let per_row: Vec<Entries> = cells
        .par_iter()
        .map(|cell| entries_of(*cell, source))
        .collect();
    let mut idx: Vec<IdxSize> = Vec::new();
    let mut keys: Vec<Option<Value>> = Vec::new();
    let mut values: Vec<Option<Value>> = Vec::new();
    let (mut entries, mut empty) = (0, 0);
    for (row, found) in per_row.into_iter().enumerate() {
        if found[0].0.is_none() {
            empty += 1;
        } else {
            entries += found.len();
        }
        for (key, value) in found {
            idx.push(row as IdxSize);
            keys.push(key);
            values.push(value);
        }
    }
    let (key_word, value_word) = match source {
        Source::Map => ("key", "value"),
        Source::List(_) => ("n", "item"),
    };
    let key_name = free_name(format!("{at}.{key_word}"), shown);
    let value_name = free_name(format!("{at}.{value_word}"), shown);
    let key_column: Column = match source {
        Source::Map => read::typed(&key_name, keys).into(),
        Source::List(_) => {
            let n: Vec<Option<i64>> = keys.iter().map(|k| k.as_ref()?.as_i64()).collect();
            Series::new(key_name.as_str().into(), n).into()
        }
    };
    let value_column: Column = read::typed(&value_name, values).into();
    let others: Vec<&String> = shown.iter().filter(|n| *n != at).collect();
    let taken = view
        .select(others.iter().map(|n| n.as_str()))
        .map_err(|e| e.to_string())?
        .take(&IdxCa::from_vec("rows".into(), idx))
        .map_err(|e| e.to_string())?;
    let mut columns: Vec<Column> = Vec::with_capacity(shown.len() + 1);
    for name in shown {
        if name == at {
            columns.push(key_column.clone());
            columns.push(value_column.clone());
        } else if let Ok(c) = taken.column(name) {
            columns.push(c.clone());
        }
    }
    let df = DataFrame::new(columns).map_err(|e| e.to_string())?;
    Ok(Long {
        df,
        rows: cells.len(),
        entries,
        empty,
        first: key_name,
    })
}

/// `2,000 rows → 7,012 entries`, and the rows with none kept once.
pub fn said(long: &Long, source: &Source) -> String {
    let what = match (source, long.entries) {
        (Source::Map, 1) => "entry",
        (Source::Map, _) => "entries",
        (Source::List(_), 1) => "item",
        (Source::List(_), _) => "items",
    };
    let rows = |n: usize| {
        format!(
            "{} {}",
            group_digits(&n.to_string()),
            if n == 1 { "row" } else { "rows" }
        )
    };
    let empty = match long.empty {
        0 => String::new(),
        n => format!(" · {} with none, kept once", rows(n)),
    };
    format!(
        " ✓ {} → {} {what}{empty} ",
        rows(long.rows),
        group_digits(&long.entries.to_string())
    )
}

impl App {
    /// `L` on the cursor's column: its rows view, asked for as a new tab, or why not.
    pub fn open_rows(&mut self) {
        let Some(col) = self.state.selected_column() else {
            return;
        };
        match self.rows_tab(col) {
            Ok(tab) => self.new_tab = Some(Box::new(tab)),
            Err(why) => self.status = Some(format!(" ✗ {why} ")),
        }
    }

    /// What `L` opens on column `col`: a map or a list column of the view, as rows.
    pub fn rows_tab(&mut self, col: usize) -> Result<NewTab, String> {
        let name = self.headers.get(col).cloned().unwrap_or_default();
        if self.groupby.active {
            return Err("A grouped table's rows are groups: B ungroups, then L".to_string());
        }
        if self.view.height() == 0 {
            return Err("No rows in view to open as rows".to_string());
        }
        let source = if self.is_map_column(col) {
            Source::Map
        } else if let Some(form) = self.list_form(col) {
            Source::List(form)
        } else {
            return Err(format!(
                "L opens a map or a list as rows: {name} holds neither"
            ));
        };
        let mut shown: Vec<String> = self
            .layout
            .display()
            .iter()
            .filter_map(|&c| self.headers.get(c).cloned())
            .collect();
        // A hidden column (from the column list) has its entries at the end.
        if !shown.contains(&name) {
            shown.push(name.clone());
        }
        let long = long(&self.view, &shown, &name, &source)?;
        let status = said(&long, &source);
        let first = long.first.clone();
        // What SQL knows of the columns, which are plain columns of the new table: a key
        // of a map stays one (with the source's verdict on its path), a column made in
        // the source or here by `L` is held by no column of the query.
        let mut carried = std::collections::HashMap::new();
        for column in long.df.get_column_names() {
            let column = column.to_string();
            let entry = if shown.contains(&column) {
                match self.sql_column(&column) {
                    crate::sql::Written::Plain => continue,
                    crate::sql::Written::Key(key) => super::Carried {
                        origin: super::Origin::Key {
                            map: key.map,
                            path: key.path,
                        },
                        key: true,
                    },
                    crate::sql::Written::Refused { why, key } => super::Carried {
                        origin: super::Origin::Made(why),
                        key,
                    },
                }
            } else {
                super::Carried {
                    origin: super::Origin::Made(format!("L made it from {name}")),
                    key: false,
                }
            };
            carried.insert(column, entry);
        }
        let mut app = App::new(long.df, self.rows_file(&name), self.theme);
        app.carried = carried;
        app.autofit_all_columns();
        if let Some(at) = app.headers.iter().position(|h| *h == first) {
            app.state.select_column(Some(at));
        }
        app.status = Some(status);
        // Made from a cut result, it says so as its source does: `first 2,000 rows only`.
        app.partial = self.partial;
        app.partial_of = self.partial.then(|| self.cut_rows());
        Ok(NewTab { app, column: name })
    }

    /// The file a rows view is named after, beside the table's own: `orders.details.csv`,
    /// so a save (`w`) proposes a name of its own.
    fn rows_file(&self, column: &str) -> String {
        let path = std::path::Path::new(&self.file_path);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("rows");
        let column: String = column
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        path.with_file_name(format!("{stem}.{column}.csv"))
            .to_string_lossy()
            .to_string()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn names(df: &DataFrame) -> Vec<String> {
        df.get_column_names()
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn texts(df: &DataFrame, name: &str) -> Vec<Option<String>> {
        let c = df.column(name).unwrap().cast(&DataType::String).unwrap();
        c.str()
            .unwrap()
            .into_iter()
            .map(|v| v.map(str::to_string))
            .collect()
    }

    fn shop() -> DataFrame {
        df! {
            "order" => [1i64, 2, 3, 4, 5],
            "qty" => [
                Some(r#"{"P-2":3,"P-1":"2"}"#),
                Some("{}"),
                None,
                Some(r#"{"P-1":1,"P-1":4}"#),
                Some("not json"),
            ],
            "customer" => ["ana", "ben", "cai", "dan", "eve"],
        }
        .unwrap()
    }

    #[test]
    fn a_map_becomes_a_row_per_entry_in_the_order_it_writes_them() {
        let df = shop();
        let shown = names(&df);
        let long = long(&df, &shown, "qty", &Source::Map).unwrap();
        assert_eq!(
            names(&long.df),
            ["order", "qty.key", "qty.value", "customer"]
        );
        assert_eq!(
            texts(&long.df, "order"),
            ["1", "1", "2", "3", "4", "5"].map(|s| Some(s.to_string()))
        );
        assert_eq!(
            texts(&long.df, "qty.key"),
            [Some("P-2"), Some("P-1"), None, None, Some("P-1"), None].map(|s| s.map(String::from))
        );
        // Numbers written as text are numbers; a key written twice keeps its last value.
        assert_eq!(
            long.df.column("qty.value").unwrap().dtype(),
            &DataType::Int64
        );
        assert_eq!(
            texts(&long.df, "qty.value"),
            [Some("3"), Some("2"), None, None, Some("4"), None].map(|s| s.map(String::from))
        );
        assert_eq!((long.rows, long.entries, long.empty), (5, 3, 3));
        assert_eq!(
            said(&long, &Source::Map),
            " ✓ 5 rows → 3 entries · 3 rows with none, kept once "
        );
    }

    #[test]
    fn a_list_becomes_a_row_per_item_with_its_position() {
        let df = df! {
            "order" => [1i64, 2, 3, 4],
            "tags" => [
                Some(r#"["gift","rush","gift"]"#),
                Some("[]"),
                Some(r#"[{"sku":"A","qty":2}]"#),
                Some("[7, 8.5]"),
            ],
        }
        .unwrap();
        let long = long(&df, &names(&df), "tags", &Source::List(ListForm::Brackets)).unwrap();
        assert_eq!(names(&long.df), ["order", "tags.n", "tags.item"]);
        assert_eq!(
            texts(&long.df, "tags.n"),
            [
                Some("1"),
                Some("2"),
                Some("3"),
                None,
                Some("1"),
                Some("1"),
                Some("2")
            ]
            .map(|s| s.map(String::from))
        );
        // Words, a map and numbers together: text, the map as its JSON text.
        assert_eq!(
            texts(&long.df, "tags.item"),
            [
                Some("gift"),
                Some("rush"),
                Some("gift"),
                None,
                Some(r#"{"qty":2,"sku":"A"}"#),
                Some("7"),
                Some("8.5")
            ]
            .map(|s| s.map(String::from))
        );
        assert!(crate::maps::is_map_column(
            &long.df.column("tags.item").unwrap().slice(4, 1).clone()
        ));
        assert_eq!(
            said(&long, &Source::List(ListForm::Brackets)),
            " ✓ 4 rows → 6 items · 1 row with none, kept once "
        );
    }

    #[test]
    fn the_made_columns_never_take_the_name_of_a_column_there() {
        let df = df! {
            "tags" => [r#"["a"]"#],
            "tags.item" => ["already here"],
        }
        .unwrap();
        let long = long(&df, &names(&df), "tags", &Source::List(ListForm::Brackets)).unwrap();
        assert_eq!(names(&long.df), ["tags.n", "tags.item 2", "tags.item"]);
    }

    // --- `L` in the app and the tabs ---

    use crate::maps::fold::tests::{at, go_to, press, shop as map_shop, shown};
    use crate::tabs::Tabs;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// A key as the event loop takes it: the tabs first, then the active table, then
    /// the step for `U`.
    fn hit(tabs: &mut Tabs, code: KeyCode) {
        let key = KeyEvent::new(code, KeyModifiers::NONE);
        if !tabs.handle_key(&key) {
            crate::events::dispatch_viewer_key(tabs.app(), &key);
            tabs.after_key();
        }
        tabs.app().checkpoint();
    }

    fn typed(tabs: &mut Tabs, keys: &str) {
        for c in keys.chars() {
            hit(tabs, KeyCode::Char(c));
        }
    }

    fn orders() -> App {
        let df = df! {
            "order" => [1i64, 2, 3, 4, 5, 6],
            "customer" => ["ana", "ben", "cai", "ana", "ben", "cai"],
            "qty_by_product" => [
                r#"{"P-0002":3,"P-0001":"2"}"#,
                r#"{"P-0001":1}"#,
                "{}",
                r#"{"P-0003":5,"P-0001":2,"P-0002":1}"#,
                r#"{"P-0002":4}"#,
                r#"{"P-0004":"7"}"#,
            ],
            "tags" => [
                r#"["gift","rush"]"#,
                r#"["rush"]"#,
                "[]",
                r#"["gift"]"#,
                r#"["fragile","gift"]"#,
                r#"["rush","rush"]"#,
            ],
            "amount" => [10.5, 20.0, 5.25, 7.0, 12.0, 3.5],
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        app
    }

    fn tabs_of(app: App) -> Tabs {
        Tabs::new(app, "orders".to_string(), None)
    }

    fn column(app: &App, name: &str) -> Vec<Option<String>> {
        texts(&app.view, name)
    }

    #[test]
    fn l_opens_a_tab_right_after_its_source_named_for_the_column() {
        let mut tabs = tabs_of(orders());
        go_to(tabs.app(), "qty_by_product");
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.active(), 1);
        assert_eq!(tabs.tabs()[1].title, "orders ▸ qty_by_product");
        assert!(tabs.tabs()[1].rows && !tabs.tabs()[1].pinned);
        let app = tabs.app();
        assert_eq!(app.title.as_deref(), Some("orders ▸ qty_by_product"));
        assert_eq!(
            app.headers,
            [
                "order",
                "customer",
                "qty_by_product.key",
                "qty_by_product.value",
                "tags",
                "amount"
            ]
        );
        // The cursor is on the key column, and the line says what was made.
        assert_eq!(app.state.selected_column(), Some(2));
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ 6 rows → 8 entries · 1 row with none, kept once ")
        );
        assert_eq!(
            column(app, "qty_by_product.key")[..3],
            [
                Some("P-0002".into()),
                Some("P-0001".into()),
                Some("P-0001".into())
            ]
        );
        // Numbers written as text are numbers: the values sum.
        assert_eq!(
            app.view.column("qty_by_product.value").unwrap().dtype(),
            &DataType::Int64
        );
        let screen = crate::maps::closed::tests::draw(app, 150, 30);
        assert!(screen.contains("orders ▸ qty_by_product"), "{screen}");
        // An ordinary table: u counts each key, s sorts by it, p charts the values, and
        // b with a sum gives the total per key.
        hit(&mut tabs, KeyCode::Char('u'));
        assert_eq!(tabs.app().mode, crate::app::Mode::UniqueValues);
        assert!(tabs
            .app()
            .unique_values
            .values
            .contains(&("P-0001".to_string(), 3)));
        hit(&mut tabs, KeyCode::Esc);
        hit(&mut tabs, KeyCode::Char('s'));
        assert_eq!(tabs.app().sort.sorts.len(), 1);
        assert_eq!(
            column(tabs.app(), "qty_by_product.key")[1],
            Some("P-0001".into())
        );
        hit(&mut tabs, KeyCode::Char('S'));
        go_to(tabs.app(), "qty_by_product.value");
        hit(&mut tabs, KeyCode::Char('p'));
        assert_eq!(tabs.app().mode, crate::app::Mode::Plot);
        hit(&mut tabs, KeyCode::Esc);
        go_to(tabs.app(), "qty_by_product.key");
        hit(&mut tabs, KeyCode::Char('b'));
        go_to(tabs.app(), "qty_by_product.value");
        hit(&mut tabs, KeyCode::Char('a'));
        hit(&mut tabs, KeyCode::Char('B'));
        let app = tabs.app();
        assert!(app.groupby.active);
        let keys = column(app, "qty_by_product.key");
        let at = keys
            .iter()
            .position(|k| k.as_deref() == Some("P-0001"))
            .unwrap();
        let sums: Vec<String> = app
            .headers
            .iter()
            .filter(|h| h.starts_with("qty_by_product.value"))
            .map(|h| column(app, h)[at].clone().unwrap_or_default())
            .collect();
        assert_eq!(sums, ["5"], "2 + 1 + 2 in orders 1, 2 and 4");
    }

    /// Narrow columns, then wide ones, then a histogram written as a map of 40 keys
    /// (keyed by data): the columns `L` makes are far to the right.
    fn wide_orders() -> App {
        let note = "left at the door, ring twice, call first";
        let hist: Vec<String> = (0..6)
            .map(|i| {
                let pairs: Vec<String> = (0..40)
                    .map(|k| format!(r#""{}":{}"#, 5 * k, 1 + (i + k) % 4))
                    .collect();
                format!("{{{}}}", pairs.join(","))
            })
            .collect();
        let df = df! {
            "a" => [1i64, 2, 3, 4, 5, 6],
            "b" => [1i64, 2, 3, 4, 5, 6],
            "c" => [1i64, 2, 3, 4, 5, 6],
            "d" => [1i64, 2, 3, 4, 5, 6],
            "e" => [1i64, 2, 3, 4, 5, 6],
            "note" => [note; 6],
            "more" => [note; 6],
            "hist" => hist,
            "amount" => [1.5, 2.0, 3.0, 4.0, 5.0, 6.0],
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.autofit_all_columns();
        app.state.select(Some(0));
        app.state.select_column(Some(7));
        app
    }

    #[test]
    fn the_rows_tab_opens_with_its_made_column_on_screen_at_every_size() {
        use crate::maps::closed::tests::draw;
        for (w, h) in [(150, 30), (100, 25), (80, 24), (60, 20)] {
            for enter in [false, true] {
                let mut app = wide_orders();
                draw(&mut app, w, h);
                if enter {
                    // Enter on the first bar of the chart: the rows of key 0.
                    hit_app(&mut app, KeyCode::Char('p'));
                    draw(&mut app, w, h);
                    hit_app(&mut app, KeyCode::Enter);
                } else {
                    hit_app(&mut app, KeyCode::Char('L'));
                }
                let mut tab = app.new_tab.take().unwrap().app;
                let at = tab.state.selected_column().unwrap();
                assert_eq!(tab.headers[at], "hist.key", "{w}x{h}");
                let screen = draw(&mut tab, w, h);
                let header = screen.lines().nth(1).unwrap();
                assert!(
                    header.contains("hist.key"),
                    "{w}x{h} enter {enter}:\n{screen}"
                );
            }
        }
    }

    fn hit_app(app: &mut App, code: KeyCode) {
        crate::events::dispatch_viewer_key(app, &KeyEvent::new(code, KeyModifiers::NONE));
        app.checkpoint();
    }

    #[test]
    fn a_rows_tab_of_a_cut_result_says_it_is_cut_as_its_source_does() {
        use crate::maps::closed::tests::draw;
        let mut app = orders();
        app.partial = true;
        go_to(&mut app, "tags");
        let mut tabs = tabs_of(app);
        hit(&mut tabs, KeyCode::Char('L'));
        let rows = tabs.app();
        assert!(rows.partial);
        let screen = draw(rows, 150, 30);
        assert!(screen.contains("first 6 rows only"), "{screen}");
        // Its own rows tab too, and its charts and column list.
        go_to(tabs.app(), "tags.item");
        hit(&mut tabs, KeyCode::Char('p'));
        let screen = draw(tabs.app(), 150, 30);
        assert!(screen.contains("first 6 rows only"), "{screen}");
        hit(&mut tabs, KeyCode::Esc);
        hit(&mut tabs, KeyCode::Char('i'));
        let screen = draw(tabs.app(), 150, 30);
        assert!(screen.contains("first 6 rows only"), "{screen}");
    }

    /// The tab strip, the first row of the screen, `width` wide.
    fn strip(tabs: &mut Tabs, width: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
        terminal
            .draw(|frame| tabs.render(frame, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..width)
            .map(|x| buffer[(x, 0)].symbol().to_string())
            .collect()
    }

    #[test]
    fn rows_tabs_keep_their_column_readable_in_a_narrow_strip() {
        let df = df! {
            "order" => [1i64, 2],
            "tags" => [r#"["gift"]"#, r#"["rush"]"#],
            "sizes" => ["[S, M]", "[L]"],
            "qty_by_product" => [r#"{"P-1":2}"#, r#"{"P-2":1}"#],
            "qty_by_store" => [r#"{"S-1":2}"#, r#"{"S-2":1}"#],
        }
        .unwrap();
        let mut app = App::new(
            df,
            "shop_rows.csv".to_string(),
            crate::theme::default_theme(),
        );
        app.state.select(Some(0));
        let mut tabs = Tabs::new(app, "shop_rows.csv".to_string(), None);
        for name in ["tags", "sizes", "qty_by_product", "qty_by_store"] {
            tabs.select(0);
            go_to(tabs.app(), name);
            hit(&mut tabs, KeyCode::Char('L'));
        }
        assert_eq!(tabs.len(), 5);
        for width in [150u16, 100, 80, 60] {
            let line = strip(&mut tabs, width);
            let labels: Vec<&str> = line
                .split("  ")
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            assert_eq!(labels.len(), 5, "{width}: {line}");
            for (i, a) in labels.iter().enumerate() {
                for b in &labels[i + 1..] {
                    assert_ne!(a, b, "{width}: {line}");
                }
            }
            // The column, the part that tells them apart, is never what is cut first.
            if width >= 80 {
                for column in ["tags", "sizes", "qty_by_product", "qty_by_store"] {
                    assert!(line.contains(column), "{width}: {line}");
                }
            }
        }
    }

    #[test]
    fn the_rows_are_the_views_rows_in_its_order_and_hidden_columns_are_left_out() {
        let mut app = orders();
        app.add_filter("customer", "^(ana|ben)$").unwrap();
        go_to(&mut app, "amount");
        press(&mut app, 's');
        press(&mut app, 's');
        go_to(&mut app, "customer");
        press(&mut app, 'H');
        go_to(&mut app, "tags");
        let mut tabs = tabs_of(app);
        hit(&mut tabs, KeyCode::Char('L'));
        let rows = tabs.app();
        assert_eq!(
            rows.headers,
            ["order", "qty_by_product", "tags.n", "tags.item", "amount"]
        );
        // Amount high to low over ana and ben: 2 (20), 5 (12), 1 (10.5), 4 (7).
        assert_eq!(
            column(rows, "order"),
            ["2", "5", "5", "1", "1", "4"].map(|s| Some(s.to_string()))
        );
        assert_eq!(
            column(rows, "tags.item"),
            ["rush", "fragile", "gift", "gift", "rush", "gift"].map(|s| Some(s.to_string()))
        );
        assert_eq!(
            column(rows, "tags.n"),
            ["1", "1", "2", "1", "2", "1"].map(|s| Some(s.to_string()))
        );
        assert_eq!(rows.status.as_deref(), Some(" ✓ 4 rows → 6 items "));
    }

    #[test]
    fn l_says_why_on_a_plain_column_a_grouped_table_and_no_rows() {
        let mut app = orders();
        go_to(&mut app, "customer");
        press(&mut app, 'L');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✗ L opens a map or a list as rows: customer holds neither ")
        );
        assert!(app.new_tab.is_none());
        press(&mut app, 'b');
        go_to(&mut app, "amount");
        press(&mut app, 'a');
        press(&mut app, 'B');
        assert!(app.groupby.active);
        go_to(&mut app, "customer");
        press(&mut app, 'L');
        assert!(
            app.status.as_deref().unwrap().contains("grouped table"),
            "{:?}",
            app.status
        );
        press(&mut app, 'B');
        app.add_filter("customer", "nobody").unwrap();
        go_to(&mut app, "tags");
        press(&mut app, 'L');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✗ No rows in view to open as rows ")
        );
        assert!(app.new_tab.is_none());
    }

    #[test]
    fn a_map_with_one_entry_and_a_list_with_one_element_give_one_row_each() {
        let df = df! {
            "order" => [1i64, 2],
            "extra" => [r#"{"note":"rush"}"#, r#"{"note":"call first"}"#],
            "tags" => [r#"["gift"]"#, "[say \"hi\"]"],
        }
        .unwrap();
        let long_map = long(&df, &names(&df), "extra", &Source::Map).unwrap();
        assert_eq!(long_map.df.height(), 2);
        assert_eq!(
            texts(&long_map.df, "extra.value"),
            [Some("rush".into()), Some("call first".into())]
        );
        let long_list = long(&df, &names(&df), "tags", &Source::List(ListForm::Brackets)).unwrap();
        assert_eq!(
            texts(&long_list.df, "tags.item"),
            [Some("gift".into()), Some(r#"say "hi""#.into())]
        );
        assert_eq!(
            said(&long_list, &Source::List(ListForm::Brackets)),
            " ✓ 2 rows → 2 items "
        );
    }

    #[test]
    fn nested_maps_and_lists_of_maps_open_again_in_the_rows_tab() {
        let df = df! {
            "order" => [1i64, 2],
            "lines" => [
                r#"[{"sku":"A-1","qty":2},{"sku":"B-7","qty":1}]"#,
                r#"[{"sku":"A-1","qty":"3","gift":true}]"#,
            ],
            "stock" => [
                r#"{"lyon":{"A-1":4,"B-7":0},"oslo":{"A-1":1}}"#,
                r#"{"lyon":{"A-1":2}}"#,
            ],
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        go_to(&mut app, "lines");
        let mut tabs = tabs_of(app);
        hit(&mut tabs, KeyCode::Char('L'));
        // Each item is a map, its JSON text: ( opens it there.
        go_to(tabs.app(), "lines.item");
        hit(&mut tabs, KeyCode::Char('('));
        assert_eq!(
            shown(tabs.app()),
            [
                "order",
                "lines.n",
                "lines.item.qty",
                "lines.item.sku",
                "lines.item.gift",
                "stock"
            ]
        );
        let qty = tabs.app().view.column("lines.item.qty").unwrap().clone();
        assert_eq!(qty.dtype(), &DataType::Int64);
        // A map of maps: L then ( on its values; L again on a value that is a map.
        hit(&mut tabs, KeyCode::Char('['));
        go_to(tabs.app(), "stock");
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.active(), 1, "the new tab sits right after its source");
        assert_eq!(tabs.tabs()[1].title, "orders ▸ stock");
        assert_eq!(
            column(tabs.app(), "stock.key"),
            [
                Some("lyon".into()),
                Some("oslo".into()),
                Some("lyon".into())
            ]
        );
        go_to(tabs.app(), "stock.value");
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.tabs()[2].title, "orders ▸ stock ▸ stock.value");
        assert_eq!(
            column(tabs.app(), "stock.value.key"),
            ["A-1", "B-7", "A-1", "A-1"].map(|s| Some(s.to_string()))
        );
    }

    #[test]
    fn l_on_a_key_column_that_holds_maps() {
        let mut tabs = Tabs::new(map_shop(), "orders".to_string(), None);
        hit(&mut tabs, KeyCode::Char('('));
        go_to(tabs.app(), "details.shipping");
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.tabs().len(), 2);
        let rows = tabs.app();
        assert!(rows.headers.contains(&"details.shipping.key".to_string()));
        assert!(!rows.headers.contains(&"details.shipping".to_string()));
        assert_eq!(
            rows.status.as_deref(),
            Some(" ✓ 12 rows → 20 entries · 2 rows with none, kept once ")
        );
    }

    #[test]
    fn at_the_tab_cap_l_is_refused_and_says_so() {
        let mut tabs = tabs_of(orders());
        go_to(tabs.app(), "tags");
        for n in 2..=crate::tabs::MAX_TABS {
            hit(&mut tabs, KeyCode::Char('['));
            while tabs.active() != 0 {
                hit(&mut tabs, KeyCode::Char('['));
            }
            hit(&mut tabs, KeyCode::Char('L'));
            assert_eq!(tabs.len(), n);
        }
        hit(&mut tabs, KeyCode::Char('['));
        while tabs.active() != 0 {
            hit(&mut tabs, KeyCode::Char('['));
        }
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.len(), crate::tabs::MAX_TABS);
        assert_eq!(tabs.active(), 0);
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✗ 9 tabs are open: close one first (q closes a tab, P unpins it) ")
        );
    }

    #[test]
    fn a_new_result_replaces_the_source_never_the_rows_tab_and_q_closes_it() {
        let mut tabs = tabs_of(orders());
        go_to(tabs.app(), "tags");
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.active(), 1);
        // A new result replaces the live tab, the source: the rows tab stays.
        let df = df! { "x" => [1i64] }.unwrap();
        let next = App::new(df, "next.csv".to_string(), crate::theme::default_theme());
        let at = tabs.open(next, "next".to_string(), None).unwrap();
        assert_eq!(at, 0);
        assert_eq!(tabs.tabs()[1].title, "orders ▸ tags");
        // With only rows tabs and pinned ones, a result opens a new tab.
        tabs.set_pinned(0, Some(true));
        let df = df! { "y" => [1i64] }.unwrap();
        let third = App::new(df, "third.csv".to_string(), crate::theme::default_theme());
        assert_eq!(tabs.open(third, "third".to_string(), None).unwrap(), 2);
        // q q closes the rows tab (it is not pinned), and its left neighbour shows.
        tabs.select(1);
        typed(&mut tabs, "qq");
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.tabs()[0].title, "next");
    }

    #[test]
    fn the_source_changing_after_the_rows_tab_was_made_leaves_it_as_it_was() {
        let mut tabs = tabs_of(orders());
        go_to(tabs.app(), "tags");
        hit(&mut tabs, KeyCode::Char('L'));
        let before = tabs.app().view.clone();
        hit(&mut tabs, KeyCode::Char('['));
        tabs.app().add_filter("customer", "ana").unwrap();
        go_to(tabs.app(), "order");
        hit(&mut tabs, KeyCode::Char('s'));
        hit(&mut tabs, KeyCode::Char(']'));
        assert!(tabs.app().view.equals_missing(&before));
        assert_eq!(tabs.app().view.height(), 9);
    }

    #[test]
    fn l_is_no_step_of_the_source_and_the_rows_tab_has_undo_of_its_own() {
        let mut tabs = tabs_of(orders());
        go_to(tabs.app(), "tags");
        hit(&mut tabs, KeyCode::Char('L'));
        hit(&mut tabs, KeyCode::Char('['));
        assert!(
            tabs.app().history_is_empty(),
            "L changes nothing in its source"
        );
        hit(&mut tabs, KeyCode::Char(']'));
        assert!(tabs.app().history_is_empty());
        let item = at(tabs.app(), "tags.item");
        tabs.app().state.select_column(Some(item));
        tabs.app().state.select(Some(0));
        hit(&mut tabs, KeyCode::Char('*'));
        assert_eq!(tabs.app().view.height(), 3, "gift: orders 1, 4 and 5");
        hit(&mut tabs, KeyCode::Char('U'));
        assert_eq!(tabs.app().view.height(), 9);
        let key = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);
        crate::events::dispatch_viewer_key(tabs.app(), &key);
        assert_eq!(tabs.app().view.height(), 3);
    }

    #[test]
    fn l_works_from_the_column_list_and_the_key_list_too() {
        let mut tabs = tabs_of(orders());
        hit(&mut tabs, KeyCode::Char('i'));
        // order, customer, qty_by_product
        typed(&mut tabs, "jj");
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.app().mode, crate::app::Mode::Normal);
        assert_eq!(tabs.tabs()[1].title, "orders ▸ qty_by_product");
        hit(&mut tabs, KeyCode::Char('['));
        go_to(tabs.app(), "qty_by_product");
        hit(&mut tabs, KeyCode::Char('u'));
        assert_eq!(tabs.app().mode, crate::app::Mode::MapKeys);
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs.active(), 1);
        // On a line that is no map or list, the list says why and stays.
        hit(&mut tabs, KeyCode::Char('['));
        hit(&mut tabs, KeyCode::Char('i'));
        hit(&mut tabs, KeyCode::Char('L'));
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs.app().mode, crate::app::Mode::ColumnsView);
    }

    #[test]
    fn l_is_named_in_the_key_lists_bar_and_on_a_map_or_list_line_of_the_column_list() {
        use crate::maps::closed::tests::draw;
        let mut app = orders();
        go_to(&mut app, "qty_by_product");
        press(&mut app, 'u');
        for (w, h) in [(150, 30), (100, 25)] {
            let screen = draw(&mut app, w, h);
            let bar = screen.lines().last().unwrap().to_string();
            assert!(bar.contains("L  Rows"), "{w}x{h}: {bar}");
        }
        press(&mut app, 'q');
        press(&mut app, 'i');
        // order, customer, qty_by_product, tags: L on the map and the list only.
        for (down, rows) in [(0, false), (1, false), (1, true), (1, true), (1, false)] {
            for _ in 0..down {
                press(&mut app, 'j');
            }
            for (w, h) in [(150, 30), (100, 25)] {
                let screen = draw(&mut app, w, h);
                let bar = screen.lines().last().unwrap().to_string();
                assert_eq!(bar.contains("L  Rows"), rows, "{w}x{h}: {bar}");
            }
        }
    }

    /// `L` on 100,000 rows of five entries each, through `App::rows_tab` (the read, the
    /// typed key and value columns, the other columns repeated, widths), in release.
    /// `cargo test --release rows_timing -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn rows_timing() {
        let rows = 100_000;
        let maps: Vec<String> = (0..rows)
            .map(|i| {
                let pairs: Vec<String> = (0..5)
                    .map(|j| format!(r#""P-{:04}":"{}""#, (i * 7 + j * 13) % 3000, (i + j) % 9))
                    .collect();
                format!("{{{}}}", pairs.join(","))
            })
            .collect();
        let df = df! {
            "order" => (0..rows as i64).collect::<Vec<_>>(),
            "customer" => (0..rows).map(|i| format!("c{}", i % 500)).collect::<Vec<_>>(),
            "qty_by_product" => maps,
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        let start = std::time::Instant::now();
        let tab = app.rows_tab(2).unwrap();
        let took = start.elapsed();
        println!("L on {rows} rows x 5 entries: {took:?}");
        assert_eq!(tab.app.view.height(), rows * 5);
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    }
}
