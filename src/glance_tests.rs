//! Tests of the column list's lines: every number and shape computed by hand, the widths
//! in a narrow pane, the reading in parts, and the list's keys.

use super::*;
use crate::app::Mode;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn app_of(df: DataFrame) -> App {
    let mut app = App::new(df, "t.csv".to_string(), crate::theme::default_theme());
    app.state.select(Some(0));
    app.state.select_column(Some(0));
    app
}

fn press(app: &mut App, code: KeyCode) {
    crate::events::dispatch_viewer_key(app, &KeyEvent::new(code, KeyModifiers::NONE));
}

fn shop() -> DataFrame {
    df! {
        "order_id" => [101i64, 102, 103, 104],
        "status" => [Some("closed"), Some("closed"), Some("active"), None],
        "amount" => [5.0f64, 1200.0, 30.0, 7.0],
        "city" => ["Lyon", "Oslo", "Lyon", "Rome"],
    }
    .unwrap()
}

fn screen(app: &mut App, w: u16, h: u16) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            crate::ui::ui(frame, app, area);
        })
        .unwrap();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn text(parts: &[(String, Role)]) -> String {
    parts.iter().map(|(t, _)| t.as_str()).collect()
}

#[test]
fn a_short_share_is_whole_from_ten_percent_and_never_rounds_to_none_or_all() {
    assert_eq!(short_share(0.0), "0%");
    assert_eq!(short_share(0.04), "<0.1%");
    assert_eq!(short_share(0.6), "0.6%");
    assert_eq!(short_share(9.4), "9.4%");
    assert_eq!(short_share(9.96), "10%");
    assert_eq!(short_share(57.4), "57%");
    assert_eq!(short_share(99.6), ">99%");
    assert_eq!(short_share(100.0), "100%");
}

#[test]
fn bars_are_eighths_of_the_tallest_and_a_range_with_rows_shows() {
    // 10 is the tallest: 5 → 40/10 = 4 eighths; 1 → 0.8, at least one; 2 → 1.6 → 2.
    assert_eq!(
        heights(&[10, 5, 0, 1, 0, 0, 0, 2]),
        [8, 4, 0, 1, 0, 0, 0, 2]
    );
    assert_eq!(heights(&[0; BARS]), [0; BARS]);
}

#[test]
fn eight_values_evenly_apart_fill_eight_bars() {
    let values: Vec<f64> = (0..8).map(f64::from).collect();
    assert_eq!(spread(&values, true), [8; BARS]);
    // One value only: the middle bar.
    assert_eq!(spread(&[3.0, 3.0], true), [0, 0, 0, 0, 8, 0, 0, 0]);
}

#[test]
fn a_long_tail_is_spread_over_the_log() {
    // Over the values, 1 to 64 all land in the first eighth of 1 to 1000: one bar and
    // seven at the floor. Over ln(1 + v): 1 and 2 in the first range (8 rows), 4 and 8
    // in the second (16), 16 (5), 32 (3), 64 (2), and 1000 in the last.
    let mut values = Vec::new();
    for (v, n) in [
        (1, 3),
        (2, 5),
        (4, 8),
        (8, 8),
        (16, 5),
        (32, 3),
        (64, 2),
        (1000, 1),
    ] {
        values.extend(std::iter::repeat_n(f64::from(v), n));
    }
    assert_eq!(spread(&values, true), [4, 8, 3, 2, 1, 0, 0, 1]);
}

#[test]
fn a_measure_line_has_its_bars_its_median_and_its_mean() {
    let s = Series::new("amount".into(), &[5i64, 1200, 1200, 30, 7]);
    let g = glance(&s, Kind::Measure);
    assert_eq!(g.distinct, 4);
    // Sorted 5 7 30 1200 1200: the median is the 3rd (rank ⌈2.5⌉). Five rows are too
    // few for p10 and p90. The mean is 2442 / 5 = 488.4.
    let Shape::Bars(bars, words) = &g.shape else {
        panic!("{:?}", g.shape)
    };
    assert_eq!(
        words,
        &vec![
            Part::Word("median ".to_string()),
            Part::Value("30".to_string()),
            Part::Spare(2),
            Part::Word(" · mean ".to_string()),
            // Whole numbers: the mean of three digits has no decimals.
            Part::Value("488".to_string()),
        ]
    );
    // Over the values, 5, 7 and 30 fill the first range of 5..1200 and 1200 the last:
    // six bars empty. Over ln(1 + v) (1.79 to 7.09, ranges 0.66 wide): 5 and 7 in the
    // first, 30 (3.43) in the third, 1200 twice in the last: five empty, so the log.
    assert_eq!(bars, &[8, 0, 4, 0, 0, 0, 0, 8]);
    assert_eq!(text(&fit(&g.shape, 40)), "█ ▄    █  median 30 · mean 488");
}

#[test]
fn from_ten_rows_a_measure_line_gives_the_usual_range_p10_to_p90() {
    // 0 to 19: the median is the 10th (9), p10 the 2nd (1), p90 the 18th (17); the
    // mean 190 / 20 = 9.5.
    let s = Series::new("n".into(), (0..20i64).collect::<Vec<_>>());
    let g = glance(&s, Kind::Measure);
    assert_eq!(
        text(&fit(&g.shape, 60))
            .trim_start_matches(|c: char| c != ' ')
            .trim(),
        "median 9 (1 to 17) · mean 9.5"
    );
}

#[test]
fn a_narrow_measure_line_drops_the_range_then_the_mean_and_never_cuts_a_value() {
    // 0.0, 0.5, … 9.5: median 4.5, p10 0.5, p90 8.5, mean 4.75.
    let s = Series::new(
        "n".into(),
        (0..20).map(|i| f64::from(i) / 2.0).collect::<Vec<_>>(),
    );
    let g = glance(&s, Kind::Measure);
    let words = |room: usize| {
        text(&fit(&g.shape, room))
            .trim_start_matches(|c: char| c != ' ')
            .trim()
            .to_string()
    };
    // The bars and two spaces take ten cells.
    let full = "median 4.5 (0.5 to 8.5) · mean 4.75";
    let need = full.chars().count();
    assert_eq!(words(10 + need), full);
    assert_eq!(words(10 + need - 1), "median 4.5 · mean 4.75");
    assert_eq!(words(10 + 22), "median 4.5 · mean 4.75");
    assert_eq!(words(10 + 21), "median 4.5");
    assert_eq!(words(10 + 10), "median 4.5");
    assert_eq!(words(10 + 9), "");
}

#[test]
fn a_category_line_lists_its_values_with_their_shares_of_rows() {
    let s = Series::new(
        "status".into(),
        &[Some("closed"), Some("closed"), Some("active"), None],
    );
    let g = glance(&s, Kind::Category);
    assert_eq!(g.distinct, 2);
    // Of 4 rows: closed 2 (50%), active 1 (25%); the empty cell is not listed.
    assert_eq!(
        g.shape,
        Shape::Shares(vec![
            ("closed".to_string(), 50.0),
            ("active".to_string(), 25.0)
        ])
    );
    assert_eq!(text(&fit(&g.shape, 60)), "closed 50% · active 25%");
}

#[test]
fn shares_stop_at_the_last_that_fits_and_the_first_is_cut() {
    let shape = Shape::Shares(vec![
        ("closed".to_string(), 57.0),
        ("active".to_string(), 31.0),
        ("paused".to_string(), 11.0),
    ]);
    assert_eq!(natural_width(&shape), 36);
    assert_eq!(
        text(&fit(&shape, 36)),
        "closed 57% · active 31% · paused 11%"
    );
    assert_eq!(text(&fit(&shape, 30)), "closed 57% · active 31%");
    assert_eq!(text(&fit(&shape, 8)), "clo… 57%");
}

#[test]
fn an_id_line_says_whether_values_repeat() {
    let unique = Series::new("order_id".into(), &[1i64, 2, 3]);
    let g = glance(&unique, Kind::Id);
    assert_eq!(g.distinct, 3);
    assert_eq!(text(&fit(&g.shape, 40)), "all different");
    // 1 and 3 appear again: 2 values.
    let again = Series::new("customer_id".into(), &[1i64, 1, 2, 3, 3, 4]);
    let g = glance(&again, Kind::Id);
    assert_eq!(g.distinct, 4);
    assert_eq!(text(&fit(&g.shape, 40)), "2 repeat");
}

#[test]
fn a_date_line_has_rows_over_the_span_and_its_first_and_last_day() {
    let s = Series::new(
        "created".into(),
        &[
            Some("2026-01-01 10:00:00"),
            Some("2026-01-05 12:00:00"),
            Some("2026-01-09 00:00:00"),
            None,
        ],
    );
    let g = glance(&s, Kind::Date);
    assert_eq!(g.distinct, 3);
    // The span is 7 days 14 hours; Jan 5 12:00 is 4 days 2 hours in: 4.31 eighths → 4.
    assert_eq!(
        text(&fit(&g.shape, 40)),
        "█   █  █  2026-01-01 to 2026-01-09"
    );
    let one_day = Series::new("created".into(), &["2026-01-01", "2026-01-01"]);
    assert_eq!(
        text(&fit(&glance(&one_day, Kind::Date).shape, 40)),
        "    █     2026-01-01"
    );
}

#[test]
fn a_map_line_counts_its_keys_and_other_says_nothing() {
    let s = Series::new(
        "attrs".into(),
        &[Some(r#"{"a": 1, "b": 2}"#), Some(r#"{"a": 3}"#), None],
    );
    let g = glance(&s, Kind::Map);
    // The keys with their share of the rows, the most common first.
    assert_eq!(text(&fit(&g.shape, 40)), "2 keys  a 67% · b 33%");
    // As many as fit, and `…` for the rest; the count alone when none fits.
    assert_eq!(text(&fit(&g.shape, 18)), "2 keys  a 67% …");
    assert_eq!(text(&fit(&g.shape, 8)), "2 keys");
    // Empty cells and empty maps are its empty ones.
    assert_eq!(g.empty, Some(1));
    let notes = Series::new("note".into(), &["call me", "late"]);
    let g = glance(&notes, Kind::Other);
    assert_eq!((g.distinct, g.shape), (2, Shape::Nothing));
}

#[test]
fn bars_are_left_out_when_they_do_not_fit_and_their_words_are_never_cut() {
    let shape = Shape::Bars(
        [8; BARS],
        vec![
            Part::Word("median ".to_string()),
            Part::Value("24".to_string()),
        ],
    );
    assert!(fit(&shape, 7).is_empty());
    assert_eq!(text(&fit(&shape, 8)), "████████");
    // No room for `median 24` whole: the bars alone, never a cut word or value.
    assert_eq!(text(&fit(&shape, 14)), "████████");
    assert_eq!(text(&fit(&shape, 19)), "████████  median 24");
}

#[test]
fn a_narrow_pane_cuts_the_shape_then_drops_it_before_the_name() {
    // A space at either end and two between: 1 + 10 + 2 + 8 + 2 + 5 + 2 + 6 + 2 + 36 + 1.
    let w = widths(10, 6, 36, 98);
    assert_eq!((w.name, w.shape, w.inner), (10, 36, 75));
    // 60 cells: 27 for the fixed columns, 10 for the name, 2 apart: 21 for the shape.
    assert_eq!(widths(10, 6, 36, 60).shape, 21);
    // 40 cells: 1 left for the shape: it is dropped, the name stays whole.
    let w = widths(10, 6, 36, 40);
    assert_eq!((w.name, w.shape, w.inner), (10, 0, 37));
    // 45 cells and a long name: the name is cut to what is left.
    let w = widths(30, 6, 36, 45);
    assert_eq!((w.name, w.shape), (18, 0));
}

#[test]
fn the_list_opens_with_every_line_read() {
    let mut app = app_of(shop());
    press(&mut app, KeyCode::Char('i'));
    assert_eq!(app.mode, Mode::ColumnsView);
    assert!(!app.columns_view.wide);
    let kinds: Vec<Kind> = (0..4)
        .map(|c| app.column_glance(c).map(|g| g.kind).unwrap())
        .collect();
    assert_eq!(
        kinds,
        [Kind::Id, Kind::Category, Kind::Measure, Kind::Category]
    );
    let s = screen(&mut app, 120, 20);
    assert!(s.contains("Columns · 4 rows"), "{s}");
    assert!(
        s.contains("column              kind      empty  values  shape"),
        "{s}"
    );
    // One status of four is empty: 25%; two values: closed 2 of 4 rows, active 1.
    assert!(
        s.contains("status              category    25%       2  closed 50% · active 25%"),
        "{s}"
    );
    assert!(
        s.contains("city                category     0%       3  Lyon 50% · Oslo 25% · Rome 25%"),
        "{s}"
    );
}

#[test]
fn a_hidden_column_is_marked_in_the_list() {
    let mut app = app_of(shop());
    app.hide_column(1);
    press(&mut app, KeyCode::Char('i'));
    let s = screen(&mut app, 120, 20);
    assert!(s.contains("status  (hidden)"), "{s}");
}

#[test]
fn reading_in_parts_starts_with_the_lines_on_screen() {
    let mut app = app_of(shop());
    app.build_columns_profile();
    app.columns_view.on_screen = (2, 1);
    // No time at all: one line, the one on screen.
    assert!(app.read_columns(Duration::ZERO));
    assert!(app.column_glance(2).is_some());
    assert!((0..4)
        .filter(|&c| c != 2)
        .all(|c| app.column_glance(c).is_none()));
    // While the list is open the event loop reads the rest.
    app.mode = Mode::ColumnsView;
    while app.columns_tick() {}
    assert!((0..4).all(|c| app.column_glance(c).is_some()));
    assert!(!app.columns_tick());
}

#[test]
fn an_unread_line_says_so_and_the_shape_keeps_its_widest_room() {
    let mut app = app_of(shop());
    app.build_columns_profile();
    app.columns_view.wide = true;
    app.mode = Mode::ColumnsView;
    let s = screen(&mut app, 140, 20);
    assert!(s.contains("order_id            …        "), "{s}");
    // The widest shape is kept while lines are unread, so the box does not grow later:
    // 1 + 8 (order_id) + 10 (room for a mark) + 2 + 8 + 2 + 5 + 2 + 6 + 2 + 64 + 1 = 111
    // inside the borders.
    let top = s.lines().find(|l| l.contains("Columns · 4 rows")).unwrap();
    let from = top.chars().position(|c| c == '╭').unwrap();
    let to = top.chars().position(|c| c == '╮').unwrap();
    assert_eq!(to - from + 1, 113, "{top}");
}

#[test]
fn a_line_is_read_again_when_the_rows_or_its_kind_change() {
    let mut app = app_of(shop());
    press(&mut app, KeyCode::Char('i'));
    assert!(app.column_glance(3).is_some());
    app.info.chosen.insert("city".to_string(), Kind::Id);
    assert!(app.column_glance(3).is_none());
    app.read_columns(Duration::MAX);
    assert_eq!(app.column_glance(3).map(|g| g.kind), Some(Kind::Id));
    app.add_filter("city", "= Lyon").unwrap();
    assert!(app.column_glance(0).is_none());
}

#[test]
fn a_shows_every_hidden_column_and_says_how_many() {
    let mut app = app_of(shop());
    app.hide_column(1);
    app.hide_column(3);
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('a'));
    assert!(app.layout.hidden.is_empty());
    assert_eq!(app.layout.display(), &[0, 1, 2, 3]);
    assert_eq!(app.mode, Mode::ColumnsView);
    assert_eq!(
        app.status.as_deref(),
        Some(" ✓ Showing 2 hidden columns again ")
    );
    press(&mut app, KeyCode::Char('a'));
    assert_eq!(app.status.as_deref(), Some(" No column is hidden "));
}

#[test]
fn e_opens_the_box_of_the_line_and_closing_it_goes_back_to_the_list() {
    let mut app = app_of(shop());
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(app.mode, Mode::Info);
    let info = app.info.open.as_ref().unwrap();
    assert_eq!((info.col, info.from_list), (1, true));
    // The table's cursor has not moved.
    assert_eq!(app.state.selected_column(), Some(0));
    // l moves the box and the list's cursor together.
    press(&mut app, KeyCode::Char('l'));
    assert_eq!(app.info.open.as_ref().map(|i| i.col), Some(2));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::ColumnsView);
    assert!(app.info.open.is_none());
    assert_eq!(app.columns_view.state.selected(), Some(2));
    // The list is drawn again, the box gone.
    let s = screen(&mut app, 120, 20);
    assert!(s.contains("Columns · 4 rows"), "{s}");
}

#[test]
fn the_box_from_the_list_is_drawn_over_the_list() {
    let mut app = app_of(shop());
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('e'));
    let s = screen(&mut app, 120, 24);
    assert!(s.contains("╭ Columns · 4"), "{s}");
    assert!(s.contains("order_id · id · 4 rows"), "{s}");
}

#[test]
fn enter_in_a_box_from_the_list_acts_on_that_column_in_the_table() {
    let mut app = app_of(shop());
    app.hide_column(1);
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('e'));
    // The first line of the status box: closed, 2 rows.
    let info = app.info.open.as_mut().unwrap();
    info.cursor = info
        .lines
        .iter()
        .position(|l| l.fact.label == "closed")
        .unwrap();
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.view.height(), 2);
    assert_eq!(app.state.selected_column(), Some(1));
    assert!(!app.layout.hidden.contains(&1));
}

#[test]
fn the_last_line_is_the_one_acted_on_after_g_before_a_frame() {
    let mut app = app_of(shop());
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('G'));
    press(&mut app, KeyCode::Char(' '));
    assert!(app.layout.hidden.contains(&3));
}

/// The time to open the list on 50 columns of 100,000 rows, and to read every line.
/// `cargo test --release glance_timing -- --ignored --nocapture`
#[test]
#[ignore]
fn glance_timing() {
    let rows = 100_000usize;
    let mut columns = Vec::new();
    let statuses = ["closed", "active", "paused"];
    for c in 0..50 {
        let name = format!("col_{c}");
        let column: Column = match c % 6 {
            0 => Series::new(
                name.into(),
                (0..rows)
                    .map(|i| ((i * 7919) % 10_007) as f64 * 1.37 / (1 + i % 97) as f64)
                    .collect::<Vec<f64>>(),
            ),
            1 => Series::new(
                name.into(),
                (0..rows).map(|i| (i % 10) as i64).collect::<Vec<i64>>(),
            ),
            2 => Series::new(
                name.into(),
                (0..rows)
                    .map(|i| statuses[i % 3].to_string())
                    .collect::<Vec<String>>(),
            ),
            3 => Series::new(
                name.into(),
                (0..rows)
                    .map(|i| format!("City{:03}", (i * 31) % 300))
                    .collect::<Vec<String>>(),
            ),
            4 => Series::new(
                name.into(),
                (0..rows)
                    .map(|i| 20_000_000 + i as i64)
                    .collect::<Vec<i64>>(),
            ),
            _ => Series::new(
                name.into(),
                (0..rows)
                    .map(|i| format!("2026-{:02}-{:02} 10:00:00", 1 + i % 12, 1 + i % 28))
                    .collect::<Vec<String>>(),
            ),
        }
        .into();
        columns.push(column);
    }
    let df = DataFrame::new(columns).unwrap();
    let mut app = app_of(df);
    let start = Instant::now();
    press(&mut app, KeyCode::Char('i'));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 30)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            crate::ui::ui(frame, &mut app, area);
        })
        .unwrap();
    let opened = start.elapsed();
    let read_at_open = (0..50).filter(|&c| app.column_glance(c).is_some()).count();
    while app.columns_tick() {}
    let all = start.elapsed();
    let again = Instant::now();
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('i'));
    let reopened = again.elapsed();
    println!(
        "open and first frame: {opened:?} ({read_at_open} of 50 lines read); every line: {all:?}; open again: {reopened:?}"
    );
}

#[test]
fn a_long_list_stays_inside_the_frame_and_says_where_it_is() {
    let columns: Vec<Column> = (0..40)
        .map(|i| Column::new(format!("label_{i:02}").into(), [i as i64, 2, 3]))
        .collect();
    let mut app = app_of(DataFrame::new(columns).unwrap());
    press(&mut app, KeyCode::Char('i'));
    let text = screen(&mut app, 100, 25);
    let lines: Vec<&str> = text.lines().collect();
    // The table's title stays whole on its border; the list starts under it.
    assert!(lines[0].contains(" t.csv "), "{text}");
    assert!(!lines[0].contains("Columns"), "{text}");
    assert!(lines[1].contains("Columns · 3 rows"), "{text}");
    // 40 columns do not fit: the bottom border says which are shown, and follows.
    assert!(text.contains(" 1–18 of 40 "), "{text}");
    for _ in 0..20 {
        press(&mut app, KeyCode::Char('j'));
    }
    let text = screen(&mut app, 100, 25);
    assert!(text.contains(" 4–21 of 40 "), "{text}");
}

#[test]
fn a_cut_result_says_so_in_the_title() {
    let mut app = app_of(shop());
    app.partial = true;
    press(&mut app, KeyCode::Char('i'));
    let text = screen(&mut app, 100, 25);
    assert!(
        text.contains("Columns · 4 rows · first 4 rows only"),
        "{text}"
    );
}

/// The shop of the map tests: 12 orders, `details` a map in each (one `{}`).
fn map_shop() -> App {
    let mut app = crate::maps::fold::tests::shop();
    app.state.select_column(Some(0));
    app
}

fn key_lines(app: &App) -> Vec<String> {
    app.columns_view
        .lines
        .iter()
        .map(|l| match l {
            ListLine::Column(c) => app.headers[*c].clone(),
            ListLine::Key { key, .. } => format!("· {key}"),
        })
        .collect()
}

/// The list's cursor on the line named `name` (`· key` for a key line).
fn to_line(app: &mut App, name: &str) {
    let at = key_lines(app).iter().position(|l| l == name).unwrap();
    app.columns_view.state.select(Some(at));
}

#[test]
fn a_map_line_names_its_keys_with_their_share_of_rows_and_counts_empty_maps() {
    let mut app = map_shop();
    press(&mut app, KeyCode::Char('i'));
    let g = app.column_glance(1).unwrap().clone();
    assert_eq!(g.kind, Kind::Map);
    // The `{}` of order 12 is an empty one.
    assert_eq!(g.empty, Some(1));
    let s = screen(&mut app, 150, 30);
    let line = s.lines().find(|l| l.contains("│ details")).unwrap();
    assert!(
        line.contains("8.3%")
            && line.contains("7 keys  channel 92% · items 92% · total 92% · shipping 83%"),
        "{s}"
    );
    // Over the rows of a filter: Ana and Cai's maps.
    press(&mut app, KeyCode::Esc);
    app.add_filter("customer", "^(ana|cai)$").unwrap();
    press(&mut app, KeyCode::Char('i'));
    let Shape::Keys(n, shares) = &app.column_glance(1).unwrap().shape else {
        panic!("a map's line names its keys")
    };
    assert_eq!(*n, 6);
    assert_eq!(shares[0], ("channel".to_string(), 100.0));
    assert!(shares.contains(&("coupon".to_string(), 50.0)));
}

#[test]
fn a_map_keyed_by_data_says_so_in_its_line() {
    let maps: Vec<String> = (0..50)
        .map(|i| format!(r#"{{"P-{:04}":1,"P-{:04}":2}}"#, i, i + 50))
        .collect();
    let mut app = app_of(df! { "qty" => maps }.unwrap());
    press(&mut app, KeyCode::Char('i'));
    let s = screen(&mut app, 120, 12);
    let line = s.lines().find(|l| l.contains("│ qty ")).unwrap();
    assert!(
        line.contains(" map ") && line.contains("keyed by data  100 keys"),
        "{s}"
    );
    // ( says why it does not open in the list either, and what does.
    press(&mut app, KeyCode::Char('('));
    assert!(app
        .status
        .as_deref()
        .unwrap()
        .contains("keyed by data: L opens it as rows"));
    assert_eq!(app.columns_view.lines.len(), 1);
}

#[test]
fn paren_opens_a_map_in_the_list_with_a_line_per_key_and_the_table_unchanged() {
    let mut app = map_shop();
    press(&mut app, KeyCode::Char('i'));
    to_line(&mut app, "details");
    press(&mut app, KeyCode::Char('('));
    assert_eq!(
        key_lines(&app),
        [
            "order",
            "details",
            "· channel",
            "· items",
            "· total",
            "· shipping",
            "· gift wrap",
            "· coupon",
            "· gift_note",
            "customer"
        ]
    );
    // The table has not changed: no column made, nothing to undo.
    assert_eq!(app.headers.len(), 3);
    app.checkpoint();
    assert!(app.history_is_empty());
    // A key line reads like a column's: its kind, its empty share (the rows without
    // the key), its values and its shape.
    let s = screen(&mut app, 150, 30);
    let coupon = s.lines().find(|l| l.contains("│   · coupon ")).unwrap();
    assert!(coupon.contains("92%") && coupon.contains("SPRING"), "{s}");
    let total = s.lines().find(|l| l.contains("│   · total ")).unwrap();
    assert!(total.contains("measure") && total.contains("8.3%"), "{s}");
    let shipping = s.lines().find(|l| l.contains("│   · shipping ")).unwrap();
    assert!(
        shipping.contains("map") && shipping.contains("2 keys"),
        "{s}"
    );
    let g = app.key_glance(1, "coupon").unwrap();
    assert_eq!((g.empty, g.distinct), (Some(11), 1));
    // ) on a key line closes the map in the list, the cursor on its line.
    to_line(&mut app, "· coupon");
    press(&mut app, KeyCode::Char(')'));
    assert_eq!(key_lines(&app), ["order", "details", "customer"]);
    assert_eq!(app.columns_view.state.selected(), Some(1));
    // It stays open when the list opens again.
    press(&mut app, KeyCode::Char('('));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('i'));
    assert_eq!(key_lines(&app).len(), 10);
}

#[test]
fn space_on_a_key_line_shows_its_column_beside_the_map_and_enter_goes_to_it() {
    let mut app = map_shop();
    press(&mut app, KeyCode::Char('i'));
    to_line(&mut app, "details");
    press(&mut app, KeyCode::Char('('));
    to_line(&mut app, "· coupon");
    press(&mut app, KeyCode::Char(' '));
    let coupon = app
        .headers
        .iter()
        .position(|h| h == "details.coupon")
        .unwrap();
    assert_eq!(app.layout.position(coupon), Some(2), "beside the map");
    // Its column is its key line, not a line of its own; the cursor stays.
    assert_eq!(key_lines(&app).len(), 10);
    assert_eq!(
        key_lines(&app)[app.columns_view.state.selected().unwrap()],
        "· coupon"
    );
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.layout.position(coupon), None, "hidden again");
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.layout.position(coupon), Some(2));
    // Enter on another key line goes to its column in the table.
    to_line(&mut app, "· total");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    let total = app
        .headers
        .iter()
        .position(|h| h == "details.total")
        .unwrap();
    assert_eq!(app.state.selected_column(), Some(total));
    assert!(app.layout.position(total).is_some());
}

#[test]
fn slash_narrows_the_key_lines_and_keeps_their_map() {
    let mut app = map_shop();
    press(&mut app, KeyCode::Char('i'));
    to_line(&mut app, "details");
    press(&mut app, KeyCode::Char('('));
    press(&mut app, KeyCode::Char('/'));
    for c in "gift".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    assert_eq!(key_lines(&app), ["details", "· gift wrap", "· gift_note"]);
    let s = screen(&mut app, 150, 30);
    // The list keeps its height while it is narrowed.
    assert!(s.contains("Columns · 1 of 3"), "{s}");
    // The cursor is on the first key that starts with it, not on the map: Enter goes
    // to its column.
    press(&mut app, KeyCode::Enter);
    let gift = app
        .headers
        .iter()
        .position(|h| h == "details[\"gift wrap\"]");
    assert_eq!(app.state.selected_column(), gift);
}

#[test]
fn a_map_open_in_the_list_and_then_in_the_table_lists_its_key_columns_as_today() {
    let mut app = map_shop();
    press(&mut app, KeyCode::Char('i'));
    to_line(&mut app, "details");
    press(&mut app, KeyCode::Char('('));
    press(&mut app, KeyCode::Esc);
    app.state.select_column(Some(1));
    press(&mut app, KeyCode::Char('('));
    press(&mut app, KeyCode::Char('i'));
    let lines = key_lines(&app);
    assert!(!lines.iter().any(|l| l.starts_with('·')), "{lines:?}");
    assert!(lines.contains(&"details.channel".to_string()), "{lines:?}");
    assert!(!lines.contains(&"details".to_string()), "{lines:?}");
    // Closed in the table again, the map is back in the list, still open there.
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char(')'));
    press(&mut app, KeyCode::Char('i'));
    let lines = key_lines(&app);
    assert_eq!(lines[1], "details");
    assert_eq!(lines[2], "· channel");
    assert_eq!(lines.len(), 10, "{lines:?}");
}

#[test]
fn e_on_a_key_line_opens_the_keys_box_without_making_its_column() {
    let mut app = map_shop();
    press(&mut app, KeyCode::Char('i'));
    to_line(&mut app, "details");
    press(&mut app, KeyCode::Char('('));
    to_line(&mut app, "· total");
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(app.mode, Mode::Info);
    let info = app.info.open.as_ref().unwrap();
    assert_eq!(
        (info.name.as_str(), info.kind),
        ("details.total", Kind::Measure)
    );
    assert_eq!(app.headers.len(), 3);
    let s = screen(&mut app, 150, 30);
    assert!(s.contains("details.total · measure · 12 rows"), "{s}");
    // l goes to the next line of the list: another key.
    press(&mut app, KeyCode::Char('l'));
    assert_eq!(app.info.open.as_ref().unwrap().name, "details.shipping");
    // Enter on a line acts on the key's column, made beside the map.
    press(&mut app, KeyCode::Char('h'));
    let info = app.info.open.as_mut().unwrap();
    info.cursor = info
        .lines
        .iter()
        .position(|l| l.fact.label == "Empty")
        .unwrap();
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.headers.len(), 4);
    assert_eq!(
        app.filter.filters,
        [("details.total".to_string(), "= (null)".to_string())]
    );
    assert_eq!(app.view.height(), 1);
}

#[test]
fn slash_puts_the_cursor_on_the_line_named_as_typed_not_on_its_map() {
    let mut app = map_shop();
    press(&mut app, KeyCode::Char('i'));
    to_line(&mut app, "details");
    press(&mut app, KeyCode::Char('('));
    press(&mut app, KeyCode::Char('/'));
    for c in "coup".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    assert_eq!(key_lines(&app), ["details", "· coupon"]);
    assert_eq!(
        app.list_line(),
        Some(ListLine::Key {
            map: 1,
            key: "coupon".into()
        })
    );
    press(&mut app, KeyCode::Enter);
    let coupon = app.headers.iter().position(|h| h == "details.coupon");
    assert_eq!(app.state.selected_column(), coupon);
    // Among columns: the name as typed before a name that holds it.
    let df = df! {
        "subtotal" => [1i64, 2],
        "total" => [3i64, 4],
    }
    .unwrap();
    let mut app = app_of(df);
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('/'));
    for c in "Total".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.state.selected_column(), Some(1));
}

#[test]
fn a_key_column_whose_key_has_no_row_in_the_view_is_still_a_key_line() {
    let mut app = map_shop();
    app.add_key_column(1, "coupon").unwrap();
    // Ana's order has no coupon.
    app.add_filter("customer", "^ana$").unwrap();
    press(&mut app, KeyCode::Char('i'));
    to_line(&mut app, "details");
    press(&mut app, KeyCode::Char('('));
    let lines = key_lines(&app);
    assert!(lines.contains(&"· coupon".to_string()), "{lines:?}");
    assert!(!lines.contains(&"details.coupon".to_string()), "{lines:?}");
    let s = screen(&mut app, 150, 30);
    assert!(s.contains("│   · coupon "), "{s}");
}

fn mouse(app: &mut App, kind: crossterm::event::MouseEventKind, x: u16, y: u16) -> bool {
    let event = crossterm::event::MouseEvent {
        kind,
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    };
    crate::events::dispatch_viewer_mouse(app, &event)
}

/// A press and a release of the left button, as a terminal sends a click. Returns
/// whether the press changed anything.
fn click(app: &mut App, x: u16, y: u16) -> bool {
    use crossterm::event::{MouseButton, MouseEventKind};
    let changed = mouse(app, MouseEventKind::Down(MouseButton::Left), x, y);
    mouse(app, MouseEventKind::Up(MouseButton::Left), x, y);
    changed
}

/// A cell inside the first `text` on a `w`×`h` screen, drawn now.
fn cell_of(app: &mut App, text: &str, w: u16, h: u16) -> (u16, u16) {
    let s = screen(app, w, h);
    for (y, line) in s.lines().enumerate() {
        if let Some(i) = line.find(text) {
            return (line[..i].chars().count() as u16 + 1, y as u16);
        }
    }
    panic!("{text} is not on screen:\n{s}")
}

/// The shop with a list of tags: a column of each kind the list draws.
fn tagged_shop() -> App {
    let mut df = shop();
    let tags = Column::new(
        "tags".into(),
        [r#"["gift","sale"]"#, r#"["sale"]"#, "[]", r#"["new"]"#],
    );
    df.with_column(tags).unwrap();
    app_of(df)
}

#[test]
fn a_click_puts_the_cursor_on_a_line_and_a_second_goes_to_its_column() {
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let mut app = tagged_shop();
        press(&mut app, KeyCode::Char('i'));
        let (x, y) = cell_of(&mut app, "│ city ", w, h);
        assert!(click(&mut app, x + 2, y));
        assert_eq!(app.list_line(), Some(ListLine::Column(3)), "{w}×{h}");
        assert_eq!(app.mode, Mode::ColumnsView);
        // The second click on the same line does what Enter does.
        assert!(click(&mut app, x + 2, y));
        assert_eq!(app.mode, Mode::Normal, "{w}×{h}");
        assert_eq!(app.state.selected_column(), Some(3));
        // A list's line is a line like the others.
        press(&mut app, KeyCode::Char('i'));
        let s = screen(&mut app, w, h);
        let tags = s.lines().find(|l| l.contains("│ tags ")).unwrap();
        assert!(tags.contains(" list "), "{s}");
        let (x, y) = cell_of(&mut app, "│ tags ", w, h);
        click(&mut app, x + 2, y);
        click(&mut app, x + 2, y);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.state.selected_column(), Some(4));
    }
}

#[test]
fn clicks_on_two_lines_or_far_apart_are_not_a_double_click() {
    let mut app = tagged_shop();
    press(&mut app, KeyCode::Char('i'));
    let (x, status) = cell_of(&mut app, "│ status ", 100, 25);
    let (_, city) = cell_of(&mut app, "│ city ", 100, 25);
    click(&mut app, x + 2, status);
    click(&mut app, x + 2, city);
    assert_eq!(app.mode, Mode::ColumnsView);
    assert_eq!(app.list_line(), Some(ListLine::Column(3)));
    // Two clicks on the line further apart than a double click.
    let cv = &mut app.columns_view;
    let now = Instant::now();
    let late = now + Duration::from_millis(crate::config::DOUBLE_CLICK_MS as u64 + 100);
    cv.last_click = None;
    assert!(!cv.clicked(1, now));
    assert!(!cv.clicked(1, late));
    assert!(cv.clicked(1, late + Duration::from_millis(50)));
    // A third click starts again.
    assert!(!cv.clicked(1, late + Duration::from_millis(100)));
}

#[test]
fn a_click_outside_the_list_closes_it_as_esc_does_and_the_heading_is_no_line() {
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let mut app = tagged_shop();
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('i'));
        press(&mut app, KeyCode::Char('j'));
        // The heading, the top and the bottom border are no line: nothing happens.
        let (x, head) = cell_of(&mut app, "column ", w, h);
        assert!(!click(&mut app, x, head), "{w}×{h}");
        assert!(!click(&mut app, x, head - 1), "{w}×{h}");
        let bottom = app.columns_view.popup.bottom() - 1;
        assert!(!click(&mut app, x, bottom), "{w}×{h}");
        assert_eq!(app.columns_view.state.selected(), Some(1));
        assert_eq!(app.mode, Mode::ColumnsView);
        // Outside: closed, the table's cursor where it was.
        assert!(click(&mut app, 0, h - 1));
        assert_eq!(app.mode, Mode::Normal, "{w}×{h}");
        assert_eq!(app.state.selected_column(), Some(0));
    }
}

#[test]
fn a_double_click_outside_the_list_leaves_the_table_behind_alone() {
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let mut app = tagged_shop();
        // The header of tags, and a cell of city on the last row: both outside the list.
        let (head_x, head_y) = cell_of(&mut app, " tags", w, h);
        let (cell_x, cell_y) = cell_of(&mut app, "Rome", w, h);
        for (x, y) in [(head_x + 1, head_y), (cell_x, cell_y)] {
            press(&mut app, KeyCode::Char('i'));
            screen(&mut app, w, h);
            let at = ratatui::layout::Position::new(x, y);
            assert!(!app.columns_view.popup.contains(at), "{w}×{h}");
            // The first press closes the list; the second, at once, is dropped.
            assert!(click(&mut app, x, y));
            assert_eq!(app.mode, Mode::Normal, "{w}×{h}");
            screen(&mut app, w, h);
            assert!(!click(&mut app, x, y), "{w}×{h}");
            assert_eq!(app.mode, Mode::Normal, "{w}×{h}");
            assert_eq!(app.state.selected(), Some(0), "{w}×{h}");
            assert_eq!(app.state.selected_column(), Some(0), "{w}×{h}");
        }
        // The press after it is a click of its own: the header opens its values.
        assert!(click(&mut app, head_x + 1, head_y));
        assert_eq!(app.mode, Mode::UniqueValues, "{w}×{h}");
    }
}

#[test]
fn the_wheel_moves_the_cursor_in_the_list() {
    use crossterm::event::MouseEventKind;
    let mut app = tagged_shop();
    press(&mut app, KeyCode::Char('i'));
    screen(&mut app, 100, 25);
    assert!(mouse(&mut app, MouseEventKind::ScrollDown, 50, 10));
    assert!(mouse(&mut app, MouseEventKind::ScrollDown, 50, 10));
    assert_eq!(app.list_line(), Some(ListLine::Column(2)));
    assert!(mouse(&mut app, MouseEventKind::ScrollUp, 50, 10));
    assert_eq!(app.list_line(), Some(ListLine::Column(1)));
    assert_eq!(app.mode, Mode::ColumnsView);
}

#[test]
fn a_click_lands_on_the_line_drawn_in_a_scrolled_list() {
    let columns: Vec<Column> = (0..40)
        .map(|i| Column::new(format!("label_{i:02}").into(), [i as i64, 2, 3]))
        .collect();
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let mut app = app_of(DataFrame::new(columns.clone()).unwrap());
        press(&mut app, KeyCode::Char('i'));
        press(&mut app, KeyCode::Char('G'));
        let s = screen(&mut app, w, h);
        assert!(s.contains(" of 40 "), "{s}");
        assert!(!s.contains("│ label_00 "), "{s}");
        let (x, y) = cell_of(&mut app, "│ label_30 ", w, h);
        click(&mut app, x + 2, y);
        assert_eq!(app.list_line(), Some(ListLine::Column(30)), "{w}×{h}");
        click(&mut app, x + 2, y);
        assert_eq!(app.state.selected_column(), Some(30));
    }
}

#[test]
fn a_click_while_a_name_is_typed_moves_the_cursor_and_outside_closes() {
    let mut app = tagged_shop();
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('/'));
    press(&mut app, KeyCode::Char('t'));
    // order_id, status, amount, tags hold a t; the list keeps its height.
    assert_eq!(app.columns_view.lines.len(), 4);
    let (x, y) = cell_of(&mut app, "│ tags ", 100, 25);
    assert!(click(&mut app, x + 2, y));
    assert_eq!(app.list_line(), Some(ListLine::Column(4)));
    // Still typing, as in the value list.
    assert!(app.columns_view.searching);
    press(&mut app, KeyCode::Char('a'));
    assert_eq!(app.columns_view.query, "ta");
    assert_eq!(app.columns_view.lines.len(), 2);
    let (_, y) = cell_of(&mut app, "│ status ", 100, 25);
    assert!(click(&mut app, x + 2, y));
    assert_eq!(app.list_line(), Some(ListLine::Column(1)));
    // The room under the narrowed lines is no line.
    let (_, tags) = cell_of(&mut app, "│ tags ", 100, 25);
    assert!(!click(&mut app, x + 2, tags + 1));
    assert!(!click(&mut app, x + 2, tags + 2));
    assert_eq!(app.list_line(), Some(ListLine::Column(1)));
    // A double click goes to the column, as Enter does while typing; a click between
    // on no line breaks it.
    click(&mut app, x + 2, y);
    assert_eq!(app.mode, Mode::ColumnsView);
    click(&mut app, x + 2, y);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.state.selected_column(), Some(1));
    // Outside while typing: closed, as the value list is.
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Char('/'));
    screen(&mut app, 100, 25);
    assert!(click(&mut app, 0, 24));
    assert_eq!(app.mode, Mode::Normal);
    assert!(!app.columns_view.searching);
}

#[test]
fn a_double_click_on_a_key_line_makes_its_column_and_on_a_map_line_goes_to_the_map() {
    for (w, h) in [(150, 30), (100, 25), (80, 24)] {
        let mut app = map_shop();
        press(&mut app, KeyCode::Char('i'));
        to_line(&mut app, "details");
        press(&mut app, KeyCode::Char('('));
        // A click on a key line puts the cursor there and makes nothing.
        let (x, y) = cell_of(&mut app, "│   · coupon ", w, h);
        assert!(click(&mut app, x + 4, y));
        assert_eq!(
            app.list_line(),
            Some(ListLine::Key {
                map: 1,
                key: "coupon".to_string()
            })
        );
        assert_eq!(app.headers.len(), 3, "{w}×{h}");
        // The second makes the key's column beside its map and goes to it, as Enter.
        click(&mut app, x + 4, y);
        assert_eq!(app.mode, Mode::Normal, "{w}×{h}");
        let coupon = app.headers.iter().position(|h| h == "details.coupon");
        assert!(coupon.is_some(), "{w}×{h}");
        assert_eq!(app.state.selected_column(), coupon);
        assert_eq!(app.layout.position(coupon.unwrap()), Some(2));
        // The map's line goes to the map.
        press(&mut app, KeyCode::Char('i'));
        let (x, y) = cell_of(&mut app, "│ details ", w, h);
        click(&mut app, x + 2, y);
        click(&mut app, x + 2, y);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.state.selected_column(), Some(1));
    }
}
