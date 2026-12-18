//! What a column is: an id, a measure, a category, a flag, a date, a map, a list, or
//! other.
//!
//! The type of a column says little on its own: whole numbers can be ids, counts, years
//! or codes, and text can be ids, categories or free notes. [`guess`] looks at the
//! values of the rows in view and says which questions the column answers, so the info
//! box (`e`, [`crate::info`]) asks those and leaves out the rest. The guess can be
//! wrong; the box switches the kind with a key ([`allowed`] lists the kinds a column's
//! type can take), and the choice is kept for that column.
//!
//! The rule, in order:
//!
//! | Column | Kind |
//! |---|---|
//! | true/false; or only 0 and 1; or text `true`/`false` | flag |
//! | a date, or a date with a time, also written as text (`2026-03-02 21:15:00`) | date |
//! | text holding JSON objects | map |
//! | text holding lists in brackets (`[1, 2]`, `["a"]`, `[a, b]`; [`crate::maps::list`]) | list |
//! | no value filled in | other |
//! | fewer than [`FEW_ROWS`] filled rows | id when the name ends in `id`; else category for text, measure for numbers |
//! | numbers with decimals | measure |
//! | whole numbers, at least [`ID_SHARE`] of the filled rows with a value of their own, none below zero, and ids by shape (same count of digits, or a dense run, or the name ends in `id`) | id |
//! | whole numbers with more than [`LIST_LINES`] values and a name ending in `id` | id |
//! | whole numbers of one width of 3 digits or more: up to [`MANY_CODES`] values (years, codes) | category |
//! | the same with more values (customer numbers, zip codes) | id |
//! | other whole numbers | measure |
//! | text, at least [`ID_SHARE`] of rows with a value of their own, single words | id |
//! | text, at least [`ID_SHARE`] of rows with a value of their own, with spaces (notes) | other (id when the name ends in `id`) |
//! | text with more than [`LIST_LINES`] values and a name ending in `id` | id |
//! | other text | category |

use polars::prelude::*;
use std::collections::HashSet;

/// What a column is, for the questions the info box asks about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Id,
    Measure,
    Category,
    Flag,
    Date,
    Map,
    List,
    Other,
}

/// Every kind, in the order the box cycles through them.
const ORDER: [Kind; 8] = [
    Kind::Id,
    Kind::Measure,
    Kind::Category,
    Kind::Flag,
    Kind::Date,
    Kind::Map,
    Kind::List,
    Kind::Other,
];

impl Kind {
    /// The kind in a word, as the box's title says it.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Id => "id",
            Kind::Measure => "measure",
            Kind::Category => "category",
            Kind::Flag => "flag",
            Kind::Date => "date",
            Kind::Map => "map",
            Kind::List => "list",
            Kind::Other => "other",
        }
    }
}

/// Share of the filled rows that must hold a value of their own for an id.
pub const ID_SHARE: f64 = 0.9;
/// Below this many filled rows the values say too little, and the type decides.
pub const FEW_ROWS: usize = 5;
/// Values a category box lists before it says how many more there are.
pub const LIST_LINES: usize = 12;

/// Whole numbers of one width with more values than this are keys (an id that repeats),
/// not a list of codes to read.
pub const MANY_CODES: usize = 50;
/// Values looked at for the shape of text (spaces) and of numbers (digits).
const SAMPLE: usize = 2_000;

/// The type of a column, as far as kinds go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Type {
    Integer,
    Number,
    Text,
    Bool,
    Date,
    Other,
}

pub fn type_of(dtype: &DataType) -> Type {
    match dtype {
        d if d.is_integer() => Type::Integer,
        DataType::Decimal(_, Some(0)) => Type::Integer,
        d if d.is_primitive_numeric() || matches!(d, DataType::Decimal(_, _)) => Type::Number,
        DataType::String => Type::Text,
        d if d.is_categorical() || d.is_enum() => Type::Text,
        DataType::Boolean => Type::Bool,
        DataType::Date | DataType::Datetime(_, _) => Type::Date,
        _ => Type::Other,
    }
}

/// The name says id: `user_id`, `orderid`, `id`. It tips a case the values leave open.
pub fn named_id(name: &str) -> bool {
    name.to_lowercase().ends_with("id")
}

/// What the values of a text column look like, beyond their type.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shape {
    /// JSON objects: the app treats the column as a map.
    pub map: bool,
    /// At most two different values: it can be a flag.
    pub two: bool,
    /// Dates written as text (`2026-03-02 21:15:00`): it can be a date.
    pub dated: bool,
}

/// The kinds a column of this type can be switched to, in the order the box cycles them.
pub fn allowed(ty: Type, shape: Shape) -> Vec<Kind> {
    ORDER
        .into_iter()
        .filter(|kind| match (ty, kind) {
            (Type::Bool, k) => *k == Kind::Flag,
            (Type::Date, k) => *k == Kind::Date,
            (Type::Other, k) => *k == Kind::Other,
            (_, Kind::Flag) => shape.two,
            (Type::Integer | Type::Number, k) => {
                matches!(k, Kind::Id | Kind::Measure | Kind::Category)
            }
            (Type::Text, Kind::Map) => shape.map,
            // Any text but a map can be read as a list, split at a separator `t`
            // proposes: a map's commands follow its keys, never a list's elements.
            (Type::Text, Kind::List) => !shape.map,
            (Type::Text, Kind::Date) => shape.dated,
            (Type::Text, k) => matches!(k, Kind::Id | Kind::Category | Kind::Other),
        })
        .collect()
}

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A date written as text, `2026-03-02`, with an optional time after a space or a `T`
/// (`21:15`, `21:15:07`, `21:15:07.250`, a zone after it is ignored): the day as days
/// since 1970-01-01, and the second of that day when there is a time.
pub fn parse_stamp(text: &str) -> Option<(i64, Option<i64>)> {
    let t = text.trim();
    let b = t.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |s: &str| -> Option<u32> {
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())
            .flatten()
    };
    let (year, month, day) = (num(&t[..4])?, num(&t[5..7])?, num(&t[8..10])?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(i64::from(year), month, day);
    let rest = &t[10..];
    if rest.is_empty() {
        return Some((days, None));
    }
    let time = rest.strip_prefix([' ', 'T'])?;
    let tb = time.as_bytes();
    if tb.len() < 5 || tb[2] != b':' {
        return None;
    }
    let (hour, minute) = (num(&time[..2])?, num(&time[3..5])?);
    let second = match tb.get(5) {
        Some(b':') => num(time.get(6..8)?)?,
        _ => 0,
    };
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some((days, Some(i64::from(hour * 3600 + minute * 60 + second))))
}

/// Whether every filled value of a sample of the text is a date ([`parse_stamp`]).
pub fn text_dates(series: &Series) -> bool {
    let Ok(text) = series.str() else {
        return false;
    };
    let mut seen = 0;
    for value in text.into_iter().flatten().take(SAMPLE) {
        if parse_stamp(value).is_none() {
            return false;
        }
        seen += 1;
    }
    seen > 0
}

/// The kind after `kind` among `allowed`, wrapping round; `kind` when it is the only one.
pub fn next(kind: Kind, allowed: &[Kind]) -> Kind {
    match allowed.iter().position(|k| *k == kind) {
        Some(at) => allowed[(at + 1) % allowed.len()],
        None => allowed.first().copied().unwrap_or(kind),
    }
}

/// What the values of `series` say the column is. `nested` is whether the app treats
/// it as a map or a list column, decided over the loaded table
/// ([`crate::app::App::nested`]), so it holds on any rows of the view, none included.
pub fn guess(series: &Series, name: &str, nested: crate::maps::Nested) -> Kind {
    let ty = type_of(series.dtype());
    match ty {
        Type::Bool => return Kind::Flag,
        Type::Date => return Kind::Date,
        Type::Other => return Kind::Other,
        _ => {}
    }
    match (ty, nested) {
        (Type::Text, crate::maps::Nested::Map) => return Kind::Map,
        (Type::Text, crate::maps::Nested::List) => return Kind::List,
        _ => {}
    }
    let filled = series.len() - series.null_count();
    if filled == 0 {
        return Kind::Other;
    }
    let hint = named_id(name);
    let distinct = series.n_unique().unwrap_or(0) - usize::from(series.null_count() > 0);
    let own = distinct as f64 / filled as f64;
    match ty {
        Type::Text => guess_text(series, filled, distinct, own, hint),
        _ => guess_number(series, filled, distinct, own, hint),
    }
}

fn guess_number(series: &Series, filled: usize, distinct: usize, own: f64, hint: bool) -> Kind {
    let Ok(cast) = series.cast(&DataType::Float64) else {
        return Kind::Measure;
    };
    let Ok(values) = cast.f64() else {
        return Kind::Measure;
    };
    let values: Vec<f64> = values
        .into_iter()
        .flatten()
        .filter(|v| v.is_finite())
        .collect();
    if !values.is_empty() && values.iter().all(|v| *v == 0.0 || *v == 1.0) {
        return Kind::Flag;
    }
    if filled < FEW_ROWS {
        return if hint { Kind::Id } else { Kind::Measure };
    }
    if values.iter().any(|v| v.fract() != 0.0) {
        return Kind::Measure;
    }
    let (min, max) = values
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let width = one_width(&values);
    if own >= ID_SHARE && min >= 0.0 {
        // A run with few holes (row numbers, ids given in order) is an id, and so are
        // numbers that all have as many digits; counts and amounts spread over widths.
        let dense = max - min + 1.0 <= 3.0 * distinct as f64;
        if hint || dense || width.is_some() {
            return Kind::Id;
        }
    }
    if hint && distinct > LIST_LINES {
        return Kind::Id;
    }
    if width.is_some_and(|digits| digits >= 3) && min >= 100.0 {
        // Numbers that name things: a few of them are a list to read (years, codes),
        // many of them are keys that repeat (customers, zip codes).
        return if distinct > MANY_CODES {
            Kind::Id
        } else {
            Kind::Category
        };
    }
    Kind::Measure
}

/// The count of digits nine values in ten share, when there is one.
fn one_width(values: &[f64]) -> Option<usize> {
    let mut widths = std::collections::HashMap::new();
    let sample = &values[..values.len().min(SAMPLE)];
    for v in sample {
        *widths
            .entry(format!("{}", v.abs() as u64).len())
            .or_insert(0usize) += 1;
    }
    let (&width, &count) = widths.iter().max_by_key(|(w, c)| (**c, **w))?;
    (count * 10 >= sample.len() * 9).then_some(width)
}

fn guess_text(series: &Series, filled: usize, distinct: usize, own: f64, hint: bool) -> Kind {
    let Ok(cast) = series.cast(&DataType::String) else {
        return Kind::Other;
    };
    let Ok(text) = cast.str() else {
        return Kind::Other;
    };
    if distinct <= 2 {
        let words: HashSet<String> = text.into_iter().flatten().map(str::to_lowercase).collect();
        if words.iter().all(|w| w == "true" || w == "false") {
            return Kind::Flag;
        }
    }
    if text_dates(series) {
        return Kind::Date;
    }
    if filled < FEW_ROWS {
        return if hint { Kind::Id } else { Kind::Category };
    }
    if own >= ID_SHARE {
        // An id is one word; free notes have spaces.
        let sample: Vec<&str> = text.into_iter().flatten().take(SAMPLE).collect();
        let spaced = sample
            .iter()
            .filter(|t| t.trim().contains(char::is_whitespace))
            .count();
        return if spaced * 10 <= sample.len() || hint {
            Kind::Id
        } else {
            Kind::Other
        };
    }
    if hint && distinct > LIST_LINES {
        return Kind::Id;
    }
    Kind::Category
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::Nested;

    fn ints(name: &str, values: &[Option<i64>]) -> Series {
        Series::new(name.into(), values)
    }

    fn all_ints(name: &str, values: impl IntoIterator<Item = i64>) -> Series {
        let v: Vec<i64> = values.into_iter().collect();
        Series::new(name.into(), v)
    }

    fn texts(name: &str, values: Vec<String>) -> Series {
        Series::new(name.into(), values)
    }

    fn kind(series: &Series) -> Kind {
        let nested = crate::maps::nested_of(&series.clone().into());
        guess(series, series.name(), nested)
    }

    #[test]
    fn ids_with_a_few_repeats_are_ids() {
        // 400 rows, 380 different 8-digit numbers: 95% have a value of their own.
        let s = all_ints(
            "customer",
            (0..400).map(|i| 18_830_000 + if i < 40 { i / 2 } else { i * 37 }),
        );
        assert_eq!(kind(&s), Kind::Id);
        // The same as text.
        let s = texts(
            "ref",
            (0..400)
                .map(|i| format!("C{:05}", if i < 40 { i / 2 } else { i }))
                .collect(),
        );
        assert_eq!(kind(&s), Kind::Id);
    }

    #[test]
    fn row_numbers_are_ids_but_amounts_spread_over_widths_are_not() {
        assert_eq!(kind(&all_ints("n", 1..=300)), Kind::Id);
        // Every value different, but from 3 to 90,000: a long-tailed amount.
        let amounts = all_ints("amount", (1..=300).map(|i| 3 + i * i));
        assert_eq!(kind(&amounts), Kind::Measure);
    }

    #[test]
    fn a_year_and_a_few_codes_are_categories_and_many_codes_are_ids() {
        let years = all_ints("year", (0..200).map(|i| 2019 + i % 7));
        assert_eq!(kind(&years), Kind::Category);
        let codes = all_ints("zip", (0..1000).map(|i| 10_001 + (i * 7919) % 40));
        assert_eq!(kind(&codes), Kind::Category);
        // 300 zip codes, or 300 customer numbers that repeat: keys, not a list to read.
        let zips = all_ints("zip", (0..1000).map(|i| 10_001 + (i * 7919) % 300));
        assert_eq!(kind(&zips), Kind::Id);
        let customers = all_ints("customer", (0..1000).map(|i| 5_000 + (i * 7919) % 400));
        assert_eq!(kind(&customers), Kind::Id);
    }

    #[test]
    fn a_count_mostly_zero_and_one_is_a_measure() {
        let counts = all_ints(
            "orders",
            (0..100).map(|i| [0, 1, 0, 0, 1][i % 5]).chain([7]),
        );
        assert_eq!(kind(&counts), Kind::Measure);
        // Only 0 and 1: a flag.
        let flags = all_ints("paid", (0..100).map(|i| i % 2));
        assert_eq!(kind(&flags), Kind::Flag);
    }

    #[test]
    fn a_status_is_a_category_and_true_false_a_flag() {
        let status = texts(
            "status",
            (0..300)
                .map(|i| ["closed", "active", "paused", "closed"][i % 4].to_string())
                .collect(),
        );
        assert_eq!(kind(&status), Kind::Category);
        let flag = texts(
            "gift",
            (0..30)
                .map(|i| if i % 3 == 0 { "True" } else { "false" }.to_string())
                .collect(),
        );
        assert_eq!(kind(&flag), Kind::Flag);
        let bools = Series::new("b".into(), [true, false, true]);
        assert_eq!(kind(&bools), Kind::Flag);
    }

    #[test]
    fn a_price_with_decimals_is_a_measure() {
        let prices = Series::new(
            "price".into(),
            (0..200).map(|i| 9.99 + i as f64 * 0.5).collect::<Vec<_>>(),
        );
        assert_eq!(kind(&prices), Kind::Measure);
        // Whole numbers stored with decimals follow the rules of whole numbers.
        let whole = Series::new("n".into(), (1..=50).map(f64::from).collect::<Vec<_>>());
        assert_eq!(kind(&whole), Kind::Id);
    }

    #[test]
    fn free_notes_are_other_and_names_with_repeats_a_category() {
        let notes = texts(
            "note",
            (0..100)
                .map(|i| format!("called back on day {i}, left a message"))
                .collect(),
        );
        assert_eq!(kind(&notes), Kind::Other);
        // Hundreds of names that repeat: a category with a long list.
        let names = texts(
            "customer_name",
            (0..1000).map(|i| format!("Name {}", i % 400)).collect(),
        );
        assert_eq!(kind(&names), Kind::Category);
    }

    #[test]
    fn an_empty_column_is_other_and_one_row_goes_by_its_type() {
        assert_eq!(kind(&ints("x", &[None, None, None])), Kind::Other);
        assert_eq!(kind(&ints("qty", &[Some(7)])), Kind::Measure);
        assert_eq!(
            kind(&texts("city", vec!["Lyon".to_string()])),
            Kind::Category
        );
        assert_eq!(kind(&ints("order_id", &[Some(7)])), Kind::Id);
        let dates = Series::new("d".into(), [Some(19_000i32), None])
            .cast(&DataType::Date)
            .unwrap();
        assert_eq!(kind(&dates), Kind::Date);
    }

    #[test]
    fn the_name_tips_only_what_the_values_leave_open() {
        // 100 orders by 40 customers: values repeat, and the name says id.
        let customer = texts(
            "customer_id",
            (0..100).map(|i| format!("C{:03}", i % 40)).collect(),
        );
        assert_eq!(kind(&customer), Kind::Id);
        let same = texts(
            "customer",
            (0..100).map(|i| format!("C{:03}", i % 40)).collect(),
        );
        assert_eq!(kind(&same), Kind::Category);
        // A few values: a category whatever the name says.
        let region = all_ints("region_id", (0..100).map(|i| 1 + i % 5));
        assert_eq!(kind(&region), Kind::Measure);
        let region = texts(
            "region_id",
            (0..100).map(|i| format!("R{}", i % 5)).collect(),
        );
        assert_eq!(kind(&region), Kind::Category);
        // Notes that are all different, named as an id, are ids.
        let notes = texts("note_id", (0..50).map(|i| format!("a b {i}")).collect());
        assert_eq!(kind(&notes), Kind::Id);
    }

    #[test]
    fn a_small_whole_number_with_few_values_is_a_measure() {
        // Quantities 1 to 5, ratings and months: counted, not listed. `t` switches.
        let qty = all_ints("quantity", (0..100).map(|i| 1 + i % 5));
        assert_eq!(kind(&qty), Kind::Measure);
        // Negative whole numbers are never ids.
        let delta = all_ints("delta", (0..100).map(|i| i - 50));
        assert_eq!(kind(&delta), Kind::Measure);
    }

    #[test]
    fn a_map_column_is_a_map() {
        let maps = texts("attrs", vec![r#"{"a":1}"#.to_string(); 10]);
        assert_eq!(guess(&maps, "attrs", Nested::Map), Kind::Map);
    }

    #[test]
    fn a_column_of_lists_is_a_list_and_labels_with_bars_are_not() {
        let json = texts("tags", vec![r#"["gift","rush"]"#.to_string(); 10]);
        assert_eq!(kind(&json), Kind::List);
        let bracketed = texts("tags", (0..10).map(|i| format!("[a{i}, b]")).collect());
        assert_eq!(kind(&bracketed), Kind::List);
        let labels = texts(
            "segment",
            (0..30)
                .map(|i| ["north|retail", "south|web"][i % 2].to_string())
                .collect(),
        );
        assert_eq!(kind(&labels), Kind::Category);
    }

    #[test]
    fn the_kinds_a_type_allows_cycle_in_order() {
        let numbers = allowed(Type::Integer, Shape::default());
        assert_eq!(numbers, [Kind::Id, Kind::Measure, Kind::Category]);
        assert_eq!(next(Kind::Measure, &numbers), Kind::Category);
        assert_eq!(next(Kind::Category, &numbers), Kind::Id);
        let shape = Shape {
            map: true,
            two: true,
            dated: false,
        };
        let text = allowed(Type::Text, shape);
        assert_eq!(
            text,
            [Kind::Id, Kind::Category, Kind::Flag, Kind::Map, Kind::Other],
            "a map is never offered as a list: its commands follow its keys"
        );
        let dated = Shape {
            dated: true,
            ..Shape::default()
        };
        assert_eq!(
            allowed(Type::Text, dated),
            [
                Kind::Id,
                Kind::Category,
                Kind::Date,
                Kind::List,
                Kind::Other
            ]
        );
        assert_eq!(allowed(Type::Date, Shape::default()), [Kind::Date]);
        assert_eq!(next(Kind::Date, &[Kind::Date]), Kind::Date);
        assert_eq!(allowed(Type::Bool, shape), [Kind::Flag]);
    }

    #[test]
    fn dates_written_as_text_are_dates() {
        assert_eq!(parse_stamp("2026-01-02"), Some((20_455, None)));
        assert_eq!(
            parse_stamp("2026-01-02 21:15:07.250"),
            Some((20_455, Some(21 * 3600 + 15 * 60 + 7)))
        );
        assert_eq!(
            parse_stamp("2026-01-02T08:30Z"),
            Some((20_455, Some(8 * 3600 + 30 * 60)))
        );
        assert_eq!(parse_stamp("2026-13-02"), None);
        assert_eq!(parse_stamp("2026-01-02x"), None);
        assert_eq!(parse_stamp("C-0001-0002"), None);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2024, 2, 29), 19_782);
        let stamps = texts(
            "created_at",
            (0..50)
                .map(|i| format!("2026-03-{:02} 21:{:02}:00", 1 + i % 28, i))
                .collect(),
        );
        assert_eq!(kind(&stamps), Kind::Date);
        // One value that is not a date: text.
        let mixed = texts(
            "when",
            [
                "2026-03-01",
                "soon",
                "2026-03-02",
                "2026-03-03",
                "2026-03-04",
                "soon",
            ]
            .map(String::from)
            .to_vec(),
        );
        assert_eq!(kind(&mixed), Kind::Category);
    }
}
