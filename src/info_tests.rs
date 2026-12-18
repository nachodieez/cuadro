//! Tests of the info box: every number it shows, computed by hand, and every key.

use super::*;
use crossterm::event::KeyModifiers;

fn app_of(df: DataFrame) -> App {
    let mut app = App::new(df, "t.csv".to_string(), crate::theme::default_theme());
    app.state.select(Some(0));
    app.state.select_column(Some(0));
    app
}

fn press(app: &mut App, code: KeyCode) {
    crate::events::dispatch_viewer_key(app, &KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_keys(app: &mut App, keys: &str) {
    for c in keys.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// The line labelled `label`: (value, note or share as shown, all rows).
fn line<'a>(lines: &'a [BoxLine], label: &str) -> &'a BoxLine {
    lines
        .iter()
        .find(|l| l.fact.label == label)
        .unwrap_or_else(|| panic!("no line {label}: {lines:#?}"))
}

fn value(facts: &Facts, label: &str) -> String {
    facts
        .lines
        .iter()
        .find(|f| f.label == label)
        .map(|f| f.value.clone())
        .unwrap_or_else(|| panic!("no line {label}"))
}

fn fact<'a>(facts: &'a Facts, label: &str) -> &'a Fact {
    facts
        .lines
        .iter()
        .find(|f| f.label == label)
        .unwrap_or_else(|| panic!("no line {label}"))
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
                + "\n"
        })
        .collect()
}

/// The words of the box's line that starts with `label`.
fn words(text: &str, label: &str) -> Vec<String> {
    let line = text
        .lines()
        .find_map(|l| {
            let inner = l.split('│').nth(2)?;
            inner.trim_start().starts_with(label).then_some(inner)
        })
        .unwrap_or_else(|| panic!("no line {label} in\n{text}"));
    line.split_whitespace().map(str::to_string).collect()
}

/// The screen column just past `what` on the box's line that starts with `label`.
fn end_of(text: &str, label: &str, what: &str) -> usize {
    let line = text
        .lines()
        .find(|l| {
            l.split('│')
                .nth(2)
                .is_some_and(|inner| inner.trim_start().starts_with(label))
        })
        .unwrap();
    let inner_start = line
        .char_indices()
        .filter(|(_, c)| *c == '│')
        .nth(1)
        .unwrap()
        .0;
    let after_label = inner_start + line[inner_start..].find(label).unwrap() + label.len();
    let at = after_label + line[after_label..].find(what).unwrap() + what.len();
    line[..at].chars().count()
}

/// -10, 0, 0, 10, 20, 30, 40, 100, 800 and one empty cell.
fn amounts() -> Series {
    Series::new(
        "amount".into(),
        [
            Some(0.0),
            Some(0.0),
            Some(10.0),
            Some(20.0),
            Some(30.0),
            Some(40.0),
            Some(100.0),
            Some(800.0),
            None,
            Some(-10.0),
        ],
    )
}

#[test]
fn a_measure_counts_empty_zero_and_negative_apart() {
    let f = facts(&amounts(), Kind::Measure);
    let empty = fact(&f, "Empty");
    assert_eq!((empty.value.as_str(), empty.pct), ("1", Some(10.0)));
    assert_eq!(empty.action, Action::Filter("= (null)".into()));
    let zero = fact(&f, "Zero");
    assert_eq!((zero.value.as_str(), zero.pct), ("2", Some(20.0)));
    assert_eq!(zero.action, Action::Filter("= 0".into()));
    let negative = fact(&f, "Negative");
    assert_eq!((negative.value.as_str(), negative.pct), ("1", Some(10.0)));
    assert_eq!(negative.action, Action::Filter("< 0".into()));
    // -10, 0, 10, 20, 30, 40, 100, 800.
    assert_eq!(value(&f, "Different values"), "8");
}

#[test]
fn a_measure_gives_real_values_at_nearest_rank() {
    let f = facts(&amounts(), Kind::Measure);
    // Nine numbers: p25 is the 3rd (ceil 2.25), the median the 5th, p75 the 7th, p90
    // and p99 the 9th.
    assert_eq!(value(&f, "Min"), "-10.0");
    assert_eq!(value(&f, "p25"), "0.0");
    assert_eq!(value(&f, "Median"), "20.0");
    assert_eq!(value(&f, "p75"), "40.0");
    assert_eq!(value(&f, "p90"), "800.0");
    assert_eq!(value(&f, "p99"), "800.0");
    assert_eq!(value(&f, "Max"), "800.0");
    // Min and Max say their row and go there; a percentile keeps the rows at or above.
    assert_eq!(fact(&f, "Max").note, "row 8");
    assert_eq!(fact(&f, "Max").action, Action::GoToRow(7));
    assert_eq!(fact(&f, "Min").action, Action::GoToRow(9));
    assert_eq!(fact(&f, "p90").action, Action::Filter(">= 800.0".into()));
    // 990 / 9 = 110, 5.5 times the median.
    assert_eq!(value(&f, "Mean"), "110");
    assert_eq!(fact(&f, "Mean").note, "5.5 × the median");
    // A negative value: no share of the sum.
    assert!(f.lines.iter().all(|l| !l.label.starts_with("Top")));
    // 0 is the most common value, which the Zero line says; no other value repeats.
    assert!(f.lines.iter().all(|l| !l.label.starts_with("Most common")));
    // No sum line any more.
    assert!(f.lines.iter().all(|l| l.label != "Sum"));
}

#[test]
fn when_zero_is_the_most_common_the_last_line_gives_the_next() {
    // 0 three times, 5 twice, 7 and -2 once: the Zero line says 0, the last line 5.
    let series = Series::new("n".into(), [0i64, 0, 0, 5, 5, 7, -2]);
    let f = facts(&series, Kind::Measure);
    assert!(f.lines.iter().all(|l| l.label != "Most common"));
    let next = fact(&f, "Most common, not 0");
    assert_eq!((next.value.as_str(), next.pct), ("5", Some(200.0 / 7.0)));
    assert_eq!(next.action, Action::Filter("= 5".into()));
    // These rows against all rows: the same line in both columns. Rows without the
    // -2 and the 7 still have 0 most common; all rows give 5 too.
    let mut app = app_of(df!("n" => [0i64, 0, 0, 5, 5, 7, -2]).unwrap());
    app.add_filter("n", ">= 0").unwrap();
    type_keys(&mut app, "e");
    let info = app.info.open.as_ref().unwrap();
    let last = line(&info.lines, "Most common, not 0");
    assert_eq!(
        (last.fact.value.as_str(), last.all.as_deref()),
        ("5", Some("5"))
    );
    // Rows where 5 is the most common, beside all rows where 0 is: all rows give
    // their most common, 0, on the same line.
    let mut app = app_of(df!("n" => [0i64, 0, 0, 5, 5, 7, -2]).unwrap());
    app.add_filter("n", "> 0").unwrap();
    type_keys(&mut app, "e");
    let info = app.info.open.as_ref().unwrap();
    let last = line(&info.lines, "Most common");
    assert_eq!(
        (last.fact.value.as_str(), last.all.as_deref()),
        ("5", Some("0"))
    );
}

#[test]
fn the_top_rows_hold_a_share_of_the_sum() {
    // 19 ones and an 81: the sum is 100.
    let mut values = vec![1i64; 19];
    values.push(81);
    let f = facts(&Series::new("n".into(), values), Kind::Measure);
    // Top 1% of 20 rows is one row (81); top 10% is two (81 + 1).
    assert_eq!(value(&f, "Top 1% of rows hold"), "81.0%");
    assert_eq!(value(&f, "Top 10% of rows hold"), "82.0%");
    assert_eq!(fact(&f, "Top 1% of rows hold").note, "of the sum");
    // Mean 5, median 1.
    assert_eq!(value(&f, "Mean"), "5");
    assert_eq!(fact(&f, "Mean").note, "5.0 × the median");
    assert_eq!(value(&f, "Most common"), "1");
    assert_eq!(fact(&f, "Most common").pct, Some(95.0));
    assert_eq!(value(&f, "Max"), "81");
}

#[test]
fn an_id_says_who_repeats() {
    let ids = Series::new(
        "user_id".into(),
        [
            Some("a"),
            Some("b"),
            Some("b"),
            Some("c"),
            Some("c"),
            Some("c"),
            None,
            Some("d"),
        ],
    );
    let f = facts(&ids, Kind::Id);
    assert_eq!(value(&f, "Empty"), "1");
    assert_eq!(value(&f, "Different values"), "4");
    // a and d appear once: half of the 4 values.
    let once = fact(&f, "Appear once");
    assert_eq!((once.value.as_str(), once.pct), ("2", Some(50.0)));
    // b and c appear again, in 5 of the 8 rows.
    let again = fact(&f, "Appear again");
    assert_eq!((again.value.as_str(), again.note.as_str()), ("2", "5 rows"));
    assert_eq!(again.pct, Some(62.5));
    assert_eq!(again.action, Action::Filter(r#"in ["c","b"]"#.into()));
    let most = fact(&f, "Most rows for one");
    assert_eq!((most.value.as_str(), most.note.as_str()), ("3", "c"));
    assert_eq!(most.action, Action::Filter("= c".into()));
    // No numbers of a measure.
    for label in ["Min", "Max", "Mean", "Median", "p90"] {
        assert!(f.lines.iter().all(|l| l.label != label), "{label}");
    }
}

#[test]
fn too_many_repeating_ids_are_said_not_filtered() {
    let values: Vec<i64> = (0..(MAX_LIST as i64 + 1) * 2).map(|i| i / 2).collect();
    let f = facts(&Series::new("id".into(), values), Kind::Id);
    match &fact(&f, "Appear again").action {
        Action::Say(message) => assert!(message.contains("1,001 values appear again"), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_category_lists_every_value_with_its_share() {
    let status = Series::new(
        "status".into(),
        [
            Some("closed"),
            Some("active"),
            Some("closed"),
            None,
            Some("paused"),
            Some("closed"),
            Some("active"),
            Some("paused"),
            Some("active"),
            Some("closed"),
        ],
    );
    let f = facts(&status, Kind::Category);
    let got: Vec<(&str, &str, Option<f64>)> = f
        .lines
        .iter()
        .map(|l| (l.label.as_str(), l.value.as_str(), l.pct))
        .collect();
    assert_eq!(
        got,
        [
            ("closed", "4", Some(40.0)),
            ("active", "3", Some(30.0)),
            ("paused", "2", Some(20.0)),
            ("(empty)", "1", Some(10.0)),
        ]
    );
    assert_eq!(f.distinct, 3);
    assert_eq!(f.lines[0].action, Action::Filter("= closed".into()));
    assert_eq!(f.lines[3].action, Action::Filter("= (null)".into()));
    assert_eq!(f.lines[0].copy, "closed");
}

#[test]
fn a_long_category_says_how_many_more_values_u_lists() {
    let values: Vec<String> = (0..15).map(|i| format!("city {i:02}")).collect();
    let f = facts(&Series::new("city".into(), values), Kind::Category);
    assert_eq!(f.lines.len(), LIST_LINES);
    let last = f.lines.last().unwrap();
    assert_eq!(last.label, "4 more values");
    assert_eq!(last.note, "u lists them");
    assert_eq!(last.action, Action::OpenValues);
}

#[test]
fn a_value_that_would_not_survive_as_text_is_kept_as_a_list() {
    assert_eq!(keep_value(Some(" a")), r#"in [" a"]"#);
    assert_eq!(keep_value(Some("(null)")), r#"in ["(null)"]"#);
    assert_eq!(keep_value(Some("North")), "= North");
}

#[test]
fn dates_count_days_and_holes() {
    // 2026-01-02 is day 20,455: two rows that day, one on the 3rd, three on the 6th.
    let days = Series::new(
        "created".into(),
        [
            Some(20_455i32),
            Some(20_459),
            Some(20_455),
            Some(20_456),
            None,
            Some(20_459),
            Some(20_459),
        ],
    )
    .cast(&DataType::Date)
    .unwrap();
    let f = facts(&days, Kind::Date);
    assert_eq!(value(&f, "First"), "2026-01-02");
    assert_eq!(fact(&f, "First").action, Action::GoToRow(0));
    assert_eq!(value(&f, "Last"), "2026-01-06");
    assert_eq!(fact(&f, "Last").action, Action::GoToRow(1));
    assert_eq!(value(&f, "Span"), "5 days");
    assert_eq!(value(&f, "Days with rows"), "3");
    assert_eq!(fact(&f, "Days with rows").note, "2 without");
    // Days of 1, 2 and 3 rows: the median is 2.
    assert_eq!(value(&f, "Rows per day"), "2");
    let busiest = fact(&f, "Busiest day");
    assert_eq!(
        (busiest.value.as_str(), busiest.note.as_str()),
        ("2026-01-06", "3 rows")
    );
    assert_eq!(busiest.action, Action::Filter("= 2026-01-06".into()));
    assert!(f.lines.iter().all(|l| l.label != "Busiest hour"));
    assert_eq!(value(&f, "Empty"), "1");
}

#[test]
fn a_date_with_times_has_a_busiest_hour_and_keeps_its_day_by_its_start() {
    let hour = 3_600_000i64;
    let day = 24 * hour;
    // 2026-01-02 at 21:00 twice and at 08:00 once, 2026-01-03 at 21:30.
    let base = 20_455 * day;
    let times = Series::new(
        "at".into(),
        [
            base + 21 * hour,
            base + 8 * hour,
            base + 21 * hour + 60_000,
            base + day + 21 * hour + 1_800_000,
        ],
    )
    .cast(&DataType::Datetime(TimeUnit::Milliseconds, None))
    .unwrap();
    let f = facts(&times, Kind::Date);
    assert_eq!(value(&f, "Busiest hour"), "21:00");
    assert_eq!(fact(&f, "Busiest hour").note, "3 rows");
    assert_eq!(value(&f, "Span"), "2 days");
    // Times are kept from the day to the next, as the time series keeps a day: two
    // filters that SQL writes with typed literals, never a pattern.
    assert_eq!(
        fact(&f, "Busiest day").action,
        Action::Filters(vec![">= 2026-01-02".into(), "< 2026-01-03".into()])
    );
    assert!(value(&f, "First").starts_with("2026-01-02 08:00"));
    // Enter keeps the three rows of that day, and W writes typed literals.
    let mut app = app_of(DataFrame::new(vec![times.into()]).unwrap());
    type_keys(&mut app, "e");
    cursor_to(&mut app, "Busiest day");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 3);
    let kind_of = |name: &str| Some(crate::sql::Kind::of(app.df.column(name).ok()?.dtype()));
    let (sql, _) = crate::sql::where_clause(&app.filter.filters, kind_of, &app.key_columns);
    assert_eq!(
        sql,
        "WHERE at >= DATE '2026-01-02'\n  AND at < DATE '2026-01-03'"
    );
}

#[test]
fn days_since_1970_are_dates() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(20_455), (2026, 1, 2));
    assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    assert_eq!(civil_from_days(-1), (1969, 12, 31));
}

#[test]
fn a_map_points_to_its_keys() {
    let maps = Series::new("attrs".into(), [r#"{"a":1}"#, r#"{"b":2}"#, r#"{"a":1}"#]);
    let f = facts(&maps, Kind::Map);
    assert_eq!(value(&f, "Different values"), "2");
    assert_eq!(fact(&f, "Keys").action, Action::OpenValues);
}

fn orders() -> DataFrame {
    df!(
        "amount" => [Some(0i64), Some(0), Some(10), Some(20), Some(30), None, Some(500), Some(40)],
        "status" => ["closed", "open", "closed", "closed", "open", "open", "closed", "void"],
    )
    .unwrap()
}

#[test]
fn e_opens_the_box_titled_with_the_column_and_its_kind() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    assert_eq!(app.mode, Mode::Info);
    let info = app.info.open.as_ref().unwrap();
    assert_eq!((info.kind, info.all_rows), (Kind::Measure, None));
    let text = screen(&mut app, 100, 30);
    assert!(text.contains("╭ amount · measure · 8 rows "), "{text}");
    // Values at the right edge of their column, shares after them, and what they are
    // a share of said once, on the first of them.
    assert_eq!(words(&text, "Empty"), ["Empty", "1", "12.5%", "of", "rows"]);
    assert_eq!(words(&text, "Zero"), ["Zero", "2", "25.0%"]);
    assert_eq!(words(&text, "Max"), ["Max", "500", "row", "7"]);
    // 0 is the most common value: the Zero line says so, and nothing says it again.
    assert!(!text.contains("Most common"), "{text}");
    assert_eq!(end_of(&text, "Zero", "2"), end_of(&text, "Max", "500"));
    assert_eq!(end_of(&text, "Mean", "85.71"), end_of(&text, "Max", "500"));
    // The key bar names the keys, Enter last with what it does here.
    assert!(text.contains("Kind"), "{text}");
    assert!(text.contains("Keep these rows"), "{text}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.info.open.is_none());
}

#[test]
fn j_and_k_move_over_the_lines_and_skip_the_blank_ones() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    // Empty, Zero, Negative, Different values, (blank), Min.
    type_keys(&mut app, "jjjj");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!(info.current().unwrap().label, "Min");
    type_keys(&mut app, "k");
    assert_eq!(
        app.info.open.as_ref().unwrap().current().unwrap().label,
        "Different values"
    );
    type_keys(&mut app, "G");
    assert_eq!(
        app.info.open.as_ref().unwrap().current().unwrap().label,
        "Top 10% of rows hold"
    );
    type_keys(&mut app, "g");
    assert_eq!(app.info.open.as_ref().unwrap().cursor, 0);
}

fn cursor_to(app: &mut App, label: &str) {
    type_keys(app, "g");
    for _ in 0..40 {
        if app.info.open.as_ref().unwrap().current().unwrap().label == label {
            return;
        }
        type_keys(app, "j");
    }
    panic!("no line {label}");
}

#[test]
fn enter_on_a_percentile_keeps_the_rows_at_or_above_it() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    // Seven numbers 0 0 10 20 30 40 500: p75 is the 6th, 40.
    cursor_to(&mut app, "p75");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.filter.filters, [("amount".into(), ">= 40".into())]);
    assert_eq!(app.view.height(), 2);
}

#[test]
fn enter_on_max_goes_to_its_row() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    cursor_to(&mut app, "Max");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.state.selected(), Some(6));
    assert!(app.filter.filters.is_empty());
}

#[test]
fn enter_on_empty_zero_and_a_value_keeps_those_rows() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.filter.filters, [("amount".into(), "= (null)".into())]);
    assert_eq!(app.view.height(), 1);
    type_keys(&mut app, "F");
    type_keys(&mut app, "ej");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 2);
    type_keys(&mut app, "F");
    // The status column is a category: Enter on a value keeps its rows.
    type_keys(&mut app, "lej");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!(info.kind, Kind::Category);
    assert_eq!(info.current().unwrap().label, "open");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.filter.filters, [("status".into(), "= open".into())]);
    assert_eq!(app.view.height(), 3);
}

#[test]
fn enter_on_a_value_keeps_the_cursor_on_its_row_or_goes_to_the_first() {
    // open is on rows 1, 4 and 5. The cursor on row 4 stays on it: the 2nd row kept.
    let mut app = app_of(orders());
    app.state.select(Some(4));
    type_keys(&mut app, "lej");
    assert_eq!(
        app.info.open.as_ref().unwrap().current().unwrap().label,
        "open"
    );
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 3);
    assert_eq!(app.state.selected(), Some(1));
    // On row 6 (closed), the row is not kept: the cursor goes to the first row.
    let mut app = app_of(orders());
    app.state.select(Some(6));
    type_keys(&mut app, "lej");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 3);
    assert_eq!(app.state.selected(), Some(0));
}

#[test]
fn enter_on_a_line_with_nothing_to_do_does_nothing() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    cursor_to(&mut app, "Mean");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Info);
    assert!(app.status.is_none());
    assert!(app.filter.filters.is_empty());
    let text = screen(&mut app, 100, 30);
    assert!(!text.contains("Enter"), "{text}");
}

#[test]
fn enter_on_appear_again_keeps_the_rows_of_the_values_that_repeat() {
    // 20 users, u03 twice and u07 three times: 23 rows.
    let ids: Vec<String> = (1..=20)
        .chain([3, 7, 7])
        .map(|i| format!("u{i:02}"))
        .collect();
    let mut app = app_of(df!("user_id" => ids).unwrap());
    type_keys(&mut app, "e");
    assert_eq!(app.info.open.as_ref().unwrap().kind, Kind::Id);
    cursor_to(&mut app, "Appear again");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.filter.filters,
        [("user_id".into(), r#"in ["u07","u03"]"#.into())]
    );
    assert_eq!(app.view.height(), 5);
}

#[test]
fn t_switches_the_kind_and_the_choice_is_kept_for_the_column() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    type_keys(&mut app, "t");
    assert_eq!(app.info.open.as_ref().unwrap().kind, Kind::Category);
    type_keys(&mut app, "t");
    assert_eq!(app.info.open.as_ref().unwrap().kind, Kind::Id);
    press(&mut app, KeyCode::Esc);
    // Kept when the box opens again, and after a filter changes the rows.
    type_keys(&mut app, "e");
    assert_eq!(app.info.open.as_ref().unwrap().kind, Kind::Id);
    press(&mut app, KeyCode::Esc);
    app.add_filter("status", "= closed").unwrap();
    assert_eq!(app.column_kind(0), Kind::Id);
    // A date has one kind: t says so and changes nothing.
    let days = Series::new("d".into(), [20_455i32, 20_456])
        .cast(&DataType::Date)
        .unwrap();
    let mut app = app_of(DataFrame::new(vec![days.into()]).unwrap());
    type_keys(&mut app, "et");
    assert_eq!(app.info.open.as_ref().unwrap().kind, Kind::Date);
    assert!(app
        .status
        .as_deref()
        .unwrap()
        .contains("only be read as a date"));
}

#[test]
fn h_and_l_move_the_box_to_the_next_column() {
    let mut app = app_of(orders());
    type_keys(&mut app, "el");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!((info.name.as_str(), info.kind), ("status", Kind::Category));
    assert_eq!(app.state.selected_column(), Some(1));
    type_keys(&mut app, "h");
    assert_eq!(app.info.open.as_ref().unwrap().name, "amount");
}

#[test]
fn y_copies_the_value_of_the_line_and_m_the_whole_box() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    cursor_to(&mut app, "Max");
    assert_eq!(
        app.info.open.as_ref().unwrap().current().unwrap().copy,
        "500"
    );
    type_keys(&mut app, "y");
    assert!(app.status.as_deref().unwrap().contains("Copied 500"));
    assert_eq!(app.mode, Mode::Info);
    type_keys(&mut app, "M");
    assert!(app.status.as_deref().unwrap().contains("Markdown"));
    let md = app.info.open.as_ref().unwrap().markdown();
    let lines: Vec<&str> = md.lines().collect();
    assert_eq!(lines[0], "| amount · measure | 8 rows |");
    assert_eq!(lines[1], "| --- | ---: |");
    assert!(lines.contains(&"| Zero | 2 · 25.0% of rows |"), "{md}");
    assert!(lines.contains(&"| Max | 500 · row 7 |"), "{md}");
    assert!(lines.contains(&"| Negative | 0 |"), "{md}");
}

#[test]
fn with_a_filter_on_the_box_compares_these_rows_with_all_rows() {
    let mut app = app_of(orders());
    app.add_filter("status", "= closed").unwrap();
    type_keys(&mut app, "e");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!((info.rows, info.all_rows), (4, Some(8)));
    let rows = line(&info.lines, "Rows");
    assert_eq!(
        (rows.fact.value.as_str(), rows.all.as_deref()),
        ("4", Some("8"))
    );
    // Closed rows: 0, 10, 20, 500. All rows: 0, 0, 10, 20, 30, 40, 500 and an empty one.
    let zero = line(&info.lines, "Zero");
    assert_eq!(
        (zero.fact.compared(), zero.all.as_deref()),
        ("25.0%".to_string(), Some("25.0%"))
    );
    let empty = line(&info.lines, "Empty");
    assert_eq!(
        (empty.fact.compared(), empty.all.as_deref()),
        ("0.0%".to_string(), Some("12.5%"))
    );
    // Median of 4 is the 2nd (10); of 7 the 4th (20).
    let median = line(&info.lines, "Median");
    assert_eq!(
        (median.fact.value.as_str(), median.all.as_deref()),
        ("10", Some("20"))
    );
    let text = screen(&mut app, 100, 30);
    assert!(text.contains("╭ amount · measure "), "{text}");
    assert!(text.contains("these rows  all rows"), "{text}");
    assert_eq!(
        words(&text, "Empty"),
        ["Empty", "0.0%", "12.5%", "of", "rows"]
    );
    assert_eq!(words(&text, "Zero"), ["Zero", "25.0%", "25.0%"]);
    assert_eq!(words(&text, "Median"), ["Median", "10", "20"]);
    // Both columns right-aligned under their headings.
    assert_eq!(
        end_of(&text, "Median", "10"),
        end_of(&text, "these", "rows")
    );
    assert_eq!(
        end_of(&text, "Median", "20"),
        end_of(&text, "these", "all rows")
    );
}

#[test]
fn a_category_compares_each_value_share() {
    let mut app = app_of(orders());
    app.add_filter("amount", ">= 10").unwrap();
    type_keys(&mut app, "le");
    let info = app.info.open.as_ref().unwrap();
    // amount >= 10: closed 10, 20, 500; open 30; void 40.
    let closed = line(&info.lines, "closed");
    assert_eq!(
        (closed.fact.compared(), closed.all.as_deref()),
        ("60.0%".to_string(), Some("50.0%"))
    );
    let void = line(&info.lines, "void");
    assert_eq!(void.all.as_deref(), Some("12.5%"));
    let different = line(&info.lines, "Different values");
    assert_eq!(
        (different.fact.value.as_str(), different.all.as_deref()),
        ("3", Some("3"))
    );
}

#[test]
fn a_grouped_table_is_described_as_it_is() {
    let mut app = app_of(orders());
    app.add_filter("status", "= closed").unwrap();
    app.state.select_column(Some(1));
    app.toggle_groupby_key();
    app.state.select_column(Some(0));
    app.cycle_groupby_agg();
    app.apply_groupby();
    type_keys(&mut app, "e");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!(info.all_rows, None);
    assert_eq!(info.rows, 1);
}

#[test]
fn the_box_reads_the_view_again_when_it_changes_under_it() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    app.add_filter("status", "= open").unwrap();
    app.mode = Mode::Info;
    screen(&mut app, 100, 30);
    assert_eq!(app.info.open.as_ref().unwrap().rows, 3);
}

#[test]
fn the_mouse_moves_the_cursor_and_a_click_outside_closes() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    screen(&mut app, 100, 30);
    let wheel = |kind| MouseEvent {
        kind,
        column: 50,
        row: 10,
        modifiers: KeyModifiers::NONE,
    };
    assert!(handle_mouse(&mut app, &wheel(MouseEventKind::ScrollDown)));
    assert_eq!(app.info.open.as_ref().unwrap().cursor, 1);
    let list = app.info.open.as_ref().unwrap().list;
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: list.x + 2,
        row: list.y + 3,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(&mut app, &click);
    assert_eq!(app.info.open.as_ref().unwrap().cursor, 3);
    let outside = MouseEvent {
        column: 0,
        row: 0,
        ..click
    };
    handle_mouse(&mut app, &outside);
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn a_tall_box_scrolls_with_its_cursor_in_a_short_pane() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    let text = screen(&mut app, 100, 12);
    assert!(text.contains("Empty"), "{text}");
    type_keys(&mut app, "G");
    let text = screen(&mut app, 100, 12);
    assert!(text.contains("Top 10% of rows hold"), "{text}");
    assert!(!text.contains("Empty "), "{text}");
}

#[test]
fn a_time_written_as_text_is_read_as_a_date() {
    let times = Series::new(
        "created_at".into(),
        [
            Some("2026-03-01 21:15:00"),
            Some("2026-03-04 08:00:00"),
            None,
            Some("2026-03-01 21:50:00"),
            Some("2026-03-02 09:00:00"),
            Some("2026-03-04 21:05:00"),
        ],
    );
    assert_eq!(kind::guess(&times, "created_at", false), Kind::Date);
    let f = facts(&times, Kind::Date);
    // Mar 1 to Mar 4: four days, rows on three of them (2, 1, 2 rows).
    assert_eq!(value(&f, "Span"), "4 days");
    assert_eq!(value(&f, "Days with rows"), "3");
    assert_eq!(fact(&f, "Days with rows").note, "1 without");
    assert_eq!(value(&f, "Rows per day"), "2");
    // A tie between Mar 1 and Mar 4: the earliest.
    let busiest = fact(&f, "Busiest day");
    assert_eq!(busiest.value, "2026-03-01");
    assert_eq!(busiest.action, Action::Filter("^2026-03-01".into()));
    assert_eq!(value(&f, "Busiest hour"), "21:00");
    assert_eq!(fact(&f, "Busiest hour").note, "3 rows");
    assert_eq!(value(&f, "First"), "2026-03-01 21:15:00");
    assert_eq!(value(&f, "Last"), "2026-03-04 21:05:00");
    assert_eq!(fact(&f, "Last").action, Action::GoToRow(5));
}

#[test]
fn a_category_box_says_its_shares_are_of_rows_once() {
    let mut app = app_of(orders());
    type_keys(&mut app, "le");
    let text = screen(&mut app, 100, 30);
    assert!(
        text.contains("╭ status · category · 8 rows · 3 values "),
        "{text}"
    );
    assert_eq!(
        words(&text, "closed"),
        ["closed", "4", "50.0%", "of", "rows"]
    );
    assert_eq!(words(&text, "open"), ["open", "3", "37.5%"]);
    assert_eq!(words(&text, "void"), ["void", "1", "12.5%"]);
}
