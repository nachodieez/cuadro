//! The numbers a chart is drawn from, taken out of the table's `view` once.

use polars::prelude::*;

/// What a column holds, as far as charts are concerned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Number { integer: bool },
    Date,
    Datetime,
    Text,
    Bool,
    Other,
}

pub fn kind_of(dtype: &DataType) -> Kind {
    match dtype {
        d if d.is_integer() => Kind::Number { integer: true },
        DataType::Decimal(_, Some(0)) => Kind::Number { integer: true },
        d if d.is_primitive_numeric() || matches!(d, DataType::Decimal(_, _)) => {
            Kind::Number { integer: false }
        }
        DataType::Date => Kind::Date,
        DataType::Datetime(_, _) => Kind::Datetime,
        DataType::String => Kind::Text,
        d if d.is_categorical() || d.is_enum() => Kind::Text,
        DataType::Boolean => Kind::Bool,
        _ => Kind::Other,
    }
}

/// The kind of the column `name` of `view`.
pub fn column_kind(view: &DataFrame, name: &str) -> Kind {
    view.column(name)
        .map_or(Kind::Other, |c| kind_of(c.dtype()))
}

/// Why `p` draws nothing for this column, said plainly, with what does work instead.
/// `None` when a histogram can be drawn.
pub fn refusal(view: &DataFrame, name: &str) -> Option<String> {
    let because = match column_kind(view, name) {
        Kind::Number { .. } => {
            return match values(view, name) {
                Some(v) if v.iter().any(Option::is_some) => None,
                _ => Some(format!("{name} has no numbers in these rows to chart")),
            };
        }
        Kind::Text => "holds text",
        Kind::Bool => "holds true and false",
        Kind::Date | Kind::Datetime => "holds dates",
        Kind::Other => "holds lists or other values",
    };
    Some(format!(
        "{name} {because}: a chart needs numbers · u counts each value"
    ))
}

/// The values of a number column as `f64`, in row order. An empty cell, and a value
/// that is not a finite number, is `None`.
pub fn values(view: &DataFrame, name: &str) -> Option<Vec<Option<f64>>> {
    let column = view.column(name).ok()?;
    if !matches!(kind_of(column.dtype()), Kind::Number { .. }) {
        return None;
    }
    let cast = column
        .as_materialized_series()
        .cast(&DataType::Float64)
        .ok()?;
    let ca = cast.f64().ok()?;
    Some(
        ca.into_iter()
            .map(|v| v.filter(|v| v.is_finite()))
            .collect(),
    )
}

/// One column's numbers, sorted, for a histogram.
#[derive(Debug, Clone)]
pub struct Sample {
    pub sorted: Vec<f64>,
    /// Rows in the view.
    pub rows: usize,
    /// Rows without a number.
    pub empty: usize,
    pub zeros: usize,
    pub integer: bool,
}

pub fn sample(view: &DataFrame, name: &str) -> Result<Sample, String> {
    if let Some(why) = refusal(view, name) {
        return Err(why);
    }
    let values = values(view, name).unwrap_or_default();
    let rows = values.len();
    let mut sorted: Vec<f64> = values.into_iter().flatten().collect();
    sorted.sort_by(f64::total_cmp);
    Ok(Sample {
        empty: rows - sorted.len(),
        zeros: sorted.iter().filter(|v| **v == 0.0).count(),
        rows,
        sorted,
        integer: matches!(column_kind(view, name), Kind::Number { integer: true }),
    })
}

/// Pairs of numbers from two columns of the same rows, for a scatter.
#[derive(Debug, Clone, Default)]
pub struct Points {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// The row of the view each point comes from.
    pub row: Vec<usize>,
    /// Rows where either value is missing.
    pub empty: usize,
    pub x_integer: bool,
    pub y_integer: bool,
}

pub fn points(view: &DataFrame, x: &str, y: &str) -> Result<Points, String> {
    for name in [x, y] {
        if !matches!(column_kind(view, name), Kind::Number { .. }) {
            return Err(refusal(view, name).unwrap_or_default());
        }
    }
    let (Some(xs), Some(ys)) = (values(view, x), values(view, y)) else {
        return Err(format!("{x} and {y} cannot be read as numbers"));
    };
    let mut out = Points {
        x_integer: matches!(column_kind(view, x), Kind::Number { integer: true }),
        y_integer: matches!(column_kind(view, y), Kind::Number { integer: true }),
        ..Points::default()
    };
    for (i, (a, b)) in xs.into_iter().zip(ys).enumerate() {
        match (a, b) {
            (Some(a), Some(b)) => {
                out.x.push(a);
                out.y.push(b);
                out.row.push(i);
            }
            _ => out.empty += 1,
        }
    }
    if out.x.is_empty() {
        return Err(format!("No row has both {x} and {y}"));
    }
    Ok(out)
}

/// A date or a date and time column as seconds since 1970-01-01, in row order. Any
/// time zone is ignored: the times read as they are stored.
pub fn times(view: &DataFrame, name: &str) -> Option<Vec<Option<i64>>> {
    let column = view.column(name).ok()?;
    let (div, mul) = match column.dtype() {
        DataType::Date => (1, 86_400),
        DataType::Datetime(unit, _) => (
            match unit {
                TimeUnit::Nanoseconds => 1_000_000_000,
                TimeUnit::Microseconds => 1_000_000,
                TimeUnit::Milliseconds => 1_000,
            },
            1,
        ),
        _ => return None,
    };
    let physical = column
        .as_materialized_series()
        .to_physical_repr()
        .cast(&DataType::Int64)
        .ok()?;
    let ca = physical.i64().ok()?;
    Some(
        ca.into_iter()
            .map(|v| v.map(|v| v.div_euclid(div) * mul))
            .collect(),
    )
}

/// Lines a category can be split into: one colour each.
pub const MAX_LINES: usize = 6;

/// Rows over time, for a time series: in time order, each with its value (1 when the
/// rows are counted) and the line it belongs to.
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    /// Seconds since 1970, ascending.
    pub t: Vec<i64>,
    pub v: Vec<f64>,
    /// The row of the view each point comes from.
    pub row: Vec<usize>,
    /// Index into `names`.
    pub group: Vec<usize>,
    /// The lines: the values of the category column, or one empty name.
    pub names: Vec<String>,
    pub rows: usize,
    /// Rows without a time (or, for a value, without the value).
    pub empty: usize,
    /// The time column holds dates without a time of day.
    pub date_only: bool,
    /// Rows are counted: there is no value column.
    pub counts: bool,
}

pub fn timeline(
    view: &DataFrame,
    time: &str,
    value: Option<&str>,
    by: Option<&str>,
) -> Result<Timeline, String> {
    let Some(times) = times(view, time) else {
        return Err(format!("{time} holds no dates"));
    };
    let values = match value {
        Some(name) => match values(view, name) {
            Some(v) => Some(v),
            None => return Err(refusal(view, name).unwrap_or_default()),
        },
        None => None,
    };
    let labels: Option<Vec<String>> = match by {
        Some(name) => {
            let column = view.column(name).map_err(|e| e.to_string())?;
            let text = column
                .as_materialized_series()
                .cast(&DataType::String)
                .map_err(|e| e.to_string())?;
            let ca = text.str().map_err(|e| e.to_string())?;
            Some(
                ca.into_iter()
                    .map(|v| v.unwrap_or("(empty)").to_string())
                    .collect(),
            )
        }
        None => None,
    };
    let mut names: Vec<String> = match &labels {
        Some(labels) => {
            let mut seen: Vec<String> = labels.clone();
            seen.sort();
            seen.dedup();
            seen
        }
        None => vec![String::new()],
    };
    if names.len() > MAX_LINES {
        return Err(format!(
            "{} has {} values: a line each takes {} or fewer · filter some out first",
            by.unwrap_or_default(),
            super::scale::count(names.len()),
            MAX_LINES
        ));
    }
    let mut points: Vec<(i64, usize, f64, usize)> = Vec::new();
    let mut empty = 0;
    for (i, t) in times.iter().enumerate() {
        let v = match &values {
            Some(values) => values[i],
            None => Some(1.0),
        };
        match (t, v) {
            (Some(t), Some(v)) => {
                let group = match &labels {
                    Some(labels) => names.binary_search(&labels[i]).unwrap_or(0),
                    None => 0,
                };
                points.push((*t, i, v, group));
            }
            _ => empty += 1,
        }
    }
    if points.is_empty() {
        return Err(format!("No row has a time in {time} to draw"));
    }
    points.sort_by_key(|p| (p.0, p.1));
    // A category value whose rows all lack a time draws no line.
    let used: Vec<bool> = (0..names.len())
        .map(|g| points.iter().any(|p| p.3 == g))
        .collect();
    if used.iter().any(|u| !u) {
        let keep: Vec<usize> = (0..names.len()).filter(|g| used[*g]).collect();
        for p in points.iter_mut() {
            p.3 = keep.iter().position(|g| *g == p.3).unwrap_or(0);
        }
        names = keep.iter().map(|g| names[*g].clone()).collect();
    }
    Ok(Timeline {
        t: points.iter().map(|p| p.0).collect(),
        row: points.iter().map(|p| p.1).collect(),
        v: points.iter().map(|p| p.2).collect(),
        group: points.iter().map(|p| p.3).collect(),
        names,
        rows: times.len(),
        empty,
        date_only: matches!(column_kind(view, time), Kind::Date),
        counts: value.is_none(),
    })
}

/// The number columns of the view, by name, in the order of the table.
pub fn number_columns(view: &DataFrame) -> Vec<String> {
    view.get_columns()
        .iter()
        .filter(|c| matches!(kind_of(c.dtype()), Kind::Number { .. }))
        .map(|c| c.name().to_string())
        .collect()
}

/// The word a list of columns marks a column's kind with.
pub fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Number { .. } => "number",
        Kind::Date | Kind::Datetime => "date",
        Kind::Text => "text",
        Kind::Bool => "true/false",
        Kind::Other => "other",
    }
}

/// A name that reads as an id: `id`, `order_id`, `order id`. Nobody draws against an
/// id, so lists of columns put these last.
pub fn is_id(name: &str) -> bool {
    let n = name.to_lowercase();
    n == "id" || n.ends_with("_id") || n.ends_with(" id")
}

/// `names` with the id-like ones moved to the end, each part in its own order.
pub fn ids_last(names: Vec<String>) -> Vec<String> {
    let (ids, mut rest): (Vec<String>, Vec<String>) = names.into_iter().partition(|n| is_id(n));
    rest.extend(ids);
    rest
}

/// How an empty cell is keyed in the value list's counts (and so in the bars).
pub const EMPTY_KEY: &str = "(null)";

/// A value's key as the chart writes it: an empty cell is `(empty)`.
pub fn shown(key: &str) -> &str {
    if key == EMPTY_KEY {
        "(empty)"
    } else {
        key
    }
}

/// The values of a text (or true/false) column with their rows, for bars.
#[derive(Debug, Clone)]
pub struct Bars {
    /// Every value and its rows, the most rows first (the value list's count). An empty
    /// cell is [`EMPTY_KEY`].
    pub counts: Vec<(String, usize)>,
    /// Rows in the view.
    pub rows: usize,
}

pub fn bars(view: &DataFrame, name: &str) -> Result<Bars, String> {
    if view.column(name).is_err() {
        return Err(format!("{name} is not in these rows"));
    }
    if matches!(column_kind(view, name), Kind::Other) {
        return Err(format!("{name} holds lists or other values: no chart"));
    }
    Ok(Bars {
        counts: crate::app::every_value_count(view, name),
        rows: view.height(),
    })
}

/// One key of a closed map over the rows of the view: a bar of `p` on the map.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyBar {
    pub key: String,
    pub kind: crate::maps::KeyType,
    /// Rows of the view whose map has the key, with a value.
    pub rows: usize,
    /// The sum of its values, for a key that holds numbers.
    pub sum: Option<f64>,
    /// The same sum exactly, for a key of whole numbers (added as `i128`).
    pub exact: Option<i128>,
    /// The kind guess (or `t` on its column) calls the key an id: never summed.
    pub id: bool,
    /// The first row of the view that has it.
    pub first: Option<usize>,
    /// A key that is a number, as one: the keys of a map keyed by data go in key order
    /// when they all are.
    pub at: Option<f64>,
    /// The rows of the view that have it, for a map keyed by data whose keys are
    /// numbers: a range of keys counts each row once.
    pub rows_of: Vec<u32>,
    /// A line that stands for a range of keys: its ends, and whether the end is in it.
    pub span: Option<(f64, f64, bool)>,
    /// How many keys the line stands for: one, or the keys of a range.
    pub keys: usize,
    /// A range's first and last key as written, so the filter it makes holds exactly
    /// its keys, never an edge read through a decimal.
    pub ends: Option<(String, String)>,
}

/// What the bars of the keys chart are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeysOf {
    /// The keys of a closed map.
    #[default]
    Map,
    /// The keys of a map keyed by data: `numbers` when every key is a number (they go in
    /// key order, in ranges when they do not fit), `sums` when its values are numbers
    /// (the bars are their sum per key).
    Data { numbers: bool, sums: bool },
    /// The elements of a list column, by the rows that hold them.
    List,
}

/// The keys of a closed map over the rows of the view, the most rows first. Made by
/// the app from what the map's reader keeps (`App::key_bars`), not from the view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyBars {
    pub map: String,
    /// Rows in the view.
    pub rows: usize,
    pub keys: Vec<KeyBar>,
    pub of: KeysOf,
}

/// The first row of the view whose `name` holds one of `keys` (keyed as the value list
/// keys them), or with `negate`, none of them.
pub fn first_row_of(view: &DataFrame, name: &str, keys: &[String], negate: bool) -> Option<usize> {
    let text = view
        .column(name)
        .ok()?
        .as_materialized_series()
        .cast(&DataType::String)
        .ok()?;
    let ca = text.str().ok()?;
    let row = ca
        .into_iter()
        .position(|v| keys.iter().any(|k| k == v.unwrap_or(EMPTY_KEY)) != negate);
    row
}

/// The numbers of `value` for the rows of each value of `by`, sorted, keyed as the value
/// list keys them (an empty cell is [`EMPTY_KEY`]), with the first row of each.
/// Rows without a number are left out.
pub fn groups(
    view: &DataFrame,
    by: &str,
    value: &str,
) -> Option<std::collections::HashMap<String, (Vec<f64>, usize)>> {
    let numbers = values(view, value)?;
    let keys = view
        .column(by)
        .ok()?
        .as_materialized_series()
        .cast(&DataType::String)
        .ok()?;
    let keys = keys.str().ok()?;
    let mut out: std::collections::HashMap<String, (Vec<f64>, usize)> = Default::default();
    for (row, (key, v)) in keys.into_iter().zip(numbers).enumerate() {
        let Some(v) = v else { continue };
        out.entry(key.unwrap_or(EMPTY_KEY).to_string())
            .or_insert_with(|| (Vec::new(), row))
            .0
            .push(v);
    }
    for (numbers, _) in out.values_mut() {
        numbers.sort_by(f64::total_cmp);
    }
    Some(out)
}

/// The most values a box chart draws: a box each.
pub const MAX_BOXES: usize = 20;

/// One value of the text column, with its numbers.
#[derive(Debug, Clone)]
pub struct Group {
    /// The key, as the value list keys it.
    pub key: String,
    pub sorted: Vec<f64>,
    /// The first row of the view with this value and a number.
    pub first_row: usize,
}

/// A number split by the values of a text column, for a box per value.
#[derive(Debug, Clone)]
pub struct Boxes {
    /// The values with the most numbers first, at most [`MAX_BOXES`].
    pub groups: Vec<Group>,
    /// Different values that have a number, drawn or not.
    pub values: usize,
    pub rows: usize,
    /// Rows without a number.
    pub empty: usize,
    pub integer: bool,
}

pub fn boxes(view: &DataFrame, value: &str, by: &str) -> Result<Boxes, String> {
    if let Some(why) = refusal(view, value) {
        return Err(why);
    }
    let Some(found) = groups(view, by, value) else {
        return Err(format!("{by} cannot be read"));
    };
    let mut groups: Vec<Group> = found
        .into_iter()
        .map(|(key, (sorted, first_row))| Group {
            key,
            sorted,
            first_row,
        })
        .collect();
    groups.sort_by(|a, b| b.sorted.len().cmp(&a.sorted.len()).then(a.key.cmp(&b.key)));
    let counted: usize = groups.iter().map(|g| g.sorted.len()).sum();
    let values = groups.len();
    groups.truncate(MAX_BOXES);
    Ok(Boxes {
        groups,
        values,
        rows: view.height(),
        empty: view.height() - counted,
        integer: matches!(column_kind(view, value), Kind::Number { integer: true }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_counts_empty_cells_and_zeros() {
        let df = df! {
            "n" => [Some(3i64), None, Some(0), Some(1), None, Some(0)],
            "f" => [Some(1.5f64), Some(f64::NAN), Some(2.0), None, Some(f64::INFINITY), Some(0.5)],
        }
        .unwrap();
        let s = sample(&df, "n").unwrap();
        assert_eq!(s.sorted, vec![0.0, 0.0, 1.0, 3.0]);
        assert_eq!((s.rows, s.empty, s.zeros), (6, 2, 2));
        assert!(s.integer);
        let f = sample(&df, "f").unwrap();
        assert_eq!(
            f.sorted,
            vec![0.5, 1.5, 2.0],
            "NaN and infinity are not drawn"
        );
        assert_eq!(f.empty, 3);
        assert!(!f.integer);
    }

    #[test]
    fn text_dates_and_empty_columns_are_refused_with_a_reason() {
        let df = df! {
            "region" => ["North", "South"],
            "none" => [None::<f64>, None],
        }
        .unwrap();
        let why = refusal(&df, "region").unwrap();
        assert!(why.contains("text") && why.contains("u counts"), "{why}");
        assert!(refusal(&df, "none").unwrap().contains("no numbers"));
        assert!(sample(&df, "region").is_err());
    }

    #[test]
    fn times_are_seconds_and_a_timeline_is_in_time_order() {
        let df = df! {
            "day" => ["2025-01-03", "2025-01-01", "2025-01-02", "2025-01-01"],
            "sales" => [Some(3.0f64), Some(1.0), None, Some(4.0)],
            "shop" => ["B", "A", "A", "B"],
        }
        .unwrap();
        let df = df
            .lazy()
            .with_column(col("day").cast(DataType::Date))
            .collect()
            .unwrap();
        let t = times(&df, "day").unwrap();
        assert_eq!(t[1], Some(20089 * 86_400), "2025-01-01");
        let tl = timeline(&df, "day", Some("sales"), Some("shop")).unwrap();
        assert_eq!(
            tl.v,
            vec![1.0, 4.0, 3.0],
            "in time order, the empty value left out"
        );
        assert_eq!(tl.row, vec![1, 3, 0]);
        assert_eq!(tl.names, vec!["A", "B"]);
        assert_eq!(tl.group, vec![0, 1, 1]);
        assert_eq!((tl.empty, tl.date_only, tl.counts), (1, true, false));
        let counts = timeline(&df, "day", None, None).unwrap();
        assert_eq!(counts.v, vec![1.0; 4]);
        assert!(counts.counts);
        assert!(timeline(&df, "shop", None, None).is_err());
    }

    #[test]
    fn a_category_with_too_many_values_is_refused() {
        let df = df! {
            "at" => (0..8).map(|i| i as i64 * 1_000).collect::<Vec<_>>(),
            "k" => (0..8).map(|i| format!("v{i}")).collect::<Vec<_>>(),
        }
        .unwrap();
        let df = df
            .lazy()
            .with_column(col("at").cast(DataType::Datetime(TimeUnit::Milliseconds, None)))
            .collect()
            .unwrap();
        assert_eq!(times(&df, "at").unwrap()[3], Some(3));
        let why = timeline(&df, "at", None, Some("k")).unwrap_err();
        assert!(why.contains("k has 8 values"), "{why}");
    }

    #[test]
    fn points_keep_their_rows_and_skip_half_empty_ones() {
        let df = df! {
            "a" => [Some(1i64), None, Some(3), Some(4)],
            "b" => [Some(10.0f64), Some(20.0), None, Some(40.0)],
        }
        .unwrap();
        let p = points(&df, "a", "b").unwrap();
        assert_eq!(p.x, vec![1.0, 4.0]);
        assert_eq!(p.y, vec![10.0, 40.0]);
        assert_eq!(p.row, vec![0, 3]);
        assert_eq!(p.empty, 2);
        assert!(p.x_integer && !p.y_integer);
        assert_eq!(number_columns(&df), vec!["a", "b"]);
    }
}
