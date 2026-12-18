//! Working with a closed map: a column command on it asks which key, and `p` draws its
//! keys.
//!
//! `f`, `s` and `b` pressed on a closed map open its key list to pick one key
//! ([`super::Pick`]); the key's column is then made (or shown) beside the map, the
//! cursor goes to it, and the command runs there as on any column, so the filter, the
//! sort or the group has a name on screen. `p` draws one bar per key
//! ([`crate::plot::keys`]): the share of the rows of the view that have it, or with
//! `Tab` the sum of each key's numbers. A map keyed by data is not drawn as bars: its
//! keys are data, thousands of them, and its rows view is a later piece of work.

use super::read::MapRead;
use super::{KeyType, Pick, Then};
use crate::app::{App, Mode};
use crate::plot::data::{KeyBar, KeyBars};
use polars::prelude::*;
use rayon::prelude::*;

impl App {
    /// `f`, `s` or `b` on the cursor's column: when it is a closed map, its key list
    /// opens to pick the key the command runs on, and this returns true. False (the
    /// command runs on the column itself) for any other column, on a grouped table, and
    /// when the command takes back what was done to the map itself: `s` on a map sorted
    /// by its text, `b` on a map marked as a group key.
    pub fn pick_on_map(&mut self, pick: Pick) -> bool {
        let Some(col) = self.state.selected_column() else {
            return false;
        };
        if self.groupby.active || !self.is_map_column(col) {
            return false;
        }
        let undoing = match pick {
            Pick::Sort => self.sort.sorts.iter().any(|(c, _)| *c == col),
            Pick::Group => self.groupby.keys.contains(&col),
            Pick::Filter => false,
        };
        if undoing {
            return false;
        }
        self.open_key_picker(col, pick);
        true
    }

    /// The key `key` of the map column `map_col` was picked for `pick`: its column is
    /// shown beside the map, the cursor goes to it, and the command runs there.
    pub fn run_on_key(&mut self, map_col: usize, pick: Pick, key: &str) {
        self.map_keys = None;
        self.mode = Mode::Normal;
        let Some(col) = self.add_key_column(map_col, key) else {
            return;
        };
        self.state.select_column(Some(col));
        match pick {
            Pick::Filter => {
                self.mode = Mode::Filter;
                self.filter.query = String::new();
                self.filter.col = Some(col);
                self.pick_step(map_col);
            }
            Pick::Sort => self.sort_by_column(),
            Pick::Group => self.toggle_groupby_key(),
        }
    }

    /// `p` on a closed map: a bar per key, the share of the rows of the view with it.
    pub fn chart_map(&mut self, col: usize) {
        let Some(name) = self.headers.get(col).cloned() else {
            return;
        };
        if self.view.height() == 0 {
            self.status = Some(" ✗ No rows to chart ".to_string());
            return;
        }
        let Some(read) = self.map_read(col, Then::Chart) else {
            return;
        };
        if read.by_data {
            self.status = Some(format!(
                " ✗ {name} is keyed by data ({} keys): no bar per key; a view of its rows comes later ",
                crate::app::group_digits(&read.keys.len().to_string())
            ));
            return;
        }
        self.plot.open(crate::plot::Kind::Keys { map: name });
        self.mode = Mode::Plot;
        self.chart_map_keys();
    }

    /// The keys of the map column `col` over the rows of the view, from what its reader
    /// keeps: the rows with each, the sum of a key that holds numbers, the first row.
    /// A key no row of the view has is left out.
    pub fn key_bars(&self, col: usize) -> Result<KeyBars, String> {
        let name = self.headers.get(col).cloned().unwrap_or_default();
        let read = self
            .maps
            .reads
            .get(&name)
            .ok_or_else(|| format!("{name} is not read yet"))?;
        let ids = self
            .view_row_ids()
            .ok_or_else(|| "A grouped table has no maps to count: B ungroups".to_string())?;
        let mut keys = bars_of(read, &ids);
        // A kind picked with `t` on a key's column counts over the guess.
        for bar in &mut keys {
            if let Some(kind) = self.info.chosen.get(&self.key_line_name(col, &bar.key)) {
                bar.id = *kind == crate::kind::Kind::Id;
            }
        }
        Ok(KeyBars {
            map: name,
            rows: ids.len(),
            keys,
        })
    }

    /// Before a key or a frame of a chart of a map's keys: counts them again when the
    /// view changed since they were counted.
    pub fn chart_map_keys(&mut self) {
        let version = self.view_version;
        let Some(map) = self
            .plot
            .chart
            .as_ref()
            .and_then(|c| c.keys_wanted(version))
        else {
            return;
        };
        let bars = match self.headers.iter().position(|h| *h == map) {
            Some(col) => self.key_bars(col),
            None => Err(format!("{map} is not in this table")),
        };
        if let Some(chart) = self.plot.chart.as_mut() {
            chart.set_keys(bars, version);
        }
    }

    /// Keeps the rows whose map (the column `map_col`) has `key`: its column is shown
    /// beside the map and filtered with `has`.
    pub fn keep_rows_with_key(&mut self, map_col: usize, key: &str) {
        let Some(col) = self.add_key_column(map_col, key) else {
            return;
        };
        let name = self.headers[col].clone();
        self.status = Some(match self.add_filter(&name, "has") {
            Ok(()) => {
                let rows = self.view.height();
                format!(
                    " ✓ {name} has: {} {} ",
                    crate::app::group_digits(&rows.to_string()),
                    if rows == 1 { "row" } else { "rows" }
                )
            }
            Err(e) => format!(" ✗ {e} "),
        });
    }
}

/// The sum of a column of whole numbers, exactly: as `i128`, which no sum of `u64` or
/// `i64` values of a table can overflow. `None` for any other column.
fn exact_sum(series: &Series) -> Option<i128> {
    let dtype = series.dtype();
    if dtype.is_unsigned_integer() {
        let values = series.cast(&DataType::UInt64).ok()?;
        Some(
            values
                .u64()
                .ok()?
                .into_iter()
                .flatten()
                .map(i128::from)
                .sum(),
        )
    } else if dtype.is_signed_integer() {
        let values = series.cast(&DataType::Int64).ok()?;
        Some(
            values
                .i64()
                .ok()?
                .into_iter()
                .flatten()
                .map(i128::from)
                .sum(),
        )
    } else {
        None
    }
}

/// The bars of every key over the rows `ids` of the table, in that order: the most
/// rows first, then by name. A key of numbers has its sum, and says whether the kind
/// guess calls it an id, as it would its column.
fn bars_of(read: &MapRead, ids: &[IdxSize]) -> Vec<KeyBar> {
    let idx = IdxCa::from_vec("rows".into(), ids.to_vec());
    let mut bars: Vec<KeyBar> = read
        .keys
        .par_iter()
        .zip(read.columns.par_iter())
        .filter_map(|((key, _), column)| {
            let taken = column.take(&idx).ok()?;
            let rows = taken.len() - taken.null_count();
            if rows == 0 {
                return None;
            }
            let kind = KeyType::of(&taken);
            let series = taken.as_materialized_series();
            let number = kind == KeyType::Number;
            let exact = number.then(|| exact_sum(series)).flatten();
            let sum = match (number, exact) {
                (true, Some(whole)) => Some(whole as f64),
                (true, None) => series
                    .cast(&DataType::Float64)
                    .ok()
                    .and_then(|s| s.f64().ok().and_then(|ca| ca.sum())),
                _ => None,
            };
            let id = number && crate::kind::guess(series, key, false) == crate::kind::Kind::Id;
            let first = series
                .is_not_null()
                .into_iter()
                .position(|v| v == Some(true));
            Some(KeyBar {
                key: key.clone(),
                kind,
                rows,
                sum,
                exact,
                id,
                first,
            })
        })
        .collect();
    bars.sort_by(|a, b| b.rows.cmp(&a.rows).then_with(|| a.key.cmp(&b.key)));
    bars
}

#[cfg(test)]
mod tests {
    use super::super::fold::tests::{at, go_to, press, shop, shown};
    use super::*;
    use crate::plot::Kind as Chart;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// A key as the event loop takes it, with the step it makes for `U`.
    fn key(app: &mut App, code: KeyCode) {
        crate::events::dispatch_viewer_key(app, &KeyEvent::new(code, KeyModifiers::NONE));
        app.checkpoint();
    }

    fn type_in(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, c);
        }
    }

    /// The whole screen, drawn as the app draws it.
    fn draw(app: &mut App, w: u16, h: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, app, area);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn chart_kind(app: &App) -> Option<Chart> {
        app.plot.chart.as_ref().map(|c| c.kind.clone())
    }

    #[test]
    fn f_on_a_closed_map_asks_which_key_and_filters_on_its_column_beside_the_map() {
        let mut app = shop();
        press(&mut app, 'f');
        assert_eq!(app.mode, Mode::MapKeys);
        let list = app.map_keys.as_ref().unwrap();
        assert_eq!(list.pick, Some(Pick::Filter));
        assert!(app.is_typing(), "the picker is typed into at once");
        // Typing narrows; j and k are letters here.
        type_in(&mut app, "coup");
        assert_eq!(
            app.map_keys.as_ref().unwrap().current().unwrap().key,
            "coupon"
        );
        let screen = draw(&mut app, 120, 24);
        assert!(
            screen.contains("Filter on which key of details"),
            "{screen}"
        );
        assert!(screen.contains("Enter  Filter on it"), "{screen}");
        key(&mut app, KeyCode::Enter);
        // The prompt is the usual one, on the key's column, drawn after the map.
        assert_eq!(app.mode, Mode::Filter);
        let coupon = at(&app, "details.coupon");
        assert_eq!(app.filter.col, Some(coupon));
        assert_eq!(app.state.selected_column(), Some(coupon));
        assert_eq!(
            shown(&app),
            ["order", "details", "details.coupon", "customer"]
        );
        let screen = draw(&mut app, 120, 24);
        assert!(
            screen.contains("Filter details.coupon: _   (has, no,"),
            "{screen}"
        );
        assert!(
            screen.contains("and a number; or paste a list)"),
            "{screen}"
        );
        type_in(&mut app, "has");
        // The rows the filter keeps, as it is typed.
        assert_eq!(app.view.height(), 1);
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            app.filter.filters,
            [("details.coupon".to_string(), "!= (null)".to_string())]
        );
        assert_eq!(app.filter_text("details.coupon", "!= (null)"), "has");
        let screen = draw(&mut app, 120, 24);
        assert!(screen.contains("Filter details.coupon: has"), "{screen}");
    }

    #[test]
    fn has_and_no_are_words_for_not_empty_and_empty_on_a_key_column_only() {
        let mut app = shop();
        app.add_key_column(1, "gift wrap");
        let name = "details[\"gift wrap\"]";
        app.add_filter(name, "no").unwrap();
        assert_eq!(app.filter.filters[0].1, "= (null)");
        assert_eq!(app.view.height(), 8);
        assert_eq!(app.filter_text(name, "= (null)"), "no");
        app.filter.filters.clear();
        app.add_filter(name, " has ").unwrap();
        assert_eq!(app.view.height(), 4);
        // On any other column `has` is a text to look for, as it always was.
        app.filter.filters.clear();
        app.add_filter("customer", "has").unwrap();
        assert_eq!(app.filter.filters[0].1, "has");
        assert_eq!(app.view.height(), 0);
        assert_eq!(app.filter_text("customer", "= (null)"), "= (null)");
    }

    #[test]
    fn a_filter_made_through_the_picker_is_one_step_for_undo_and_redo() {
        let mut app = shop();
        press(&mut app, 'f');
        type_in(&mut app, "gift w");
        key(&mut app, KeyCode::Enter);
        type_in(&mut app, "= yes");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.view.height(), 2);
        let made = app.headers.len();
        press(&mut app, 'U');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ undid: column details[\"gift wrap\"], filter details[\"gift wrap\"] = yes ")
        );
        assert!(app.filter.filters.is_empty());
        assert_eq!(app.headers.len(), made - 1);
        assert_eq!(shown(&app), ["order", "details", "customer"]);
        press(&mut app, 'r');
        assert_eq!(app.view.height(), 2);
        assert_eq!(app.headers.len(), made);
        assert_eq!(
            shown(&app),
            ["order", "details", "details[\"gift wrap\"]", "customer"]
        );
    }

    #[test]
    fn esc_leaves_the_picker_with_nothing_changed() {
        let mut app = shop();
        press(&mut app, 's');
        type_in(&mut app, "tot");
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.map_keys.is_none());
        assert!(app.sort.sorts.is_empty());
        assert_eq!(app.headers.len(), 3);
        assert!(app.history_is_empty());
    }

    #[test]
    fn s_and_b_on_a_closed_map_sort_and_group_by_the_picked_key() {
        let mut app = shop();
        press(&mut app, 's');
        type_in(&mut app, "total");
        key(&mut app, KeyCode::Enter);
        let total = at(&app, "details.total");
        assert_eq!(
            app.sort.sorts,
            [(total, crate::app::SortDirection::Ascending)]
        );
        assert_eq!(app.state.selected_column(), Some(total));
        // As s sorts any column: the empty cell (the empty map) first, then 5.25.
        let order = app.view.column("order").unwrap().i64().unwrap();
        assert_eq!((order.get(0), order.get(1)), (Some(12), Some(5)));
        // s again on the map asks again; the same key goes the other way, as s does.
        go_to(&mut app, "details");
        press(&mut app, 's');
        type_in(&mut app, "total");
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            app.sort.sorts,
            [(total, crate::app::SortDirection::Descending)]
        );
        assert_eq!(app.headers.len(), 4, "the key's column is made once");

        go_to(&mut app, "details");
        press(&mut app, 'b');
        type_in(&mut app, "chan");
        key(&mut app, KeyCode::Enter);
        let channel = at(&app, "details.channel");
        assert_eq!(app.groupby.keys, [channel]);
        go_to(&mut app, "order");
        press(&mut app, 'a');
        press(&mut app, 'B');
        assert!(app.groupby.active);
        // web, app, store and the empty map's group.
        assert_eq!(app.view.height(), 4);
        // Grouped, nothing asks which key: f is the filter of the column under the cursor.
        press(&mut app, 'f');
        assert_eq!(app.mode, Mode::Filter);
    }

    #[test]
    fn the_picker_counts_the_rows_of_a_filtered_view_and_a_view_of_none() {
        let mut app = shop();
        app.add_filter("customer", "^(ana|cai)$").unwrap();
        press(&mut app, 'f');
        let screen = draw(&mut app, 120, 24);
        // Ana's map has gift wrap, Cai's a coupon: 6 keys in these 2 rows.
        assert!(screen.contains("6 keys · 2 rows with a map"), "{screen}");
        // Narrowed to no key: Enter says so and the list stays.
        type_in(&mut app, "zzz");
        key(&mut app, KeyCode::Enter);
        assert!(app.status.as_deref().unwrap().contains("No key of details"));
        assert_eq!(app.mode, Mode::MapKeys);
        key(&mut app, KeyCode::Esc);
        // No row left: no map to see in the view, so f is the usual prompt; p says why.
        app.add_filter("customer", "nobody").unwrap();
        press(&mut app, 'f');
        assert_eq!(app.mode, Mode::Filter);
        key(&mut app, KeyCode::Esc);
        press(&mut app, 'p');
        assert_eq!(app.status.as_deref(), Some(" ✗ No rows to chart "));
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn p_on_a_closed_map_draws_a_bar_per_key_and_tab_the_sums_of_number_keys() {
        let mut app = shop();
        press(&mut app, 'p');
        assert_eq!(app.mode, Mode::Plot);
        assert_eq!(
            chart_kind(&app),
            Some(Chart::Keys {
                map: "details".into()
            })
        );
        let bars = app.key_bars(1).unwrap();
        let keys: Vec<(&str, usize, &str)> = bars
            .keys
            .iter()
            .map(|k| (k.key.as_str(), k.rows, k.kind.word()))
            .collect();
        assert_eq!(
            keys,
            [
                ("channel", 11, "text"),
                ("items", 11, "number"),
                ("total", 11, "number"),
                ("shipping", 10, "map"),
                ("gift wrap", 4, "text"),
                ("coupon", 1, "text"),
                ("gift_note", 1, "text"),
            ]
        );
        assert_eq!(bars.keys[1].sum, Some(30.0));
        assert_eq!(bars.keys[0].sum, None);
        let screen = draw(&mut app, 120, 30);
        assert!(
            screen.contains("keys of details · share of rows with each · 12 rows · 7 keys"),
            "{screen}"
        );
        let channel = screen.lines().find(|l| l.contains("channel")).unwrap();
        assert!(
            channel.contains("11") && channel.contains("91.7%"),
            "{channel}"
        );
        key(&mut app, KeyCode::Tab);
        let screen = draw(&mut app, 120, 30);
        assert!(
            screen.contains("sums of 2 keys of details · 5 left out: not numbers · 12 rows"),
            "{screen}"
        );
        // By their sum: total (386.29) before items (30).
        let total = screen.lines().position(|l| l.contains("│ total")).unwrap();
        let items = screen.lines().position(|l| l.contains("│ items")).unwrap();
        assert!(total < items, "{screen}");
        assert!(!screen.contains("│ channel"), "{screen}");
    }

    #[test]
    fn enter_on_a_key_bar_charts_the_key_and_esc_goes_back_to_the_keys_then_closes() {
        let mut app = shop();
        press(&mut app, 'p');
        key(&mut app, KeyCode::Char('G'));
        key(&mut app, KeyCode::Char('k'));
        key(&mut app, KeyCode::Char('k'));
        key(&mut app, KeyCode::Enter);
        // gift wrap: text, so bars; its column is made beside the map, the cursor stays.
        assert_eq!(
            chart_kind(&app),
            Some(Chart::Bars {
                col: "details[\"gift wrap\"]".into()
            })
        );
        assert_eq!(
            shown(&app),
            ["order", "details", "details[\"gift wrap\"]", "customer"]
        );
        assert_eq!(app.state.selected_column(), Some(1));
        key(&mut app, KeyCode::Esc);
        assert!(matches!(chart_kind(&app), Some(Chart::Keys { .. })));
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.plot.chart.is_none());
        // A key of numbers is drawn as p draws its column.
        press(&mut app, 'p');
        key(&mut app, KeyCode::Char('g'));
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Enter);
        // total: amounts with cents, a measure, so a histogram.
        assert_eq!(
            chart_kind(&app),
            Some(Chart::Histogram {
                col: "details.total".into()
            })
        );
    }

    #[test]
    fn enter_on_a_key_that_holds_maps_draws_its_keys_over_the_outer_ones() {
        let mut app = shop();
        press(&mut app, 'p');
        // channel, items, total, shipping.
        for _ in 0..3 {
            key(&mut app, KeyCode::Char('j'));
        }
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            chart_kind(&app),
            Some(Chart::Keys {
                map: "details.shipping".into()
            })
        );
        let shipping = at(&app, "details.shipping");
        let keys: Vec<String> = app
            .key_bars(shipping)
            .unwrap()
            .keys
            .into_iter()
            .map(|k| k.key)
            .collect();
        assert_eq!(keys, ["days", "method"]);
        key(&mut app, KeyCode::Esc);
        assert_eq!(
            chart_kind(&app),
            Some(Chart::Keys {
                map: "details".into()
            })
        );
    }

    #[test]
    fn f_on_a_key_bar_keeps_the_rows_with_the_key_and_o_goes_to_the_first() {
        let mut app = shop();
        press(&mut app, 'p');
        key(&mut app, KeyCode::Char('G'));
        key(&mut app, KeyCode::Char('o'));
        // gift_note is in order 9 only.
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.state.selected(), Some(8));
        press(&mut app, 'p');
        key(&mut app, KeyCode::Char('G'));
        key(&mut app, KeyCode::Char('f'));
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.filter.filters,
            [("details.gift_note".to_string(), "!= (null)".to_string())]
        );
        assert_eq!(app.view.height(), 1);
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ details.gift_note has: 1 row ")
        );
        assert_eq!(
            shown(&app),
            ["order", "details", "details.gift_note", "customer"]
        );
        // v and b draw two columns; the keys are not one.
        press(&mut app, 'p');
        key(&mut app, KeyCode::Char('v'));
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("Enter charts the key"));
    }

    #[test]
    fn a_map_keyed_by_data_is_not_drawn_as_bars() {
        let maps: Vec<String> = (0..50)
            .map(|i| format!(r#"{{"P-{:04}":1,"P-{:04}":2}}"#, i, i + 50))
            .collect();
        let df = df! { "qty" => maps }.unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        press(&mut app, 'p');
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.status.as_deref(),
            Some(" ✗ qty is keyed by data (100 keys): no bar per key; a view of its rows comes later ")
        );
    }

    #[test]
    fn a_map_of_one_key_and_a_key_that_is_never_set() {
        let df = df! {
            "extra" => [r#"{"note":"rush","promo":null}"#, r#"{"note":"gift"}"#, "{}"],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        press(&mut app, 'p');
        // promo never has a value: no bar.
        let bars = app.key_bars(0).unwrap();
        assert_eq!(bars.keys.len(), 1);
        assert_eq!((bars.keys[0].key.as_str(), bars.keys[0].rows), ("note", 2));
        key(&mut app, KeyCode::Esc);
        // The picker lists it, and has finds no row.
        press(&mut app, 'f');
        type_in(&mut app, "promo");
        key(&mut app, KeyCode::Enter);
        type_in(&mut app, "has");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.view.height(), 0);
    }

    #[test]
    fn the_key_list_has_a_type_column_and_p_and_f_on_a_key() {
        let mut app = shop();
        press(&mut app, 'u');
        let screen = draw(&mut app, 120, 24);
        let line = |name: &str| {
            screen
                .lines()
                .find(|l| l.contains(name))
                .unwrap()
                .to_string()
        };
        assert!(line("Most common").contains("Type"), "{screen}");
        assert!(line("shipping").contains("map"), "{screen}");
        assert!(line("items").contains("number"), "{screen}");
        assert!(line("gift wrap").contains("text"), "{screen}");
        assert!(screen.contains("p  Chart"), "{screen}");
        // p charts the key under the cursor; closing it goes back to the list.
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Char('p'));
        assert_eq!(app.mode, Mode::Plot);
        assert!(
            matches!(chart_kind(&app), Some(Chart::Histogram { col } | Chart::Bars { col }) if col == "details.items")
        );
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::MapKeys);
        // f filters on the key under the cursor, through the usual prompt.
        key(&mut app, KeyCode::Char('f'));
        assert_eq!(app.mode, Mode::Filter);
        assert_eq!(app.filter.col, Some(at(&app, "details.items")));
        assert!(app.map_keys.is_none());
    }

    #[test]
    fn a_filter_from_a_key_chart_opened_from_the_list_closes_the_list_too() {
        let mut app = shop();
        press(&mut app, 'u');
        key(&mut app, KeyCode::Char('p'));
        // Enter on a bar of channel keeps its value.
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.map_keys.is_none());
        assert_eq!(app.filter.filters.len(), 1);
        assert_eq!(app.filter.filters[0].0, "details.channel");
    }

    #[test]
    fn the_row_card_shows_a_map_key_by_key_and_enter_goes_to_a_keys_column() {
        let mut app = shop();
        press(&mut app, 'K');
        let screen = draw(&mut app, 150, 30);
        let card: Vec<&str> = screen
            .lines()
            .map(|l| l.rsplit('│').nth(1).unwrap_or("").trim_end())
            .filter(|l| !l.is_empty())
            .collect();
        // Row 1, its keys in the order of the table (the most common first), the
        // shipping map indented once more.
        let row = card
            .iter()
            .position(|l| l.starts_with("details"))
            .unwrap_or_else(|| panic!("{screen}"));
        assert!(card[row].contains("{5 keys}"), "{screen}");
        let keys: Vec<String> = card[row + 1..row + 8]
            .iter()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        assert_eq!(
            keys,
            [
                "channel web",
                "items 2",
                "total 12.50",
                "shipping {2 keys}",
                "days 2",
                "method post",
                "gift wrap yes",
            ]
        );
        // Enter on a key's line: its column, beside the map.
        let card = app.row_card.as_mut().unwrap();
        card.select(row + 3);
        key(&mut app, KeyCode::Enter);
        let total = at(&app, "details.total");
        assert_eq!(app.state.selected_column(), Some(total));
        assert_eq!(
            shown(&app),
            ["order", "details", "details.total", "customer"]
        );
        assert_eq!(app.mode, Mode::Normal);
        // The card stays beside the table; back to it, a nested key: its own column,
        // named by its path.
        assert!(app.row_card.is_some());
        app.mode = Mode::RowCard;
        draw(&mut app, 150, 30);
        let card = app.row_card.as_mut().unwrap();
        card.select(row + 6);
        key(&mut app, KeyCode::Enter);
        let method = at(&app, "details.shipping.method");
        assert_eq!(app.state.selected_column(), Some(method));
        // l opens a key's value.
        app.mode = Mode::RowCard;
        draw(&mut app, 150, 30);
        app.row_card.as_mut().unwrap().select(row + 4);
        key(&mut app, KeyCode::Char('l'));
        assert_eq!(app.mode, Mode::ValueView);
        assert!(app
            .value_view
            .as_ref()
            .unwrap()
            .title
            .starts_with("details.shipping · row 1"));
        assert_eq!(app.value_view_path, ["shipping".to_string()]);
        // c on a line there makes the key under it a column: the path from the map.
        draw(&mut app, 150, 30);
        key(&mut app, KeyCode::Char('c'));
        assert!(
            app.headers.contains(&"details.shipping.days".to_string()),
            "{:?} {:?}",
            app.status,
            app.headers
        );
    }

    #[test]
    fn a_json_list_too_long_for_its_cell_says_how_many_items_it_has() {
        let df = df! {
            "order" => [1i64, 2],
            "tags" => [r#"["gift","rush","fragile","oversize"]"#, r#"["gift"]"#],
            "details" => [r#"{"tags":["a","b","c"],"n":1}"#, r#"{"n":2}"#],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.column_widths[1] = 14;
        app.column_widths[2] = 30;
        let screen = draw(&mut app, 80, 10);
        assert!(screen.contains("[4 items]"), "{screen}");
        assert!(screen.contains(r#"["gift"]"#), "{screen}");
        assert!(screen.contains("tags: [3 items] · n: 1"), "{screen}");
    }

    /// A table of one map column `m` holding `maps`, the cursor on it.
    fn maps_of(maps: &[&str]) -> App {
        let df = df! { "m" => maps }.unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        app
    }

    /// The screen drawn as the app draws it, as a buffer, for its colours.
    fn buffer(app: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, app, area);
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn the_picker_puts_the_key_named_as_typed_first_then_keys_that_start_with_it() {
        let rows = [
            r#"{"subtotal":1,"total":2}"#,
            r#"{"subtotal":1}"#,
            r#"{"subtotal":1,"total":3}"#,
        ];
        // s, `total`, Enter: total, not subtotal (more rows).
        let mut app = maps_of(&rows);
        press(&mut app, 's');
        type_in(&mut app, "total");
        key(&mut app, KeyCode::Enter);
        let total = at(&app, "m.total");
        assert_eq!(app.sort.sorts[0].0, total);
        // f and b the same way; case does not count.
        let mut app = maps_of(&rows);
        press(&mut app, 'f');
        type_in(&mut app, "TOTAL");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.col, Some(at(&app, "m.total")));
        // The name as typed, then names that start with it, then the others; the most
        // rows first inside each.
        let mut app = maps_of(&[
            r#"{"order_id":1,"paid":1,"idle":1,"id":1}"#,
            r#"{"order_id":2,"paid":1,"idle":1}"#,
            r#"{"order_id":3,"paid":1,"identity":1}"#,
            r#"{"order_id":4}"#,
        ]);
        press(&mut app, 'b');
        type_in(&mut app, "Id");
        let list = app.map_keys.as_ref().unwrap();
        let (text, _) = list.markdown();
        let keys: Vec<&str> = text
            .lines()
            .skip(2)
            .map(|l| l.split('|').nth(1).unwrap().trim())
            .collect();
        assert_eq!(keys, ["id", "idle", "identity", "order_id", "paid"]);
        // The same order in the key list's own `/`.
        let mut app = maps_of(&rows);
        press(&mut app, 'u');
        key(&mut app, KeyCode::Char('/'));
        type_in(&mut app, "total");
        assert_eq!(
            app.map_keys.as_ref().unwrap().current().unwrap().key,
            "total"
        );
    }

    #[test]
    fn esc_from_a_key_chart_opened_from_a_key_that_holds_maps_goes_back_to_the_list() {
        let mut app = shop();
        press(&mut app, 'u');
        // channel, items, total, shipping.
        for _ in 0..3 {
            key(&mut app, KeyCode::Char('j'));
        }
        key(&mut app, KeyCode::Char('p'));
        assert_eq!(
            chart_kind(&app),
            Some(Chart::Keys {
                map: "details.shipping".into()
            })
        );
        // Enter on days: its histogram over the keys of shipping.
        key(&mut app, KeyCode::Enter);
        assert!(matches!(
            chart_kind(&app),
            Some(Chart::Histogram { col } | Chart::Bars { col }) if col == "details.shipping.days"
        ));
        key(&mut app, KeyCode::Esc);
        assert!(matches!(chart_kind(&app), Some(Chart::Keys { .. })));
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::MapKeys);
        assert!(app.map_keys.is_some());
    }

    /// Sums below zero, a long name, an id and a text.
    fn odd() -> App {
        maps_of(&[
            r#"{"sale":50,"returns":-10,"adjustments_after_the_quarter_closed":-200,"order_id":1001,"note":"x"}"#,
            r#"{"sale":35,"returns":-20,"adjustments_after_the_quarter_closed":-400,"order_id":1002}"#,
            r#"{"sale":0,"order_id":1003}"#,
        ])
    }

    #[test]
    fn the_sums_view_reads_right_with_sums_below_zero_and_an_id() {
        let mut app = odd();
        press(&mut app, 'p');
        key(&mut app, KeyCode::Tab);
        let screen = draw(&mut app, 120, 24);
        let lines: Vec<&str> = screen.lines().collect();
        let line = |name: &str| {
            *lines
                .iter()
                .find(|l| l.contains(&format!("│ {name}")))
                .unwrap_or_else(|| panic!("no {name}: {screen}"))
        };
        assert!(line("sale").contains("85"), "{screen}");
        assert!(line("returns").contains("-30"), "{screen}");
        assert!(line("adjustments").contains("-600"), "{screen}");
        // The largest sum first, the smallest last.
        let order: Vec<usize> = ["sale", "returns", "adjustments"]
            .iter()
            .map(|n| {
                lines
                    .iter()
                    .position(|l| l.contains(&format!("│ {n}")))
                    .unwrap()
            })
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{screen}");
        // A sum below zero: no share anywhere, and the readout gives the sum alone.
        assert!(!screen.contains('%'), "{screen}");
        assert!(!screen.contains("of the sum"), "{screen}");
        assert!(
            screen.contains("sale   sum 85 · 3 rows with it"),
            "{screen}"
        );
        // The id is left out, and counted with the text.
        assert!(!screen.contains("│ order_id"), "{screen}");
        assert!(
            screen.contains("2 left out: not numbers or ids"),
            "{screen}"
        );
        // The bar of a sum below zero: as long as its size says, in the warning colour.
        let buf = buffer(&mut app, 120, 24);
        let y = lines
            .iter()
            .position(|l| l.contains("│ adjustments"))
            .unwrap() as u16;
        let bar: Vec<ratatui::style::Color> = (0..120)
            .map(|x| &buf[(x, y)])
            .filter(|c| c.symbol() == "█")
            .map(|c| c.fg)
            .collect();
        assert!(!bar.is_empty(), "{screen}");
        assert!(bar.iter().all(|c| *c == app.theme.warn), "{bar:?}");
        let returns = lines.iter().position(|l| l.contains("│ returns")).unwrap() as u16;
        let width = |y: u16| (0..120).filter(|x| buf[(*x, y)].symbol() == "█").count();
        assert!(width(y) > width(returns), "{screen}");
    }

    #[test]
    fn a_sum_of_whole_numbers_has_every_digit() {
        // 3 × 9,007,199,254,740,993: past 2^53, where a float loses the last digits.
        let big = r#"{"units":9007199254740993,"n":1}"#;
        let mut app = maps_of(&[big, big, big]);
        press(&mut app, 'p');
        key(&mut app, KeyCode::Tab);
        let screen = draw(&mut app, 120, 24);
        let units = screen.lines().find(|l| l.contains("│ units")).unwrap();
        assert!(units.contains("27,021,597,764,222,979"), "{screen}");
        assert!(screen.contains("sum 27,021,597,764,222,979 · "), "{screen}");
    }

    #[test]
    fn the_sums_view_gives_shares_only_when_every_sum_is_above_zero() {
        // One sum below zero among two above: no share reads >99.9%.
        let mut app = maps_of(&[
            r#"{"sale":50,"fee":5,"refund":-1}"#,
            r#"{"sale":45,"fee":5}"#,
        ]);
        press(&mut app, 'p');
        key(&mut app, KeyCode::Tab);
        let screen = draw(&mut app, 100, 25);
        assert!(!screen.contains('%'), "{screen}");
        // All above zero: shares of the total, and the readout says so.
        let mut app = maps_of(&[r#"{"sale":75,"fee":25}"#, r#"{"sale":0}"#]);
        press(&mut app, 'p');
        key(&mut app, KeyCode::Tab);
        let screen = draw(&mut app, 100, 25);
        assert!(
            screen.contains("sum 75 · 75.0% of the sum · 2 rows with it"),
            "{screen}"
        );
        assert!(screen.contains("25.0%"), "{screen}");
    }

    #[test]
    fn the_sums_title_always_says_how_many_keys_are_left_out() {
        for (w, h) in [(80, 24), (100, 25)] {
            let mut app = shop();
            press(&mut app, 'p');
            key(&mut app, KeyCode::Tab);
            let screen = draw(&mut app, w, h);
            let title = screen.lines().find(|l| l.contains("details")).unwrap();
            assert!(
                title.contains("5 left out: not numbers"),
                "{w}x{h}: {screen}"
            );
        }
        // A long map name gives way first.
        let long = "details_of_the_order_as_the_shop_sent_them_with_every_field";
        let df = df! { long => [r#"{"a":1,"b":"x","c":"y"}"#, r#"{"a":2}"#] }.unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        press(&mut app, 'p');
        key(&mut app, KeyCode::Tab);
        let screen = draw(&mut app, 80, 24);
        let title = screen.lines().find(|l| l.contains("details_of")).unwrap();
        assert!(title.contains("2 left out: not numbers"), "{screen}");
    }

    #[test]
    fn m_and_y_copy_the_keys_chart_as_it_is_drawn() {
        let mut app = shop();
        press(&mut app, 'p');
        draw(&mut app, 120, 30);
        let copy = |app: &mut App, c: char| {
            let k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
            match app.plot.handle_key(&k, &app.view, app.view_version) {
                crate::plot::Outcome::Copy { text, what } => (text, what),
                other => panic!("{other:?}"),
            }
        };
        let (text, what) = copy(&mut app, 'M');
        assert_eq!(what, "7 keys as a Markdown table");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "| key of details | type | rows | share of rows |");
        assert_eq!(lines[2], "| channel | text | 11 | 91.7% |");
        assert_eq!(lines.len(), 9);
        let (text, what) = copy(&mut app, 'Y');
        assert!(what.starts_with("the chart as text"), "{what}");
        assert!(text.contains("keys of details"), "{text}");
        assert!(text.contains("gift_note"), "{text}");
        // In the sums: the number keys and their sums, shares of a total above zero.
        key(&mut app, KeyCode::Tab);
        let (text, what) = copy(&mut app, 'M');
        assert_eq!(what, "2 keys as a Markdown table");
        assert!(text.contains("| total | 386.29 |"), "{text}");
        assert!(text.contains("| items | 30 |"), "{text}");
    }

    #[test]
    fn esc_at_the_prompt_after_the_picker_takes_the_new_column_away() {
        let mut app = shop();
        press(&mut app, 'f');
        type_in(&mut app, "gift");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Filter);
        assert_eq!(
            shown(&app),
            ["order", "details", "details[\"gift wrap\"]", "customer"]
        );
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(shown(&app), ["order", "details", "customer"]);
        assert_eq!(app.state.selected_column(), Some(1));
        press(&mut app, 'U');
        assert_eq!(app.status.as_deref(), Some(" ✗ Nothing to undo "));
        // A column there before the pick stays.
        let mut app = shop();
        let gift = app.add_key_column(1, "gift wrap").unwrap();
        app.checkpoint();
        go_to(&mut app, "details");
        press(&mut app, 'f');
        type_in(&mut app, "gift w");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.col, Some(gift));
        key(&mut app, KeyCode::Esc);
        assert_eq!(
            shown(&app),
            ["order", "details", "details[\"gift wrap\"]", "customer"]
        );
        press(&mut app, 'U');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ undid: column details[\"gift wrap\"] ")
        );
    }

    #[test]
    fn a_ctl_request_while_the_prompt_after_the_picker_is_open_joins_no_step() {
        let mut tabs = crate::tabs::Tabs::new(shop(), "orders".to_string(), None);
        let app = tabs.app();
        press(app, 'f');
        type_in(app, "coup");
        key(app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Filter);
        // A request from the editor, as `serve_tabs` answers it: refused while the
        // user types, so nothing of it can join the pick's step.
        let line = serde_json::json!({
            "id": 1,
            "method": "filter",
            "params": {"column": "customer", "query": "^(ana|cai)$"}
        })
        .to_string();
        let reply = crate::ctl::respond_tabs(&mut tabs, &line);
        assert!(reply.contains("busy"), "{reply}");
        tabs.app().checkpoint();
        let app = tabs.app();
        assert_eq!(app.mode, Mode::Filter);
        assert!(app.filter.filters.is_empty());
        type_in(app, "has");
        key(app, KeyCode::Enter);
        assert_eq!(app.view.height(), 1);
        press(app, 'U');
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ undid: column details.coupon, filter details.coupon has ")
        );
        press(app, 'U');
        assert_eq!(app.status.as_deref(), Some(" ✗ Nothing to undo "));
    }

    #[test]
    fn a_key_of_texts_in_braces_is_text_not_a_map() {
        let mut app = maps_of(&[
            r#"{"note":"{template}","n":1}"#,
            r#"{"note":"{other one}","n":2}"#,
        ]);
        let bars = app.key_bars(0);
        assert!(bars.is_err(), "not read yet");
        press(&mut app, 'p');
        let bars = app.key_bars(0).unwrap();
        let note = bars.keys.iter().find(|k| k.key == "note").unwrap();
        assert_eq!(note.kind, KeyType::Text);
        key(&mut app, KeyCode::Esc);
        press(&mut app, 'u');
        let (text, _) = app.map_keys.as_ref().unwrap().markdown();
        assert!(text.contains("| note | text |"), "{text}");
    }

    #[test]
    fn narrowing_the_row_card_puts_the_cursor_on_the_line_named_as_typed() {
        let mut app = shop();
        press(&mut app, 'K');
        draw(&mut app, 150, 30);
        key(&mut app, KeyCode::Char('/'));
        type_in(&mut app, "total");
        draw(&mut app, 150, 30);
        // The map's line is kept above its key; the cursor goes to the key.
        key(&mut app, KeyCode::Enter);
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.state.selected_column(), Some(at(&app, "details.total")));
    }
}
