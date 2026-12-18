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

/// The texts of a line's values, as the line writes them.
fn parts(fact: &Fact) -> Vec<String> {
    fact.parts.iter().map(Part::text).collect()
}

#[test]
fn a_measure_gives_real_values_at_nearest_rank() {
    let f = facts(&amounts(), Kind::Measure);
    // Nine numbers: the median is the 5th (ceil 4.5). Fewer than ten: no p10 and p90.
    // A whole number is written without `.0`, as the chart writes it, in the filter
    // and the copy too.
    let median = fact(&f, "Median");
    assert_eq!(parts(median), ["20"]);
    assert_eq!(median.action, Action::Filter(">= 20".into()));
    assert_eq!(median.copy, "20");
    // 990 / 9 = 110, 5.5 times the median.
    assert_eq!(value(&f, "Mean"), "110");
    assert_eq!(fact(&f, "Mean").note, "5.5 × the median");
    // Fewer than 1,000 rows: no p1 or p99, which would be the ends under other names.
    assert!(f.lines.iter().all(|l| !l.label.ends_with(" end")));
    // Zeros are 2 of 10 rows: the middle of the others too. -10 10 20 30 40 100 800:
    // the 4th of 7. Enter keeps the rows other than 0 at or above it.
    let without = fact(&f, "Without zeros");
    assert_eq!(parts(without), ["30", "7 rows"]);
    assert_eq!(
        without.parts[0].action,
        Action::Filters(vec!["!= 0".into(), ">= 30".into()])
    );
    assert_eq!(without.parts[1].action, Action::Filter("!= 0".into()));
    // Fewer than ten rows: the values themselves, in order, with their rows when they
    // have several; Enter goes to the first row holding one.
    let values = fact(&f, "Values");
    assert_eq!(
        parts(values),
        ["-10", "0 (2 rows)", "10", "20", "30", "40", "100", "800"]
    );
    assert_eq!(values.parts[0].action, Action::GoToRow(9));
    assert_eq!(values.parts[7].action, Action::GoToRow(7));
    assert!(f.lines.iter().all(|l| l.label != "Smallest"));
    // A negative value: no share of the sum.
    assert!(f.lines.iter().all(|l| !l.label.starts_with("Top")));
    // 0 has its own line; no other value repeats.
    assert!(f.lines.iter().all(|l| !l.label.starts_with("Most common")));
    // No sum line, no quartiles: they are in the chart's table.
    assert!(f
        .lines
        .iter()
        .all(|l| !["Sum", "p25", "p75"].contains(&l.label.as_str())));
}

#[test]
fn from_ten_rows_the_median_has_p10_and_p90_and_each_end_its_values() {
    // 0 twice and 1 to 20: 22 values. The median is the 11th (9), p10 the 3rd (ceil
    // 2.2: 1), p90 the 20th (ceil 19.8: 18).
    let mut v: Vec<i64> = (1..=20).collect();
    v.extend([0, 0]);
    let f = facts(&Series::new("n".into(), v), Kind::Measure);
    let median = fact(&f, "Median");
    assert_eq!(parts(median), ["9", "p10 1", "p90 18"]);
    assert_eq!(
        (median.value.as_str(), median.note.as_str()),
        ("9", "p10 1 · p90 18")
    );
    assert_eq!(median.parts[1].action, Action::Filter("<= 1".into()));
    assert_eq!(median.parts[2].action, Action::Filter(">= 18".into()));
    assert_eq!(median.compare_label, "Median · p10 · p90");
    assert_eq!(
        parts(fact(&f, "Smallest")),
        ["0 (2 rows)", "1", "2", "3", "4"]
    );
    assert_eq!(parts(fact(&f, "Largest")), ["20", "19", "18", "17", "16"]);
    // Zeros are 2 of 22 rows, under a fifth: no line without them, kept to compare.
    assert!(f.lines.iter().all(|l| l.label != "Without zeros"));
    assert!(f.spare.iter().any(|l| l.label == "Without zeros"));
    // The sum is 210. Under 100 rows there is no top 1% (it would be one row of 22,
    // 4.5% of them); the top 10% is three rows (20, 19, 18): 57, 27.1%.
    assert!(f.lines.iter().all(|l| l.label != "Top 1% of rows hold"));
    let top = fact(&f, "Top 10% of rows hold");
    assert_eq!(
        (top.value.as_str(), top.note.as_str()),
        ("27.1%", "of the sum")
    );
    assert_eq!(top.compare_label, "Sum held by top 10%");
}

#[test]
fn the_top_1_percent_is_shown_from_100_rows_and_the_top_10_from_ten() {
    // 1 to 100, sum 5,050: the top 1% is one row (100), 2.0%; the top 10% ten rows
    // (91 to 100, 955), 18.9%.
    let f = facts(
        &Series::new("n".into(), (1..=100i64).collect::<Vec<_>>()),
        Kind::Measure,
    );
    let top = fact(&f, "Top 1% of rows hold");
    assert_eq!(parts(top), ["2.0% of the sum", "top 10% hold 18.9%"]);
    assert_eq!(top.compare_label, "Sum held by top 1% · 10%");
    // 1 to 99 (sum 4,950): no top 1%; the top 10% is ten rows (90 to 99, 945), 19.1%.
    let f = facts(
        &Series::new("n".into(), (1..=99i64).collect::<Vec<_>>()),
        Kind::Measure,
    );
    assert_eq!(
        parts(fact(&f, "Top 10% of rows hold")),
        ["19.1% of the sum"]
    );
    // Nine rows, 100 to 900 (sum 4,500): the largest row, 900, holds 20.0%.
    let f = facts(
        &Series::new("n".into(), (1..=9i64).map(|i| i * 100).collect::<Vec<_>>()),
        Kind::Measure,
    );
    assert!(f.lines.iter().all(|l| !l.label.starts_with("Top")));
    assert_eq!(parts(fact(&f, "Largest row holds")), ["20.0% of the sum"]);
    // One row holds all of it: nothing to say.
    let f = facts(&Series::new("n".into(), [5i64]), Kind::Measure);
    assert!(f.lines.iter().all(|l| !l.label.contains("hold")));
}

#[test]
fn the_ends_need_ten_rows_beyond_them() {
    // 1 to 1,000: p1 is the 10th, p99 the 990th; no p0.1 or p99.9 under 10,000 rows.
    let f = facts(
        &Series::new("n".into(), (1..=1_000i64).collect::<Vec<_>>()),
        Kind::Measure,
    );
    assert_eq!(parts(fact(&f, "Low end")), ["p1 10"]);
    assert_eq!(parts(fact(&f, "High end")), ["p99 990"]);
    assert_eq!(fact(&f, "Low end").action, Action::Filter("<= 10".into()));
    assert_eq!(fact(&f, "High end").action, Action::Filter(">= 990".into()));
    // 1 to 12,000: p0.1 is the 12th, p99.9 the 11,988th (as floats, 0.999 × 12,000 is
    // a hair over 11,988, and must not round up to the next row).
    let f = facts(
        &Series::new("n".into(), (1..=12_000i64).collect::<Vec<_>>()),
        Kind::Measure,
    );
    assert_eq!(parts(fact(&f, "Low end")), ["p1 120", "p0.1 12"]);
    assert_eq!(parts(fact(&f, "High end")), ["p99 11,880", "p99.9 11,988"]);
    assert_eq!(fact(&f, "High end").value, "p99 11,880");
    assert_eq!(fact(&f, "High end").note, "p99.9 11,988");
}

#[test]
fn zero_has_its_own_line_and_the_most_common_line_gives_the_others() {
    // 0 three times, 5 twice, 7 and -2 once: the Zero line says 0, the last line 5.
    let series = Series::new("n".into(), [0i64, 0, 0, 5, 5, 7, -2]);
    let f = facts(&series, Kind::Measure);
    assert!(f.lines.iter().all(|l| l.label != "Most common"));
    let next = fact(&f, "Most common, not 0");
    assert_eq!(parts(next), ["5 28.6% of rows"]);
    assert_eq!(next.action, Action::Filter("= 5".into()));
    // These rows against all rows: the same line in both columns, each with its
    // share. 0 0 0 5 5 7: 5 is 2 of 6 rows; all rows 2 of 7.
    let mut app = app_of(df!("n" => [0i64, 0, 0, 5, 5, 7, -2]).unwrap());
    app.add_filter("n", ">= 0").unwrap();
    type_keys(&mut app, "e");
    let info = app.info.open.as_ref().unwrap();
    let last = line(&info.lines, "Most common, not 0");
    assert_eq!(
        (last.fact.compared(), last.all.as_deref()),
        ("5 33.3%".to_string(), Some("5 28.6%"))
    );
    // Rows without zeros beside all rows with them: one line, whatever its label.
    let mut app = app_of(df!("n" => [0i64, 0, 0, 5, 5, 7, -2]).unwrap());
    app.add_filter("n", "> 0").unwrap();
    type_keys(&mut app, "e");
    let info = app.info.open.as_ref().unwrap();
    let last = line(&info.lines, "Most common");
    assert_eq!(
        (last.fact.compared(), last.all.as_deref()),
        ("5 66.7%".to_string(), Some("5 28.6%"))
    );
}

#[test]
fn the_top_rows_hold_a_share_of_the_sum() {
    // 19 ones and an 81: the sum is 100.
    let mut values = vec![1i64; 19];
    values.push(81);
    let f = facts(&Series::new("n".into(), values), Kind::Measure);
    // 20 rows: no top 1%; the top 10% is two rows (81 + 1).
    let top = fact(&f, "Top 10% of rows hold");
    assert_eq!(parts(top), ["82.0% of the sum"]);
    assert_eq!(top.copy, "82.0");
    // Mean 5, median 1.
    assert_eq!(value(&f, "Mean"), "5");
    assert_eq!(fact(&f, "Mean").note, "5.0 × the median");
    assert_eq!(parts(fact(&f, "Most common")), ["1 95.0% of rows"]);
    // Two different values: one line of values, not the smallest and the largest.
    assert_eq!(parts(fact(&f, "Values")), ["1 (19 rows)", "81"]);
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
    let (sql, _) = crate::sql::where_clause(&app.filter.filters, kind_of, |n| app.sql_column(n));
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
    // Seven numbers: the values themselves, each with its rows when it has several.
    assert_eq!(
        words(&text, "Values"),
        ["Values", "0", "(2", "rows)", "·", "10", "·", "20", "·", "30", "·", "40", "·", "500"]
    );
    assert_eq!(
        words(&text, "Without zeros"),
        ["Without", "zeros", "30", "5", "rows"]
    );
    // 0 is the most common value: the Zero line says so, and nothing says it again.
    assert!(!text.contains("Most common"), "{text}");
    assert_eq!(end_of(&text, "Zero", "2"), end_of(&text, "Median", "20"));
    assert_eq!(end_of(&text, "Mean", "85.7"), end_of(&text, "Median", "20"));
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
    // Empty, Zero, Negative, Different values, (blank), Median.
    type_keys(&mut app, "jjjj");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!(info.current().unwrap().label, "Median");
    type_keys(&mut app, "k");
    assert_eq!(
        app.info.open.as_ref().unwrap().current().unwrap().label,
        "Different values"
    );
    type_keys(&mut app, "G");
    assert_eq!(
        app.info.open.as_ref().unwrap().current().unwrap().label,
        "Largest row holds"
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
    // Seven numbers 0 0 10 20 30 40 500: the median is the 4th, 20.
    cursor_to(&mut app, "Median");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.filter.filters, [("amount".into(), ">= 20".into())]);
    assert_eq!(app.view.height(), 4);
}

/// 30 rows: 1.5 to 30.5, a measure (fractions).
fn thirty() -> DataFrame {
    df!("amount" => (1..=30).map(|i| i as f64 + 0.5).collect::<Vec<_>>()).unwrap()
}

#[test]
fn h_and_l_pick_a_value_of_a_line_of_several_and_enter_keeps_its_rows() {
    // p10 of 30 is the 3rd (3.5): Enter keeps the rows at or below it; p90 the 27th.
    let mut app = app_of(thirty());
    type_keys(&mut app, "e");
    cursor_to(&mut app, "Median");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!((info.picks(), info.part), (3, 0));
    assert_eq!(key_bar(Some(info))[1], ("h / l", "Value", 6));
    type_keys(&mut app, "l");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!(info.part, 1);
    assert_eq!(info.copy(), Some("3.5"));
    assert_eq!(info.action(), Some(&Action::Filter("<= 3.5".into())));
    // l stops at the last value, and does not move the box to another column.
    type_keys(&mut app, "lll");
    let info = app.info.open.as_ref().unwrap();
    assert_eq!((info.name.as_str(), info.part), ("amount", 2));
    assert_eq!(info.action(), Some(&Action::Filter(">= 27.5".into())));
    type_keys(&mut app, "h");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.filter.filters, [("amount".into(), "<= 3.5".into())]);
    assert_eq!(app.view.height(), 3);
    // A line of one value: h and l move the box, as before.
    let mut app = app_of(df!("a" => [1i64, 2], "b" => [3i64, 4]).unwrap());
    type_keys(&mut app, "ej");
    assert_eq!(app.info.open.as_ref().unwrap().picks(), 0);
    type_keys(&mut app, "l");
    assert_eq!(app.info.open.as_ref().unwrap().name, "b");
}

#[test]
fn the_value_picked_is_marked_in_the_line_and_moving_away_forgets_it() {
    let mut app = app_of(thirty());
    type_keys(&mut app, "e");
    cursor_to(&mut app, "Median");
    type_keys(&mut app, "ll");
    let text = screen(&mut app, 100, 30);
    // The line reads the same whatever is picked: nothing moves.
    assert_eq!(
        words(&text, "Median"),
        ["Median", "15.5", "p10", "3.5", "·", "p90", "27.5"]
    );
    type_keys(&mut app, "jk");
    assert_eq!(app.info.open.as_ref().unwrap().part, 0);
}

#[test]
fn enter_on_the_largest_value_goes_to_its_row() {
    let mut app = app_of(orders());
    type_keys(&mut app, "e");
    // The values: 0 (2 rows), 10, 20, 30, 40, 500; 500 is on row 7.
    cursor_to(&mut app, "Values");
    type_keys(&mut app, "lllll");
    assert_eq!(app.info.open.as_ref().unwrap().copy(), Some("500"));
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
    cursor_to(&mut app, "Values");
    type_keys(&mut app, "lllll");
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
    assert!(
        lines.contains(&"| Values | 0 (2 rows) · 10 · 20 · 30 · 40 · 500 |"),
        "{md}"
    );
    assert!(lines.contains(&"| Median | 20 |"), "{md}");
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
    assert!(text.contains("Largest row holds"), "{text}");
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
    assert_eq!(
        kind::guess(&times, "created_at", crate::maps::Nested::Plain),
        Kind::Date
    );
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

#[test]
fn nan_and_infinities_are_counted_apart_and_left_out_as_the_chart_leaves_them() {
    // 1, 1.5, 2, 2.5, 3, 3.5, 4.5, 7, 8, 10, NaN and inf: ten numbers. The median is
    // the 5th (3), p10 the 1st (1), p90 the 9th (8); the mean 43 / 10 = 4.3.
    let s = Series::new(
        "amount".into(),
        [
            1.5,
            2.5,
            3.5,
            f64::NAN,
            4.5,
            10.0,
            f64::INFINITY,
            2.0,
            3.0,
            7.0,
            8.0,
            1.0,
        ],
    );
    let f = facts(&s, Kind::Measure);
    let odd = fact(&f, "NaN or infinite");
    assert_eq!(
        (odd.value.as_str(), odd.pct),
        ("2", Some(2.0 * 100.0 / 12.0))
    );
    assert_eq!(parts(fact(&f, "Median")), ["3", "p10 1", "p90 8"]);
    assert_eq!(value(&f, "Mean"), "4.3");
    assert_eq!(parts(fact(&f, "Largest")), ["10", "8", "7", "4.5", "3.5"]);
}

#[test]
fn a_value_is_written_as_the_chart_writes_it_and_the_mean_to_the_column() {
    // Whole amounts held as floats: 100.0 three times, 480.0 to 489.0, 41.5 once.
    let mut v: Vec<f64> = vec![100.0, 100.0, 100.0, 41.5];
    v.extend((480..490).map(f64::from));
    let f = facts(&Series::new("n".into(), v), Kind::Measure);
    // 14 values; sorted 41.5 100 100 100 480 … 489: the median the 7th (482).
    assert_eq!(parts(fact(&f, "Median")), ["482", "p10 100", "p90 488"]);
    assert_eq!(parts(fact(&f, "Most common"))[0], "100 21.4% of rows");
    assert_eq!(
        fact(&f, "Most common").action,
        Action::Filter("= 100.0".into())
    );
    // (300 + 41.5 + 4,845) / 14 = 370.46: one decimal, as the values have.
    assert_eq!(value(&f, "Mean"), "370.5");
}

#[test]
fn a_narrow_box_leaves_out_the_last_values_of_a_line_whole() {
    // Twenty values 123,456.11 to 123,458.20: the lines of the smallest and the
    // largest are 60 cells wide.
    let v: Vec<f64> = (0..20).map(|i| 123_456.11 + f64::from(i) * 0.11).collect();
    let mut app = app_of(df!("amount" => v).unwrap());
    type_keys(&mut app, "e");
    let text = screen(&mut app, 60, 30);
    assert!(!text.contains('…'), "{text}");
    let smallest = words(&text, "Smallest");
    // Each value whole: the line ends on a value, not on a cut one.
    assert_eq!(smallest[1], "123,456.11");
    let last = smallest.last().unwrap();
    assert!(
        last.starts_with("123,456.") && last.len() == 10,
        "{smallest:?}"
    );
    // l stops at the last value on screen: y copies it.
    cursor_to(&mut app, "Smallest");
    type_keys(&mut app, "lllll");
    type_keys(&mut app, "y");
    let copied = app.status.clone().unwrap_or_default();
    assert!(
        copied.contains(&format!("Copied {}", last.replace(',', ""))),
        "{copied} {smallest:?}"
    );
}

#[test]
fn a_narrow_comparison_puts_the_units_in_the_labels_and_keeps_the_numbers() {
    let mut app = app_of(orders());
    app.add_filter("status", "= closed").unwrap();
    type_keys(&mut app, "e");
    // Wide: the unit in a column of its own.
    let text = screen(&mut app, 100, 30);
    assert_eq!(
        words(&text, "Empty"),
        ["Empty", "0.0%", "12.5%", "of", "rows"]
    );
    // 50 cells: the unit in the label, no column for it; the numbers whole.
    let text = screen(&mut app, 50, 30);
    let line_of = |label: &str| -> Vec<String> {
        text.lines()
            .find(|l| l.trim_start_matches('│').trim_start().starts_with(label))
            .unwrap_or_else(|| panic!("{label}: {text}"))
            .split(|c: char| c == '│' || c.is_whitespace())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    assert_eq!(line_of("Empty"), ["Empty", "(of", "rows)", "0.0%", "12.5%"]);
    assert_eq!(line_of("Median"), ["Median", "10", "20"]);
}

#[test]
fn the_ends_of_all_rows_stay_beside_these_rows_without_them() {
    // 1 to 1,000: all rows have p1 (10) and p99 (990); the 500 kept do not.
    let mut app = app_of(df!("n" => (1..=1_000i64).collect::<Vec<_>>()).unwrap());
    app.info.chosen.insert("n".to_string(), Kind::Measure);
    app.add_filter("n", "<= 500").unwrap();
    type_keys(&mut app, "e");
    let info = app.info.open.as_ref().unwrap();
    let labels: Vec<&str> = info.lines.iter().map(|l| l.fact.label.as_str()).collect();
    let at = |label: &str| labels.iter().position(|l| *l == label).unwrap();
    assert_eq!(
        (at("Low end"), at("High end")),
        (at("Mean") + 1, at("Mean") + 2)
    );
    let low = line(&info.lines, "Low end");
    assert_eq!(
        (low.fact.compared(), low.all.as_deref()),
        ("—".to_string(), Some("10"))
    );
    let high = line(&info.lines, "High end");
    assert_eq!(high.all.as_deref(), Some("990"));
    assert_eq!(high.fact.action, Action::None);
}

/// The box of the map `details` of the shop of the map tests.
fn map_box(app: &mut App) -> &InfoBox {
    app.state.select_column(Some(1));
    press(app, KeyCode::Char('e'));
    app.info.open.as_ref().unwrap()
}

#[test]
fn a_maps_box_counts_its_keys_and_lists_them_with_type_and_share() {
    let mut app = crate::maps::fold::tests::shop();
    let info = map_box(&mut app);
    let lines = info.lines.clone();
    assert_eq!(info.kind, Kind::Map);
    // An empty map counts as empty: order 12 is `{}`.
    let empty = line(&lines, "Empty or {}");
    assert_eq!(empty.fact.value, "1");
    assert_eq!(
        empty.fact.action,
        Action::Filter(r#"in [null,"{}"]"#.into())
    );
    assert_eq!(line(&lines, "Keys").fact.value, "7");
    // Keys with a value per map: 0 ({}), 3, four maps of 4, six of 5.
    assert_eq!(line(&lines, "Keys per map").fact.value, "median 4 · most 5");
    let channel = &line(&lines, "channel").fact;
    assert_eq!(
        (channel.value.as_str(), channel.pct),
        ("text", Some(11.0 * 100.0 / 12.0))
    );
    assert_eq!(line(&lines, "shipping").fact.value, "map");
    assert_eq!(line(&lines, "total").fact.value, "number");
    // The most common first.
    let keys: Vec<&str> = lines
        .iter()
        .skip_while(|l| !l.fact.is_gap())
        .skip(1)
        .map(|l| l.fact.label.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "channel",
            "items",
            "total",
            "shipping",
            "gift wrap",
            "coupon",
            "gift_note"
        ]
    );
    let s = screen(&mut app, 120, 30);
    assert!(s.contains("details · map · 12 rows"), "{s}");
    let coupon = s.lines().find(|l| l.contains("│ coupon")).unwrap();
    assert!(coupon.contains("text") && coupon.contains("8.3%"), "{s}");
    // Enter on a key keeps the rows that have it, its column beside the map.
    let info = app.info.open.as_mut().unwrap();
    info.cursor = info
        .lines
        .iter()
        .position(|l| l.fact.label == "coupon")
        .unwrap();
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(
        app.filter.filters,
        [("details.coupon".to_string(), "!= (null)".to_string())]
    );
    assert_eq!(app.view.height(), 1);
}

#[test]
fn a_maps_box_lists_as_many_keys_as_fit_and_says_how_many_more() {
    let maps: Vec<String> = (0..20)
        .map(|i| {
            let keys: Vec<String> = (0..15)
                .filter(|k| k <= &(i % 15))
                .map(|k| format!(r#""field_{k:02}":{k}"#))
                .collect();
            format!("{{{}}}", keys.join(","))
        })
        .collect();
    let mut app = app_of(df! { "id" => (0..20i64).collect::<Vec<_>>(), "attrs" => maps }.unwrap());
    let lines = map_box(&mut app).lines.clone();
    assert_eq!(line(&lines, "Keys").fact.value, "15");
    let more = line(&lines, "4 more keys");
    assert_eq!(more.fact.note, "u lists them");
    assert_eq!(more.fact.action, Action::OpenValues);
    assert_eq!(
        lines.iter().filter(|l| l.fact.value == "number").count(),
        11
    );
    // field_00 is in every map, field_14 in one of twenty.
    assert_eq!(line(&lines, "field_00").fact.pct, Some(100.0));
}

#[test]
fn a_maps_box_beside_all_rows_while_a_filter_is_on_and_a_keys_box_is_its_kinds() {
    let mut app = crate::maps::fold::tests::shop();
    app.add_filter("customer", "^(ana|ben|cai|dov)$").unwrap();
    let lines = map_box(&mut app).lines.clone();
    assert_eq!(line(&lines, "Keys").fact.value, "6");
    assert_eq!(line(&lines, "Keys").all.as_deref(), Some("7"));
    // Gift wrap: 2 of these 4 rows, 4 of all 12.
    let gift = line(&lines, "gift wrap");
    assert_eq!(gift.fact.pct, Some(50.0));
    assert_eq!(gift.all.as_deref(), Some("33.3%"));
    press(&mut app, KeyCode::Esc);
    // A key's column has the box of its kind: total is a measure.
    let total = app.add_key_column(1, "total").unwrap();
    app.state.select_column(Some(total));
    press(&mut app, KeyCode::Char('e'));
    let info = app.info.open.as_ref().unwrap();
    assert_eq!(info.kind, Kind::Measure);
    assert!(info.lines.iter().any(|l| l.fact.label == "Median"));
}

#[test]
fn a_maps_box_beside_all_rows_says_different_values_once_and_keeps_the_key_types() {
    let mut app = crate::maps::fold::tests::shop();
    app.add_filter("customer", "^(ana|ben|lu)$").unwrap();
    let lines = map_box(&mut app).lines.clone();
    let different = lines
        .iter()
        .filter(|l| l.fact.label == "Different values")
        .count();
    assert_eq!(different, 1, "{lines:#?}");
    let s = screen(&mut app, 120, 30);
    let channel = s.lines().find(|l| l.contains("│ channel")).unwrap();
    assert!(channel.contains("text"), "{s}");
    assert!(
        channel.contains("66.7%") && channel.contains("91.7%"),
        "{s}"
    );
}

#[test]
fn enter_on_empty_or_empty_map_keeps_every_row_it_counts_however_spaced() {
    let df = df! {
        "id" => [1i64, 2, 3, 4, 5, 6],
        "m" => [Some(r#"{"a":1}"#), Some("{ }"), Some("{}"), Some(r#"{"a":2}"#), Some(" {}\n"), None],
    }
    .unwrap();
    let mut app = app_of(df);
    let lines = map_box(&mut app).lines.clone();
    let empty = line(&lines, "Empty or {}");
    assert_eq!(empty.fact.value, "4");
    let info = app.info.open.as_mut().unwrap();
    info.cursor = info
        .lines
        .iter()
        .position(|l| l.fact.label == "Empty or {}")
        .unwrap();
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.height(), 4);
    let ids: Vec<Option<i64>> = app
        .view
        .column("id")
        .unwrap()
        .i64()
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(ids, [Some(2), Some(3), Some(5), Some(6)]);
}
