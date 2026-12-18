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
    // The strip under the axis: the median and the mean, the middle half of the rows.
    assert!(lines.contains('│') && lines.contains('◆'), "{lines}");
    assert!(lines.contains(" | median "), "{lines}");
    // The readout: the bin, where it sits among the rows, what is at or above it.
    assert!(
        lines.contains(" · from p") && lines.contains("   ≥ "),
        "{lines}"
    );
    // Esc and p both close it.
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
    keys(&mut app, "pp");
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn p_on_a_list_column_says_why_and_draws_nothing() {
    let df = df! {
        "tags" => [Series::new("".into(), [1i64, 2]), Series::new("".into(), [3i64])],
    }
    .unwrap();
    let mut app = App::new(df, "tags.csv".to_string(), crate::theme::default_theme());
    column_on(&mut app, "tags");
    keys(&mut app, "p");
    assert_eq!(app.mode, Mode::Normal);
    let status = app.status.clone().unwrap();
    assert!(status.contains("tags holds lists"), "{status}");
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
    // The totals' largest is far above their median: the chart opens on a log scale.
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    assert!(app.plot.chart.as_ref().unwrap().log_x);
    keys(&mut app, "xy+");
    let bins = app.plot.chart.as_mut().unwrap().bins().unwrap().len();
    keys(&mut app, "p");
    assert!(app.plot.chart.is_none());
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    let chart = app.plot.chart.as_mut().unwrap();
    assert!(!chart.log_x && chart.log_y);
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
    assert!(
        lines.contains("items against total · rank correlation 0.10 · 59 points"),
        "{lines}"
    );
    assert!(lines
        .chars()
        .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c)));
    assert!(lines.contains("Scatter"));
    // The selection is still there after the chart closes.
    press(&mut app, KeyCode::Esc);
    assert!(app.selection().is_some());
}

#[test]
fn a_block_of_a_number_and_a_text_draws_a_box_per_value() {
    let mut app = shop();
    column_on(&mut app, "items");
    keys(&mut app, "vlp");
    assert_eq!(app.mode, Mode::Plot);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Boxes {
            value: "items".into(),
            by: "region".into()
        }
    );
    press(&mut app, KeyCode::Esc);
    // Text then a number: the bars of the number's sum.
    let mut app = shop();
    column_on(&mut app, "region");
    keys(&mut app, "vlp");
    let chart = app.plot.chart.as_ref().unwrap();
    assert_eq!(
        chart.kind,
        Kind::Bars {
            col: "region".into()
        }
    );
    assert_eq!(chart.measure, Measure::Sum("weight".into()));
}

#[test]
fn a_block_that_has_no_chart_is_refused() {
    let mut app = shop();
    column_on(&mut app, "items");
    keys(&mut app, "vll");
    keys(&mut app, "p");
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
    assert!(lines.contains("Draw against"), "{lines}");
    // Every other column, each with its kind.
    assert!(
        lines.contains(" items ") && lines.contains("number"),
        "{lines}"
    );
    assert!(
        lines.contains(" region ") && lines.contains("text"),
        "{lines}"
    );
    let names: Vec<&str> = app
        .plot
        .chart
        .as_ref()
        .unwrap()
        .picker
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["items", "region", "weight"],
        "not the chart's own"
    );
    // `/` narrows; q is a letter while typing, not a quit.
    keys(&mut app, "/");
    assert!(app.is_typing());
    keys(&mut app, "q");
    assert!(!app.should_quit);
    assert!(screen(&mut app, 100, 25).join("\n").contains("no column"));
    press(&mut app, KeyCode::Backspace);
    keys(&mut app, "wei");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(
        lines.contains("/wei_") && !lines.contains(" items "),
        "{lines}"
    );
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
        // Each key at most once; the keys of what is on screen (the bin, going to a
        // row, a cutoff) and the next view always; v from 150 cells.
        for key in ["h l", "Enter", "> <", "x y", "Esc", " v "] {
            assert!(bar.matches(key).count() <= 1, "{w}: {bar}");
        }
        for key in [" h l ", " o ", " c ", " Tab ", " Enter ", " Esc "] {
            assert_eq!(bar.matches(key).count(), 1, "{w}: {bar}");
        }
        assert_eq!(bar.contains(" v "), w == 150, "{w}: {bar}");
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
    keys(&mut app, "o");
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
    keys(&mut app, "o");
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

/// A made-up store of 12 orders: a status (closed 6, active 3, paused 2, one empty), an
/// amount (one empty), a customer (ten values), a paid flag and a day.
///
/// | status  | rows | amounts                  | sum   | mean   | median |
/// |---------|------|--------------------------|-------|--------|--------|
/// | closed  | 6    | 10 30 50 70 90 2.5       | 252.5 | 42.08  | 30     |
/// | active  | 3    | 200 100 (empty)          | 300   | 150    | 100    |
/// | paused  | 2    | 5 15                     | 20    | 10     | 5      |
/// | (empty) | 1    | 7                        | 7     | 7      | 7      |
fn store() -> App {
    let status = [
        Some("closed"),
        Some("active"),
        Some("closed"),
        Some("paused"),
        Some("closed"),
        Some("active"),
        None,
        Some("closed"),
        Some("paused"),
        Some("closed"),
        Some("active"),
        Some("closed"),
    ];
    let amount = [
        Some(10.0f64),
        Some(200.0),
        Some(30.0),
        Some(5.0),
        Some(50.0),
        Some(100.0),
        Some(7.0),
        Some(70.0),
        Some(15.0),
        Some(90.0),
        None,
        Some(2.5),
    ];
    let day0 = timeline::days_from_civil(2025, 3, 1);
    let df = df! {
        "status" => status,
        "amount" => amount,
        "customer" => (0..12).map(|i| format!("c{:02}", i % 10)).collect::<Vec<_>>(),
        "paid" => (0..12).map(|i| i % 4 != 0).collect::<Vec<_>>(),
        "day" => (0..12).map(|i| (day0 + i / 4) as i32).collect::<Vec<i32>>(),
    }
    .unwrap()
    .lazy()
    .with_column(col("day").cast(DataType::Date))
    .collect()
    .unwrap();
    App::new(df, "store.csv".to_string(), crate::theme::default_theme())
}

/// The line of the screen that holds `text`.
fn line_with(lines: &[String], text: &str) -> String {
    lines
        .iter()
        .find(|l| l.contains(text))
        .map(|l| l.trim_end_matches([' ', '│']).to_string())
        .unwrap_or_else(|| panic!("no line with {text}:\n{}", lines.join("\n")))
}

#[test]
fn p_on_text_draws_a_bar_per_value_sorted_by_rows() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "p");
    assert_eq!(app.mode, Mode::Plot);
    let lines = screen(&mut app, 100, 25);
    let all = lines.join("\n");
    assert!(all.contains("status · 12 rows · 4 values"), "{all}");
    assert!(all.contains("Bars · sorted by rows"), "{all}");
    // Rows and their share of the 12, right-aligned at the end; the longest bar is
    // the most rows, and the empty cell is a value of its own.
    let closed = line_with(&lines, "closed  ");
    assert!(closed.trim_end().ends_with("6  50.0%"), "{closed}");
    assert!(line_with(&lines, "active  ")
        .trim_end()
        .ends_with("3  25.0%"));
    assert!(line_with(&lines, "paused  ")
        .trim_end()
        .ends_with("2  16.7%"));
    assert!(line_with(&lines, "(empty)  ")
        .trim_end()
        .ends_with("1   8.3%"));
    let order: Vec<usize> = ["closed  ", "active  ", "paused  ", "(empty)  "]
        .iter()
        .map(|t| lines.iter().position(|l| l.contains(t)).unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    let blocks = |l: &str| l.chars().filter(|c| "█▏▎▍▌▋▊▉".contains(*c)).count();
    assert!(blocks(&closed) > blocks(&line_with(&lines, "active  ")));
    // The bottom line reads the bar under the cursor.
    assert!(all.contains("closed   6 rows · 50.0% of rows"), "{all}");
    keys(&mut app, "j");
    assert!(screen(&mut app, 100, 25)
        .join("\n")
        .contains("active   3 rows · 25.0% of rows"));
    keys(&mut app, "G");
    assert!(screen(&mut app, 100, 25)
        .join("\n")
        .contains("(empty)   1 row · 8.3% of rows"));
    keys(&mut app, "k");
    assert!(screen(&mut app, 100, 25)
        .join("\n")
        .contains("paused   2 rows"));
}

#[test]
fn a_true_false_column_draws_bars_too() {
    let mut app = store();
    column_on(&mut app, "paid");
    keys(&mut app, "p");
    let lines = screen(&mut app, 100, 25);
    assert!(line_with(&lines, "true  ").trim_end().ends_with("9  75.0%"));
    assert!(line_with(&lines, "false  ")
        .trim_end()
        .ends_with("3  25.0%"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 9);
    assert_eq!(
        app.filter.filters,
        vec![("paid".to_string(), "= true".to_string())]
    );
}

#[test]
fn m_measures_the_bars_and_nothing_moves() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pj");
    // The first m asks which number column.
    keys(&mut app, "m");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(
        lines.contains("Measure with") && lines.contains("amount"),
        "{lines}"
    );
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 100, 25);
    let all = lines.join("\n");
    assert!(
        all.contains("sum of amount by status · 12 rows · 4 values"),
        "{all}"
    );
    // Sums and their share of 579.5; the order is still by rows.
    assert!(line_with(&lines, "closed  ")
        .trim_end()
        .ends_with("252.50  43.6%"));
    assert!(line_with(&lines, "active  ")
        .trim_end()
        .ends_with("300.00  51.8%"));
    assert!(line_with(&lines, "paused  ")
        .trim_end()
        .ends_with("20.00   3.5%"));
    assert!(line_with(&lines, "(empty)  ")
        .trim_end()
        .ends_with("7.00   1.2%"));
    assert!(
        lines.iter().position(|l| l.contains("closed  "))
            < lines.iter().position(|l| l.contains("active  "))
    );
    // The cursor stayed on active.
    assert!(
        all.contains("active   3 rows · 25.0% of rows · sum of amount 300 · 51.8% of the sum"),
        "{all}"
    );
    keys(&mut app, "m");
    let lines = screen(&mut app, 100, 25);
    assert!(lines.join("\n").contains("mean of amount by status"));
    assert!(line_with(&lines, "closed  ")
        .trim_end()
        .ends_with("42.08  6 rows"));
    assert!(lines
        .join("\n")
        .contains("active   3 rows · 25.0% of rows · mean of amount 150"));
    keys(&mut app, "m");
    let lines = screen(&mut app, 100, 25);
    assert!(
        line_with(&lines, "closed  ")
            .trim_end()
            .ends_with("30  6 rows"),
        "median by nearest rank"
    );
    assert!(line_with(&lines, "paused  ")
        .trim_end()
        .ends_with("5  2 rows"));
    keys(&mut app, "m");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("status · 12 rows"), "back to rows: {all}");
    assert!(all.contains("active   3 rows · 25.0% of rows"));
}

#[test]
fn s_sorts_by_the_measure_and_the_cursor_keeps_its_value() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pm");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "s");
    let lines = screen(&mut app, 100, 25);
    let at = |t: &str| lines.iter().position(|l| l.contains(t)).unwrap();
    assert!(at("active  ") < at("closed  ") && at("closed  ") < at("paused  "));
    assert!(lines.join("\n").contains("Bars · sorted by sum of amount"));
    assert!(
        lines.join("\n").contains("closed   6 rows"),
        "the cursor is still on closed"
    );
    // Closed and opened again: as it was left.
    keys(&mut app, "pp");
    let chart = app.plot.chart.as_ref().unwrap();
    assert_eq!(chart.measure, Measure::Sum("amount".into()));
    assert_eq!(chart.sort, Measure::Sum("amount".into()));
    assert!(screen(&mut app, 100, 25)
        .join("\n")
        .contains("closed   6 rows"));
}

#[test]
fn enter_keeps_a_bar_and_o_goes_to_its_first_row() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pj");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.view.height(), 3);
    assert_eq!(app.status.as_deref(), Some(" ✓ status active: 3 rows "));
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pG");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 1, "the empty cell");
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pjj");
    keys(&mut app, "o");
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.state.selected(), Some(3), "the first paused row");
    assert_eq!(app.view.height(), 12, "nothing filtered");
}

#[test]
fn values_that_do_not_fit_share_one_line_named_other() {
    let mut app = store();
    column_on(&mut app, "customer");
    keys(&mut app, "p");
    // 100 × 10: room for four lines, so three values and the rest.
    let lines = screen(&mut app, 100, 10);
    let all = lines.join("\n");
    assert!(all.contains("customer · 12 rows · 10 values"), "{all}");
    // c00 and c01 have two rows each; then c02, then seven values of one row.
    assert!(
        line_with(&lines, "other (7 values)")
            .trim_end()
            .ends_with("7  58.3%"),
        "{all}"
    );
    keys(&mut app, "G");
    let all = screen(&mut app, 100, 10).join("\n");
    assert!(
        all.contains("other (7 values)   7 rows · 58.3% of rows"),
        "{all}"
    );
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 7);
    let mut app = store();
    column_on(&mut app, "customer");
    keys(&mut app, "p");
    screen(&mut app, 100, 10);
    keys(&mut app, "Go");
    assert_eq!(
        app.state.selected(),
        Some(3),
        "c03, the first row of the rest"
    );
}

#[test]
fn q_steps_back_one_chart_as_esc_does_and_is_a_letter_while_typing() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pv/amo");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().measure,
        Measure::Sum("amount".into())
    );
    // Typed into the list of columns, q is a letter, not a step back.
    keys(&mut app, "v/q");
    assert_eq!(app.mode, Mode::Plot);
    assert!(app.is_typing());
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    keys(&mut app, "q");
    assert_eq!(app.mode, Mode::Plot);
    assert_eq!(app.plot.chart.as_ref().unwrap().measure, Measure::Rows);
    keys(&mut app, "q");
    assert_eq!(app.mode, Mode::Normal);
    assert!(!app.should_quit);
}

#[test]
fn v_crosses_any_two_columns() {
    // Text and a number: the bars of the number's sum; Esc goes back.
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pv/amo");
    press(&mut app, KeyCode::Enter);
    let chart = app.plot.chart.as_ref().unwrap();
    assert_eq!(
        chart.kind,
        Kind::Bars {
            col: "status".into()
        }
    );
    assert_eq!(chart.measure, Measure::Sum("amount".into()));
    assert!(screen(&mut app, 100, 25).join("\n").contains("Esc  Back"));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.plot.chart.as_ref().unwrap().measure, Measure::Rows);
    // Two text columns: a grid of counts, Esc back to the bars, then closed.
    keys(&mut app, "v/cust");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Grid { .. }
    ));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
    // Two dates have no chart: said in the bottom line; the list stays.
    let df = df! { "a" => [1i32, 2], "b" => [3i32, 4] }
        .unwrap()
        .lazy()
        .with_columns([col("a").cast(DataType::Date), col("b").cast(DataType::Date)])
        .collect()
        .unwrap();
    let mut app = App::new(df, "d.csv".to_string(), crate::theme::default_theme());
    keys(&mut app, "pv");
    press(&mut app, KeyCode::Enter);
    assert!(app
        .status
        .clone()
        .unwrap()
        .contains("two dates have no chart"));
    assert!(app.plot.chart.as_ref().unwrap().picker.is_some());
    // A number and a text: a box per value. A number and a date: over time.
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "pv/stat");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Boxes {
            value: "amount".into(),
            by: "status".into()
        }
    );
    keys(&mut app, "v/day");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Timeline {
            time: "day".into(),
            value: Some("amount".into()),
            by: None
        }
    );
    // A date and a text: rows of each value over time.
    let mut app = store();
    column_on(&mut app, "day");
    keys(&mut app, "pv/status");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Timeline {
            time: "day".into(),
            value: None,
            by: Some("status".into())
        }
    );
    keys(&mut app, "v/day");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(
        lines.contains("no column"),
        "the chart's own columns are not offered: {lines}"
    );
}

#[test]
fn a_box_per_value_reads_real_values_of_the_column() {
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "pv/stat");
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 100, 25);
    let all = lines.join("\n");
    assert!(
        all.contains("amount by status · 12 rows · 4 values · 1 without amount"),
        "{all}"
    );
    assert!(all.contains("Box per value"), "{all}");
    // closed: 2.5 10 30 50 70 90; nearest rank p5 2.5, p25 10, median 30, p75 70, p95 90.
    assert!(
        all.contains("closed   6 rows · median 30 · p25 10 · p75 70 · p95 90 · max 90"),
        "{all}"
    );
    let closed = line_with(&lines, "closed  ");
    assert!(
        closed.contains('│') && closed.contains('▒') && closed.contains('├'),
        "{closed}"
    );
    assert!(closed.trim_end().ends_with('6'));
    // The shared scale: round numbers under the lines.
    assert!(all.contains("┬"), "{all}");
    // Values by rows: closed 6, then active and paused with 2 numbers each.
    keys(&mut app, "j");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(
        all.contains("active   2 rows · median 100 · p25 100 · p75 200 · p95 200 · max 200"),
        "{all}"
    );
    // x: a log scale; the cursor stays on active.
    keys(&mut app, "x");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(
        all.contains("Box per value · log X") && all.contains("active   2 rows"),
        "{all}"
    );
    // Tab: a small histogram per value, same cursor, same scale.
    press(&mut app, KeyCode::Tab);
    let lines = screen(&mut app, 100, 25);
    let all = lines.join("\n");
    assert!(
        all.contains("Histogram per value · log X") && all.contains("active   2 rows"),
        "{all}"
    );
    assert!(!line_with(&lines, "closed  ").contains('▒'));
    assert!(line_with(&lines, "closed  ")
        .chars()
        .any(|c| "▁▂▃▄▅▆▇█".contains(c)));
    assert!(all.contains("Tab  Boxes"), "{all}");
    press(&mut app, KeyCode::Tab);
    assert!(screen(&mut app, 100, 25)
        .join("\n")
        .contains("Box per value · log X"));
    // Enter keeps the rows of the value; o goes to its first row.
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.filter.filters,
        vec![("status".to_string(), "= active".to_string())]
    );
    assert_eq!(app.view.height(), 3);
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "pv/stat");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "jjo");
    assert_eq!(app.state.selected(), Some(3), "the first paused row");
}

#[test]
fn boxes_past_twenty_values_are_dropped_and_the_title_says_so() {
    let df = df! {
        "amount" => (0..300).map(|i| i as f64).collect::<Vec<_>>(),
        "shop" => (0..300).map(|i| format!("s{:02}", i % 30)).collect::<Vec<_>>(),
    }
    .unwrap();
    let mut app = App::new(df, "shops.csv".to_string(), crate::theme::default_theme());
    column_on(&mut app, "amount");
    keys(&mut app, "pv/shop");
    press(&mut app, KeyCode::Enter);
    let all = screen(&mut app, 150, 30).join("\n");
    assert!(
        all.contains("amount by shop · 300 rows · top 20 of 30 values"),
        "{all}"
    );
    let all = screen(&mut app, 100, 15).join("\n");
    assert!(
        all.contains("top 8 of 30 values"),
        "fewer when the pane is short: {all}"
    );
}

#[test]
fn enter_keeps_the_period_and_o_goes_to_a_row_in_a_time_series() {
    let mut app = traffic();
    column_on(&mut app, "day");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    keys(&mut app, "gl");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(
        app.filter.filters,
        vec![
            ("day".to_string(), ">= 2025-03-02".to_string()),
            ("day".to_string(), "< 2025-03-03".to_string())
        ]
    );
    assert_eq!(app.view.height(), 3);
    assert_eq!(app.status.as_deref(), Some(" ✓ day 2025-03-02: 3 rows "));
    // A date and time column: the period's rows, whatever their time of day.
    let mut app = traffic();
    column_on(&mut app, "first");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    let (from, rows) = {
        let chart = app.plot.chart.as_mut().unwrap();
        let slot = chart.slot();
        let lines = chart.lines().unwrap();
        let s = lines.slots[slot].clone();
        (s.from, s.lines[0].unwrap().2)
    };
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), rows, "{:?}", app.filter.filters);
    assert_eq!(
        app.filter.filters[0].1,
        format!(">= {}", timeline::full_time(from, from % 86_400 == 0))
    );
}

#[test]
fn o_goes_to_the_first_row_of_a_bin_and_of_a_point() {
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    keys(&mut app, "G");
    keys(&mut app, "o");
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.state.selected(), Some(1), "200, the largest, is row 2");
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "vlp");
    screen(&mut app, 100, 25);
    let point = app.plot.chart.as_ref().unwrap().point().unwrap();
    let row = app.plot.chart.as_ref().unwrap().points().unwrap().row[point];
    keys(&mut app, "o");
    assert_eq!(app.state.selected(), Some(row));
}

#[test]
fn bars_and_boxes_fit_their_area_at_every_size() {
    for (column, setup) in [("status", ""), ("customer", ""), ("amount", "v/stat\r")] {
        for (w, h) in [
            (100, 25),
            (150, 30),
            (60, 14),
            (40, 10),
            (20, 6),
            (3, 2),
            (1, 1),
        ] {
            let mut app = store();
            column_on(&mut app, column);
            keys(&mut app, "p");
            for c in setup.chars() {
                press(
                    &mut app,
                    if c == '\r' {
                        KeyCode::Enter
                    } else {
                        KeyCode::Char(c)
                    },
                );
            }
            let mut chart = app.plot.chart.take().unwrap();
            let area = Rect::new(3, 2, w, h);
            let mut buf = Buffer::empty(Rect::new(0, 0, w + 6, h + 4));
            let theme = crate::theme::default_theme();
            chart.render(&mut buf, theme, area, &app.view, app.view_version);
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
fn tab_says_when_a_chart_has_one_view() {
    // A number over time has one view.
    let mut app = store();
    column_on(&mut app, "day");
    keys(&mut app, "pv/amount");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.status.as_deref(), Some(" This chart has one view "));
    assert_eq!(app.mode, Mode::Plot);
}

#[test]
fn the_key_bars_of_bars_and_boxes_name_each_key_once() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "p");
    for (w, h) in [(100, 25), (150, 30)] {
        let lines = screen(&mut app, w, h);
        let bar = &lines[h as usize - 1];
        for key in ["j k", "Enter", "m ", "Esc"] {
            assert!(bar.matches(key).count() <= 1, "{w}: {bar}");
        }
        for key in [" v ", " Tab ", " m ", " Enter ", " Esc "] {
            assert_eq!(bar.matches(key).count(), 1, "{w}: {bar}");
        }
    }
}

#[test]
fn a_date_column_filters_by_a_date_and_nothing_else_does() {
    let mut app = traffic();
    // Dates: the day itself and after.
    app.add_filter("day", ">= 2025-03-09").unwrap();
    assert_eq!(app.view.height(), 6);
    app.add_filter("day", "< 2025-03-10").unwrap();
    assert_eq!(app.view.height(), 3);
    // Dates and times: midnight is in its day; a time of day cuts the day.
    let mut app = traffic();
    app.add_filter("first", ">= 2025-03-01 01:00").unwrap();
    assert_eq!(
        app.view.height(),
        29,
        "only 00:00 of the first day is before"
    );
    app.add_filter("first", "< 2025-03-02").unwrap();
    assert_eq!(app.view.height(), 2);
    // A date on a text or number column is still refused.
    let mut app = traffic();
    assert!(app.add_filter("page", ">= 2025-03-01").is_err());
    assert!(app.add_filter("visits", ">= 2025-03-01").is_err());
    assert!(app.add_filter("day", ">= March").is_err());
}

#[test]
fn two_dates_have_no_chart_and_say_so() {
    let app = traffic();
    let why = cross(&app.view, "day", "first").unwrap_err();
    assert!(why.contains("two dates have no chart"), "{why}");
}

#[test]
fn the_box_chart_opens_again_on_its_view_scale_and_value() {
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "pv/stat");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "jx");
    press(&mut app, KeyCode::Tab);
    keys(&mut app, "p");
    assert!(app.plot.chart.is_none());
    // Drawn again from the histogram of amount.
    keys(&mut app, "pv/stat");
    press(&mut app, KeyCode::Enter);
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Histogram per value · log X"), "{all}");
    assert!(all.contains("active   2 rows"), "{all}");
}

/// The bottom line of the chart (the line above its bottom border).
fn bottom_line(app: &mut App, w: u16, h: u16) -> String {
    let lines = screen(app, w, h);
    lines[h as usize - 4]
        .trim_start_matches('│')
        .trim_end_matches([' ', '│'])
        .trim()
        .to_string()
}

/// A key straight to the open chart, for what it hands back (a copy).
fn chart_key(app: &mut App, c: char) -> Outcome {
    let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
    app.plot.handle_key(&key, &app.view, app.view_version)
}

#[test]
fn tab_in_a_histogram_draws_the_percentiles_the_share_curve_then_the_running_total() {
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    // The table of percentiles first, then the share curve, as the key bar says.
    assert!(bar_at_100(&mut app).contains(" Tab  Percentiles "));
    press(&mut app, KeyCode::Tab);
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(
        all.contains("amount · percentiles · 12 rows · 1 empty"),
        "{all}"
    );
    assert!(bar_at_100(&mut app).contains(" Tab  Share curve "));
    press(&mut app, KeyCode::Tab);
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(
        all.contains("amount · share of the sum, largest rows first · 12 rows · 1 empty"),
        "{all}"
    );
    assert!(all.contains("Share curve | median 30"), "{all}");
    assert!(all.contains("share of rows"), "{all}");
    assert!(bar_at_100(&mut app).contains(" Tab  Running total "));
    press(&mut app, KeyCode::Tab);
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(
        all.contains("amount · share of rows at or below · 12 rows · 1 empty"),
        "{all}"
    );
    assert!(all.contains("Running total · "), "{all}");
    assert!(all.contains("100% ┤"), "{all}");
    // The bottom line counts the rows up to the bin, and Enter keeps exactly those.
    keys(&mut app, "g");
    let line = bottom_line(&mut app, 100, 25);
    let n: usize = line
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(n, _)| n.parse().unwrap())
        .unwrap_or_else(|| panic!("{line}"));
    assert!(
        // One amount is empty: the shares are of the rows with a value, and say so.
        line.contains(" of the rows with a value (") && line.contains(") are "),
        "{line}"
    );
    assert!(bar_at_100(&mut app).contains(" Tab  Histogram "));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), n, "{line}");
    keys(&mut app, "F");
    // Again, and Tab goes back to the histogram.
    keys(&mut app, "p");
    press(&mut app, KeyCode::Tab);
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Histogram · "), "back to the histogram: {all}");
}

/// The store's amounts, largest first: 200, 100, 90, 70, 50, 30, 15, 10, 7, 5, 2.5
/// (11 rows, one empty; the sum is 579.5).
#[test]
fn the_share_curve_reads_a_sentence_about_the_top_rows() {
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    // 1: 0.1% of 11 rows is less than one row: the top row, 200 of 579.5.
    keys(&mut app, "1");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "the top 9.1% of rows with a value (1) hold 34.5% of the sum · they are ≥ 200"
    );
    // 6: 10% is 1.1 rows, so 2: 200 + 100 = 300 of 579.5.
    keys(&mut app, "6");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "the top 18.2% of rows with a value (2) hold 51.8% of the sum · they are ≥ 100"
    );
    // l and h move a column along the curve; on 11 rows over 60 columns, a row each.
    keys(&mut app, "l");
    assert!(bottom_line(&mut app, 100, 25).ends_with("they are ≥ 90"));
    keys(&mut app, "hh");
    assert!(bottom_line(&mut app, 100, 25).ends_with("they are ≥ 200"));
    // 9: 50% is 5.5 rows, so 6: 200 + 100 + 90 + 70 + 50 + 30 = 540 of 579.5.
    keys(&mut app, "9");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "the top 54.5% of rows with a value (6) hold 93.2% of the sum · they are ≥ 30"
    );
    // m, x, y, + and - leave the cursor where it is.
    keys(&mut app, "xy+-m");
    assert!(bottom_line(&mut app, 100, 25).ends_with("they are ≥ 30"));
    // Enter keeps those rows.
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.view.height(), 6);
    assert_eq!(
        app.status.as_deref(),
        Some(" ✓ amount at or above 30: 6 rows ")
    );
}

#[test]
fn the_share_curve_counts_every_row_of_a_tied_cut() {
    // 5, 5, 5, 5, 1: the top 20% asked for is one 5, and every 5 is at or above it.
    let df = df! { "n" => [5i64, 5, 5, 5, 1] }.unwrap();
    let mut app = App::new(df, "ties.csv".to_string(), crate::theme::default_theme());
    keys(&mut app, "p");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    keys(&mut app, "7");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "the top 80.0% of rows (4) hold 95.2% of the sum · they are ≥ 5"
    );
}

#[test]
fn the_share_curve_says_why_it_is_not_drawn() {
    let df = df! { "n" => [-2.0f64, 1.0, 3.0], "z" => [0i64, 0, 0] }.unwrap();
    let mut app = App::new(df, "signed.csv".to_string(), crate::theme::default_theme());
    // Only zeros reads as a flag, which draws bars: read as a measure (`t`), it is a
    // histogram whose curve has no sum.
    app.info
        .chosen
        .insert("z".to_string(), crate::kind::Kind::Measure);
    for (col, why) in [
        (
            "n",
            "The share curve needs no value below zero: 1 is below zero",
        ),
        (
            "z",
            "The share curve needs a sum above zero: every value is zero",
        ),
    ] {
        column_on(&mut app, col);
        keys(&mut app, "p");
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Tab);
        let all = screen(&mut app, 100, 25).join("\n");
        assert!(all.contains(why), "{all}");
        // The key bar offers only what does something here.
        let bar = bar_at_100(&mut app);
        for gone in ["1-9", "Enter", " o ", " h l ", "Y M"] {
            assert!(!bar.contains(gone), "{gone}: {bar}");
        }
        for kept in [" Tab  Running total ", " v  Versus ", " Esc "] {
            assert!(bar.contains(kept), "{kept}: {bar}");
        }
        // Its keys do nothing, and Tab still goes on.
        keys(&mut app, "l9");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Plot);
        keys(&mut app, "p");
    }
}

#[test]
fn tab_keeps_the_value_between_the_bins_and_the_curve() {
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    let cursor = app.plot.chart.as_ref().unwrap().cursor();
    // Through the percentiles and the curve to the running total and back: the bin.
    for _ in 0..4 {
        press(&mut app, KeyCode::Tab);
        screen(&mut app, 100, 25);
    }
    assert_eq!(app.plot.chart.as_ref().unwrap().cursor(), cursor);
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    // On the curve at 200; back on the bins (the running total, then the histogram),
    // the bin holding 200 (the last).
    keys(&mut app, "g");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    let all = screen(&mut app, 100, 25).join("\n");
    let chart = app.plot.chart.as_mut().unwrap();
    let bins = chart.bins().unwrap().clone();
    assert_eq!(chart.cursor(), bins.bin_of(200.0), "{all}");
    // Closed and opened again: the same view and value.
    keys(&mut app, "pp");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Histogram · "), "{all}");
    assert_eq!(
        app.plot.chart.as_ref().unwrap().cursor(),
        bins.bin_of(200.0)
    );
}

#[test]
fn y_copies_the_chart_as_drawn_without_the_keys() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    let Outcome::Copy { text, what } = chart_key(&mut app, 'Y') else {
        panic!("Y copies");
    };
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "status · 12 rows · 4 values");
    assert!(
        lines[1].starts_with(" closed ") && lines[1].ends_with("6  50.0%"),
        "{text}"
    );
    assert_eq!(
        lines.last().unwrap().trim(),
        "closed   6 rows · 50.0% of rows"
    );
    assert!(!text.contains("Esc") && !text.contains('│') && !text.contains('╭'));
    assert_eq!(what, format!("the chart as text, {} lines", lines.len()));
    // Through the app, the status line says so.
    keys(&mut app, "Y");
    let status = app.status.clone().unwrap_or_default();
    assert!(status.contains("Copied the chart as text"), "{status}");
    assert_eq!(app.mode, Mode::Plot);
}

#[test]
fn m_copies_the_numbers_behind_each_chart() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "p");
    let Outcome::Copy { text, what } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert_eq!(
        text,
        "| status | rows | share of rows |\n| --- | ---: | ---: |\n\
         | closed | 6 | 50.0% |\n| active | 3 | 25.0% |\n| paused | 2 | 16.7% |\n\
         | (empty) | 1 | 8.3% |"
    );
    assert_eq!(what, "4 values as a Markdown table");
    // The sum of amount: closed 252.5 of 579.5 (the whole sum, the empty value's 7 too).
    chart_key(&mut app, 'm');
    press(&mut app, KeyCode::Enter);
    let Outcome::Copy { text, .. } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert!(
        text.starts_with("| status | rows | share of rows | sum of amount | share of the sum |"),
        "{text}"
    );
    assert!(
        text.contains("| closed | 6 | 50.0% | 252.50 | 43.6% |"),
        "{text}"
    );
    keys(&mut app, "p");
    // A box per value: closed is 2.5, 10, 30, 50, 70, 90.
    column_on(&mut app, "amount");
    keys(&mut app, "pv/stat");
    press(&mut app, KeyCode::Enter);
    let Outcome::Copy { text, .. } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert!(
        text.starts_with("| status | rows | p5 | p25 | median | p75 | p95 | max |"),
        "{text}"
    );
    assert!(
        text.contains("| closed | 6 | 2.5 | 10 | 30 | 70 | 90 | 90 |"),
        "{text}"
    );
    // The table of percentiles: eleven rows support min, p10, the quartiles, p90 and
    // max. p90 is the 10th, 100: two rows at or above it hold 300 of 579.5.
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Tab);
    let Outcome::Copy { text, what } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert_eq!(what, "7 percentiles as a Markdown table");
    assert!(
        text.starts_with(
            "| amount | value | rows at or above | of rows with a value | of the sum |"
        ),
        "{text}"
    );
    assert!(text.contains("| min | 2.5 | 11 | 100% | 100% |"), "{text}");
    assert!(text.contains("| p90 | 100 | 2 | 18.2% | 51.8% |"), "{text}");
    assert!(text.contains("| max | 200 | 1 | 9.1% | 34.5% |"), "{text}");
    // The share curve: the ladder of the digit keys.
    press(&mut app, KeyCode::Tab);
    let Outcome::Copy { text, what } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert_eq!(what, "9 shares of rows as a Markdown table");
    assert!(text.contains("| 0.1% | 1 | 9.1% | 200 | 34.5% |"), "{text}");
    assert!(text.contains("| 50% | 6 | 54.5% | 30 | 93.2% |"), "{text}");
    // A scatter has nothing to tabulate: it says so and copies nothing.
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "pv/weight");
    press(&mut app, KeyCode::Enter);
    let outcome = chart_key(&mut app, 'M');
    assert_eq!(
        outcome,
        Outcome::Say(" A scatter has no table to copy: each dot is a row of the table ".into())
    );
}

#[test]
fn plus_and_minus_change_the_step_and_the_cursor_keeps_its_time() {
    let mut app = traffic();
    column_on(&mut app, "day");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    keys(&mut app, "h");
    assert_eq!(bottom_line(&mut app, 100, 25), "2025-03-09   3 rows");
    // Week: 2025-03-03 to 2025-03-09, seven days of three rows.
    keys(&mut app, "-");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Time series · rows per week"), "{all}");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "week of 2025-03-03   21 rows"
    );
    // Ten days of March are one month: no longer step.
    keys(&mut app, "-");
    assert_eq!(
        app.status.as_deref(),
        Some(" The time span is too short for a longer step ")
    );
    keys(&mut app, "+");
    assert_eq!(bottom_line(&mut app, 100, 25), "2025-03-09   3 rows");
    keys(&mut app, "+");
    assert_eq!(
        app.status.as_deref(),
        Some(" A day is the finest step for dates ")
    );
    // A number over time has no step.
    let mut app = traffic();
    column_on(&mut app, "visits");
    keys(&mut app, "pv/day");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "+");
    assert_eq!(
        app.status.as_deref(),
        Some(" Each row is drawn at its own time: a step is for rows counted ")
    );
}

#[test]
fn tab_with_a_line_per_value_draws_each_values_share_of_the_period() {
    let mut app = traffic();
    column_on(&mut app, "day");
    keys(&mut app, "pv/page");
    press(&mut app, KeyCode::Enter);
    screen(&mut app, 100, 25);
    keys(&mut app, "h");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "2025-03-09   /blog 1 row · /docs 1 row · /home 1 row"
    );
    press(&mut app, KeyCode::Tab);
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(
        all.contains("day by page · share of each period's rows · 30 rows"),
        "{all}"
    );
    assert!(
        all.contains("share of rows per day") && all.contains("100%"),
        "{all}"
    );
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "2025-03-09   /blog 33.3% (1) · /docs 33.3% (1) · /home 33.3% (1)"
    );
    let Outcome::Copy { text, .. } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert!(
        text.starts_with("| day | /blog | /docs | /home |"),
        "{text}"
    );
    assert!(
        text.contains("| 2025-03-09 | 33.3% | 33.3% | 33.3% |"),
        "{text}"
    );
    press(&mut app, KeyCode::Tab);
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "2025-03-09   /blog 1 row · /docs 1 row · /home 1 row"
    );
}

/// Times of six orders: Monday 2025-03-03 at 06:10 and 06:50, the next Monday at
/// 06:05, Tuesday at 23:30, Sunday at 12:00, and one without a time.
fn week_orders() -> App {
    let mon = timeline::days_from_civil(2025, 3, 3) * timeline::DAY;
    let (h, m, d) = (timeline::HOUR, timeline::MINUTE, timeline::DAY);
    let at = [
        Some(mon + 6 * h + 10 * m),
        Some(mon + 6 * h + 50 * m),
        Some(mon + 7 * d + 6 * h + 5 * m),
        Some(mon + d + 23 * h + 30 * m),
        Some(mon + 6 * d + 12 * h),
        None,
    ];
    let df = df! {
        "at" => at.iter().map(|t| t.map(|t| t * 1_000)).collect::<Vec<_>>(),
        "plan" => ["basic", "plus", "basic", "plus", "basic", "plus"],
    }
    .unwrap()
    .lazy()
    .with_column(col("at").cast(DataType::Datetime(TimeUnit::Milliseconds, None)))
    .collect()
    .unwrap();
    App::new(df, "orders.csv".to_string(), crate::theme::default_theme())
}

#[test]
fn tab_draws_a_grid_of_weekday_by_hour_for_times() {
    let mut app = week_orders();
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    press(&mut app, KeyCode::Tab);
    let lines = screen(&mut app, 100, 25);
    let all = lines.join("\n");
    assert!(
        all.contains("at · rows by weekday and hour · 6 rows · 1 empty"),
        "{all}"
    );
    assert!(all.contains("Weekday by hour"), "{all}");
    for day in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
        assert!(
            lines.iter().any(|l| l.contains(&format!("│ {day} "))),
            "{day}: {all}"
        );
    }
    // The cursor starts on the weekday and hour of the time series' cursor (the
    // latest time, Monday at 6); the three Mondays at 6 are 3 of 5 rows.
    keys(&mut app, "kkkkkk");
    keys(&mut app, "g");
    keys(&mut app, "llllll");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "Monday 06:00 to 07:00   3 rows · 60.0% of rows with a value"
    );
    keys(&mut app, "j");
    keys(&mut app, "G");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "Tuesday 23:00 to 00:00   1 row · 20.0% of rows with a value"
    );
    // No filter can keep a weekday and an hour: Enter says so; o goes to a row.
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.status.as_deref(),
        Some(" A weekday and an hour cannot be one filter · o goes to a row of it ")
    );
    assert_eq!(app.mode, Mode::Plot);
    let Outcome::Copy { text, what } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert_eq!(what, "7 weekdays by 24 hours as a Markdown table");
    assert!(
        text.contains("| Monday | 0 | 0 | 0 | 0 | 0 | 0 | 3 | 0 |"),
        "{text}"
    );
    keys(&mut app, "o");
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.state.selected(), Some(3), "the Tuesday row");
    // Opened again on the grid, on the same cell.
    keys(&mut app, "p");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "Tuesday 23:00 to 00:00   1 row · 20.0% of rows with a value"
    );
}

#[test]
fn the_new_views_fit_their_area_at_every_size() {
    type Make = fn() -> App;
    let views: [(Make, &str, usize); 4] = [
        (store, "amount", 1),
        (store, "amount", 2),
        (week_orders, "at", 1),
        (traffic, "day", 0),
    ];
    for (make, column, tabs) in views {
        for (w, h) in [(100, 25), (150, 30), (60, 14), (40, 10), (20, 6), (1, 1)] {
            let mut app = make();
            column_on(&mut app, column);
            keys(&mut app, "p");
            for _ in 0..tabs {
                press(&mut app, KeyCode::Tab);
            }
            let mut chart = app.plot.chart.take().unwrap();
            let area = Rect::new(2, 1, w, h);
            let mut buf = Buffer::empty(Rect::new(0, 0, w + 4, h + 2));
            let theme = crate::theme::default_theme();
            chart.render(&mut buf, theme, area, &app.view, app.view_version);
            for y in 0..h + 2 {
                for x in 0..w + 4 {
                    if !area.contains((x, y).into()) {
                        assert_eq!(buf[(x, y)].symbol(), " ", "{column} {w}x{h} at {x},{y}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_curve_is_cut_where_the_cursors_bin_starts() {
    // On a linear axis the cursor's bin starts at 0; on a log axis the first bin holds
    // 12. The curve is cut at the start of the bin on screen, not at the 0 left over.
    let df = df! { "n" => [12.0f64, 13.0, 20.0, 50.0, 1_000.0, 5_000.0] }.unwrap();
    let mut app = App::new(df, "n.csv".to_string(), crate::theme::default_theme());
    // 5,000 is 250 times the median (20): the chart opens on the log axis itself.
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    assert!(app.plot.chart.as_ref().unwrap().log_x);
    let chart = app.plot.chart.as_mut().unwrap();
    let edges = chart.bins().unwrap().edges.clone();
    let start = edges[chart.cursor()];
    assert!(start > 0.0 && start <= 12.0, "{start}");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    let line = bottom_line(&mut app, 100, 25);
    assert!(
        line.ends_with(&format!("they are ≥ {}", scale::exact_grouped(start))),
        "{line}"
    );
}

/// Status crossed with paid in the store (computed by hand from `store`):
///
/// |         | true | false | total |
/// |---------|------|-------|-------|
/// | closed  | 4    | 2     | 6     |
/// | active  | 3    | 0     | 3     |
/// | paused  | 1    | 1     | 2     |
/// | (empty) | 1    | 0     | 1     |
/// | total   | 9    | 3     | 12    |
///
/// The sums of amount: closed true 30 + 70 + 90 + 2.5 = 192.5, closed false 10 + 50 = 60,
/// active true 300, paused 5 and 15, (empty) 7; true 504.5, false 75, all 579.5.
fn status_by_paid() -> App {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "pv/paid");
    press(&mut app, KeyCode::Enter);
    app
}

#[test]
fn v_from_bars_to_a_text_column_draws_a_grid_of_counts() {
    let mut app = status_by_paid();
    assert!(matches!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Grid { .. }
    ));
    let lines = screen(&mut app, 100, 25);
    let all = lines.join("\n");
    assert!(all.contains("status × paid · rows "), "{all}");
    let squeeze = |l: String| l.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(squeeze(line_with(&lines, " true ")), "│ true false total");
    assert_eq!(squeeze(line_with(&lines, " closed ")), "│ closed 4 2 6");
    assert_eq!(squeeze(line_with(&lines, " active ")), "│ active 3 0 3");
    assert_eq!(squeeze(line_with(&lines, " (empty) ")), "│ (empty) 1 0 1");
    assert_eq!(squeeze(line_with(&lines, "│ total ")), "│ total 9 3 12");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "closed and true: 4 rows · 66.7% of closed · 44.4% of true · 33.3% of all"
    );
    // h j k l move over the cells and the totals.
    keys(&mut app, "jl");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "active and false: 0 rows · 0% of active · 0% of false · 0% of all"
    );
    keys(&mut app, "l");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "active: 3 rows · 25.0% of all"
    );
    keys(&mut app, "jjjl");
    assert_eq!(bottom_line(&mut app, 100, 25), "all: 12 rows");
    keys(&mut app, "g");
    assert!(bottom_line(&mut app, 100, 25).starts_with("closed and true:"));
}

#[test]
fn tab_reads_the_grid_as_shares_and_the_cursor_stays() {
    let mut app = status_by_paid();
    keys(&mut app, "jjl");
    let squeeze = |l: String| l.split_whitespace().collect::<Vec<_>>().join(" ");
    let cases = [
        (
            "share of the row",
            "│ paused 50.0% 50.0% 100%",
            "│ total 75.0% 25.0% 100%",
        ),
        (
            "share of the column",
            "│ paused 11.1% 33.3% 16.7%",
            "│ total 100% 100% 100%",
        ),
        (
            "share of all",
            "│ paused 8.3% 8.3% 16.7%",
            "│ total 75.0% 25.0% 100%",
        ),
    ];
    for (name, paused, total) in cases {
        press(&mut app, KeyCode::Tab);
        let lines = screen(&mut app, 100, 25);
        assert!(
            lines[0].contains(&format!("status × paid · rows · {name} ")),
            "{}",
            lines[0]
        );
        assert_eq!(squeeze(line_with(&lines, " paused ")), paused);
        assert_eq!(squeeze(line_with(&lines, "│ total ")), total);
        assert_eq!(
            bottom_line(&mut app, 100, 25),
            "paused and false: 1 row · 50.0% of paused · 33.3% of false · 8.3% of all"
        );
    }
    press(&mut app, KeyCode::Tab);
    assert!(screen(&mut app, 100, 25)[0].contains("status × paid · rows ─"));
}

#[test]
fn m_measures_the_grid_and_a_share_of_a_mean_says_why_not() {
    let mut app = status_by_paid();
    keys(&mut app, "m");
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 100, 25);
    let squeeze = |l: String| l.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        lines[0].contains("status × paid · sum of amount "),
        "{}",
        lines[0]
    );
    assert_eq!(
        squeeze(line_with(&lines, " closed ")),
        "│ closed 192.50 60.00 252.50"
    );
    assert_eq!(
        squeeze(line_with(&lines, "│ total ")),
        "│ total 504.50 75.00 579.50"
    );
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "closed and true: sum of amount 192.5 · 76.2% of closed · 38.2% of true · 33.2% of all · 4 rows"
    );
    press(&mut app, KeyCode::Tab);
    assert_eq!(
        squeeze(line_with(&screen(&mut app, 100, 25), " closed ")),
        "│ closed 76.2% 23.8% 100%"
    );
    // The mean: 192.5 / 4 = 48.125, two decimals rounding the tie to even; a share of
    // it means nothing, and the view says so.
    keys(&mut app, "m");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(
        all.contains("A share needs rows or a sum, not the mean of amount"),
        "{all}"
    );
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    let lines = screen(&mut app, 100, 25);
    assert_eq!(
        squeeze(line_with(&lines, " closed ")),
        "│ closed 48.12 30.00 42.08"
    );
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "closed and true: mean of amount 48.12 · 4 rows"
    );
}

#[test]
fn enter_keeps_a_cell_or_a_total_and_o_goes_to_a_row() {
    // A cell: two filters.
    let mut app = status_by_paid();
    keys(&mut app, "l");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(
        app.filter.filters,
        vec![
            ("status".to_string(), "= closed".to_string()),
            ("paid".to_string(), "= false".to_string())
        ]
    );
    assert_eq!(app.view.height(), 2);
    assert!(app
        .status
        .as_deref()
        .unwrap()
        .contains("status closed, paid false: 2 rows"));
    // A total: one filter.
    let mut app = status_by_paid();
    keys(&mut app, "Gh");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.filter.filters,
        vec![("paid".to_string(), "= false".to_string())]
    );
    assert_eq!(app.view.height(), 3);
    // The empty value is kept as the value list keeps it.
    let mut app = status_by_paid();
    keys(&mut app, "jjjll");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.filter.filters,
        vec![("status".to_string(), "= (null)".to_string())]
    );
    assert_eq!(app.view.height(), 1);
    // The corner keeps nothing and says so.
    let mut app = status_by_paid();
    keys(&mut app, "G");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Plot);
    assert!(app.status.as_deref().unwrap().contains("nothing to keep"));
    // o: the first row of paused and false is the ninth.
    let mut app = status_by_paid();
    keys(&mut app, "jjlo");
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.state.selected(), Some(8));
}

#[test]
fn a_block_of_two_text_columns_draws_the_grid_and_copies_it() {
    let mut app = store();
    column_on(&mut app, "customer");
    keys(&mut app, "vlp");
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Grid {
            rows: "customer".to_string(),
            cols: "paid".to_string()
        }
    );
    let lines = screen(&mut app, 100, 25);
    let squeeze = |l: String| l.split_whitespace().collect::<Vec<_>>().join(" ");
    // c00 and c01 come back on rows 10 and 11: two rows each, c00's paid at 4 only.
    assert_eq!(squeeze(line_with(&lines, " c00 ")), "│ c00 1 1 2");
    let Outcome::Copy { text, what } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert_eq!(what, "a grid of 10 values by 2 values as a Markdown table");
    let md: Vec<&str> = text.lines().collect();
    assert_eq!(md[0], "| customer | true | false | total |");
    assert_eq!(md[1], "| --- | ---: | ---: | ---: |");
    assert_eq!(md[2], "| c00 | 1 | 1 | 2 |");
    assert_eq!(md.last().copied(), Some("| total | 9 | 3 | 12 |"));
    let Outcome::Copy { text, .. } = chart_key(&mut app, 'Y') else {
        panic!("Y copies");
    };
    assert!(text.starts_with("customer × paid · rows"), "{text}");
    assert!(text.contains("c00 and true: 1 row"), "{text}");
}

#[test]
fn a_grid_reopens_on_its_cell_view_and_measure() {
    let mut app = status_by_paid();
    keys(&mut app, "jl");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
    column_on(&mut app, "status");
    keys(&mut app, "pv/paid");
    press(&mut app, KeyCode::Enter);
    assert!(screen(&mut app, 100, 25)[0].contains("share of the row"));
    assert!(bottom_line(&mut app, 100, 25).starts_with("active and false:"));
}

#[test]
fn a_grid_wider_than_the_pane_scrolls_and_keeps_its_first_column() {
    let n = 400;
    let df = df! {
        "city" => (0..n).map(|i| format!("City number {:02}", i % 30)).collect::<Vec<_>>(),
        "plan" => (0..n).map(|i| ["free", "pro", "team"][i % 3]).collect::<Vec<_>>(),
    }
    .unwrap();
    let mut app = App::new(df, "wide.csv".to_string(), crate::theme::default_theme());
    column_on(&mut app, "plan");
    keys(&mut app, "pv/city");
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 60, 20);
    assert!(
        lines[0].contains("city: top 12 of 30 values"),
        "{}",
        lines[0]
    );
    assert!(lines[1].ends_with("▸│"), "{}", lines[1]);
    assert!(!lines[1].contains('◂'));
    assert!(
        lines[18].contains("Grid · columns 1 to 2 of 14"),
        "{}",
        lines[18]
    );
    for _ in 0..13 {
        keys(&mut app, "l");
    }
    let lines = screen(&mut app, 60, 20);
    assert!(
        lines[1].contains('◂') && lines[1].contains("total"),
        "{}",
        lines[1]
    );
    assert!(line_with(&lines, "│ free ").contains("134"), "{}", lines[2]);
    assert!(bottom_line(&mut app, 60, 20).starts_with("free: 134 rows"));
}

#[test]
fn grids_fit_their_area_at_every_size() {
    for tabs in 0..4 {
        for (w, h) in [(100, 25), (150, 30), (60, 14), (40, 10), (20, 6), (1, 1)] {
            let mut app = status_by_paid();
            for _ in 0..tabs {
                press(&mut app, KeyCode::Tab);
            }
            let mut chart = app.plot.chart.take().unwrap();
            let area = Rect::new(2, 1, w, h);
            let mut buf = Buffer::empty(Rect::new(0, 0, w + 4, h + 2));
            let theme = crate::theme::default_theme();
            chart.render(&mut buf, theme, area, &app.view, app.view_version);
            for y in 0..h + 2 {
                for x in 0..w + 4 {
                    if !area.contains((x, y).into()) {
                        assert_eq!(buf[(x, y)].symbol(), " ", "{tabs} {w}x{h} at {x},{y}");
                    }
                }
            }
        }
    }
}

/// A scatter of total against weight in the shop.
fn shop_scatter() -> App {
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "pv/weight");
    press(&mut app, KeyCode::Enter);
    screen(&mut app, 100, 25);
    app
}

#[test]
fn b_colours_the_dots_by_a_text_column_and_b_again_takes_it_away() {
    let mut app = shop_scatter();
    let point = app.plot.chart.as_ref().unwrap().point();
    keys(&mut app, "b");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(
        lines.contains("Colour by") && lines.contains("region") && lines.contains("3 values"),
        "{lines}"
    );
    assert!(!lines.contains("no colour"), "nothing to take away yet");
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 100, 25);
    assert!(
        lines[0].contains("weight against total by region · rank correlation 0.14 · 59 points"),
        "{}",
        lines[0]
    );
    // Three values of 20 rows each (19 for the one with the empty total): a colour each.
    assert!(
        lines[1].contains("■ East") && lines[1].contains("■ North") && lines[1].contains("■ South"),
        "{}",
        lines[1]
    );
    assert!(!lines[1].contains("other"));
    assert_eq!(
        app.plot.chart.as_ref().unwrap().point(),
        point,
        "b moves no point"
    );
    let i = point.unwrap();
    let region =
        ["North", "South", "East"][app.plot.chart.as_ref().unwrap().points().unwrap().row[i] % 3];
    let bottom = bottom_line(&mut app, 100, 25);
    assert!(
        bottom.contains(&format!("· region {region}   row")),
        "{bottom}"
    );
    // The dots take the series colours of the theme.
    let theme = crate::theme::default_theme();
    let mut chart = app.plot.chart.take().unwrap();
    let area = Rect::new(0, 0, 100, 22);
    let mut buf = Buffer::empty(area);
    chart.render(&mut buf, theme, area, &app.view, app.view_version);
    let coloured = (0..100u16)
        .flat_map(|x| (2..18u16).map(move |y| (x, y)))
        .filter(|p| ('⠁'..='⣿').contains(&buf[*p].symbol().chars().next().unwrap_or(' ')))
        .filter(|p| buf[*p].bg != theme.accent)
        .map(|p| buf[p].fg)
        .collect::<std::collections::HashSet<_>>();
    assert!(
        coloured.iter().all(|c| theme.series[..3].contains(c)),
        "{coloured:?}"
    );
    app.plot.chart = Some(chart);
    // b again: no colour first.
    keys(&mut app, "b");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(lines.contains("no colour"), "{lines}");
    press(&mut app, KeyCode::Enter);
    assert!(screen(&mut app, 100, 25)[0]
        .contains("weight against total · rank correlation 0.14 · 59 points"));
    // It reopens as it was left: coloured.
    keys(&mut app, "b");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    let mut app2 = app;
    column_on(&mut app2, "total");
    keys(&mut app2, "pv/weight");
    press(&mut app2, KeyCode::Enter);
    assert!(screen(&mut app2, 100, 25)[0].contains("by region"));
}

#[test]
fn the_title_gives_the_rank_correlation() {
    // Ranks differ by -1 1 -1 1 0: 1 - 6 · 4 / (5 · 24) = 0.80.
    let df = df! {
        "a" => [1.0f64, 2.0, 3.0, 4.0, 5.0],
        "b" => [2.0f64, 1.0, 4.0, 3.0, 5.0],
    }
    .unwrap();
    let mut app = App::new(df, "ab.csv".to_string(), crate::theme::default_theme());
    keys(&mut app, "vlp");
    let lines = screen(&mut app, 100, 25);
    assert!(
        lines[0].contains("b against a · rank correlation 0.80 · 5 points"),
        "{}",
        lines[0]
    );
}

#[test]
fn tab_draws_the_median_in_ranges_and_enter_keeps_one() {
    let n = 200;
    let df = df! {
        "size" => (0..n).map(|i| (i % 100) as i64).collect::<Vec<_>>(),
        "price" => (0..n).map(|i| (2 * (i % 100) + i / 100) as f64).collect::<Vec<_>>(),
    }
    .unwrap();
    let mut app = App::new(df, "sp.csv".to_string(), crate::theme::default_theme());
    keys(&mut app, "vlp");
    screen(&mut app, 100, 25);
    let point = app.plot.chart.as_ref().unwrap().point();
    press(&mut app, KeyCode::Tab);
    let lines = screen(&mut app, 100, 25);
    assert!(
        lines[0].contains("median of price in ranges of size · rank correlation 1.00 · 200 points"),
        "{}",
        lines[0]
    );
    assert!(lines.join("\n").contains('━') && lines.join("\n").contains('░'));
    assert!(
        lines[23].contains("Median in ranges · 10 rows or more each"),
        "{}",
        lines[23]
    );
    // The first range, read against its own rows.
    keys(&mut app, "g");
    let range = app.plot.chart.as_mut().unwrap().scatter_ranges().unwrap()[0].clone();
    let mut ys: Vec<f64> = (0..n)
        .filter(|i| range.holds((i % 100) as f64))
        .map(|i| (2 * (i % 100) + i / 100) as f64)
        .collect();
    ys.sort_by(f64::total_cmp);
    let rank = |q: f64| ys[crate::app::nearest_rank(ys.len(), q).unwrap()];
    assert!(range.rows >= 10 && range.rows == ys.len());
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        format!(
            "size {}   {} rows · median price {} · p25 {} · p75 {}",
            range.label(),
            ys.len(),
            rank(0.5),
            rank(0.25),
            rank(0.75)
        )
    );
    // l moves a range; Tab goes back to the same point.
    keys(&mut app, "l");
    assert!(!bottom_line(&mut app, 100, 25).starts_with(&format!("size {} ", range.label())));
    let Outcome::Copy { text, .. } = chart_key(&mut app, 'M') else {
        panic!("M copies the ranges");
    };
    assert!(
        text.starts_with("| size | rows | p25 | median | p75 |"),
        "{text}"
    );
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.plot.chart.as_ref().unwrap().point(), point);
    press(&mut app, KeyCode::Tab);
    keys(&mut app, "g");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.view.height(), range.rows);
    assert_eq!(
        app.filter.filters[0].1,
        format!(">= {}", scale::exact(range.lo))
    );
}

#[test]
fn a_box_on_the_dots_keeps_the_rows_inside_it() {
    let mut app = shop_scatter();
    keys(&mut app, "V");
    let bottom = bottom_line(&mut app, 100, 25);
    assert!(bottom.contains(" in the box"), "{bottom}");
    assert!(screen(&mut app, 100, 25)[24].contains("Grow the box"));
    // Grow it over the whole plot: every point is inside.
    for _ in 0..100 {
        keys(&mut app, "hk");
    }
    let bottom = bottom_line(&mut app, 100, 25);
    assert!(
        bottom.starts_with("1 row in the box") || bottom.contains("in the box"),
        "{bottom}"
    );
    for _ in 0..100 {
        keys(&mut app, "lj");
    }
    // The corner went to the far end: the box spans from the start cell to it.
    let (n, xs, ys) = app.plot.chart.as_ref().unwrap().box_rows().unwrap();
    assert!(n > 0);
    assert!(bottom_line(&mut app, 100, 25).starts_with(&format!("{} in the box", rows(n))));
    // Esc drops the box and keeps the chart; V again, and Enter keeps the rows.
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Plot);
    assert!(app.plot.chart.as_ref().unwrap().boxsel.is_none());
    keys(&mut app, "V");
    for _ in 0..100 {
        keys(&mut app, "lj");
    }
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.view.height(), n);
    assert_eq!(
        app.filter.filters,
        vec![
            ("total".to_string(), format!(">= {}", scale::exact(xs.0))),
            ("total".to_string(), format!("<= {}", scale::exact(xs.1))),
            ("weight".to_string(), format!(">= {}", scale::exact(ys.0))),
            ("weight".to_string(), format!("<= {}", scale::exact(ys.1))),
        ]
    );
}

#[test]
fn b_splits_a_time_series_and_b_again_joins_it() {
    let mut app = store();
    column_on(&mut app, "day");
    keys(&mut app, "pl");
    screen(&mut app, 100, 25);
    let before = bottom_line(&mut app, 100, 25);
    keys(&mut app, "b");
    let lines = screen(&mut app, 100, 25).join("\n");
    assert!(
        lines.contains("Split by") && !lines.contains("no split"),
        "{lines}"
    );
    // Ten customers are too many lines: said, and the list stays.
    keys(&mut app, "/cust");
    press(&mut app, KeyCode::Enter);
    assert!(app
        .status
        .as_deref()
        .unwrap()
        .contains("customer has 10 values"));
    assert!(app.plot.chart.as_ref().unwrap().picker.is_some());
    press(&mut app, KeyCode::Esc);
    keys(&mut app, "/stat");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Timeline {
            time: "day".into(),
            value: None,
            by: Some("status".into())
        }
    );
    let lines = screen(&mut app, 100, 25);
    assert!(lines[0].contains("day by status"), "{}", lines[0]);
    // The cursor keeps its day: 2025-03-02 holds rows 4 to 7, closed, active, empty
    // and closed.
    let after = bottom_line(&mut app, 100, 25);
    assert_eq!(before, "2025-03-02   4 rows");
    assert_eq!(
        after,
        "2025-03-02   (empty) 1 row · active 1 row · closed 2 rows · paused 0 rows"
    );
    keys(&mut app, "b");
    assert!(screen(&mut app, 100, 25).join("\n").contains("no split"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Timeline {
            time: "day".into(),
            value: None,
            by: None
        }
    );
    // Split again, close, and p opens it split.
    keys(&mut app, "b/stat");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    column_on(&mut app, "day");
    keys(&mut app, "p");
    assert!(screen(&mut app, 100, 25)[0].contains("day by status"));
}

#[test]
fn the_scatter_views_fit_their_area_at_every_size() {
    for step in ["", "b\r", "\t", "V"] {
        for (w, h) in [(100, 25), (150, 30), (60, 14), (40, 10), (20, 6), (1, 1)] {
            let mut app = shop_scatter();
            for c in step.chars() {
                match c {
                    '\r' => press(&mut app, KeyCode::Enter),
                    '\t' => press(&mut app, KeyCode::Tab),
                    c => keys(&mut app, &c.to_string()),
                }
            }
            let mut chart = app.plot.chart.take().unwrap();
            let area = Rect::new(2, 1, w, h);
            let mut buf = Buffer::empty(Rect::new(0, 0, w + 4, h + 2));
            let theme = crate::theme::default_theme();
            chart.render(&mut buf, theme, area, &app.view, app.view_version);
            for y in 0..h + 2 {
                for x in 0..w + 4 {
                    if !area.contains((x, y).into()) {
                        assert_eq!(buf[(x, y)].symbol(), " ", "{step:?} {w}x{h} at {x},{y}");
                    }
                }
            }
        }
    }
}

/// Twenty emails over 21 rows: nineteen appear once, one twice.
fn emails() -> App {
    let mut list: Vec<String> = (0..20).map(|i| format!("p{i:02}@example.com")).collect();
    list.push("p07@example.com".to_string());
    let df = df! { "email" => list, "n" => (0..21).collect::<Vec<i64>>() }.unwrap();
    App::new(df, "emails.csv".to_string(), crate::theme::default_theme())
}

#[test]
fn bars_of_a_column_of_values_seen_once_open_on_values_by_rows() {
    let mut app = emails();
    keys(&mut app, "p");
    let lines = screen(&mut app, 100, 25);
    assert!(
        lines[0].contains(
            "email · values by their rows · 21 rows · 20 values · most values appear once"
        ),
        "{}",
        lines[0]
    );
    assert!(line_with(&lines, "│ 1 row ").ends_with("19 values  95.0%"));
    assert!(line_with(&lines, "│ 2 rows ").ends_with("1 value   5.0%"));
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "1 row: 19 values · 95.0% of values · 19 rows · 90.5% of rows"
    );
    assert!(lines[23].contains("Values by rows"), "{}", lines[23]);
    keys(&mut app, "j");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "2 rows: 1 value · 5.0% of values · 2 rows · 9.5% of rows"
    );
    // m and s say where they work.
    keys(&mut app, "m");
    assert!(app.status.as_deref().unwrap().contains("Tab goes back"));
    // Tab: the plain bars; again, back on the same line.
    press(&mut app, KeyCode::Tab);
    assert!(screen(&mut app, 100, 25)[0].contains("email · 21 rows · 20 values ─"));
    press(&mut app, KeyCode::Tab);
    assert!(bottom_line(&mut app, 100, 25).starts_with("2 rows:"));
    let Outcome::Copy { text, .. } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert_eq!(
        text,
        "| rows per value of email | values | share of values | rows | share of rows |\n\
         | --- | ---: | ---: | ---: | ---: |\n\
         | 1 row | 19 | 95.0% | 19 | 90.5% |\n\
         | 2 rows | 1 | 5.0% | 2 | 9.5% |"
    );
    // Enter keeps the rows of the values on the line: an `in` list.
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.view.height(), 2);
    assert_eq!(app.filter.filters[0].1, "in [\"p07@example.com\"]");
    assert!(app
        .status
        .as_deref()
        .unwrap()
        .contains("email values with 2 rows: 2 rows"));
}

#[test]
fn values_by_rows_is_a_tab_away_in_any_bars_and_reopens_as_left() {
    let mut app = store();
    column_on(&mut app, "status");
    keys(&mut app, "p");
    assert!(screen(&mut app, 100, 25)[0].contains("status · 12 rows · 4 values ─"));
    // The cursor on closed (6 rows): Tab lands on the line of 6 rows.
    press(&mut app, KeyCode::Tab);
    let lines = screen(&mut app, 100, 25);
    assert!(
        lines[0].contains("status · values by their rows · 12 rows · 4 values ─"),
        "{}",
        lines[0]
    );
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "6 rows: 1 value · 25.0% of values · 6 rows · 50.0% of rows"
    );
    let labels: Vec<String> = lines[1..5]
        .iter()
        .map(|l| {
            l.trim_start_matches('│')
                .split("  ")
                .next()
                .unwrap()
                .trim()
                .to_string()
        })
        .collect();
    assert_eq!(labels, vec!["1 row", "2 rows", "3 rows", "6 rows"]);
    press(&mut app, KeyCode::Esc);
    column_on(&mut app, "status");
    keys(&mut app, "p");
    assert!(screen(&mut app, 100, 25)[0].contains("values by their rows"));
    // A column of values seen once opens on the plain bars once it was left there.
    let mut app = emails();
    keys(&mut app, "p");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Esc);
    keys(&mut app, "p");
    assert!(screen(&mut app, 100, 25)[0].contains("email · 21 rows · 20 values ─"));
}

#[test]
fn the_new_views_name_each_of_their_keys_once() {
    type Setup = fn() -> App;
    let cases: [(Setup, &str, &[&str]); 5] = [
        (
            status_by_paid,
            "",
            &["h j k l", "Enter", "m ", "Tab", "Esc"],
        ),
        (
            shop_scatter,
            "",
            &["h j k l", "V  Box", "b  Colour by", "Tab", "Esc"],
        ),
        (shop_scatter, "\t", &["h l", "Enter", "Tab", "Esc"]),
        (shop_scatter, "V", &["h j k l", "Enter", "Esc"]),
        (emails, "p", &["j k", "Enter", "Tab", "Esc"]),
    ];
    for (setup, steps, names) in cases {
        let mut app = setup();
        for c in steps.chars() {
            match c {
                '\t' => press(&mut app, KeyCode::Tab),
                c => keys(&mut app, &c.to_string()),
            }
        }
        let lines = screen(&mut app, 150, 30);
        let bar = &lines[29];
        for key in names {
            assert_eq!(bar.matches(key).count(), 1, "{steps:?} {key:?}: {bar}");
        }
    }
}

#[test]
fn a_title_too_long_for_the_pane_leaves_out_its_last_parts_and_says_so() {
    let mut app = shop_scatter();
    press(&mut app, KeyCode::Tab);
    let lines = screen(&mut app, 60, 20);
    assert!(
        lines[0].starts_with("╭ median of weight in ranges of total · … ─"),
        "{}",
        lines[0]
    );
    let lines = screen(&mut app, 100, 25);
    assert!(
        lines[0].contains("rank correlation 0.14 · 59 points · 1 row without both ─"),
        "{}",
        lines[0]
    );
}

#[test]
fn other_and_the_totals_are_not_shaded_nor_counted_in_the_shades() {
    // Thirty cities of 13 or 14 rows over three plans: `other` holds 18 of them.
    let mut app = {
        let n = 400;
        let df = df! {
            "plan" => (0..n).map(|i| ["free", "pro", "team"][i % 3]).collect::<Vec<_>>(),
            "city" => (0..n).map(|i| format!("c{:02}", i % 30)).collect::<Vec<_>>(),
        }
        .unwrap();
        App::new(df, "c.csv".to_string(), crate::theme::default_theme())
    };
    column_on(&mut app, "plan");
    keys(&mut app, "pv/city");
    press(&mut app, KeyCode::Enter);
    let theme = crate::theme::default_theme();
    let mut chart = app.plot.chart.take().unwrap();
    let area = Rect::new(0, 0, 150, 27);
    let mut buf = Buffer::empty(area);
    chart.render(&mut buf, theme, area, &app.view, app.view_version);
    let text: Vec<String> = (0..27)
        .map(|y| (0..150).map(|x| buf[(x, y)].symbol().to_string()).collect())
        .collect();
    let row = text.iter().position(|l| l.contains("│ pro ")).unwrap() as u16;
    let other = text[1].find("other").unwrap();
    let other_x = text[1][..other].chars().count() as u16 + 2;
    assert_eq!(buf[(other_x, row)].bg, theme.bg, "{}", text[row as usize]);
    // A city falls on one plan only (i % 30 fixes i % 3): its cell holds its 13 or 14
    // rows. The top shade is the fullest city, 14, not other's 80 or so.
    let key = text.iter().find(|l| l.contains("shade")).unwrap();
    assert!(
        key.contains("up to 14 ") && !key.contains("up to 8"),
        "{key}"
    );
}

/// 120 orders: `items` 1 to 4 (a measure by the guess), `customer` numbers of four
/// digits with 55 different values, each on two or three rows (an id that repeats),
/// `amount` with decimals.
fn kinds_frame() -> App {
    let df = df! {
        "items" => (0..120).map(|i| 1 + i % 4).collect::<Vec<i64>>(),
        "customer" => (0..120).map(|i| 1000 + i % 55).collect::<Vec<i64>>(),
        "amount" => (0..120).map(|i| 0.5 + i as f64 * 1.25).collect::<Vec<f64>>(),
    }
    .unwrap();
    App::new(df, "kinds.csv".to_string(), crate::theme::default_theme())
}

fn chart_kind(app: &App) -> Kind {
    app.plot.chart.as_ref().unwrap().kind.clone()
}

#[test]
fn p_on_a_number_goes_by_its_kind() {
    let mut app = kinds_frame();
    use crate::kind::Kind as K;
    column_on(&mut app, "items");
    assert_eq!(app.column_kind(0), K::Measure);
    keys(&mut app, "p");
    assert_eq!(
        chart_kind(&app),
        Kind::Histogram {
            col: "items".into()
        }
    );
    press(&mut app, KeyCode::Esc);
    // t in the info box makes it a category: p draws its bars.
    keys(&mut app, "e");
    while app.column_kind(0) != K::Category {
        keys(&mut app, "t");
    }
    press(&mut app, KeyCode::Esc);
    keys(&mut app, "p");
    assert_eq!(
        chart_kind(&app),
        Kind::Bars {
            col: "items".into()
        }
    );
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Bars · sorted by rows"), "{all}");
    press(&mut app, KeyCode::Esc);
    // Back to a measure: the histogram again, not the bars left a moment ago.
    app.info.chosen.insert("items".into(), K::Measure);
    keys(&mut app, "p");
    assert_eq!(
        chart_kind(&app),
        Kind::Histogram {
            col: "items".into()
        }
    );
    press(&mut app, KeyCode::Esc);
    // An id draws bars opened on "values by rows".
    column_on(&mut app, "customer");
    assert_eq!(app.column_kind(1), K::Id);
    keys(&mut app, "p");
    assert_eq!(
        chart_kind(&app),
        Kind::Bars {
            col: "customer".into()
        }
    );
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Values by rows"), "{all}");
    press(&mut app, KeyCode::Esc);
    // The decimals stay a histogram.
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    assert_eq!(
        chart_kind(&app),
        Kind::Histogram {
            col: "amount".into()
        }
    );
}

#[test]
fn bars_left_under_one_kind_do_not_come_back_under_another() {
    use crate::kind::Kind as K;
    let mut app = kinds_frame();
    column_on(&mut app, "customer");
    app.info.chosen.insert("customer".into(), K::Category);
    keys(&mut app, "p");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Bars · sorted by rows"), "{all}");
    press(&mut app, KeyCode::Esc);
    // Read as an id again: the bars open on "values by rows", not as they were left.
    app.info.chosen.remove("customer");
    keys(&mut app, "p");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Values by rows"), "{all}");
    // Left on the bars, they open on the bars next time, while it stays an id.
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Esc);
    keys(&mut app, "p");
    let all = screen(&mut app, 100, 25).join("\n");
    assert!(all.contains("Bars · sorted by rows"), "{all}");
}

#[test]
fn ids_are_never_summed() {
    // kinds_frame with a city: bars of city measure amount, never customer (an id).
    let mut app = kinds_frame();
    let city: Vec<&str> = (0..120).map(|i| ["Lyon", "Oslo", "Rome"][i % 3]).collect();
    app.df
        .with_column(Series::new("city".into(), city))
        .unwrap();
    app.headers.push("city".into());
    app.column_widths.push(8);
    app.layout.rebuild(app.headers.len());
    app.update_filter();
    column_on(&mut app, "city");
    keys(&mut app, "p");
    assert_eq!(chart_kind(&app), Kind::Bars { col: "city".into() });
    // m: the list of numbers to measure leaves the id out.
    keys(&mut app, "m");
    let items: Vec<String> = app
        .plot
        .chart
        .as_ref()
        .unwrap()
        .picker
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|(n, _)| n.clone())
        .collect();
    assert_eq!(items, ["items", "amount"]);
    press(&mut app, KeyCode::Esc);
    // v onto the id: the bottom line says why, and nothing is drawn.
    keys(&mut app, "v");
    keys(&mut app, "/customer");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    assert_eq!(chart_kind(&app), Kind::Bars { col: "city".into() });
    assert_eq!(app.plot.chart.as_ref().unwrap().measure, Measure::Rows);
    assert_eq!(
        app.status.as_deref(),
        Some(" ✗ customer is an id: a sum of ids says nothing · pick a measure ")
    );
}

/// The key bar of the chart on screen at 100 × 25.
fn bar_at_100(app: &mut App) -> String {
    let lines = screen(app, 100, 25);
    lines[24].clone()
}

#[test]
fn a_narrow_key_bar_keeps_the_keys_that_open_something() {
    let has = |bar: &str, keys: &[&str]| {
        for key in keys {
            assert!(bar.contains(key), "{key}: {bar}");
        }
    };
    let (v, tab, m, b) = (" v  Versus ", " Tab ", " m  Measure ", " b  ");
    // Histogram, percentiles, share curve, running total: the keys of what is on
    // screen and the next view stay; in the histogram and the running total v goes.
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    for (moving, next) in [
        (" h l  Bin ", " Tab  Percentiles "),
        (" j k  Line ", " Tab  Share curve "),
        (" h l  Move ", " Tab  Running total "),
        (" h l  Bin ", " Tab  Histogram "),
    ] {
        has(&bar_at_100(&mut app), &[moving, " o  Go to row ", next]);
        press(&mut app, KeyCode::Tab);
    }
    press(&mut app, KeyCode::Esc);
    // Bars and values by rows; a box per value; a grid and its shares.
    column_on(&mut app, "status");
    keys(&mut app, "p");
    has(&bar_at_100(&mut app), &[v, tab, m]);
    press(&mut app, KeyCode::Tab);
    has(&bar_at_100(&mut app), &[v, tab]);
    press(&mut app, KeyCode::Tab);
    keys(&mut app, "v/customer");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(chart_kind(&app), Kind::Grid { .. }));
    for _ in 0..4 {
        has(&bar_at_100(&mut app), &[v, tab, m]);
        press(&mut app, KeyCode::Tab);
    }
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    column_on(&mut app, "amount");
    keys(&mut app, "pv/status");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(chart_kind(&app), Kind::Boxes { .. }));
    has(&bar_at_100(&mut app), &[v, tab]);
    // A scatter and its medians.
    let mut app = shop();
    column_on(&mut app, "total");
    keys(&mut app, "pv/weight");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(chart_kind(&app), Kind::Scatter { .. }));
    has(&bar_at_100(&mut app), &[v, tab, b]);
    press(&mut app, KeyCode::Tab);
    has(&bar_at_100(&mut app), &[v, tab]);
    // Rows over time, weekday by hour, a line per value.
    let mut app = traffic();
    column_on(&mut app, "first");
    keys(&mut app, "p");
    has(&bar_at_100(&mut app), &[v, tab, b]);
    press(&mut app, KeyCode::Tab);
    has(&bar_at_100(&mut app), &[v, tab, b]);
    press(&mut app, KeyCode::Tab);
    keys(&mut app, "b/page");
    press(&mut app, KeyCode::Enter);
    has(&bar_at_100(&mut app), &[v, tab, b]);
}

/// The amounts of the store sorted: 2.5 5 7 10 15 30 50 70 90 100 200 (11 rows with a
/// value of 12; the sum is 579.5).
fn store_histogram() -> App {
    let mut app = store();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    app
}

#[test]
fn the_status_line_gives_the_median_its_usual_range_and_the_mean() {
    let mut app = store_histogram();
    // The median is the 6th (30), p10 the 2nd (5), p90 the 10th (100); the mean
    // 579.5 / 11 = 52.68.
    let lines = screen(&mut app, 100, 25);
    assert!(
        line_with(&lines, "Histogram · ").ends_with("| median 30 (p10 5 · p90 100) · mean 52.7"),
        "{lines:?}"
    );
    // Fewer than ten rows: no p10 and p90.
    let df = df! { "n" => [1.5f64, 2.5, 4.0] }.unwrap();
    let mut app = App::new(df, "n.csv".to_string(), crate::theme::default_theme());
    keys(&mut app, "p");
    let lines = screen(&mut app, 100, 25);
    assert!(line_with(&lines, "Histogram · ").ends_with("| median 2.5 · mean 2.67"));
}

#[test]
fn a_long_tail_opens_on_a_log_scale_and_says_why_until_x() {
    // 5,000 is 250 times the median (20).
    let df = df! { "n" => [12.0f64, 13.0, 20.0, 50.0, 1_000.0, 5_000.0] }.unwrap();
    let mut app = App::new(df, "n.csv".to_string(), crate::theme::default_theme());
    keys(&mut app, "p");
    let lines = screen(&mut app, 100, 25);
    assert!(line_with(&lines, "Histogram · ").contains(" · log X (max 250 × median) |"));
    // Closed and opened again, it still says why.
    keys(&mut app, "pp");
    let lines = screen(&mut app, 100, 25);
    assert!(line_with(&lines, "Histogram · ").contains(" · log X (max 250 × median) |"));
    keys(&mut app, "x");
    let lines = screen(&mut app, 100, 25);
    assert!(!line_with(&lines, "Histogram · ").contains("log X"));
    // A tail under fifty times the median opens linear.
    let mut app = store_histogram();
    assert!(!app.plot.chart.as_ref().unwrap().log_x);
    let lines = screen(&mut app, 100, 25);
    assert!(!line_with(&lines, "Histogram · ").contains("log X"));
}

#[test]
fn c_draws_a_cutoff_and_reads_it_in_a_sentence() {
    let mut app = store_histogram();
    keys(&mut app, "c");
    assert!(app.is_typing());
    let bar = bar_at_100(&mut app);
    assert!(bar.contains("Enter  Draw the cutoff"), "{bar}");
    // Only a number is typed: q is no quit here, and letters are left out.
    keys(&mut app, "q5x0");
    assert_eq!(app.mode, Mode::Plot);
    assert!(bottom_line(&mut app, 100, 25).starts_with("Cutoff, rows at or above: 50"));
    press(&mut app, KeyCode::Enter);
    assert!(!app.is_typing());
    // 50 70 90 100 200: 5 of 11, 6 below (p55), 510 of 579.5 of the sum.
    let lines = screen(&mut app, 100, 25);
    line_with(
        &lines,
        "≥ 50   5 of 11 rows with a value (45.5%) · p55 · hold 88.0% of the sum",
    );
    // The cutoff is picked: Enter keeps its rows.
    let bar = bar_at_100(&mut app);
    assert!(bar.contains("Enter  Filter"), "{bar}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.filter.filters, [("amount".into(), ">= 50".into())]);
    assert_eq!(app.view.height(), 5);
    assert_eq!(
        app.status.as_deref(),
        Some(" ✓ amount at or above 50: 5 rows ")
    );
    // It is kept with the chart, and Esc while typing gives up.
    keys(&mut app, "F");
    keys(&mut app, "p");
    let lines = screen(&mut app, 100, 25);
    line_with(&lines, "≥ 50   5 of 11");
    keys(&mut app, "c7");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Plot);
    assert_eq!(app.plot.chart.as_ref().unwrap().cutoffs, vec![50.0]);
}

#[test]
fn several_cutoffs_make_a_table_j_and_k_pick_one_d_drops_it_and_m_copies_them() {
    let mut app = store_histogram();
    // Enter alone: a cutoff where the cursor's bin starts.
    let start = {
        let chart = app.plot.chart.as_mut().unwrap();
        let c = chart.cursor();
        chart.bins().unwrap().edges[c]
    };
    keys(&mut app, "c");
    let line = bottom_line(&mut app, 100, 25);
    assert!(
        line.contains(&format!("Enter alone: {}", scale::exact_grouped(start))),
        "{line}"
    );
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "c100");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "c7");
    press(&mut app, KeyCode::Enter);
    let chart = app.plot.chart.as_ref().unwrap();
    let mut want = vec![start, 100.0, 7.0];
    want.sort_by(f64::total_cmp);
    want.dedup();
    assert_eq!(chart.cutoffs, want);
    let lines = screen(&mut app, 100, 25);
    line_with(
        &lines,
        "cutoff   rows at or above   of rows with a value   percentile   of the sum",
    );
    // 7 10 15 30 50 70 90 100 200: 9 of 11, 2 below (p18), 579.5 - 7.5 = 572.
    let words = |text: &str| -> Vec<String> {
        line_with(&lines, text)
            .split_whitespace()
            .map(str::to_string)
            .collect()
    };
    assert_eq!(words("≥ 7 ")[1..], ["≥", "7", "9", "81.8%", "p18", "98.7%"]);
    // 100 200: 2 of 11, 9 below (p82), 300 of 579.5.
    assert_eq!(
        words("≥ 100 ")[1..],
        ["≥", "100", "2", "18.2%", "p82", "51.8%"]
    );
    // M copies the list while a cutoff is picked.
    let Outcome::Copy { text, what } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert_eq!(what, format!("{} cutoffs as a Markdown table", want.len()));
    assert!(
        text.contains("| ≥ 100 | 2 | 18.2% | p82 | 51.8% |"),
        "{text}"
    );
    // k picks the one before, d drops it; h or l gives Enter back to the bins.
    keys(&mut app, "k");
    let picked = app.plot.chart.as_ref().unwrap().cut_at;
    keys(&mut app, "d");
    assert_eq!(
        app.plot.chart.as_ref().unwrap().cutoffs.len(),
        want.len() - 1
    );
    assert!(picked.is_some());
    keys(&mut app, "l");
    assert_eq!(app.plot.chart.as_ref().unwrap().cut_at, None);
    let Outcome::Copy { what, .. } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert!(what.ends_with("bins as a Markdown table"), "{what}");
    // Six at most: two are left, four more make six.
    assert_eq!(app.plot.chart.as_ref().unwrap().cutoffs.len(), 2);
    for v in ["1", "2", "3", "4"] {
        keys(&mut app, &format!("c{v}"));
        press(&mut app, KeyCode::Enter);
    }
    keys(&mut app, "c");
    assert!(!app.is_typing());
    assert!(app
        .status
        .as_deref()
        .unwrap_or_default()
        .contains("Six cutoffs at most"));
}

#[test]
fn the_table_of_percentiles_keeps_the_rows_of_a_line() {
    let mut app = store_histogram();
    press(&mut app, KeyCode::Tab);
    let lines = screen(&mut app, 100, 25);
    line_with(&lines, "amount · percentiles · 12 rows · 1 empty");
    // Eleven rows: min, p10, p25, p50, p75, p90 and max; no p5 or p1.
    assert!(line_with(&lines, "p25 ").contains("7"));
    assert!(!lines.iter().any(|l| l.contains("p5 ") || l.contains("p1 ")));
    // g: min; j: p10, the 2nd (5): ten rows at or above hold 577 of 579.5.
    keys(&mut app, "gj");
    assert_eq!(
        bottom_line(&mut app, 100, 25),
        "p10   ≥ 5   10 of 11 rows with a value (90.9%) · hold 99.6% of the sum"
    );
    // At 100 cells the keys of the table and the next view all stay.
    let bar = bar_at_100(&mut app);
    for key in [
        " j k  Line ",
        "Enter  Keep ≥",
        "<  Keep ≤",
        " o  Go to row ",
        " Tab ",
    ] {
        assert!(bar.contains(key), "{key}: {bar}");
    }
    // o goes to the row holding 5; Enter keeps the rows at or above, < at or below.
    let key = KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE);
    assert_eq!(
        app.plot.handle_key(&key, &app.view, app.view_version),
        Outcome::GoToRow(3)
    );
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.filter.filters, [("amount".into(), ">= 5".into())]);
    assert_eq!(app.view.height(), 10);
    keys(&mut app, "F");
    keys(&mut app, "p<");
    assert_eq!(app.filter.filters, [("amount".into(), "<= 5".into())]);
    assert_eq!(app.view.height(), 2);
}

#[test]
fn with_a_filter_on_the_histogram_reads_all_rows_beside_these() {
    // Closed: 2.5 10 30 50 70 90 (sum 252.5).
    let mut app = store();
    app.add_filter("status", "= closed").unwrap();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    let lines = screen(&mut app, 100, 25);
    // A second strip, of all rows, and the share of all rows in the cursor's bin.
    assert!(lines.iter().any(|l| l.starts_with("│ all ")), "{lines:?}");
    assert!(bottom_line(&mut app, 100, 25).contains(" · all rows "));
    let chart = app.plot.chart.as_ref().unwrap();
    assert!(chart
        .all
        .as_ref()
        .is_some_and(|a| !a.own && a.sample.sorted.len() == 11));
    // 50 70 90: 3 of 6, p50, 210 of 252.5; all rows 5 of 11.
    keys(&mut app, "c50");
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 150, 30);
    line_with(
        &lines,
        "≥ 50   3 of 6 rows (50.0%) · p50 · hold 83.2% of the sum   all rows: 5 of 11 (45.5%)",
    );
    let Outcome::Copy { text, .. } = chart_key(&mut app, 'M') else {
        panic!("M copies");
    };
    assert!(
        text.contains("| ≥ 50 | 3 | 50.0% | p50 | 83.2% | 5 | 45.5% |"),
        "{text}"
    );
    // A filter on the column itself: its rows are a slice of all rows, not drawn
    // behind them.
    let df = app.df.clone();
    let chart = app.plot.chart.as_mut().unwrap();
    chart.set_all(
        Some(&df),
        &["status".to_string(), "amount".to_string()],
        "all rows",
    );
    assert!(chart.all.as_ref().is_some_and(|a| a.own));
    press(&mut app, KeyCode::Esc);
    // Without a filter, nothing of all rows.
    keys(&mut app, "F");
    keys(&mut app, "p");
    screen(&mut app, 100, 25);
    assert!(app.plot.chart.as_ref().unwrap().all.is_none());
}

#[test]
fn all_rows_are_drawn_behind_the_filtered_ones_unless_the_filter_is_on_the_column() {
    // Cells drawn in the colour of all rows behind the bars, on a frame of the app.
    let behind = |app: &mut App| -> usize {
        let mut terminal = Terminal::new(TestBackend::new(100, 25)).unwrap();
        terminal
            .draw(|frame| crate::ui::ui(frame, app, frame.area()))
            .unwrap();
        let theme = crate::theme::default_theme();
        let shade = draw::mix(theme.bg, theme.info, 0.28);
        let buf = terminal.backend().buffer();
        buf.content().iter().filter(|c| c.bg == shade).count()
    };
    let mut app = store();
    // Read as a measure whatever few values a filter leaves: a histogram each time.
    app.info
        .chosen
        .insert("amount".to_string(), crate::kind::Kind::Measure);
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    assert_eq!(behind(&mut app), 0, "no filter: nothing behind");
    press(&mut app, KeyCode::Esc);
    app.add_filter("status", "= closed").unwrap();
    keys(&mut app, "p");
    assert!(behind(&mut app) > 0, "all rows behind the closed ones");
    // On the amount itself: these rows are a slice of all rows, nothing behind.
    press(&mut app, KeyCode::Esc);
    app.add_filter("amount", ">= 5").unwrap();
    keys(&mut app, "p");
    let drawn = behind(&mut app);
    let chart = app.plot.chart.as_ref().unwrap();
    assert!(
        matches!(chart.kind, Kind::Histogram { .. }),
        "{:?}",
        chart.kind
    );
    assert!(chart.all.as_ref().is_some_and(|a| a.own));
    assert_eq!(drawn, 0);
}

#[test]
fn a_narrow_status_line_leaves_out_whole_parts_and_keeps_the_filter_and_the_cut() {
    // The first 12 rows of a longer result, the closed ones: 2.5 10 30 50 70 90. The
    // median is the 3rd (30), the mean 252.5 / 6 = 42.1 (the values have one decimal).
    let mut app = store();
    app.partial = true;
    app.add_filter("status", "= closed").unwrap();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let lines = screen(&mut app, w, h);
        let status = lines[h as usize - 2].trim_end().to_string();
        assert!(status.ends_with(" | first 12 rows only"), "{w}: {status}");
        assert!(status.contains(" | median 30"), "{w}: {status}");
        assert!(status.contains("status: = closed"), "{w}: {status}");
        assert!(!status.contains('…'), "{w}: {status}");
        // At 80 cells the mean goes, whole (`ui::fit_status` has the whole order).
        assert_eq!(status.contains(" · mean 42.1 |"), w > 80, "{w}: {status}");
    }
}

#[test]
fn a_cut_result_calls_its_rows_the_first_rows_not_all_rows() {
    // Closed: 3 of 6 at or above 50; the first 12 rows, 11 with a value: 5.
    let mut app = store();
    app.partial = true;
    app.add_filter("status", "= closed").unwrap();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    let lines = screen(&mut app, 150, 30);
    assert!(
        lines.iter().any(|l| l.starts_with("│first ")),
        "{}",
        lines.join("\n")
    );
    let readout = bottom_line(&mut app, 150, 30);
    assert!(readout.contains(" · first 12 rows "), "{readout}");
    assert!(!lines.join("\n").contains("all rows"));
    keys(&mut app, "c50");
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 150, 30);
    line_with(
        &lines,
        "≥ 50   3 of 6 rows (50.0%) · p50 · hold 83.2% of the sum   first 12 rows: 5 of 11 (45.5%)",
    );
    keys(&mut app, "c70");
    press(&mut app, KeyCode::Enter);
    let lines = screen(&mut app, 150, 30);
    let head = line_with(&lines, "cutoff ");
    assert!(
        head.contains("first 12 rows at or above") && head.ends_with("of first 12 rows"),
        "{head}"
    );
}

#[test]
fn the_key_bar_keeps_the_keys_of_the_bins_and_the_cutoffs_in_a_narrow_pane() {
    let mut app = store_histogram();
    let bar = |app: &mut App, w: u16, h: u16| screen(app, w, h)[h as usize - 1].clone();
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let b = bar(&mut app, w, h);
        for key in [
            " h l  Bin ",
            " Enter  Filter ",
            " o  Go to row ",
            " c  Cutoff ",
            " Esc ",
        ] {
            assert!(b.contains(key), "{w}: {key}: {b}");
        }
        assert_eq!(b.contains(" Tab  Percentiles "), w >= 100, "{w}: {b}");
    }
    // Two cutoffs, the last picked: j k and d come before the other views; at 80
    // cells, going to a row gives way.
    keys(&mut app, "c20");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "c100");
    press(&mut app, KeyCode::Enter);
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let b = bar(&mut app, w, h);
        for key in [
            " h l  Bin ",
            " j k  Pick ",
            " d  Drop ",
            " Enter  Filter ",
            " c  Cutoff ",
            " Esc ",
        ] {
            assert!(b.contains(key), "{w}: {key}: {b}");
        }
        assert_eq!(b.contains(" o  Go to row "), w >= 100, "{w}: {b}");
    }
}

#[test]
fn the_bars_keep_their_height_while_cutoffs_come_and_go() {
    let mut app = store_histogram();
    let axis = |app: &mut App| {
        screen(app, 100, 25)
            .iter()
            .position(|l| l.contains('└'))
            .unwrap()
    };
    let none = axis(&mut app);
    keys(&mut app, "c20");
    press(&mut app, KeyCode::Enter);
    let one = axis(&mut app);
    // From the first cutoff on, the room of the longest list (six and a header).
    assert_eq!(none - one, 7);
    for v in ["50", "100", "7"] {
        keys(&mut app, &format!("c{v}"));
        press(&mut app, KeyCode::Enter);
        assert_eq!(axis(&mut app), one, "{v}");
    }
    keys(&mut app, "dd");
    assert_eq!(axis(&mut app), one);
}

#[test]
fn d_without_a_cutoff_says_there_is_none() {
    let mut app = store_histogram();
    keys(&mut app, "d");
    assert_eq!(
        app.status.as_deref(),
        Some(" No cutoff to drop: c adds one ")
    );
}

#[test]
fn the_percentile_table_drops_whole_columns_in_a_narrow_pane() {
    // With a filter, the table has the columns of all rows too: at 80 cells, whole
    // columns go and the last header is whole.
    let mut app = store();
    app.add_filter("status", "= closed").unwrap();
    column_on(&mut app, "amount");
    keys(&mut app, "p");
    press(&mut app, KeyCode::Tab);
    for (w, h) in [(150, 30), (100, 25), (80, 24), (60, 24)] {
        let lines = screen(&mut app, w, h);
        let head = line_with(&lines, " value ");
        let last = head.rsplit("   ").next().unwrap().trim();
        assert!(
            [
                "of the sum",
                "of rows",
                "of all rows",
                "all rows at or above"
            ]
            .contains(&last),
            "{w}: {head}"
        );
        assert_eq!(
            head.contains("all rows at or above"),
            w >= 100,
            "{w}: {head}"
        );
        assert_eq!(head.contains("of all rows"), w >= 80, "{w}: {head}");
    }
}

#[test]
fn the_column_picker_puts_the_column_named_as_typed_first() {
    let df = df! {
        "amount" => [1.0f64, 5.0, 2.5, 8.0],
        "subtotal" => [1.0f64, 4.0, 2.0, 7.0],
        "total" => [1.2f64, 4.4, 2.2, 7.7],
    }
    .unwrap();
    let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
    column_on(&mut app, "amount");
    keys(&mut app, "pv/TOTAL");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.plot.chart.as_ref().unwrap().kind,
        Kind::Scatter {
            x: "amount".into(),
            y: "total".into()
        }
    );
}
