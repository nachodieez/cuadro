//! The filters of the table written as SQL, for the next query.
//!
//! cuadro's filters are text (`= North`, `> 100`, `in ["a","b"]`, a pattern); here each
//! becomes the SQL condition that keeps the same rows, so a query with it returns the
//! rows on screen.

use crate::app::{parse_operator, parse_value_list};
use crate::maps::list;

/// A column name as SQL reads it: bare when it is a plain name, in double quotes
/// otherwise (a quote inside is doubled).
pub fn ident(name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('"', "\"\""))
    }
}

/// A value as SQL reads it: bare for a number column, in single quotes otherwise.
pub fn literal(value: &str, bare: bool) -> String {
    if bare && value.parse::<f64>().is_ok() {
        number(value)
    } else {
        format!("'{}'", value.replace('\'', "''"))
    }
}

/// A number as SQL reads it: bare, but a whole number past a signed 64-bit integer as a
/// decimal literal (`DECIMAL '18446744073709551615'`), since a bare one that long is
/// not a number SQL parses.
fn number(value: &str) -> String {
    let digits = value.strip_prefix('-').unwrap_or(value);
    let whole = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    if whole && value.parse::<i64>().is_err() {
        format!("DECIMAL '{value}'")
    } else {
        value.to_string()
    }
}

/// A value of a date or date-with-time column as a typed literal: `DATE '2026-03-14'`,
/// `TIMESTAMP '2026-03-14 19:15:00.000'`. A value that does not start with a date stays
/// in quotes.
pub fn date_literal(value: &str) -> String {
    let date = value.get(..10).is_some_and(crate::app::is_date_text);
    match (date, value.len()) {
        (true, 10) => format!("DATE '{value}'"),
        (true, _) => format!("TIMESTAMP '{}'", value.replace('\'', "''")),
        (false, _) => literal(value, false),
    }
}

/// What a column is, for writing a condition on it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Numbers and true/false: values go bare.
    Number,
    /// Dates, with or without a time: values go as typed literals.
    Date,
    /// Everything else: values go in quotes.
    Text,
}

impl Kind {
    /// The kind of a column of this type.
    pub fn of(dtype: &polars::prelude::DataType) -> Kind {
        use polars::prelude::DataType;
        if dtype.is_primitive_numeric()
            || matches!(dtype, DataType::Decimal(_, _) | DataType::Boolean)
        {
            Kind::Number
        } else if matches!(dtype, DataType::Date | DataType::Datetime(_, _)) {
            Kind::Date
        } else {
            Kind::Text
        }
    }

    /// A value of a column of this kind, as SQL reads it.
    pub fn literal(self, value: &str) -> String {
        match self {
            Kind::Number => literal(value, true),
            Kind::Date => date_literal(value),
            Kind::Text => literal(value, false),
        }
    }
}

/// One filter as a SQL condition. `column` is how the column is written in SQL (see
/// [`column_expr`]). Returns `None` for a filter that has no SQL form.
pub fn condition(column: &str, query: &str, kind: Kind) -> Option<String> {
    if let Some(list) = parse_value_list(query) {
        let values: Vec<String> = list
            .values
            .iter()
            .flatten()
            .map(|v| kind.literal(v))
            .collect();
        let has_null = list.values.iter().any(Option::is_none);
        let listed = format!("({})", values.join(", "));
        // cuadro keeps empty cells in a `not in` unless `null` is listed, and SQL's
        // NOT IN never does: the condition says so.
        return Some(match (list.negate, values.is_empty(), has_null) {
            (false, false, false) => format!("{column} IN {listed}"),
            (false, false, true) => format!("({column} IN {listed} OR {column} IS NULL)"),
            (false, true, true) => format!("{column} IS NULL"),
            (false, true, false) => "FALSE".to_string(),
            (true, false, false) => format!("({column} NOT IN {listed} OR {column} IS NULL)"),
            (true, false, true) => format!("{column} NOT IN {listed}"),
            (true, true, true) => format!("{column} IS NOT NULL"),
            (true, true, false) => "TRUE".to_string(),
        });
    }
    let (op, rest) = parse_operator(query);
    match op {
        "=" | "!=" if rest == "(null)" => Some(format!(
            "{column} IS {}NULL",
            if op == "=" { "" } else { "NOT " }
        )),
        "=" => Some(format!("{column} = {}", kind.literal(rest))),
        "!=" => Some(format!("{column} <> {}", kind.literal(rest))),
        // A date, as a chart's period keeps it: a typed literal.
        ">" | "<" | ">=" | "<=" if crate::app::is_date_text(rest) => Some(format!(
            "{column} {op} {} '{rest}'",
            if rest.len() == 10 {
                "DATE"
            } else {
                "TIMESTAMP"
            }
        )),
        ">" | "<" | ">=" | "<=" => Some(format!("{column} {op} {}", number(rest))),
        // A pattern, as cuadro reads it: found anywhere in the text.
        _ if !rest.is_empty() => {
            let text = match kind {
                Kind::Text => column.to_string(),
                Kind::Number | Kind::Date => format!("CAST({column} AS varchar)"),
            };
            Some(format!("regexp_like({text}, {})", literal(rest, false)))
        }
        _ => None,
    }
}

/// What the values of a key column are in SQL, when they are numbers: the type the
/// map's text is cast to before it is compared with a number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Number {
    /// Whole numbers that fit a signed 64-bit column: `BIGINT`.
    Whole,
    /// Whole numbers past it, none below zero: `DECIMAL(20,0)` holds every digit, and
    /// such a value is compared as a decimal literal ([`literal`]).
    Unsigned,
    /// Numbers with decimals: `DOUBLE`.
    Decimal,
}

impl Number {
    /// The number type of a key column of this type; `None` for text and flags.
    pub fn of(dtype: &polars::prelude::DataType) -> Option<Number> {
        use polars::prelude::DataType;
        match dtype {
            DataType::UInt64 => Some(Number::Unsigned),
            d if d.is_float() => Some(Number::Decimal),
            d if d.is_primitive_numeric() => Some(Number::Whole),
            _ => None,
        }
    }

    fn sql_type(self) -> &'static str {
        match self {
            Number::Whole => "BIGINT",
            Number::Unsigned => "DECIMAL(20,0)",
            Number::Decimal => "DOUBLE",
        }
    }
}

/// A column made from a key of a map, as SQL reaches it: the map column of the query,
/// the keys from it down to the value (`["shipping", "method"]`), whether the values
/// are numbers, and whether some are maps or lists, which cuadro writes in its own
/// spelling (keys sorted, no blanks) where SQL has the map's: only `has` and `no` read
/// those the same.
#[derive(Clone, PartialEq, Debug)]
pub struct Key {
    pub map: String,
    pub path: Vec<String>,
    pub number: Option<Number>,
    pub nested: bool,
}

impl Key {
    /// The key's value as the map's text: `element_at(details, 'total')`, and one level
    /// down or more `json_extract_scalar(element_at(details, 'shipping'), '$.method')`.
    pub fn text(&self) -> String {
        let (first, deeper) = self
            .path
            .split_first()
            .map_or(("", &[][..]), |(f, d)| (f, d));
        let element = format!(
            "element_at({}, {})",
            ident(&self.map),
            literal(first, false)
        );
        if deeper.is_empty() {
            element
        } else {
            format!(
                "json_extract_scalar({element}, {})",
                literal(&json_path(deeper), false)
            )
        }
    }
}

/// A JSON path over `keys`: `$.method`, and a key that is not a plain name in brackets
/// and double quotes, with `"` and `\` escaped (`$["gift wrap"]`).
pub fn json_path(keys: &[String]) -> String {
    let mut path = "$".to_string();
    for key in keys {
        let plain = key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if plain {
            path.push('.');
            path.push_str(key);
        } else {
            path.push_str("[\"");
            path.push_str(&key.replace('\\', "\\\\").replace('"', "\\\""));
            path.push_str("\"]");
        }
    }
    path
}

/// How the column a filter is on is written in SQL.
#[derive(Clone, PartialEq, Debug)]
pub enum Written {
    /// A column of the query, by its name.
    Plain,
    /// A key of one of its maps.
    Key(Key),
    /// A column no SQL expression reads the same (a `map.…` column, a column `L` made),
    /// and why; `key` when it is a key column, whose `has` and `no` read as such.
    Refused { why: String, key: bool },
}

/// One filter on a key column as a SQL condition, or why none keeps the same rows.
///
/// The reader makes a missing key, a JSON `null` and an empty text an empty cell, so a
/// text value is read through `NULLIF(…, '')` wherever an empty cell counts (`has`,
/// `no`, `!=`, `not in`, a list with `null`, a pattern); `= web` and `in` of values
/// that are not empty need no such care. A number key is cast with `TRY_CAST`, which
/// is `NULL` for an empty or missing value as well. A pattern on a decimal key is
/// refused: cuadro matches it against the number as it writes it (`12.5`), while the
/// map may spell it otherwise (`12.50`).
pub fn key_condition(key: &Key, query: &str) -> Result<String, String> {
    if key.nested && !matches!(query, "= (null)" | "!= (null)") {
        return Err("its values are maps or lists".to_string());
    }
    let raw = key.text();
    let list = parse_value_list(query);
    let (op, rest) = parse_operator(query);
    let pattern = list.is_none() && op.is_empty();
    if let Some(number) = key.number {
        if pattern {
            if number == Number::Decimal {
                return Err("a pattern on decimals, which the map may spell otherwise".to_string());
            }
            return condition(&format!("NULLIF({raw}, '')"), query, Kind::Text)
                .ok_or_else(|| "it is empty".to_string());
        }
        let value = format!("TRY_CAST({raw} AS {})", number.sql_type());
        return condition(&value, query, Kind::Number).ok_or_else(|| "it is empty".to_string());
    }
    let filled = |v: &str| !v.is_empty();
    let never_empty = match &list {
        Some(list) => !list.negate && list.values.iter().all(|v| v.as_deref().is_some_and(filled)),
        None => op == "=" && filled(rest) && rest != "(null)",
    };
    let column = if never_empty {
        raw
    } else {
        format!("NULLIF({raw}, '')")
    };
    condition(&column, query, Kind::Text).ok_or_else(|| "it is empty".to_string())
}

/// Why `json_extract_scalar` would not read the key at `path` of the map column
/// `texts` as cuadro reads it, or `None` when it would. The path must go through maps
/// (a map held as JSON text below the first key is a text to a JSON path, though cuadro
/// reads it as a map again), and the value must not be a map or a list (the function
/// returns `NULL` for those). Only for a path of two keys or more.
pub fn json_path_refusal<'a>(
    texts: impl Iterator<Item = Option<&'a str>>,
    path: &[String],
) -> Option<String> {
    let nested_text = |s: &str| {
        let t = s.trim_start();
        (t.starts_with('{') || t.starts_with('['))
            && serde_json::from_str::<serde_json::Value>(s)
                .is_ok_and(|v| v.is_object() || v.is_array())
    };
    let (first, deeper) = path.split_first()?;
    let (last, middle) = deeper.split_last()?;
    for text in texts.flatten() {
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str(text) else {
            continue;
        };
        // The first key's value: a map, or a text holding one (what `element_at` gives).
        let mut value = match map.get(first) {
            Some(serde_json::Value::String(s)) => match serde_json::from_str(s) {
                Ok(v) => v,
                Err(_) => continue,
            },
            Some(v) => v.clone(),
            None => continue,
        };
        for key in middle {
            value = match value.get(key) {
                Some(serde_json::Value::String(s)) if nested_text(s) => {
                    return Some(format!(
                        "{key} is a map written as text, where a JSON path stops"
                    ))
                }
                Some(v) => v.clone(),
                None => serde_json::Value::Null,
            };
        }
        match value.get(last) {
            Some(serde_json::Value::Object(_) | serde_json::Value::Array(_)) => {
                return Some("its values are maps or lists".to_string())
            }
            Some(serde_json::Value::String(s)) if nested_text(s) => {
                return Some("its values are maps or lists".to_string())
            }
            _ => {}
        }
    }
    None
}

/// Whether the first key `key` of the map column `texts` holds a map or a list in some
/// row (a text holding one keeps its spelling, so it does not count).
pub fn holds_nested<'a>(texts: impl Iterator<Item = Option<&'a str>>, key: &str) -> bool {
    texts.flatten().any(|text| {
        matches!(
            serde_json::from_str::<serde_json::Value>(text),
            Ok(serde_json::Value::Object(map))
                if matches!(map.get(key), Some(serde_json::Value::Object(_) | serde_json::Value::Array(_)))
        )
    })
}

/// The filters as a `WHERE`, one condition per line. `kind_of` says what a column is,
/// and `None` for a column of the grouped table, which has no place in a `WHERE`;
/// `column_of` how a column is written. Returns the text and how many filters were
/// left out.
#[cfg(test)]
pub fn where_clause(
    filters: &[(String, String)],
    kind_of: impl Fn(&str) -> Option<Kind>,
    column_of: impl Fn(&str) -> Written,
) -> (String, usize) {
    where_lists(filters, kind_of, column_of, |_, _| {
        Err("its elements are not known".to_string())
    })
    .unwrap_or_default()
}

/// [`where_clause`], with the filters `holds` on a list column too: `elements_of`
/// says what the elements of a list column are in SQL ([`list::sql_elements`]). `Err`
/// names a filter that no SQL condition reads the same, and why: then nothing is
/// written, rather than a `WHERE` that keeps other rows.
pub fn where_lists(
    filters: &[(String, String)],
    kind_of: impl Fn(&str) -> Option<Kind>,
    column_of: impl Fn(&str) -> Written,
    elements_of: impl Fn(&str, &list::ListForm) -> Result<list::SqlElements, String>,
) -> Result<(String, usize), String> {
    let mut conditions = Vec::new();
    let mut left_out = 0;
    for (name, query) in filters {
        let Some(kind) = kind_of(name) else {
            left_out += 1;
            continue;
        };
        let written = column_of(name);
        let refused = |why: String, key: bool| {
            let said = crate::app::filter_words(query, key);
            format!("No SQL keeps the rows of {name} {said}: {why}")
        };
        if let Written::Refused { why, key } = written {
            return Err(refused(why, key));
        }
        if let Some(holds) = list::parse_holds(query) {
            let refused =
                |why: String| format!("No SQL keeps the rows of {name} {}: {why}", holds.label());
            if matches!(written, Written::Key(_)) {
                return Err(refused(
                    "a key's list is JSON text in SQL, not an array".to_string(),
                ));
            }
            let elements = elements_of(name, &holds.form).map_err(refused)?;
            let condition = list::holds_sql(&ident(name), &holds, &elements).map_err(refused)?;
            conditions.push(condition);
            continue;
        }
        let condition = match &written {
            Written::Key(key) => Some(key_condition(key, query).map_err(|why| refused(why, true))?),
            _ => condition(&ident(name), query, kind),
        };
        match condition {
            Some(c) => conditions.push(c),
            None => left_out += 1,
        }
    }
    let text = conditions
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{}{c}", if i == 0 { "WHERE " } else { "  AND " }))
        .collect::<Vec<_>>()
        .join("\n");
    Ok((text, left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_quoted_only_when_they_need_it() {
        assert_eq!(ident("user_id"), "user_id");
        assert_eq!(ident("_x1"), "_x1");
        assert_eq!(ident("order date"), "\"order date\"");
        assert_eq!(ident("1st"), "\"1st\"");
        assert_eq!(ident("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn values_are_bare_only_for_numbers_in_number_columns() {
        assert_eq!(literal("42", true), "42");
        assert_eq!(literal("42", false), "'42'");
        assert_eq!(literal("O'Neil", false), "'O''Neil'");
        assert_eq!(literal("n/a", true), "'n/a'");
    }

    #[test]
    fn each_kind_of_filter_has_its_condition() {
        let t = Kind::Text;
        let n = Kind::Number;
        assert_eq!(
            condition("region", "= North", t).unwrap(),
            "region = 'North'"
        );
        assert_eq!(condition("amount", "= 5", n).unwrap(), "amount = 5");
        assert_eq!(
            condition("region", "!= West", t).unwrap(),
            "region <> 'West'"
        );
        assert_eq!(condition("amount", ">= 2.5", n).unwrap(), "amount >= 2.5");
        // A period kept from a chart: typed date and time literals.
        assert_eq!(
            condition("day", ">= 2025-03-02", t).unwrap(),
            "day >= DATE '2025-03-02'"
        );
        assert_eq!(
            condition("at", "< 2025-03-02 06:00", t).unwrap(),
            "at < TIMESTAMP '2025-03-02 06:00'"
        );
        assert_eq!(
            condition("region", "= (null)", t).unwrap(),
            "region IS NULL"
        );
        assert_eq!(
            condition("region", "!= (null)", t).unwrap(),
            "region IS NOT NULL"
        );
        assert_eq!(
            condition("region", r#"in ["North","South"]"#, t).unwrap(),
            "region IN ('North', 'South')"
        );
        assert_eq!(
            condition("id", r#"in ["1","2"]"#, n).unwrap(),
            "id IN (1, 2)"
        );
        assert_eq!(
            condition("region", r#"in ["North",null]"#, t).unwrap(),
            "(region IN ('North') OR region IS NULL)"
        );
        assert_eq!(
            condition("region", r#"not in ["West"]"#, t).unwrap(),
            "(region NOT IN ('West') OR region IS NULL)"
        );
        assert_eq!(
            condition("region", r#"not in ["West",null]"#, t).unwrap(),
            "region NOT IN ('West')"
        );
        assert_eq!(
            condition("name", "^test_", t).unwrap(),
            "regexp_like(name, '^test_')"
        );
        assert_eq!(
            condition("id", "99", n).unwrap(),
            "regexp_like(CAST(id AS varchar), '99')"
        );
    }

    #[test]
    fn values_of_a_date_column_are_typed_literals() {
        let d = Kind::Date;
        assert_eq!(
            condition("day", "= 2026-03-14", d).unwrap(),
            "day = DATE '2026-03-14'"
        );
        assert_eq!(
            condition("ordered_at", "= 2026-03-14 19:15:00.000", d).unwrap(),
            "ordered_at = TIMESTAMP '2026-03-14 19:15:00.000'"
        );
        assert_eq!(
            condition("ordered_at", "!= 2026-03-14 19:15:00.000", d).unwrap(),
            "ordered_at <> TIMESTAMP '2026-03-14 19:15:00.000'"
        );
        assert_eq!(
            condition("day", r#"in ["2026-03-14","2026-03-15"]"#, d).unwrap(),
            "day IN (DATE '2026-03-14', DATE '2026-03-15')"
        );
        assert_eq!(
            condition("day", r#"not in ["2026-03-14"]"#, d).unwrap(),
            "(day NOT IN (DATE '2026-03-14') OR day IS NULL)"
        );
        assert_eq!(
            condition("day", r#"in ["2026-03-14",null]"#, d).unwrap(),
            "(day IN (DATE '2026-03-14') OR day IS NULL)"
        );
        assert_eq!(condition("day", "= (null)", d).unwrap(), "day IS NULL");
        assert_eq!(
            condition("day", ">= 2026-03-14", d).unwrap(),
            "day >= DATE '2026-03-14'"
        );
        // A pattern reads the date as text.
        assert_eq!(
            condition("ordered_at", "^2026-03-14", d).unwrap(),
            "regexp_like(CAST(ordered_at AS varchar), '^2026-03-14')"
        );
        assert_eq!(Kind::of(&polars::prelude::DataType::Date), Kind::Date);
    }

    #[test]
    fn the_where_joins_the_filters_and_leaves_out_grouped_ones() {
        let filters = vec![
            ("region".to_string(), r#"in ["North","South"]"#.to_string()),
            ("amount".to_string(), "> 100".to_string()),
            ("amount_sum".to_string(), "> 5".to_string()),
            ("attrs.plan".to_string(), "= pro".to_string()),
        ];
        let kind_of = |name: &str| match name {
            "region" | "attrs.plan" => Some(Kind::Text),
            "amount" => Some(Kind::Number),
            _ => None,
        };
        let column_of = |name: &str| match name {
            "attrs.plan" => Written::Key(key("attrs", &["plan"], None)),
            _ => Written::Plain,
        };
        let (text, left_out) = where_clause(&filters, kind_of, column_of);
        assert_eq!(
            text,
            "WHERE region IN ('North', 'South')\n  AND amount > 100\n  AND element_at(attrs, 'plan') = 'pro'"
        );
        assert_eq!(left_out, 1);
    }

    fn key(map: &str, path: &[&str], number: Option<Number>) -> Key {
        Key {
            map: map.to_string(),
            path: path.iter().map(|k| k.to_string()).collect(),
            number,
            nested: false,
        }
    }

    fn on(key: &Key, query: &str) -> String {
        key_condition(key, query).unwrap()
    }

    #[test]
    fn a_first_level_key_is_the_maps_element_compared_as_text() {
        let channel = key("details", &["channel"], None);
        assert_eq!(
            on(&channel, "= web"),
            "element_at(details, 'channel') = 'web'"
        );
        assert_eq!(
            on(&channel, r#"in ["web","app"]"#),
            "element_at(details, 'channel') IN ('web', 'app')"
        );
        // Wherever an empty cell counts, the map's empty text counts as one too.
        assert_eq!(
            on(&channel, "!= web"),
            "NULLIF(element_at(details, 'channel'), '') <> 'web'"
        );
        assert_eq!(
            on(&channel, r#"not in ["web"]"#),
            "(NULLIF(element_at(details, 'channel'), '') NOT IN ('web') OR NULLIF(element_at(details, 'channel'), '') IS NULL)"
        );
        assert_eq!(
            on(&channel, r#"in ["web",null]"#),
            "(NULLIF(element_at(details, 'channel'), '') IN ('web') OR NULLIF(element_at(details, 'channel'), '') IS NULL)"
        );
        assert_eq!(
            on(&channel, "^we"),
            "regexp_like(NULLIF(element_at(details, 'channel'), ''), '^we')"
        );
        // A flag is its text, true or false.
        let gift = key("details", &["gift"], None);
        assert_eq!(on(&gift, "= true"), "element_at(details, 'gift') = 'true'");
    }

    #[test]
    fn has_and_no_keep_the_rows_with_a_value_that_is_not_empty_text() {
        // `has` is `!= (null)` and `no` is `= (null)` as kept: the reader makes a
        // missing key, a JSON null and "" an empty cell.
        let coupon = key("details", &["coupon"], None);
        assert_eq!(
            on(&coupon, "!= (null)"),
            "NULLIF(element_at(details, 'coupon'), '') IS NOT NULL"
        );
        assert_eq!(
            on(&coupon, "= (null)"),
            "NULLIF(element_at(details, 'coupon'), '') IS NULL"
        );
        // On a number key, TRY_CAST is NULL for "" and a missing key alike.
        let items = key("details", &["items"], Some(Number::Whole));
        assert_eq!(
            on(&items, "!= (null)"),
            "TRY_CAST(element_at(details, 'items') AS BIGINT) IS NOT NULL"
        );
        assert_eq!(
            on(&items, "= (null)"),
            "TRY_CAST(element_at(details, 'items') AS BIGINT) IS NULL"
        );
        // A deeper key the same way.
        let method = key("details", &["shipping", "method"], None);
        assert_eq!(
            on(&method, "!= (null)"),
            "NULLIF(json_extract_scalar(element_at(details, 'shipping'), '$.method'), '') IS NOT NULL"
        );
    }

    #[test]
    fn a_number_key_is_cast_before_it_is_compared() {
        let total = key("details", &["total"], Some(Number::Decimal));
        assert_eq!(
            on(&total, "> 100"),
            "TRY_CAST(element_at(details, 'total') AS DOUBLE) > 100"
        );
        // Numbers written as text ("12.50") read as numbers: the cast takes both.
        assert_eq!(
            on(&total, "= 12.5"),
            "TRY_CAST(element_at(details, 'total') AS DOUBLE) = 12.5"
        );
        assert_eq!(
            on(&total, "!= 8"),
            "TRY_CAST(element_at(details, 'total') AS DOUBLE) <> 8"
        );
        assert_eq!(
            on(&total, r#"in ["8.0","12.5"]"#),
            "TRY_CAST(element_at(details, 'total') AS DOUBLE) IN (8.0, 12.5)"
        );
        assert_eq!(
            on(&total, r#"not in ["8.0"]"#),
            "(TRY_CAST(element_at(details, 'total') AS DOUBLE) NOT IN (8.0) OR TRY_CAST(element_at(details, 'total') AS DOUBLE) IS NULL)"
        );
        let items = key("details", &["items"], Some(Number::Whole));
        assert_eq!(
            on(&items, "<= 3"),
            "TRY_CAST(element_at(details, 'items') AS BIGINT) <= 3"
        );
        // Past a signed 64-bit integer, a bare number is not one SQL parses: the
        // value is a decimal literal, against the key cast to a decimal that holds it.
        let parcel = key("device", &["tracking"], Some(Number::Unsigned));
        assert_eq!(
            on(&parcel, "= 18446744073709551615"),
            "TRY_CAST(element_at(device, 'tracking') AS DECIMAL(20,0)) = DECIMAL '18446744073709551615'"
        );
        assert_eq!(
            on(&parcel, "> 9223372036854775808"),
            "TRY_CAST(element_at(device, 'tracking') AS DECIMAL(20,0)) > DECIMAL '9223372036854775808'"
        );
        assert_eq!(
            on(&parcel, r#"in ["7","18446744073709551615"]"#),
            "TRY_CAST(element_at(device, 'tracking') AS DECIMAL(20,0)) IN (7, DECIMAL '18446744073709551615')"
        );
        // A value that fits stays bare, on a key of whole numbers or a plain column too.
        assert_eq!(
            on(&items, "= 9223372036854775807"),
            "TRY_CAST(element_at(details, 'items') AS BIGINT) = 9223372036854775807"
        );
        assert_eq!(
            on(&items, "< -9223372036854775809"),
            "TRY_CAST(element_at(details, 'items') AS BIGINT) < DECIMAL '-9223372036854775809'"
        );
        assert_eq!(
            condition("id", "= 18446744073709551615", Kind::Number).unwrap(),
            "id = DECIMAL '18446744073709551615'"
        );
        assert_eq!(
            condition("amount", "> 2.5", Kind::Number).unwrap(),
            "amount > 2.5"
        );
        // A pattern reads the text of a whole number, which the map spells as cuadro
        // does; on decimals it is refused.
        assert_eq!(
            on(&items, "^1"),
            "regexp_like(NULLIF(element_at(details, 'items'), ''), '^1')"
        );
        let why = key_condition(&total, "12.5").unwrap_err();
        assert_eq!(
            why,
            "a pattern on decimals, which the map may spell otherwise"
        );
        assert_eq!(
            Number::of(&polars::prelude::DataType::Int64),
            Some(Number::Whole)
        );
        assert_eq!(
            Number::of(&polars::prelude::DataType::UInt64),
            Some(Number::Unsigned)
        );
        assert_eq!(
            Number::of(&polars::prelude::DataType::Float64),
            Some(Number::Decimal)
        );
        assert_eq!(Number::of(&polars::prelude::DataType::Boolean), None);
        assert_eq!(Number::of(&polars::prelude::DataType::String), None);
    }

    #[test]
    fn odd_keys_and_nested_paths_are_quoted_for_sql_and_for_the_json_path() {
        let gift = key("details", &["gift wrap"], None);
        assert_eq!(
            on(&gift, "= yes"),
            "element_at(details, 'gift wrap') = 'yes'"
        );
        let quote = key("order details", &["it's"], None);
        assert_eq!(
            on(&quote, "= yes"),
            "element_at(\"order details\", 'it''s') = 'yes'"
        );
        let method = key("details", &["shipping", "method"], None);
        assert_eq!(
            on(&method, "= post"),
            "json_extract_scalar(element_at(details, 'shipping'), '$.method') = 'post'"
        );
        let days = key("details", &["shipping", "days"], Some(Number::Whole));
        assert_eq!(
            on(&days, "> 2"),
            "TRY_CAST(json_extract_scalar(element_at(details, 'shipping'), '$.days') AS BIGINT) > 2"
        );
        let odd = key(
            "details",
            &["shipping", "the box", "2nd", "say \"hi\"", "a\\b", "o'k"],
            None,
        );
        assert_eq!(
            odd.text(),
            r#"json_extract_scalar(element_at(details, 'shipping'), '$["the box"]["2nd"]["say \"hi\""]["a\\b"]["o''k"]')"#
        );
        assert_eq!(json_path(&["a_1".to_string()]), "$.a_1");
        assert_eq!(json_path(&["".to_string()]), r#"$[""]"#);
        assert_eq!(json_path(&["é".to_string()]), r#"$["é"]"#);
    }

    #[test]
    fn a_column_without_an_honest_expression_stops_the_where_with_its_reason() {
        let filters = vec![
            ("amount".to_string(), "> 100".to_string()),
            ("details.…".to_string(), "SPRING".to_string()),
        ];
        let kind_of = |_: &str| Some(Kind::Text);
        let column_of = |name: &str| match name {
            "details.…" => Written::Refused {
                why: "it holds the keys ( left together".to_string(),
                key: false,
            },
            _ => Written::Plain,
        };
        let why = where_lists(&filters, kind_of, column_of, |_, _| {
            Ok(crate::maps::list::SqlElements::Texts)
        })
        .unwrap_err();
        assert_eq!(
            why,
            "No SQL keeps the rows of details.… SPRING: it holds the keys ( left together"
        );
        // A key column says has and no as the bar does.
        let filters = vec![("qty.value.size".to_string(), "!= (null)".to_string())];
        let column_of = |_: &str| Written::Refused {
            why: "it is a key of qty.value, which L made".to_string(),
            key: true,
        };
        let why = where_lists(&filters, kind_of, column_of, |_, _| {
            Ok(crate::maps::list::SqlElements::Texts)
        })
        .unwrap_err();
        assert_eq!(
            why,
            "No SQL keeps the rows of qty.value.size has: it is a key of qty.value, which L made"
        );
        // A list under a key is JSON text, not an array: holds is refused there.
        let filters = vec![("details.tags".to_string(), r#"holds ["gift"]"#.to_string())];
        let column_of = |_: &str| Written::Key(key("details", &["tags"], None));
        let why = where_lists(&filters, kind_of, column_of, |_, _| {
            Ok(crate::maps::list::SqlElements::Texts)
        })
        .unwrap_err();
        assert_eq!(
            why,
            r#"No SQL keeps the rows of details.tags holds ["gift"]: a key's list is JSON text in SQL, not an array"#
        );
        // A pattern on a decimal key too.
        let filters = vec![("details.total".to_string(), "12.5".to_string())];
        let column_of = |_: &str| Written::Key(key("details", &["total"], Some(Number::Decimal)));
        let why = where_lists(&filters, kind_of, column_of, |_, _| {
            Ok(crate::maps::list::SqlElements::Texts)
        })
        .unwrap_err();
        assert!(
            why.starts_with("No SQL keeps the rows of details.total 12.5: a pattern on decimals")
        );
    }

    #[test]
    fn a_json_path_through_text_or_to_a_map_is_refused() {
        let path = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        let rows = [
            Some(
                r#"{"shipping":{"method":"post","box":{"size":"S"}},"meta":"{\"site\":\"shop\"}"}"#,
            ),
            None,
            Some("not json"),
            Some(r#"{"shipping":"{\"method\":\"pickup\"}"}"#),
        ];
        // A scalar under a map, also when the first key holds the map as text.
        assert_eq!(
            json_path_refusal(rows.into_iter(), &path(&["shipping", "method"])),
            None
        );
        assert_eq!(
            json_path_refusal(rows.into_iter(), &path(&["meta", "site"])),
            None
        );
        assert_eq!(
            json_path_refusal(rows.into_iter(), &path(&["shipping", "box", "size"])),
            None
        );
        // A value that is a map: json_extract_scalar gives NULL for it.
        assert_eq!(
            json_path_refusal(rows.into_iter(), &path(&["shipping", "box"])).as_deref(),
            Some("its values are maps or lists")
        );
        // A map held as text below the first key: a JSON path does not open it.
        let held = [Some(r#"{"a":{"b":"{\"c\":1}"}}"#)];
        assert_eq!(
            json_path_refusal(held.into_iter(), &path(&["a", "b", "c"])).as_deref(),
            Some("b is a map written as text, where a JSON path stops")
        );
        assert_eq!(
            json_path_refusal(held.into_iter(), &path(&["a", "b"])).as_deref(),
            Some("its values are maps or lists")
        );
        // A first-level key is never refused here.
        assert_eq!(json_path_refusal(held.into_iter(), &path(&["a"])), None);
    }

    // --- `W` in the app: key columns by their path ---

    use crate::app::App;
    use crate::maps::fold::tests::{at, press, shop};
    use polars::prelude::*;

    /// What `W` would copy, or why nothing.
    fn where_of(app: &App) -> Result<String, String> {
        let kind_of = |name: &str| Some(Kind::of(app.df.column(name).ok()?.dtype()));
        let elements_of = |name: &str, form: &crate::maps::list::ListForm| {
            let column = app.df.column(name).map_err(|e| e.to_string())?;
            crate::maps::list::sql_elements(column.as_materialized_series(), form)
        };
        where_lists(
            &app.filter.filters,
            kind_of,
            |n| app.sql_column(n),
            elements_of,
        )
        .map(|(text, _)| text)
    }

    #[test]
    fn w_writes_each_key_column_as_its_maps_element_with_the_right_cast() {
        let mut app = shop();
        press(&mut app, '(');
        let rows = |app: &App| app.view.height();
        // Totals are written as text with decimals in most rows ("12.50"): a number.
        app.add_filter("details.total", "> 20").unwrap();
        assert_eq!(rows(&app), 5);
        app.add_filter("details.items", "<= 4").unwrap();
        app.add_filter("details.channel", "!= store").unwrap();
        app.add_filter("details[\"gift wrap\"]", "no").unwrap();
        assert_eq!(rows(&app), 3);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE TRY_CAST(element_at(details, 'total') AS DOUBLE) > 20\n  \
             AND TRY_CAST(element_at(details, 'items') AS BIGINT) <= 4\n  \
             AND NULLIF(element_at(details, 'channel'), '') <> 'store'\n  \
             AND NULLIF(element_at(details, 'gift wrap'), '') IS NULL"
        );
        // `has` on a key with a value in some rows.
        app.filter.filters.clear();
        app.add_filter("details[\"gift wrap\"]", "has").unwrap();
        assert_eq!(rows(&app), 4);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE NULLIF(element_at(details, 'gift wrap'), '') IS NOT NULL"
        );
        // A plain column is written as before, beside a key.
        app.add_filter("customer", "= ana").unwrap();
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE NULLIF(element_at(details, 'gift wrap'), '') IS NOT NULL\n  AND customer = 'ana'"
        );
        // Closed again, the filters keep their SQL: the key columns are folded, not gone.
        let col = at(&app, "details.channel");
        app.close_map(col);
        assert!(where_of(&app)
            .unwrap()
            .contains("element_at(details, 'gift wrap')"));
    }

    #[test]
    fn w_keeps_the_spelling_of_a_text_key_that_reads_as_a_number() {
        let df = df! {
            "order" => [1i64, 2, 3],
            "extra" => [r#"{"code":"007"}"#, r#"{"code":"7"}"#, r#"{"code":"n/a"}"#],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(1));
        press(&mut app, '(');
        // The viewer keeps 007 apart from 7, as text: so does the SQL.
        app.add_filter("extra.code", r#"in ["007"]"#).unwrap();
        assert_eq!(app.view.height(), 1);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE element_at(extra, 'code') IN ('007')"
        );
        app.filter.filters.clear();
        app.add_filter("extra.code", "^0").unwrap();
        assert_eq!(app.view.height(), 1);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE regexp_like(NULLIF(element_at(extra, 'code'), ''), '^0')"
        );
    }

    #[test]
    fn w_refuses_a_value_of_a_first_level_key_that_holds_maps_but_keeps_has() {
        let mut app = shop();
        press(&mut app, '(');
        // cuadro writes the map again with its keys sorted; the file has them otherwise.
        app.add_filter(
            "details.shipping",
            r#"in ["{\"days\":2,\"method\":\"post\"}"]"#,
        )
        .unwrap();
        assert_eq!(app.view.height(), 3);
        assert_eq!(
            where_of(&app).unwrap_err(),
            r#"No SQL keeps the rows of details.shipping in ["{\"days\":2,\"method\":\"post\"}"]: its values are maps or lists"#
        );
        app.filter.filters.clear();
        app.add_filter("details.shipping", "^\\{\"days").unwrap();
        assert!(where_of(&app)
            .unwrap_err()
            .ends_with(": its values are maps or lists"));
        // has and no read the map's element as it is: those stay.
        app.filter.filters.clear();
        app.add_filter("details.shipping", "has").unwrap();
        assert_eq!(app.view.height(), 10);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE NULLIF(element_at(details, 'shipping'), '') IS NOT NULL"
        );
        // A key whose values are text holding JSON keeps its spelling: not refused.
        let df = df! {
            "order" => [1i64, 2],
            "extra" => [r#"{"meta":"{\"site\": \"shop\"}"}"#, r#"{"meta":"plain"}"#],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(1));
        press(&mut app, '(');
        app.add_filter("extra.meta", "site").unwrap();
        assert_eq!(app.view.height(), 1);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE regexp_like(NULLIF(element_at(extra, 'meta'), ''), 'site')"
        );
    }

    #[test]
    fn w_writes_a_nested_key_as_a_json_path_of_its_first_keys_element() {
        let mut app = shop();
        let details = at(&app, "details");
        let path = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        let method = app
            .key_path_column(details, &path(&["shipping", "method"]))
            .unwrap();
        assert_eq!(app.headers[method], "details.shipping.method");
        let days = app
            .key_path_column(details, &path(&["shipping", "days"]))
            .unwrap();
        app.add_filter("details.shipping.method", "= post").unwrap();
        app.add_filter(&app.headers[days].clone(), "> 1").unwrap();
        assert_eq!(app.view.height(), 5);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE json_extract_scalar(element_at(details, 'shipping'), '$.method') = 'post'\n  \
             AND TRY_CAST(json_extract_scalar(element_at(details, 'shipping'), '$.days') AS BIGINT) > 1"
        );
        // `no` one level down: the rows without shipping, or with an empty method.
        app.filter.filters.clear();
        app.add_filter("details.shipping.method", "no").unwrap();
        assert_eq!(app.view.height(), 2);
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE NULLIF(json_extract_scalar(element_at(details, 'shipping'), '$.method'), '') IS NULL"
        );
    }

    #[test]
    fn w_refuses_the_rest_column_and_a_path_a_json_path_does_not_read() {
        let mut app = shop();
        press(&mut app, '(');
        // coupon and gift_note are rare: they stay in details.…, a map of its own.
        app.add_filter("details.…", "SPRING").unwrap();
        assert_eq!(app.view.height(), 1);
        assert_eq!(
            where_of(&app).unwrap_err(),
            "No SQL keeps the rows of details.… SPRING: a map cuadro made of the rare keys of details"
        );
        // Its keys, opened, are keys of details itself.
        app.filter.filters.clear();
        app.update_filter();
        let rest = at(&app, "details.…");
        app.state.select_column(Some(rest));
        press(&mut app, '(');
        app.add_filter("details.coupon", "has").unwrap();
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE NULLIF(element_at(details, 'coupon'), '') IS NOT NULL"
        );

        // A map written as text one level down, and a key whose values are maps.
        let df = df! {
            "id" => [1i64, 2],
            "extra" => [
                r#"{"box":{"label":"{\"size\":\"S\"}","seal":{"kind":"tape"}}}"#,
                r#"{"box":{"label":"{\"size\":\"M\"}","seal":{"kind":"wax"}}}"#,
            ],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        let path = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        let size = app
            .key_path_column(1, &path(&["box", "label", "size"]))
            .unwrap();
        let size = app.headers[size].clone();
        app.add_filter(&size, "= S").unwrap();
        assert_eq!(app.view.height(), 1, "cuadro reads the text as a map");
        assert_eq!(
            where_of(&app).unwrap_err(),
            "No SQL keeps the rows of extra.box.label.size = S: label is a map written as text, where a JSON path stops"
        );
        app.filter.filters.clear();
        let seal = app.key_path_column(1, &path(&["box", "seal"])).unwrap();
        let seal = app.headers[seal].clone();
        app.add_filter(&seal, "has").unwrap();
        assert_eq!(
            where_of(&app).unwrap_err(),
            "No SQL keeps the rows of extra.box.seal has: its values are maps or lists"
        );
        // One level deeper through real maps is fine.
        app.filter.filters.clear();
        let kind = app
            .key_path_column(1, &path(&["box", "seal", "kind"]))
            .unwrap();
        let kind = app.headers[kind].clone();
        app.add_filter(&kind, "= wax").unwrap();
        assert_eq!(
            where_of(&app).unwrap(),
            "WHERE json_extract_scalar(element_at(extra, 'box'), '$.seal.kind') = 'wax'"
        );
    }

    #[test]
    fn w_in_a_rows_tab_keeps_the_sources_keys_and_refuses_what_l_made() {
        let mut app = shop();
        press(&mut app, '(');
        // The rows view of details.shipping: every shown column of the source comes along.
        let shipping = at(&app, "details.shipping");
        let mut rows = app.rows_tab(shipping).unwrap().app;
        rows.add_filter("details.total", "> 20").unwrap();
        rows.add_filter("details[\"gift wrap\"]", "has").unwrap();
        rows.add_filter("customer", "!= ana").unwrap();
        assert_eq!(
            rows.filter.filters[1],
            (
                "details[\"gift wrap\"]".to_string(),
                "!= (null)".to_string()
            ),
            "a key column of the source still says has"
        );
        assert_eq!(
            where_of(&rows).unwrap(),
            "WHERE TRY_CAST(element_at(details, 'total') AS DOUBLE) > 20\n  \
             AND NULLIF(element_at(details, 'gift wrap'), '') IS NOT NULL\n  \
             AND customer <> 'ana'"
        );
        rows.add_filter("details.shipping.key", "= method").unwrap();
        assert_eq!(
            where_of(&rows).unwrap_err(),
            "No SQL keeps the rows of details.shipping.key = method: L made it from details.shipping"
        );

        // A key of a map that L made (a list of maps, each item opened with `(`).
        let df = df! {
            "order" => [1i64, 2],
            "lines" => [r#"[{"sku":"A","qty":1},{"sku":"B","qty":2}]"#, r#"[{"sku":"A","qty":3}]"#],
        }
        .unwrap();
        let mut app = App::new(df, "o.csv".to_string(), crate::theme::default_theme());
        let mut rows = app.rows_tab(1).unwrap().app;
        let item = at(&rows, "lines.item");
        rows.state.select_column(Some(item));
        press(&mut rows, '(');
        rows.add_filter("lines.item.sku", "= A").unwrap();
        assert_eq!(rows.view.height(), 2);
        assert_eq!(
            where_of(&rows).unwrap_err(),
            "No SQL keeps the rows of lines.item.sku = A: a key of lines.item, which cuadro made"
        );
    }
}
