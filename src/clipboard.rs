//! Clipboard copy for the selected cell or row.
//!
//! Text extraction is kept separate from the transport: [`cell_text`] and [`row_text`]
//! are pure functions over a [`DataFrame`], and [`copy`] is the only part that touches
//! the terminal.
//!
//! The transport is OSC 52, so the *terminal* performs the copy. That works over SSH and
//! in a headless WSL install, where a native clipboard library cannot — but it also means
//! a terminal that does not implement OSC 52 ignores the sequence silently, and the app
//! has no way to detect it.

use crossterm::clipboard::CopyToClipboard;
use crossterm::execute;
use polars::prelude::*;

/// Text of a single cell exactly as [`crate::ui`] renders it. Nulls become the empty
/// string rather than the `∅` display glyph, which would be wrong once pasted.
///
/// Returns `None` if `row` or `col` is out of range.
pub fn cell_text(df: &DataFrame, row: usize, col: usize) -> Option<String> {
    // as_materialized_series, not as_series: the latter returns None for scalar-backed
    // columns, which any 1-row frame uses.
    let s = df.get_columns().get(col)?.as_materialized_series();
    let str_s = s.cast(&DataType::String).ok()?;
    let ca = str_s.str().ok()?;
    (row < ca.len()).then(|| ca.get(row).unwrap_or_default().to_string())
}

/// The columns `cols` of `row`, in that order, tab-separated so the result pastes
/// straight into a spreadsheet.
///
/// Returns `None` if `row` is out of range.
pub fn row_text(
    df: &DataFrame,
    row: usize,
    cols: impl IntoIterator<Item = usize>,
) -> Option<String> {
    if row >= df.height() {
        return None;
    }
    let cells: Vec<String> = cols
        .into_iter()
        .map(|col| cell_text(df, row, col).unwrap_or_default())
        .collect();
    Some(cells.join("\t"))
}

/// A block of cells with the column names on top: one line per row, tab-separated, so
/// it pastes into a spreadsheet as a table. `rows` is an inclusive range; `cols` are the
/// columns to take, in the order they are written.
///
/// A tab or a line break inside a cell would shift the cells after it, so each becomes
/// a space.
///
/// Returns `None` if the block reaches outside the frame.
pub fn block_text(
    df: &DataFrame,
    rows: std::ops::RangeInclusive<usize>,
    cols: impl IntoIterator<Item = usize>,
) -> Option<String> {
    let (first, last) = (*rows.start(), *rows.end());
    let cols: Vec<usize> = cols.into_iter().collect();
    if first > last || last >= df.height() || cols.is_empty() {
        return None;
    }
    let len = last - first + 1;
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let mut lines = vec![Vec::new(); len + 1];
    for col in cols {
        let column = df.get_columns().get(col)?;
        lines[0].push(clean(column.name()));
        // Cast the rows of the block only, once per column.
        let s = column.as_materialized_series().slice(first as i64, len);
        let str_s = s.cast(&DataType::String).ok()?;
        let ca = str_s.str().ok()?;
        for (i, line) in lines[1..].iter_mut().enumerate() {
            line.push(clean(ca.get(i).unwrap_or_default()));
        }
    }
    Some(
        lines
            .iter()
            .map(|cells| cells.join("\t"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// The different values of the columns `cols` in the rows `rows`, as a list for SQL's
/// `IN`: `('a', 'b', 'c')`. Numbers and true/false go bare, everything else in single
/// quotes (a quote inside a value is doubled). Each value comes once, in the order it is
/// first met; empty cells are left out.
///
/// Returns the text, how many values it lists and how many empty cells were left out,
/// or `None` if the block reaches outside the frame.
pub fn sql_list(
    df: &DataFrame,
    rows: std::ops::RangeInclusive<usize>,
    cols: &[usize],
) -> Option<(String, usize, usize)> {
    let (first, last) = (*rows.start(), *rows.end());
    if first > last || last >= df.height() || cols.is_empty() {
        return None;
    }
    let len = last - first + 1;
    let mut seen = std::collections::HashSet::new();
    let mut values = Vec::new();
    let mut empty = 0;
    for &col in cols {
        let column = df.get_columns().get(col)?;
        let kind = crate::sql::Kind::of(column.dtype());
        let s = column.as_materialized_series().slice(first as i64, len);
        let str_s = s.cast(&DataType::String).ok()?;
        for value in str_s.str().ok()?.into_iter() {
            let Some(value) = value else {
                empty += 1;
                continue;
            };
            let text = match kind {
                crate::sql::Kind::Number => value.to_string(),
                kind => kind.literal(value),
            };
            if seen.insert(text.clone()) {
                values.push(text);
            }
        }
    }
    let count = values.len();
    Some((format!("({})", values.join(", ")), count, empty))
}

/// A block of cells as a Markdown table, for a note or a message: the column names
/// on top, number columns aligned to the right. A `|` inside a cell is escaped and a
/// line break becomes a space, so every cell stays in its column.
///
/// Returns `None` if the block reaches outside the frame.
pub fn markdown_table(
    df: &DataFrame,
    rows: std::ops::RangeInclusive<usize>,
    cols: &[usize],
) -> Option<String> {
    let (first, last) = (*rows.start(), *rows.end());
    if first > last || last >= df.height() || cols.is_empty() {
        return None;
    }
    let len = last - first + 1;
    let clean = |s: &str| s.replace(['\n', '\r', '\t'], " ").replace('|', "\\|");
    let mut header = Vec::new();
    let mut rule = Vec::new();
    let mut lines = vec![Vec::new(); len];
    for &col in cols {
        let column = df.get_columns().get(col)?;
        let dtype = column.dtype();
        let numeric = dtype.is_primitive_numeric() || matches!(dtype, DataType::Decimal(_, _));
        header.push(clean(column.name()));
        rule.push(if numeric { "---:" } else { "---" });
        let s = column.as_materialized_series().slice(first as i64, len);
        let str_s = s.cast(&DataType::String).ok()?;
        let ca = str_s.str().ok()?;
        for (i, line) in lines.iter_mut().enumerate() {
            line.push(clean(ca.get(i).unwrap_or_default()));
        }
    }
    let row = |cells: &[String]| format!("| {} |", cells.join(" | "));
    let mut out = vec![row(&header), format!("| {} |", rule.join(" | "))];
    out.extend(lines.iter().map(|cells| row(cells)));
    Some(out.join("\n"))
}

/// Hand `text` to the terminal's clipboard via OSC 52.
///
/// Writes straight to stdout rather than through ratatui's backend: OSC 52 is
/// out-of-band, so it neither moves the cursor nor disturbs the rendered frame.
pub fn copy(text: &str) -> std::io::Result<()> {
    execute!(std::io::stdout(), CopyToClipboard::to_clipboard_from(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> DataFrame {
        df![
            "name" => ["alice", "bob", "carol"],
            "qty"  => [1i64, 2, 3],
            "rate" => [1.5f64, 2.25, 3.0],
        ]
        .unwrap()
    }

    #[test]
    fn test_cell_text_reads_each_dtype() {
        let df = frame();
        assert_eq!(cell_text(&df, 0, 0).as_deref(), Some("alice"));
        assert_eq!(cell_text(&df, 1, 1).as_deref(), Some("2"));
        assert_eq!(cell_text(&df, 2, 2).as_deref(), Some("3.0"));
    }

    #[test]
    fn test_cell_text_null_is_empty_not_glyph() {
        let df = df![
            "name" => [Some("alice"), None],
            "qty"  => [Some(1i64), None],
        ]
        .unwrap();
        assert_eq!(cell_text(&df, 1, 0).as_deref(), Some(""));
        assert_eq!(cell_text(&df, 1, 1).as_deref(), Some(""));
    }

    #[test]
    fn test_cell_text_on_single_row_frame() {
        // polars backs length-1 columns with a Scalar; as_series() would return None
        // here and yield an empty copy for every 1-row file.
        let df = df!["name" => ["solitary"], "qty" => [7i64]].unwrap();
        assert_eq!(cell_text(&df, 0, 0).as_deref(), Some("solitary"));
        assert_eq!(cell_text(&df, 0, 1).as_deref(), Some("7"));
    }

    #[test]
    fn test_cell_text_formats_temporal_as_displayed() {
        let df = df!["ts" => ["2025-05-23 10:52:37", "2025-05-23 11:46:14"]]
            .unwrap()
            .lazy()
            .select([col("ts").str().to_datetime(
                None,
                None,
                StrptimeOptions {
                    format: Some("%Y-%m-%d %H:%M:%S".into()),
                    ..Default::default()
                },
                lit("raise"),
            )])
            .collect()
            .unwrap();
        assert_eq!(
            cell_text(&df, 0, 0).as_deref(),
            Some("2025-05-23 10:52:37.000000")
        );
    }

    #[test]
    fn test_cell_text_out_of_range() {
        let df = frame();
        assert_eq!(cell_text(&df, 3, 0), None);
        assert_eq!(cell_text(&df, 0, 3), None);
    }

    #[test]
    fn test_row_text_is_tab_separated_across_all_columns() {
        assert_eq!(row_text(&frame(), 1, 0..3).as_deref(), Some("bob\t2\t2.25"));
    }

    #[test]
    fn test_row_text_keeps_position_of_null() {
        let df = df![
            "a" => [Some("x")],
            "b" => [None::<i64>],
            "c" => [Some("z")],
        ]
        .unwrap();
        assert_eq!(row_text(&df, 0, 0..3).as_deref(), Some("x\t\tz"));
    }

    #[test]
    fn test_block_text_has_the_column_names_on_top() {
        let df = frame();
        let names: Vec<String> = df
            .get_column_names()
            .iter()
            .map(|n| n.to_string())
            .collect();
        let text = block_text(&df, 0..=1, 0..=1).unwrap();
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], format!("{}\t{}", names[0], names[1]));
        assert_eq!(
            lines[1],
            format!(
                "{}\t{}",
                cell_text(&df, 0, 0).unwrap(),
                cell_text(&df, 0, 1).unwrap()
            )
        );
        assert_eq!(
            lines[2],
            format!(
                "{}\t{}",
                cell_text(&df, 1, 0).unwrap(),
                cell_text(&df, 1, 1).unwrap()
            )
        );
    }

    #[test]
    fn test_block_text_keeps_one_line_per_row() {
        let df = df!("a" => ["x\ty", "p\nq"], "b" => [Some(1), None]).unwrap();
        assert_eq!(
            block_text(&df, 0..=1, 0..=1).unwrap(),
            "a\tb\nx y\t1\np q\t"
        );
    }

    #[test]
    fn test_block_text_out_of_range() {
        let df = frame();
        assert!(block_text(&df, 0..=df.height(), 0..=0).is_none());
        assert!(block_text(&df, 0..=0, 0..=df.width()).is_none());
    }

    #[test]
    fn a_sql_list_has_each_value_once_numbers_bare_and_no_empty_cells() {
        let df = df![
            "name" => [Some("o'neil"), Some("bob"), None, Some("bob")],
            "qty"  => [Some(1i64), Some(2), Some(1), None],
        ]
        .unwrap();
        assert_eq!(
            sql_list(&df, 0..=3, &[0]),
            Some(("('o''neil', 'bob')".to_string(), 2, 1))
        );
        assert_eq!(
            sql_list(&df, 0..=3, &[1]),
            Some(("(1, 2)".to_string(), 2, 1))
        );
        // Two columns: the values of both, in the order met.
        assert_eq!(sql_list(&df, 1..=1, &[0, 1]).unwrap().0, "('bob', 2)");
        assert_eq!(sql_list(&df, 2..=4, &[0]), None);
    }

    #[test]
    fn a_sql_list_of_dates_has_typed_literals() {
        let days = df!["d" => ["2026-03-14", "2026-03-15"]].unwrap();
        let days = days
            .lazy()
            .with_column(col("d").str().to_date(Default::default()))
            .collect()
            .unwrap();
        assert_eq!(
            sql_list(&days, 0..=1, &[0]).unwrap().0,
            "(DATE '2026-03-14', DATE '2026-03-15')"
        );
        let times = days
            .lazy()
            .with_column(col("d").cast(DataType::Datetime(TimeUnit::Milliseconds, None)))
            .collect()
            .unwrap();
        assert_eq!(
            sql_list(&times, 0..=0, &[0]).unwrap().0,
            "(TIMESTAMP '2026-03-14 00:00:00.000')"
        );
    }

    #[test]
    fn a_markdown_table_has_names_a_rule_and_numbers_to_the_right() {
        let df = df![
            "name" => [Some("a|b"), None],
            "qty"  => [1i64, 22],
        ]
        .unwrap();
        assert_eq!(
            markdown_table(&df, 0..=1, &[0, 1]).unwrap(),
            "| name | qty |\n| --- | ---: |\n| a\\|b | 1 |\n|  | 22 |"
        );
        assert_eq!(markdown_table(&df, 0..=2, &[0]), None);
    }

    #[test]
    fn test_row_text_out_of_range() {
        assert_eq!(row_text(&frame(), 3, 0..3), None);
    }
}
