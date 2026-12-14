//! Charts against a real `App`: the keys, the filters a bin makes, and what is drawn.

use super::*;
use crate::app::{App, Mode};
use crossterm::event::{KeyEvent, KeyModifiers};
use polars::prelude::*;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

/// A made-up shop: order totals (skewed, with an empty cell), item counts (whole
/// numbers, with zeros), a region (text) and a weight.
fn shop() -> App {
    let n = 60;
    let totals: Vec<Option<f64>> = (0..n)
        .map(|i| {
            if i == 7 {
                None
            } else {
                Some(((i * 37 % 60) as f64 / 6.0).exp().round() / 4.0)
            }
        })
        .collect();
    let items: Vec<i64> = (0..n)
        .map(|i| (i * 13 % 9) as i64 - 1)
        .map(|v| v.max(0))
        .collect();
    let regions: Vec<&str> = (0..n).map(|i| ["North", "South", "East"][i % 3]).collect();
    let weight: Vec<f64> = (0..n).map(|i| 0.5 + (i * 7 % 11) as f64 * 0.25).collect();
    let df = df! {
        "total" => totals,
        "items" => items,
        "region" => regions,
        "weight" => weight,
    }
    .unwrap();
    App::new(df, "shop.csv".to_string(), crate::theme::default_theme())
}

fn press(app: &mut App, code: KeyCode) {
    crate::events::dispatch_viewer_key(app, &KeyEvent::new(code, KeyModifiers::NONE));
}

fn keys(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// Draw the whole app into a test terminal and return the screen as lines.
fn screen(app: &mut App, w: u16, h: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal
        .draw(|frame| crate::ui::ui(frame, app, frame.area()))
        .unwrap();
    let buf = terminal.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect())
        .collect()
}

fn column_on(app: &mut App, name: &str) {
    let col = app.headers.iter().position(|h| h == name).unwrap();
    app.state.select_column(Some(col));
}

#[test]
fn p_on_a_number_column_draws_its_histogram_at_once() {
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "p");
    assert_eq!(app.mode, Mode::Plot);
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("total · 60 rows · 1 empty"), "{lines}");
    assert!(lines.contains("Histogram"));
    assert!(lines.contains('█'));
    assert!(lines.contains("▲p50"));
    assert!(lines.contains("at or above"));
    // Esc and p both close it.
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
    keys(&mut app, "pp");
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn p_on_text_says_what_to_do_instead_and_draws_nothing() {
    let mut app = shop();
    column_on(&mut app, "region");
    keys(&mut app, "p");
    assert_eq!(app.mode, Mode::Normal);
    let status = app.status.clone().unwrap();
    assert!(
        status.contains("region holds text") && status.contains("u counts"),
        "{status}"
    );
    assert!(app.plot.chart.is_none());
}

#[test]
fn zeros_are_counted_in_the_title() {
    let mut app = shop();
    column_on(&mut app, "items");
    keys(&mut app, "p");
    let zeros = app
        .view
        .column("items")
        .unwrap()
        .as_materialized_series()
        .i64()
        .unwrap()
        .into_iter()
        .filter(|v| *v == Some(0))
        .count();
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains(&format!("{zeros} zeros")), "{lines}");
}

/// Every bin's Enter, `>` and `<` filters leave exactly the rows the readout counts.
fn check_bin_filters(column: &str, log: bool) {
    let probe = {
        let mut app = shop();
        column_on(&mut app, column);
        keys(&mut app, "p");
        if log {
            keys(&mut app, "x");
        }
        screen(&mut app, 100, 25);
        let chart = app.plot.chart.as_mut().unwrap();
        chart.bins().unwrap().clone()
    };
    for bin in 0..probe.len() {
        for (key, expected) in [
            (KeyCode::Enter, probe.counts[bin]),
            (KeyCode::Char('>'), probe.counts[bin..].iter().sum()),
            (KeyCode::Char('<'), probe.counts[..=bin].iter().sum()),
        ] {
            let mut app = shop();
            column_on(&mut app, column);
            keys(&mut app, "p");
            if log {
                keys(&mut app, "x");
            }
            screen(&mut app, 100, 25);
            press(&mut app, KeyCode::Char('g'));
            for _ in 0..bin {
                press(&mut app, KeyCode::Char('l'));
            }
            assert_eq!(app.plot.chart.as_ref().unwrap().cursor(), bin);
            press(&mut app, key);
            assert_eq!(app.mode, Mode::Normal);
            assert_eq!(
                app.view.height(),
                expected,
                "{column} log {log} bin {bin} {key:?}: {:?}",
                app.filter.filters
            );
        }
    }
}

#[test]
fn a_filter_made_from_a_bin_leaves_exactly_its_rows() {
    check_bin_filters("total", false);
    check_bin_filters("total", true);
    check_bin_filters("items", false);
    check_bin_filters("items", true);
    check_bin_filters("weight", false);
}

#[test]
fn a_bin_becomes_two_filters_named_in_the_status() {
    let mut app = shop();
    column_on(&mut app, "weight");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    press(&mut app, KeyCode::Char('g'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.filter.filters.len(), 2);
    assert!(app.filter.filters[0].1.starts_with(">= "));
    assert!(app.filter.filters[1].1.starts_with("< "));
    assert!(app.status.as_deref().unwrap().contains("weight ["));
}

#[test]
fn the_cursor_stays_on_its_values_when_the_bins_change() {
    let mut app = shop();
    column_on(&mut app, "weight");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    keys(&mut app, "Gh");
    let chart = app.plot.chart.as_mut().unwrap();
    let edges = chart.bins().unwrap().edges.clone();
    let before = edges[chart.cursor()];
    keys(&mut app, "+");
    let chart = app.plot.chart.as_mut().unwrap();
    let bins = chart.bins().unwrap().clone();
    let c = chart.cursor();
    assert!(bins.edges[c] <= before && before < bins.edges[c + 1]);
}

#[test]
fn a_chart_opens_again_as_it_was_left() {
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "pxy+");
    let bins = app.plot.chart.as_mut().unwrap().bins().unwrap().len();
    keys(&mut app, "p");
    assert!(app.plot.chart.is_none());
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    let chart = app.plot.chart.as_mut().unwrap();
    assert!(chart.log_x && chart.log_y);
    assert_eq!(chart.bins().unwrap().len(), bins);
}

#[test]
fn the_numbers_are_read_again_only_when_the_view_changes() {
    let mut app = shop();
    let v0 = app.view_version;
    app.add_filter("region", "North").unwrap();
    assert!(app.view_version > v0, "a filter bumps the version");
    let v1 = app.view_version;
    column_on(&mut app, "total");
    app.sort_by_column();
    assert!(app.view_version > v1, "a sort bumps it too");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    let rows = |app: &mut App| {
        let chart = app.plot.chart.as_mut().unwrap();
        chart.bins().unwrap().total
    };
    let north = rows(&mut app);
    assert_eq!(north, 20, "the North rows, each with a total");
    // Drawing again without a change keeps the same bins.
    screen(&mut app, 100, 25);
    assert_eq!(rows(&mut app), north);
    // The view changes under the chart (as a `cuadro ctl` request can): it follows.
    app.filter.filters.clear();
    app.update_filter();
    screen(&mut app, 100, 25);
    assert_eq!(rows(&mut app), 59);
}

#[test]
fn a_block_of_two_number_columns_draws_a_scatter() {
    let mut app = shop();
    column_on(&mut app, "items");
    keys(&mut app, "vjjjhp");
    // A block of `total` and `items`: the left one along the bottom.
    assert_eq!(app.mode, Mode::Plot);
    let chart = app.plot.chart.as_ref().unwrap();
    assert_eq!(
        chart.kind,
        Kind::Scatter {
            x: "total".into(),
            y: "items".into()
        }
    );
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("items against total · 59 points"), "{lines}");
    assert!(lines
        .chars()
        .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c)));
    assert!(lines.contains("Scatter"));
    // The selection is still there after the chart closes.
    press(&mut app, KeyCode::Esc);
    assert!(app.selection().is_some());
}

#[test]
fn a_block_that_is_not_two_number_columns_is_refused() {
    let mut app = shop();
    column_on(&mut app, "items");
    keys(&mut app, "vlp");
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.status.as_deref().unwrap().contains("region holds text"));
    keys(&mut app, "lp");
    assert!(app
        .status
        .as_deref()
        .unwrap()
        .contains("Three columns chart as"));
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "vlllp");
    assert!(app.status.as_deref().unwrap().contains("this block has 4"));
}

#[test]
fn the_crosshair_snaps_to_points_and_enter_goes_to_the_row() {
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "vlp");
    screen(&mut app, 100, 25);
    let start = app.plot.chart.as_ref().unwrap().point().unwrap();
    keys(&mut app, "l");
    let moved = app.plot.chart.as_ref().unwrap().point().unwrap();
    assert_ne!(start, moved);
    // Far left, then nothing further left: the crosshair stays.
    for _ in 0..200 {
        keys(&mut app, "h");
    }
    let left = app.plot.chart.as_ref().unwrap().point().unwrap();
    keys(&mut app, "h");
    assert_eq!(app.plot.chart.as_ref().unwrap().point(), Some(left));
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("total ") && lines.contains("· items ") && lines.contains("row "));
    let (x, y) = {
        let chart = app.plot.chart.as_ref().unwrap();
        let points = chart.points().unwrap();
        (points.x[left], points.y[left])
    };
    // The leftmost cell holds the smallest totals.
    let totals = data::values(&app.view, "total").unwrap();
    let smallest = totals
        .iter()
        .flatten()
        .cloned()
        .fold(f64::INFINITY, f64::min);
    let raster = app.plot.chart.as_ref().unwrap().raster.clone().unwrap();
    assert_eq!(raster.dot_x(x) / 2, raster.dot_x(smallest) / 2);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    let row = app.state.selected().unwrap();
    assert_eq!(totals[row], Some(x), "the row of the point");
    assert_eq!(data::values(&app.view, "items").unwrap()[row], Some(y));
}

#[test]
fn v_in_a_histogram_picks_the_second_column_and_esc_comes_back() {
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "pl");
    let cursor = app.plot.chart.as_ref().unwrap().cursor();
    keys(&mut app, "v");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("Draw against") && lines.contains("weight"));
    assert!(
        !lines.contains("│ region"),
        "only number columns are offered"
    );
    keys(&mut app, "j");
    press(&mut app, KeyCode::Enter);
    let chart = app.plot.chart.as_ref().unwrap();
    assert_eq!(
        chart.kind,
        Kind::Scatter {
            x: "total".into(),
            y: "weight".into()
        }
    );
    press(&mut app, KeyCode::Esc);
    let chart = app.plot.chart.as_ref().unwrap();
    assert!(matches!(chart.kind, Kind::Histogram { .. }));
    assert_eq!(chart.cursor(), cursor, "back where it was");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn charts_fit_common_panes_and_never_draw_outside_their_area() {
    for (column, block) in [("total", ""), ("items", ""), ("total", "vl")] {
        for (w, h) in [
            (100, 25),
            (150, 30),
            (60, 14),
            (40, 10),
            (20, 6),
            (3, 2),
            (1, 1),
        ] {
            let mut app = shop();
            column_on(&mut app, column);
            keys(&mut app, block);
            keys(&mut app, "p");
            let mut chart = app.plot.chart.take().unwrap();
            // Inside a larger buffer: what lies outside the area stays blank.
            let area = Rect::new(3, 2, w, h);
            let mut buf = Buffer::empty(Rect::new(0, 0, w + 6, h + 4));
            chart.render(
                &mut buf,
                crate::theme::default_theme(),
                area,
                &app.view,
                app.view_version,
            );
            for y in 0..h + 4 {
                for x in 0..w + 6 {
                    if !area.contains((x, y).into()) {
                        assert_eq!(buf[(x, y)].symbol(), " ", "{column} {w}x{h} at {x},{y}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_small_pane_says_so_in_one_line() {
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "p");
    let lines = screen(&mut app, 30, 9);
    assert!(lines.iter().any(|l| l.contains("Pane too small")));
}

#[test]
fn the_key_bar_lists_each_key_once() {
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "p");
    for (w, h) in [(100, 25), (150, 30)] {
        let lines = screen(&mut app, w, h);
        let bar = &lines[h as usize - 1];
        for key in ["h l", "Enter", "> <", "x y", "Esc"] {
            assert_eq!(bar.matches(key).count(), 1, "{w}: {bar}");
        }
    }
}

/// A made-up web log: a day per three rows, a page, a number of visits, and the time
/// of the first visit (a date and time).
fn traffic() -> App {
    let n = 30i64;
    let day0 = timeline::days_from_civil(2025, 3, 1);
    let df = df! {
        "day" => (0..n).map(|i| (day0 + i / 3) as i32).collect::<Vec<_>>(),
        "page" => (0..n).map(|i| ["/home", "/docs", "/blog"][i as usize % 3]).collect::<Vec<_>>(),
        "visits" => (0..n).map(|i| if i == 17 { 900 } else { 10 + i * 3 % 7 }).collect::<Vec<_>>(),
        "first" => (0..n).map(|i| (day0 + i / 3) * 86_400_000 + i * 3_600_000).collect::<Vec<_>>(),
    }
    .unwrap()
    .lazy()
    .with_columns([
        col("day").cast(DataType::Date),
        col("first").cast(DataType::Datetime(TimeUnit::Milliseconds, None)),
    ])
    .collect()
    .unwrap();
    App::new(df, "traffic.csv".to_string(), crate::theme::default_theme())
}

#[test]
fn p_on_a_date_column_counts_its_rows_per_day() {
    let mut app = traffic();
    column_on(&mut app, "day");
    keys(&mut app, "p");
    assert_eq!(app.mode, Mode::Plot);
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("day · 30 rows"), "{lines}");
    assert!(lines.contains("rows per day"));
    assert!(
        lines.contains("2025-03-10   3 rows"),
        "the latest day first: {lines}"
    );
    assert!(lines.contains("Time series · rows per day"));
    keys(&mut app, "g");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("2025-03-01   3 rows"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.state.selected(), Some(0), "the first row of the day");
}

#[test]
fn a_date_a_text_and_a_number_draw_a_line_per_value() {
    let mut app = traffic();
    column_on(&mut app, "day");
    keys(&mut app, "vllp");
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Timeline {
            time: "day".into(),
            value: Some("visits".into()),
            by: Some("page".into()),
        }
    );
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(
        lines.contains("visits over day by page · 30 rows"),
        "{lines}"
    );
    assert!(lines.contains("■ /blog") && lines.contains("■ /docs") && lines.contains("■ /home"));
    // The spike of 900 is kept: it is the top of the value axis, and Enter on its
    // day goes to its row.
    assert!(lines.contains("900") || lines.contains("800"), "{lines}");
    keys(&mut app, "g");
    for _ in 0..5 {
        keys(&mut app, "l");
    }
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(
        lines.contains("2025-03-06") && lines.contains("/blog 900"),
        "{lines}"
    );
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.state.selected(), Some(17));
}

#[test]
fn date_and_time_columns_draw_too() {
    let mut app = traffic();
    column_on(&mut app, "first");
    keys(&mut app, "p");
    let lines = screen(&mut app, 150, 30).join("\n");
    assert!(lines.contains("first · 30 rows"), "{lines}");
    assert!(lines.contains("Time series · rows per"));
    // A block of a date and time and a number: the number over time.
    let mut app = traffic();
    column_on(&mut app, "visits");
    keys(&mut app, "vlp");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("visits over first"), "{lines}");
    assert!(
        lines.contains("2025-03-11 03:00 to 2025-03-11 05:00   10 to 14 in 3 rows"),
        "times in full in the readout: {lines}"
    );
}

#[test]
fn a_time_series_fits_its_area_at_every_size() {
    for block in ["", "vll"] {
        for (w, h) in [(100, 25), (150, 30), (40, 10), (20, 6), (1, 1)] {
            let mut app = traffic();
            column_on(&mut app, "day");
            keys(&mut app, block);
            keys(&mut app, "p");
            let mut chart = app.plot.chart.take().unwrap();
            let area = Rect::new(2, 1, w, h);
            let mut buf = Buffer::empty(Rect::new(0, 0, w + 4, h + 2));
            let theme = crate::theme::default_theme();
            chart.render(&mut buf, theme, area, &app.view, app.view_version);
            for y in 0..h + 2 {
                for x in 0..w + 4 {
                    if !area.contains((x, y).into()) {
                        assert_eq!(buf[(x, y)].symbol(), " ", "{block} {w}x{h} at {x},{y}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_time_cursor_stays_on_its_day_when_the_pane_changes() {
    let mut app = traffic();
    column_on(&mut app, "day");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    keys(&mut app, "ghh");
    keys(&mut app, "lll");
    let before = screen(&mut app, 100, 25).join("\n");
    assert!(before.contains("2025-03-04   3 rows"), "{before}");
    let after = screen(&mut app, 150, 30).join("\n");
    assert!(after.contains("2025-03-04   3 rows"), "{after}");
    assert_eq!(app.plot.chart.as_ref().unwrap().slot(), 3);
}
