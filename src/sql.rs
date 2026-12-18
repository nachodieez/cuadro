//! The filters of the table written as SQL, for the next query.
//!
//! cuadro's filters are text (`= North`, `> 100`, `in ["a","b"]`, a pattern); here each
//! becomes the SQL condition that keeps the same rows, so a query with it returns the
//! rows on screen.

use crate::app::{parse_operator, parse_value_list};
use crate::maps::list;
use std::collections::HashMap;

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
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "''"))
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
        ">" | "<" | ">=" | "<=" => Some(format!("{column} {op} {rest}")),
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

/// How a column is written in SQL: its name, or for a column made from a key of a map
/// (`attrs.plan`), the map's element (`attrs['plan']`).
pub fn column_expr(name: &str, key_columns: &HashMap<String, (String, String)>) -> String {
    match key_columns.get(name) {
        Some((map, key)) => format!("{}[{}]", ident(map), literal(key, false)),
        None => ident(name),
    }
}

/// The filters as a `WHERE`, one condition per line. `kind_of` says what a column is,
/// and `None` for a column of the grouped table, which has no place in a `WHERE`.
/// Returns the text and how many filters were left out.
#[cfg(test)]
pub fn where_clause(
    filters: &[(String, String)],
    kind_of: impl Fn(&str) -> Option<Kind>,
    key_columns: &HashMap<String, (String, String)>,
) -> (String, usize) {
    where_lists(filters, kind_of, key_columns, |_, _| {
        Err("its elements are not known".to_string())
    })
    .unwrap_or_default()
}

/// [`where_clause`], with the filters `holds` on a list column too: `elements_of`
/// says what the elements of a list column are in SQL ([`list::sql_elements`]). `Err`
/// names a `holds` filter that no SQL condition reads the same, and why: then nothing
/// is written, rather than a `WHERE` that keeps other rows.
pub fn where_lists(
    filters: &[(String, String)],
    kind_of: impl Fn(&str) -> Option<Kind>,
    key_columns: &HashMap<String, (String, String)>,
    elements_of: impl Fn(&str, &list::ListForm) -> Result<list::SqlElements, String>,
) -> Result<(String, usize), String> {
    let mut conditions = Vec::new();
    let mut left_out = 0;
    for (name, query) in filters {
        // A key column holds the map's text, so its values are compared as text.
        let kind = match kind_of(name) {
            Some(_) if key_columns.contains_key(name) => Some(Kind::Text),
            kind => kind,
        };
        if let Some(holds) = list::parse_holds(query) {
            if kind.is_none() {
                left_out += 1;
                continue;
            }
            let elements = elements_of(name, &holds.form).map_err(|why| {
                format!("No SQL keeps the rows of {name} {}: {why}", holds.label())
            })?;
            let written = list::holds_sql(&column_expr(name, key_columns), &holds, &elements)
                .map_err(|why| {
                    format!("No SQL keeps the rows of {name} {}: {why}", holds.label())
                })?;
            conditions.push(written);
            continue;
        }
        match kind.and_then(|kind| condition(&column_expr(name, key_columns), query, kind)) {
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
        let mut keys = HashMap::new();
        keys.insert(
            "attrs.plan".to_string(),
            ("attrs".to_string(), "plan".to_string()),
        );
        let kind_of = |name: &str| match name {
            "region" | "attrs.plan" => Some(Kind::Text),
            "amount" => Some(Kind::Number),
            _ => None,
        };
        let (text, left_out) = where_clause(&filters, kind_of, &keys);
        assert_eq!(
            text,
            "WHERE region IN ('North', 'South')\n  AND amount > 100\n  AND attrs['plan'] = 'pro'"
        );
        assert_eq!(left_out, 1);
    }
}
