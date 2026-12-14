//! Terminal rendering for all modes and overlays.
//!
//! The top-level entry point is [`ui`], which routes to a full-screen renderer
//! ([`render_plot`], [`render_columns_view`]) or builds the main table view with
//! overlays ([`render_stats_popup`], [`render_help_popup`],
//! [`render_unique_values_popup`]).
//!
//! Colors come from the active [`Theme`] resolved at startup; each renderer
//! receives `theme: &Theme` and reads semantic slots (`theme.bg`, `theme.accent`,
//! `theme.series[N]`, …). Viewport windowing is handled by [`count_visible_from`],
//! which computes how many columns fit a given terminal width starting from a
//! column offset.

use crate::app::{AggFunc, App, ColumnProfile, Mode, PlotType, SortDirection};
use crate::config;
use crate::theme::Theme;
use polars::prelude::{DataType, Series};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Axis, Block, BorderType, Borders, Cell, Chart, Clear, Dataset, GraphType, Paragraph, Row, Table,
};
use ratatui::Frame;

const NULL_GLYPH: &str = "∅";
const CHECKBOX_ON: &str = "[x]";
const CHECKBOX_OFF: &str = "[ ]";
/// The header's box when only some of the values shown are ticked.
const CHECKBOX_SOME: &str = "[-]";
const BUTTON_OK: &str = "  OK  ";
const BUTTON_CANCEL: &str = " Cancel ";

/// Marks a value that was cut to fit its column: the rest is in the value viewer.
const ELLIPSIS: char = '…';

/// `text` cut to `width` cells, ending in `…` when something was left out.
fn fit_text(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
    cut.push(ELLIPSIS);
    cut
}

/// One cell of the table, `width` cells wide.
///
/// None → muted ∅ glyph so a real null is distinguishable from an empty-string cell.
/// A number sits at the right edge of its column, so digits line up; the text is never
/// reformatted, so an id stays the plain full number. A value wider than its column is
/// cut at the right with `…`, numbers included: the leading digits are the ones to keep.
fn format_cell<'a>(value: Option<&str>, theme: &Theme, numeric: bool, width: usize) -> Cell<'a> {
    match value {
        None => {
            let glyph = Line::from(NULL_GLYPH);
            Cell::from(if numeric {
                glyph.right_aligned()
            } else {
                glyph
            })
            .style(Style::default().fg(theme.fg_muted))
        }
        Some(s) if numeric && s.chars().count() <= width => {
            Cell::from(Line::from(s.to_string()).right_aligned())
        }
        // A map reads as `key: value · key: value`, not as raw JSON.
        Some(s) if !numeric && s.starts_with('{') => {
            match crate::maps::cell_line(s, width, theme) {
                Some(line) => Cell::from(line),
                None => Cell::from(fit_text(s, width)),
            }
        }
        Some(s) => Cell::from(fit_text(s, width)),
    }
}

/// Whether a column holds numbers, which are drawn at the right edge of the column.
fn is_numeric(dtype: &DataType) -> bool {
    dtype.is_primitive_numeric() || matches!(dtype, DataType::Decimal(_, _))
}

pub fn ui(frame: &mut Frame, app: &mut App, area: Rect) {
    let theme = app.theme;

    if matches!(app.mode, Mode::Plot) {
        render_plot(frame, app, theme, area);
        return;
    }

    if matches!(app.mode, Mode::ColumnsView) {
        render_columns_view(frame, app, theme, area);
        return;
    }

    let chunks = Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    // The row card takes the right part of the table's area when the pane is wide
    // enough; otherwise it is drawn over the table while it has the keys.
    let card_side = match app.row_card {
        Some(_) => crate::row_card::side_split(chunks[0]),
        None => None,
    };
    let table_area = card_side.map_or(chunks[0], |(table, _)| table);

    // 2 borders + 1 header row + 1 header bottom-margin = 4 rows of overhead.
    let page_h = (table_area.height.saturating_sub(4)) as usize;
    let total_rows = app.view.height();
    let selected = app.state.selected().unwrap_or(0);

    // Scroll the viewport to keep `selected` visible.
    if selected < app.viewport.row {
        app.viewport.row = selected;
    } else if page_h > 0 && selected >= app.viewport.row + page_h {
        app.viewport.row = selected.saturating_sub(page_h - 1);
    }
    // Don't let the offset run past the last page.
    app.viewport.row = app
        .viewport
        .row
        .min(total_rows.saturating_sub(page_h.max(1)));

    let slice_len = page_h.min(total_rows.saturating_sub(app.viewport.row));
    let visible_view = app.view.slice(app.viewport.row as i64, slice_len);

    // Horizontal windowing: only pass columns that fit the terminal width to ratatui.
    // 2 border chars; column spacing of 1 between every pair of adjacent columns.
    let available_w = table_area.width.saturating_sub(2) as usize;
    app.viewport.width = available_w as u16;
    let selected_col = app.state.selected_column().unwrap_or(0);

    // The pinned columns are drawn first and stay; the others scroll in what is left.
    // `viewport.col` counts over the scrolling columns. When the pinned block would
    // leave no room for another column, the pins are ignored for this frame, so the
    // table can still be scrolled.
    let pinned_w: usize = app
        .layout
        .pinned
        .iter()
        .map(|&c| app.column_widths[c] as usize + 1)
        .sum();
    let use_pins = !app.layout.pinned.is_empty()
        && !app.layout.scrolling().is_empty()
        && pinned_w + config::MIN_COLUMN_WIDTH as usize <= available_w;
    let (pinned, scrolling): (Vec<usize>, Vec<usize>) = if use_pins {
        (app.layout.pinned.clone(), app.layout.scrolling().to_vec())
    } else {
        (Vec::new(), app.layout.display().to_vec())
    };
    let scroll_w = available_w - if use_pins { pinned_w } else { 0 };
    let scroll_widths: Vec<u16> = scrolling.iter().map(|&c| app.column_widths[c]).collect();

    // Scroll to keep the cursor's column visible, when it is one of the scrolling ones.
    if let Some(at) = scrolling.iter().position(|&c| c == selected_col) {
        if at < app.viewport.col {
            app.viewport.col = at;
        } else {
            let vis = count_visible_from(&scroll_widths, app.viewport.col, scroll_w);
            if at >= app.viewport.col + vis {
                app.viewport.col = at.saturating_sub(vis.saturating_sub(1));
            }
        }
    }
    app.viewport.col = app.viewport.col.min(scrolling.len().saturating_sub(1));

    let vis_count = count_visible_from(&scroll_widths, app.viewport.col, scroll_w);
    let mut vis_cols = pinned.clone();
    vis_cols.extend(scrolling.iter().skip(app.viewport.col).take(vis_count));
    // The column after the last whole one is drawn too, cut at the edge, when a few
    // cells are left: a wide table then fills the pane and shows what comes next.
    let next = scrolling.get(app.viewport.col + vis_count).copied();

    // Where each column lands, for the mouse: inside the border, one cell apart,
    // the last one cut at the right edge — the same arithmetic as `count_visible_from`.
    let right = table_area.right().saturating_sub(1);
    let mut x = table_area.x + 1;
    let mut columns = Vec::with_capacity(vis_cols.len() + 1);
    for &i in &vis_cols {
        if x >= right {
            break;
        }
        let end = x.saturating_add(app.column_widths[i]).min(right);
        columns.push((x, end, i));
        x = end + 1;
    }
    if let Some(next) = next.filter(|_| columns.len() == vis_cols.len()) {
        if right.saturating_sub(x) >= config::MIN_PARTIAL_COLUMN_WIDTH {
            columns.push((x, right, next));
        }
    }
    // What is drawn, and how wide each column is on screen.
    let vis_cols: Vec<usize> = columns.iter().map(|c| c.2).collect();
    let vis_widths: Vec<u16> = columns.iter().map(|c| c.1 - c.0).collect();
    app.table_layout = crate::app::TableLayout {
        area: table_area,
        columns,
        rows: slice_len,
    };

    // Pre-cast only the visible columns to String series.
    let all_columns = visible_view.get_columns();
    let numeric: Vec<bool> = vis_cols
        .iter()
        .map(|&i| all_columns.get(i).is_some_and(|c| is_numeric(c.dtype())))
        .collect();

    // The name of a number column sits at the right too, above its digits.
    let header_cells = Row::new(vis_cols.iter().zip(&numeric).zip(&vis_widths).map(
        |((&i, &numeric), &width)| {
            let label = app.header_label(i);
            let fits = label.chars().count() <= width as usize;
            let line = Line::from(label);
            Cell::from(if numeric && fits {
                line.right_aligned()
            } else {
                line
            })
            .style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
        },
    ))
    .style(Style::default().bg(theme.bg_alt));
    let str_columns: Vec<Option<Series>> = vis_cols
        .iter()
        .map(|&i| {
            all_columns
                .get(i)
                .map(|col| col.as_materialized_series())
                .and_then(|s| s.cast(&DataType::String).ok())
        })
        .collect();

    let selection = app.selection();
    let selection_bg = selection_color(theme);
    let rows: Vec<Row> = (0..slice_len)
        .map(|i| {
            let abs_row = app.viewport.row + i;
            let bg = if abs_row % 2 == 0 {
                theme.bg
            } else {
                theme.bg_alt
            };
            Row::new(
                str_columns
                    .iter()
                    .zip(vis_widths.iter().zip(&numeric))
                    .map(|(s, (&width, &numeric))| {
                        let opt = s
                            .as_ref()
                            .and_then(|series| series.str().ok())
                            .and_then(|ca| ca.get(i));
                        format_cell(opt, theme, numeric, width as usize)
                    })
                    .collect::<Vec<Cell>>(),
            )
            .style(Style::default().bg(bg).fg(theme.fg))
        })
        .collect();

    let widths: Vec<Constraint> = vis_widths
        .iter()
        .map(|&width| Constraint::Length(width))
        .collect();

    let table = Table::new(rows, widths)
        .header(header_cells.bottom_margin(1))
        .block(
            Block::default()
                .title(format!(" {} ", app.file_path))
                .title_style(
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                )
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border_idle))
                .style(Style::default().bg(theme.bg)),
        )
        // The shades of the cursor's row and column are drawn over the cells: with a
        // selection they would wipe its colour from that row and blur its outline.
        .row_highlight_style(match selection {
            Some(_) => Style::default(),
            None => Style::default().bg(theme.bg_alt),
        })
        .column_highlight_style(match selection {
            Some(_) => Style::default(),
            None => Style::default().bg(theme.bg_sel),
        })
        .cell_highlight_style(
            Style::default()
                .bg(theme.accent)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        );

    let bar = match app.mode {
        // The card has the keys, and the line still says where the table stands.
        Mode::Normal | Mode::RowCard => Paragraph::new(normal_status(app, theme)),
        _ => {
            let (bar_text, bar_style) = get_bar(app, theme);
            Paragraph::new(bar_text).style(bar_style)
        }
    };

    // Render with a temporary state. Column index is relative to the visible window.
    let mut render_state = ratatui::widgets::TableState::default();
    render_state.select(Some(selected.saturating_sub(app.viewport.row)));
    render_state.select_column(vis_cols.iter().position(|&c| c == selected_col));
    frame.render_stateful_widget(table, table_area, &mut render_state);

    // The column's shade stops at the last row: below it the table is empty.
    {
        let layout = &app.table_layout;
        let first_empty = layout.area.y + 3 + layout.rows as u16;
        let inner_bottom = layout.area.bottom().saturating_sub(1);
        let buffer = frame.buffer_mut();
        for y in first_empty..inner_bottom {
            for x in layout.area.x + 1..layout.area.right().saturating_sub(1) {
                if let Some(cell) = buffer.cell_mut((x, y)) {
                    cell.set_bg(theme.bg);
                }
            }
        }
    }

    // A line after the pinned columns, on the gap before the first scrolling one.
    if use_pins {
        if let Some(&(_, x, _)) = app.table_layout.columns.get(pinned.len() - 1) {
            let layout = &app.table_layout;
            let last_y = layout.area.y + 3 + layout.rows as u16;
            let buffer = frame.buffer_mut();
            for y in layout.area.y + 1..last_y {
                if let Some(cell) = buffer.cell_mut((x, y)) {
                    cell.set_symbol("│").set_fg(theme.border_idle);
                }
            }
        }
    }

    // The selected block is painted over the finished table as one rectangle, the gaps
    // between its columns included, so it reads as a block and not as stripes. The
    // cursor's cell keeps its own colour and marks the corner that moves.
    if let Some((r0, r1, _, _)) = selection {
        let selected_columns = app.selection_columns();
        let layout = &app.table_layout;
        let mut span = layout
            .columns
            .iter()
            .filter(|(_, _, col)| selected_columns.contains(col));
        if let Some(&(from, mut to, _)) = span.next() {
            if let Some(&(_, last_to, _)) = span.next_back() {
                to = last_to;
            }
            let cursor_x = layout
                .columns
                .iter()
                .find(|(_, _, col)| *col == selected_col)
                .map_or(0..0, |&(from, to, _)| from..to);
            let buffer = frame.buffer_mut();
            for i in 0..layout.rows {
                let abs_row = app.viewport.row + i;
                if !(r0..=r1).contains(&abs_row) {
                    continue;
                }
                let y = layout.area.y + 3 + i as u16;
                for x in from..to {
                    if abs_row == selected && cursor_x.contains(&x) {
                        continue;
                    }
                    if let Some(cell) = buffer.cell_mut((x, y)) {
                        cell.set_bg(selection_bg);
                    }
                }
            }
        }
    }
    frame.render_widget(bar, chunks[1]);
    frame.render_widget(
        Paragraph::new(shortcut_bar(app, theme, chunks[2].width)),
        chunks[2],
    );

    if app.show_stats {
        render_stats_popup(frame, app, theme);
    }

    if app.show_help {
        render_help_popup(frame, app, theme);
    }

    if matches!(app.mode, Mode::UniqueValues) {
        render_unique_values_popup(frame, app, theme);
    }

    if let Some(mut card) = app.row_card.take() {
        let focused = app.mode == Mode::RowCard;
        // Beside the table, or over it while it has the keys.
        let place = match card_side {
            Some((_, side)) => Some(side),
            None if focused => Some(centered_rect(80, 90, chunks[0])),
            None => None,
        };
        card.popup = card_side.is_none();
        if let Some(place) = place {
            let title = format!(
                "Row {}/{}",
                app.state.selected().map_or(0, |r| r + 1),
                app.view.height()
            );
            card.render(
                frame,
                theme,
                place,
                focused,
                title,
                &app.headers,
                &app.layout,
                &app.row_values(),
                app.state.selected_column(),
            );
        }
        app.row_card = Some(card);
    }

    if let Some(view) = app.value_view.as_mut() {
        view.render(frame, theme, area);
    }

    if let Some(keys) = app.map_keys.as_mut() {
        keys.render(frame, theme, area);
    }

    if app.mode == Mode::ThemePicker {
        if let Some(ref picker) = app.picker {
            crate::theme_picker::render_picker(frame, area, picker, app.theme);
        }
    }
}

/// Background of a selected block: the accent mixed into the background, so the block
/// is one clear tint on plain and striped rows alike and the text keeps its colour.
/// A theme without true colours falls back to its selection shade.
pub(crate) fn selection_color(theme: &Theme) -> Color {
    match (theme.accent, theme.bg) {
        (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) => {
            let mix = |a: u8, b: u8| ((a as u16 * 3 + b as u16 * 7) / 10) as u8;
            Color::Rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
        }
        _ => theme.bg_sel,
    }
}

/// Returns the number of columns that fit within `available_w` terminal cells
/// starting from column index `start`. Columns are separated by 1 spacing cell
/// except before the first column. Always returns at least 1.
fn count_visible_from(column_widths: &[u16], start: usize, available_w: usize) -> usize {
    let mut used = 0usize;
    let mut count = 0usize;
    for i in start..column_widths.len() {
        let w = column_widths.get(i).copied().unwrap_or(15) as usize;
        let needed = if count == 0 { w } else { w + 1 }; // +1 column spacing
        if used + needed > available_w && count > 0 {
            break;
        }
        used += needed;
        count += 1;
    }
    count.max(1)
}

fn render_stats_popup(frame: &mut Frame, app: &mut App, theme: &Theme) {
    let col = app
        .state
        .selected_column()
        .unwrap_or(0)
        .min(app.headers.len().saturating_sub(1));
    let stats = app.get_or_compute_stats(col);
    let name = app.headers.get(col).cloned().unwrap_or_default();
    let group = |n: usize| crate::app::group_digits(&n.to_string());
    let mut lines: Vec<(&str, String)> = vec![
        ("Rows", group(stats.count)),
        ("Empty", group(stats.empty)),
        ("Distinct", group(stats.distinct)),
        ("", String::new()),
        ("Min", stats.min.clone()),
    ];
    if stats.numeric {
        lines.extend(stats.percentiles.iter().map(|(p, v)| (*p, v.clone())));
        lines.push(("Max", stats.max.clone()));
        lines.push(("", String::new()));
        lines.push(("Mean", stat_text(stats.mean, false)));
        lines.push(("Sum", stat_text(stats.sum, stats.integer)));
    } else {
        lines.push(("Max", stats.max.clone()));
        if let Some((top, n)) = &stats.top {
            lines.push(("", String::new()));
            lines.push(("Most common", format!("{} ({})", top, group(*n))));
        }
    }
    // Sized to what it holds: names at the left, values at the right edge.
    let name_w = lines
        .iter()
        .map(|(l, _)| l.chars().count())
        .max()
        .unwrap_or(0);
    let frame_area = frame.area();
    let max_value_w = (frame_area.width as usize).saturating_sub(name_w + 8);
    let value_w = lines
        .iter()
        .map(|(_, v)| v.chars().count())
        .max()
        .unwrap_or(0)
        .min(max_value_w);
    let width = (name_w + 3 + value_w + 4).max(name.chars().count() + 6) as u16;
    let height = lines.len() as u16 + 2;
    let area = Rect {
        x: frame_area.x + frame_area.width.saturating_sub(width) / 2,
        y: frame_area.y + frame_area.height.saturating_sub(height) / 2,
        width: width.min(frame_area.width),
        height: height.min(frame_area.height),
    };
    frame.render_widget(Clear, area);
    let inner = (area.width as usize).saturating_sub(4);
    let text: Vec<Line> = lines
        .iter()
        .map(|(label, v)| {
            let v = fit_text(v, inner.saturating_sub(name_w + 1));
            let pad = inner.saturating_sub(name_w + v.chars().count());
            Line::from(vec![
                Span::styled(
                    format!(" {:<name_w$}", label),
                    Style::default().fg(theme.fg_dim),
                ),
                Span::raw(" ".repeat(pad)),
                Span::styled(format!("{v} "), Style::default().fg(theme.fg)),
            ])
        })
        .collect();
    let popup = Paragraph::new(text)
        .block(
            Block::default()
                .title(format!(" {} ", fit_text(&name, inner)))
                .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.info)),
        )
        .style(Style::default().bg(theme.bg_alt).fg(theme.fg));
    frame.render_widget(popup, area);
}

fn render_help_popup(frame: &mut Frame, app: &mut App, theme: &Theme) {
    let area = centered_rect(55, 80, frame.area());
    frame.render_widget(Clear, area);
    let text = help_text(theme);
    let total_lines = text.lines.len() as u16;
    let visible_lines = area.height.saturating_sub(2); // subtract top+bottom borders
    app.help_scroll = app
        .help_scroll
        .min(total_lines.saturating_sub(visible_lines));
    let popup = Paragraph::new(text)
        .block(
            Block::default()
                .title(" Help — j/k to scroll · ? or Esc to close ")
                .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.info)),
        )
        .style(Style::default().bg(theme.bg_alt).fg(theme.fg))
        .scroll((app.help_scroll, 0));
    frame.render_widget(popup, area);
}

/// The keys of the table: always the same ones in the same places, whatever is
/// filtered, sorted or searched (the keys that clear those are named beside them in
/// the status line). When the pane is too narrow, the least used keys are left out
/// first (the number is the rank: lower goes first), and the rest keep their order.
fn normal_bar<'a>(theme: &Theme, width: u16) -> Line<'a> {
    const BASE: &[(&str, &str, u8)] = &[
        ("/", "Search", 9),
        ("f", "Filter", 9),
        ("s", "Sort", 8),
        ("b", "Group-by", 3),
        ("p", "Plot", 2),
        ("i", "Inspector", 4),
        ("u", "Unique", 8),
        ("y", "Copy", 7),
        ("w", "Export", 5),
        ("?", "Help", 10),
        ("q", "Quit", 10),
    ];

    let key_style = Style::default()
        .bg(theme.accent)
        .fg(theme.bg)
        .add_modifier(Modifier::BOLD);
    let label = Style::default().bg(theme.bg_alt).fg(theme.fg_dim);
    let gap = Style::default().bg(theme.bg_alt);
    let item_width =
        |(key, action): &(&str, &str)| key.chars().count() + action.chars().count() + 6;
    let push = |spans: &mut Vec<Span<'a>>, (key, action): &(&str, &str)| {
        spans.push(Span::styled(format!(" {} ", key), key_style));
        spans.push(Span::styled(format!(" {} ", action), label));
        spans.push(Span::styled("  ", gap));
    };

    let room = width as usize;
    let mut kept: Vec<(&str, &str, u8)> = BASE.to_vec();
    let total = |items: &[(&str, &str, u8)]| -> usize {
        items.iter().map(|&(k, a, _)| item_width(&(k, a))).sum()
    };
    while total(&kept) > room && !kept.is_empty() {
        let lowest = (0..kept.len()).min_by_key(|&i| kept[i].2).unwrap_or(0);
        kept.remove(lowest);
    }
    let mut spans = Vec::new();
    for &(key, action, _) in &kept {
        push(&mut spans, &(key, action));
    }
    Line::from(spans).style(Style::default().bg(theme.bg_alt))
}

fn shortcut_bar<'a>(app: &App, theme: &Theme, width: u16) -> Line<'a> {
    if let Some(ref status) = app.status {
        // '✗' marks a failure; anything else is a confirmation.
        let fg = if status.contains('✗') {
            theme.error
        } else {
            theme.success
        };
        return Line::from(Span::styled(
            status.clone(),
            Style::default()
                .bg(fg)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        ))
        .style(Style::default().bg(theme.bg_alt));
    }

    // (primary, secondary) — primary keys are highlighted in blue, secondary in grey.
    // Secondary = always-valid base shortcuts not already shown in primary.
    type Shortcuts = &'static [(&'static str, &'static str)];
    let (primary, secondary): (Shortcuts, Shortcuts) = match app.mode {
        Mode::Normal => return normal_bar(theme, width),
        Mode::Search => (&[("Enter", "Jump"), ("Esc", "Cancel")], &[]),
        Mode::Filter => (&[("Enter", "Confirm"), ("Esc", "Cancel")], &[]),
        Mode::Export => (&[("Enter", "Write"), ("Esc", "Cancel")], &[]),
        Mode::PlotPickY => (
            &[
                ("← →", "Navigate"),
                ("Space", "Toggle Y"),
                ("2", "Toggle P2"),
                ("Enter", "Pick X axis"),
                ("i", "Plot with index"),
                ("Esc", "Cancel"),
            ],
            &[],
        ),
        Mode::PlotPickX => (
            &[("← →", "Navigate"), ("Enter", "Confirm"), ("Esc", "Back")],
            &[],
        ),
        // render_plot() returns early in ui() and renders its own status bar.
        Mode::Plot => unreachable!("shortcut_bar is not called in Plot mode"),
        Mode::ThemePicker => (
            &[("j / k", "Navigate"), ("Enter", "Keep"), ("Esc", "Cancel")],
            &[],
        ),
        Mode::MapKeys if app.map_keys.as_ref().is_some_and(|k| k.searching) => (
            &[("Tab", "Tick"), ("Enter", "Keep"), ("Esc", "Clear")][..],
            &[][..],
        ),
        Mode::MapKeys => (
            &[
                ("Enter", "Values of the key"),
                ("c", "As a column"),
                ("Space", "Tick"),
                ("a", "All"),
                ("/", "Narrow"),
                ("Esc", "Close"),
            ][..],
            &[][..],
        ),
        Mode::RowCard if app.row_card.as_ref().is_some_and(|c| c.searching) => {
            (&[("Enter", "Keep"), ("Esc", "Clear")][..], &[][..])
        }
        Mode::RowCard => (
            &[
                ("j / k", "Move"),
                ("/", "Narrow"),
                ("Enter", "Go to column"),
                ("l", "Open value"),
                ("y", "Copy"),
                ("Esc", "Table"),
                ("K", "Close"),
            ][..],
            &[][..],
        ),
        Mode::ValueView => match app.value_view.as_ref() {
            Some(v) if v.searching => (&[("Enter", "Keep"), ("Esc", "Clear")][..], &[][..]),
            Some(v) if v.map => (
                &[
                    ("j / k", "Move"),
                    ("/", "Narrow"),
                    ("y", "Copy this"),
                    ("Y", "Copy all"),
                    ("c", "As a column"),
                    ("Esc", "Close"),
                ][..],
                &[][..],
            ),
            Some(v) if v.structured => (
                &[
                    ("j / k", "Move"),
                    ("/", "Narrow"),
                    ("y", "Copy this"),
                    ("Y", "Copy all"),
                    ("Esc", "Close"),
                ][..],
                &[][..],
            ),
            _ => (
                &[("j / k", "Scroll"), ("y", "Copy"), ("Esc", "Close")][..],
                &[][..],
            ),
        },
        Mode::ColumnsView => {
            if app.columns_view.searching {
                (
                    &[
                        ("type", "Search"),
                        ("↑ ↓", "Navigate"),
                        ("Enter", "Jump to column"),
                        ("Tab", "Hide or show"),
                        ("Esc", "Exit search"),
                    ][..],
                    &[][..],
                )
            } else {
                (
                    &[
                        ("/", "Search"),
                        ("j / k", "Navigate"),
                        ("Enter", "Jump to column"),
                        ("Space", "Hide or show"),
                        ("!", "Pin"),
                        ("Esc / i", "Close"),
                    ][..],
                    &[][..],
                )
            }
        }
        Mode::UniqueValues => {
            if app.unique_values.searching {
                (
                    &[
                        ("type", "Search"),
                        ("↑ ↓", "Navigate"),
                        ("Tab", "Tick"),
                        ("Enter", "Apply filter"),
                        ("Esc", "Exit search"),
                    ][..],
                    &[][..],
                )
            } else {
                (
                    &[
                        ("/", "Search"),
                        ("j / k", "Navigate"),
                        ("Space", "Tick"),
                        ("a", "All"),
                        ("m", "Sum a column"),
                        ("C", "Copy as SQL"),
                        ("Enter", "Apply filter"),
                        ("Esc", "Close"),
                    ][..],
                    &[][..],
                )
            }
        }
    };

    let primary_key = Style::default()
        .bg(theme.accent)
        .fg(theme.bg)
        .add_modifier(Modifier::BOLD);
    let secondary_key = Style::default()
        .bg(theme.border_idle)
        .fg(theme.bg)
        .add_modifier(Modifier::BOLD);
    let label = Style::default().bg(theme.bg_alt).fg(theme.fg_dim);
    let gap = Style::default().bg(theme.bg_alt);
    let sep = Style::default().bg(theme.bg_alt).fg(theme.border_idle);

    let mut spans = Vec::new();

    for (key, action) in primary {
        spans.push(Span::styled(format!(" {} ", key), primary_key));
        spans.push(Span::styled(format!(" {} ", action), label));
        spans.push(Span::styled("  ", gap));
    }

    if !primary.is_empty() && !secondary.is_empty() {
        spans.push(Span::styled(" │ ", sep));
    }

    for (key, action) in secondary {
        spans.push(Span::styled(format!(" {} ", key), secondary_key));
        spans.push(Span::styled(format!(" {} ", action), label));
        spans.push(Span::styled("  ", gap));
    }

    Line::from(spans).style(Style::default().bg(theme.bg_alt))
}

/// The table's status line, in one shape whatever is active: where the cursor is
/// first, always in the same place, then what shapes the view (group-by, search,
/// filters, sort), each in its own colour. The file is named in the table's title and
/// the keys in the bar below, so neither is repeated here.
fn normal_status<'a>(app: &App, theme: &Theme) -> Line<'a> {
    let base = Style::default().bg(theme.bg_alt);
    let dim = base.fg(theme.fg_dim);
    let sep = base.fg(theme.border_idle);
    let row = app
        .state
        .selected()
        .map_or(0, |i| i.saturating_add(1).min(app.view.height()));
    let mut spans = vec![Span::styled(
        format!(
            " Row {}/{} | {}",
            row,
            app.view.height(),
            app.column_counter()
        ),
        dim,
    )];
    // A part, and the key that undoes it, dimmed after it.
    let mut part = |text: String, fg: Color, keys: &str| {
        spans.push(Span::styled(" | ", sep));
        spans.push(Span::styled(text, base.fg(fg)));
        if !keys.is_empty() {
            spans.push(Span::styled(format!(" · {}", keys), dim));
        }
    };

    if app.groupby.active {
        let keys = app
            .groupby
            .saved_headers
            .iter()
            .enumerate()
            .filter(|(i, _)| app.groupby.keys.contains(i))
            .map(|(_, h)| h.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let mut aggs: Vec<(usize, &AggFunc)> =
            app.groupby.aggs.iter().map(|(i, f)| (*i, f)).collect();
        aggs.sort_by_key(|(i, _)| *i);
        let aggs = aggs
            .iter()
            .map(|(i, func)| {
                let sym = match func {
                    AggFunc::Sum => "Σ",
                    AggFunc::Mean => "μ",
                    AggFunc::Count => "#",
                    AggFunc::Min => "↓",
                    AggFunc::Max => "↑",
                };
                format!("{}[{}]", app.groupby.saved_headers[*i], sym)
            })
            .collect::<Vec<_>>()
            .join(" ");
        part(
            format!("◆ Grouped by {} · {}", keys, aggs),
            theme.warn,
            "B clears",
        );
    } else if !app.groupby.keys.is_empty() {
        let keys = app
            .groupby
            .keys
            .iter()
            .map(|&i| app.headers[i].as_str())
            .collect::<Vec<_>>()
            .join(", ");
        part(
            format!("Group by {}", keys),
            theme.warn,
            "b toggles a key · a picks the summary · B runs",
        );
    }
    if !app.search.results.is_empty() {
        part(
            format!(
                "Search {}/{} \"{}\"",
                app.search.cursor + 1,
                app.search.results.len(),
                app.search.query
            ),
            theme.info,
            "n / N next and previous · Esc ends",
        );
    }
    if !app.filter.filters.is_empty() {
        let filters = app
            .filter
            .filters
            .iter()
            .map(|(col, q)| format!("{}: {}", col, crate::app::filter_label(q)))
            .collect::<Vec<_>>()
            .join(" · ");
        part(format!("Filter {}", filters), theme.info, "F clears");
    }
    if let Some(ref err) = app.sort.error {
        part(format!("Sort error: {}", err), theme.error, "S clears");
    } else if !app.sort.sorts.is_empty() {
        let sorts = app
            .sort
            .sorts
            .iter()
            .map(|(col, dir)| {
                let name = app.headers.get(*col).map_or("?", |h| h.as_str());
                let arrow = if matches!(dir, SortDirection::Descending) {
                    "▼"
                } else {
                    "▲"
                };
                format!("{}{}", name, arrow)
            })
            .collect::<Vec<_>>()
            .join(" → ");
        part(format!("Sort: {}", sorts), theme.info, "S clears");
    }

    Line::from(spans).style(base)
}

/// The column the filter being typed applies to.
fn filter_column(app: &App) -> &str {
    app.filter
        .col
        .or_else(|| app.state.selected_column())
        .and_then(|c| app.headers.get(c))
        .map_or("", |h| h.as_str())
}

fn get_bar(app: &App, theme: &Theme) -> (String, Style) {
    match app.mode {
        Mode::PlotPickY => {
            let p1 = if app.plot.y_cols.is_empty() {
                "none".to_string()
            } else {
                app.plot
                    .y_cols
                    .iter()
                    .map(|&i| app.headers[i].as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let p2 = if app.plot.y2_cols.is_empty() {
                "none".to_string()
            } else {
                app.plot
                    .y2_cols
                    .iter()
                    .map(|&i| app.headers[i].as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            (
                format!(
                    " P1: [{}]  P2: [{}]  —  Space p1 · 2 p2 · ←/→ navigate · i index · Enter pick X · Esc cancel ",
                    p1, p2
                ),
                Style::default()
                    .bg(theme.info)
                    .fg(theme.bg)
                    .add_modifier(Modifier::BOLD),
            )
        }
        Mode::PlotPickX => {
            let y_names = app
                .plot
                .y_cols
                .iter()
                .map(|&i| app.headers[i].as_str())
                .collect::<Vec<_>>()
                .join(", ");
            (
                format!(
                    " Y: [{}]  —  navigate to X column and press Enter  (Esc to go back) ",
                    y_names
                ),
                Style::default()
                    .bg(theme.info)
                    .fg(theme.bg)
                    .add_modifier(Modifier::BOLD),
            )
        }
        // render_plot() returns early in ui() and renders its own status bar.
        Mode::Plot => unreachable!("get_bar is not called in Plot mode"),
        Mode::MapKeys => (
            format!(
                " Keys of {} ",
                app.map_keys.as_ref().map_or("", |k| k.name.as_str())
            ),
            Style::default()
                .bg(theme.info)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::ValueView => (
            format!(
                " Value: {} ",
                app.value_view.as_ref().map_or("", |v| v.title.as_str())
            ),
            Style::default()
                .bg(theme.info)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::ThemePicker => (
            format!(" Theme: {} ", app.theme.name),
            Style::default()
                .bg(theme.accent)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::UniqueValues => (
            {
                let col = app
                    .headers
                    .get(app.unique_values.col)
                    .map_or("", |s| s.as_str());
                format!(" Values of {} ", col)
            },
            Style::default()
                .bg(theme.info)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::ColumnsView => (
            format!(" Columns · {} ", app.column_counter()),
            Style::default()
                .bg(theme.success)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        ),
        // The search looks in the cursor's column: say which, and how many rows match,
        // while typing, so Enter on no match is not a silent nothing.
        Mode::Search => {
            let column = app
                .state
                .selected_column()
                .and_then(|c| app.headers.get(c))
                .map_or("", |h| h.as_str());
            let found = match app.search.results.len() {
                _ if app.search.query.is_empty() => String::new(),
                0 => "no match".to_string(),
                1 => "1 row".to_string(),
                n => format!("{} rows", n),
            };
            (
                format!(" /{}_   in {}   {} ", app.search.query, column, found),
                Style::default()
                    .bg(if found == "no match" {
                        theme.error
                    } else {
                        theme.warn
                    })
                    .fg(theme.bg)
                    .add_modifier(Modifier::BOLD),
            )
        }
        Mode::Filter => {
            if let Some(ref err) = app.filter.error {
                (
                    format!(
                        " Filter {}: {}_ — {} ",
                        filter_column(app),
                        app.filter.query,
                        err
                    ),
                    Style::default()
                        .bg(theme.error)
                        .fg(theme.bg)
                        .add_modifier(Modifier::BOLD),
                )
            } else if app.filter.query.is_empty() {
                (
                    format!(
                        " Filter {}: _   (a text, or > < >= <= = != and a number; or paste a list) ",
                        filter_column(app),
                    ),
                    Style::default()
                        .bg(theme.info)
                        .fg(theme.bg)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                // How many rows the filter keeps, as it is typed: the table under the
                // prompt already shows them. A long pasted list is counted, not spelled out.
                let found = match app.view.height() {
                    0 => "no match".to_string(),
                    1 => "1 row".to_string(),
                    n => format!("{} rows", crate::app::group_digits(&n.to_string())),
                };
                (
                    format!(
                        " Filter {}: {}_   {} ",
                        filter_column(app),
                        crate::app::filter_label(&app.filter.query),
                        found
                    ),
                    Style::default()
                        .bg(if found == "no match" {
                            theme.error
                        } else {
                            theme.info
                        })
                        .fg(theme.bg)
                        .add_modifier(Modifier::BOLD),
                )
            }
        }
        Mode::Export => {
            // Resolving each frame is a `stat` per keystroke, which is free at typing
            // speed and puts every warning where the decision is made, not after Enter.
            let resolved = crate::export::resolve_path(&app.export_path);
            // The two cases differ only in text and severity, so the style is built once.
            let (text, warn) = match resolved.filter(|p| p.exists()) {
                Some(existing) => (
                    format!(
                        " w {}_ — ⚠ overwrites {} ",
                        app.export_path,
                        existing.display()
                    ),
                    true,
                ),
                None => (
                    format!(
                        " w {}_ (writes CSV; .csv added if missing) ",
                        app.export_path
                    ),
                    false,
                ),
            };
            (
                text,
                Style::default()
                    .bg(if warn { theme.warn } else { theme.info })
                    .fg(theme.bg)
                    .add_modifier(Modifier::BOLD),
            )
        }
        // Drawn by `normal_status`.
        Mode::Normal | Mode::RowCard => (String::new(), Style::default().bg(theme.bg_alt)),
    }
}

fn help_text(theme: &Theme) -> Text<'static> {
    let section = |title: &'static str| {
        Line::from(vec![
            Span::raw(" "),
            Span::styled(
                title,
                Style::default().fg(theme.info).add_modifier(Modifier::BOLD),
            ),
        ])
    };
    let key = |k: &'static str, desc: &'static str| {
        Line::from(vec![
            Span::styled(format!("  {:<14}", k), Style::default().fg(theme.accent)),
            Span::styled(desc, Style::default().fg(theme.fg)),
        ])
    };
    Text::from(vec![
        Line::raw(""),
        section("Navigation"),
        key("j / ↓", "Move down"),
        key("k / ↑", "Move up"),
        key("h / ←", "Move left"),
        key("l / →", "Move right"),
        key("Tab / S-Tab", "Next / previous column"),
        key("g / Home", "First row"),
        key("G / End", "Last row"),
        key("PageDown", "Scroll down 20 rows"),
        key("PageUp", "Scroll up 20 rows"),
        key("0 / $", "First / last column"),
        Line::raw(""),
        section("Wide tables"),
        key("H", "Hide this column"),
        key("!", "Pin this column to the left, or unpin it"),
        key("i", "Every column: Enter goes to one, Space hides or shows"),
        key("", "  it, ! pins it, / searches by name"),
        key("K", "Row card: this row as a list of column and value"),
        key(
            "",
            "  there: / narrows, Enter goes to the column, l opens the value",
        ),
        key("Enter", "The whole value of this cell"),
        Line::raw(""),
        section("Maps (columns of key and value)"),
        key(
            "Enter",
            "One map: a line per key; / narrows, c makes a key a column",
        ),
        key(
            "u",
            "Every map of the column: its keys, with the share of rows",
        ),
        key(
            "",
            "  that have each; Enter opens a key's values to tick and",
        ),
        key("", "  filter by, Space ticks keys, c makes them columns"),
        Line::raw(""),
        section("Search"),
        key("/", "Enter search mode"),
        key("Enter", "Jump to first match"),
        key("n / N", "Next / previous match"),
        key("Esc", "Exit search"),
        Line::raw(""),
        section("Filter"),
        key("f", "Enter filter mode (current column)"),
        key("Enter", "Apply filter"),
        key("F", "Clear all filters"),
        key("*", "Keep the rows with the value under the cursor"),
        key("", "  with a selection: any value of the selected rows"),
        key(
            "paste",
            "A list (one per line, or ('a', 'b')): filter by it",
        ),
        key("Esc", "Discard input"),
        key("", "  >, <, >=, <=, !=, = for numeric columns"),
        Line::raw(""),
        section("Sort"),
        key("s", "Add/cycle sort on column  (▲ → ▼ → off)"),
        key("S", "Clear all sorts"),
        Line::raw(""),
        section("Export"),
        key("w", "Write the current view to a CSV file"),
        key("Enter", "Write  |  Esc  Cancel"),
        key("", "  exports rows as filtered / sorted / grouped"),
        Line::raw(""),
        section("Group By"),
        key("b", "Toggle group-by key [K]"),
        key("a", "Cycle aggregation  [Σ μ # ↓ ↑]"),
        key("B", "Execute / clear group-by"),
        Line::raw(""),
        section("Plot"),
        key("p", "Mark column as Y, enter pick-Y mode"),
        key("←/→ h/l", "Navigate columns (pick-Y / pick-X)"),
        key("Space", "Toggle Y column (pick-Y)"),
        key("2", "Toggle column into panel 2 (dual-panel mode)"),
        key("Enter", "pick-Y: advance to pick-X  |  pick-X: show chart"),
        key("i", "Plot against row index (skip pick-X)"),
        key(
            "t",
            "Cycle chart type (line → bar → histogram; line ↔ bar for multi-Y)",
        ),
        key("Esc / p", "Close chart"),
        Line::raw(""),
        section("Theme"),
        key(
            "T",
            "Open theme picker (Enter keeps it for light or dark mode)",
        ),
        key("j / k", "Navigate themes (live preview)"),
        key("Enter", "Keep selected theme (saved to disk)"),
        key("Esc", "Cancel — restore previous theme"),
        Line::raw(""),
        section("Tabs"),
        key("[ / ]", "Previous / next tab (a click on a tab shows it)"),
        key("P", "Pin this tab: new tables leave it alone"),
        key("R", "Rename this tab"),
        key(
            "D",
            "Compare the column with another tab: o only here, b both",
        ),
        key("q", "Close this tab (the last one quits); not a pinned tab"),
        key("Q", "Quit, with every tab"),
        key("", "  more tables arrive with `cuadro ctl open`"),
        Line::raw(""),
        section("Mouse"),
        key("Wheel", "Scroll rows (Shift: columns)"),
        key("Click", "Go to the cell"),
        key("Double click", "The whole value of the cell"),
        key("Drag", "Select a block of cells (y copies it)"),
        key("Click header", "Unique values of that column"),
        key("", "  click a value to tick it, then OK"),
        key("Right-click", "On a header: sort by that column"),
        Line::raw(""),
        section("Other"),
        key("u", "Unique values popup (searchable, Enter to filter)"),
        key(
            "",
            "  with each value's share of the rows; m sums a column too",
        ),
        key("", "  C copies the ticked values as a SQL list"),
        key(
            "",
            "  Space ticks values, a ticks all: Enter keeps the ticked",
        ),
        key(
            "",
            "  Again on a filtered column: its kept values show ticked",
        ),
        key("i", "Column Inspector (schema + stats)"),
        key("_", "Autofit column width (again: reset)"),
        key("=", "Fit all columns again, up to 40 cells (done on open)"),
        key("-/+", "Narrow / widen current column"),
        key("y", "Copy cell to clipboard"),
        key("Y", "Copy row to clipboard (tab-separated)"),
        key("C", "Copy the column's values as a SQL list: ('a', 'b')"),
        key("", "  with a selection: the values of the block"),
        key("W", "Copy the filters as a SQL WHERE"),
        key("M", "Copy the view (or the selection) as a Markdown table"),
        key("v", "Select a block: move to grow it, Esc ends it"),
        key("", "  the bottom line shows its count, sum and average"),
        key("", "  y copies the block with column names, Y whole rows"),
        key("e", "Numbers of the column, percentiles too (Esc closes)"),
        key("?", "Toggle this help"),
        key("q", "Quit"),
        Line::raw(""),
    ])
}

fn render_unique_values_popup(frame: &mut Frame, app: &mut App, theme: &Theme) {
    let col_name = app
        .headers
        .get(app.unique_values.col)
        .map_or("", |s| s.as_str());
    let numeric = app
        .view
        .column(col_name)
        .is_ok_and(|c| is_numeric(c.dtype()));
    let truncated_note = if app.unique_values.truncated {
        " [top 500]"
    } else {
        ""
    };
    let title = format!(
        " Unique: {} ({} shown{}) ",
        col_name,
        app.unique_values.filtered.len(),
        truncated_note
    );

    // As wide as what it holds: the longest value and count, or the title, within the
    // frame; as tall as its rows, up to most of the frame. Measured on every value, not
    // only the narrowed ones, so the popup keeps its size while typing a search.
    let uv = &app.unique_values;
    let value_w = uv
        .values
        .iter()
        .map(|(v, _)| v.chars().count())
        .max()
        .unwrap_or(0)
        .clamp(5, 60) as u16;
    let count_w = uv
        .values
        .iter()
        .map(|(_, c)| crate::app::group_digits(&c.to_string()).len())
        .max()
        .unwrap_or(0)
        .max(5) as u16;
    // Each value's share of the rows counted, as a spreadsheet's pivot shows it.
    let share = |count: usize| match uv.total {
        0 => String::new(),
        total => {
            let pct = 100.0 * count as f64 / total as f64;
            if pct > 0.0 && pct < 0.1 {
                "<0.1%".to_string()
            } else {
                format!("{pct:.1}%")
            }
        }
    };
    let share_w = 6u16;
    // With a measure (`m`): its sum for each value and that sum's share of the whole.
    let measure = uv.measure.and_then(|m| app.headers.get(m));
    let measure_integer = uv
        .measure
        .and_then(|m| app.view.get_columns().get(m))
        .is_some_and(|c| c.dtype().is_integer());
    let sums = uv.sums.as_ref().filter(|_| measure.is_some());
    let sum_of = |value: &str| {
        sums.map(|(by_value, _)| {
            stat_text(by_value.get(value).copied().or(Some(0.0)), measure_integer)
        })
        .unwrap_or_default()
    };
    let sum_share = |value: &str| match sums {
        Some((by_value, total)) if *total != 0.0 => {
            let pct = 100.0 * by_value.get(value).copied().unwrap_or(0.0) / total;
            if pct > 0.0 && pct < 0.1 {
                "<0.1%".to_string()
            } else {
                format!("{pct:.1}%")
            }
        }
        _ => String::new(),
    };
    let sum_label = measure
        .map(|m| fit_text(&format!("Σ {m}"), 24))
        .unwrap_or_default();
    let sum_w = match sums {
        Some(_) => uv
            .values
            .iter()
            .map(|(v, _)| sum_of(v).chars().count())
            .chain([sum_label.chars().count()])
            .max()
            .unwrap_or(0)
            .min(24) as u16,
        None => 0,
    };
    let sum_cols = if sums.is_some() {
        1 + sum_w + 1 + share_w
    } else {
        0
    };
    let frame_area = frame.area();
    let width = (3 + 1 + value_w + 1 + count_w + 1 + share_w + sum_cols + 2 + 2)
        .max(title.chars().count() as u16 + 4)
        .max(UNIQUE_POPUP_MIN_WIDTH)
        .min(frame_area.width.saturating_sub(4));
    let height = (uv.values.len() as u16 + 2 + 2 + 1 + 2)
        .max(12)
        .min(frame_area.height * 4 / 5);
    let area = Rect::new(
        frame_area.x + (frame_area.width.saturating_sub(width)) / 2,
        frame_area.y + (frame_area.height.saturating_sub(height)) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);

    let outer = Block::default()
        .title(title)
        .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.info))
        .style(Style::default().bg(theme.bg));

    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let zones = Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    // Search field: show cursor when actively searching, otherwise hint
    let (search_text, search_style) = if app.unique_values.searching {
        (
            format!(" Search: {}_ ", app.unique_values.query),
            Style::default().bg(theme.bg_alt).fg(theme.fg),
        )
    } else if app.unique_values.query.is_empty() {
        (
            " press / to search ".to_string(),
            Style::default().bg(theme.bg_alt).fg(theme.fg_dim),
        )
    } else {
        (
            format!(" Search: {} (press / to edit) ", app.unique_values.query),
            Style::default().bg(theme.bg_alt).fg(theme.fg_dim),
        )
    };
    frame.render_widget(Paragraph::new(search_text).style(search_style), zones[0]);

    // Values table. The header's checkbox stands for every value shown.
    let checked = &app.unique_values.checked;
    let shown_checked = app
        .unique_values
        .filtered
        .iter()
        .filter(|(v, _)| checked.contains(v))
        .count();
    let all_box = match shown_checked {
        0 => CHECKBOX_OFF,
        n if n == app.unique_values.filtered.len() => CHECKBOX_ON,
        _ => CHECKBOX_SOME,
    };
    let head = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);
    let value_head = if numeric {
        Line::from("Value").right_aligned()
    } else {
        Line::from("Value")
    };
    let header = Row::new([
        Cell::from(all_box).style(head),
        Cell::from(value_head).style(head),
        Cell::from(Line::from("Count").right_aligned()).style(head),
        Cell::from(Line::from("% rows").right_aligned()).style(head),
        Cell::from(Line::from(sum_label.clone()).right_aligned()).style(head),
        Cell::from(Line::from(if sums.is_some() { "% Σ" } else { "" }).right_aligned()).style(head),
    ])
    .style(Style::default().bg(theme.bg_alt))
    .bottom_margin(1);

    let rows: Vec<Row> = app
        .unique_values
        .filtered
        .iter()
        .enumerate()
        .map(|(i, (val, count))| {
            let bg = if i % 2 == 0 { theme.bg } else { theme.bg_alt };
            let (mark, mark_fg) = if checked.contains(val) {
                (CHECKBOX_ON, theme.success)
            } else {
                (CHECKBOX_OFF, theme.fg_dim)
            };
            Row::new([
                Cell::from(mark).style(Style::default().fg(mark_fg)),
                Cell::from(if numeric {
                    Line::from(val.clone()).right_aligned()
                } else {
                    Line::from(val.clone())
                })
                .style(Style::default().fg(theme.fg)),
                Cell::from(
                    Line::from(crate::app::group_digits(&count.to_string())).right_aligned(),
                )
                .style(Style::default().fg(theme.fg_dim)),
                Cell::from(Line::from(share(*count)).right_aligned())
                    .style(Style::default().fg(theme.fg_dim)),
                Cell::from(Line::from(sum_of(val)).right_aligned())
                    .style(Style::default().fg(theme.fg)),
                Cell::from(Line::from(sum_share(val)).right_aligned())
                    .style(Style::default().fg(theme.fg_dim)),
            ])
            .style(Style::default().bg(bg))
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(3),
            Constraint::Length(value_w),
            Constraint::Length(count_w),
            Constraint::Length(share_w),
            Constraint::Length(sum_w),
            Constraint::Length(if sums.is_some() { share_w } else { 0 }),
            Constraint::Fill(1),
        ],
    )
    .column_spacing(1)
    .header(header)
    .row_highlight_style(
        Style::default()
            .bg(theme.info)
            .fg(theme.bg)
            .add_modifier(Modifier::BOLD),
    );

    frame.render_stateful_widget(table, zones[1], &mut app.unique_values.state);

    // Buttons for the mouse; Enter and Esc do the same.
    let button = Style::default()
        .bg(theme.accent)
        .fg(theme.bg)
        .add_modifier(Modifier::BOLD);
    let total_checked = checked.len();
    let note = match total_checked {
        0 => String::new(),
        n => format!("  {} ticked", n),
    };
    let buttons = Line::from(vec![
        Span::raw(" "),
        Span::styled(BUTTON_OK, button),
        Span::raw(" "),
        Span::styled(BUTTON_CANCEL, button.bg(theme.border_idle)),
        Span::styled(note, Style::default().fg(theme.fg_dim)),
    ]);
    frame.render_widget(
        Paragraph::new(buttons).style(Style::default().bg(theme.bg_alt)),
        zones[2],
    );

    // What the mouse can hit, clipped to what was actually drawn.
    let clip = |r: Rect| r.intersection(zones[2]);
    let ok_w = BUTTON_OK.chars().count() as u16;
    let cancel_w = BUTTON_CANCEL.chars().count() as u16;
    app.unique_values.layout = crate::app::UniqueValuesLayout {
        popup: area,
        header: Rect::new(
            zones[1].x,
            zones[1].y,
            zones[1].width,
            1.min(zones[1].height),
        ),
        // Header row and its bottom margin sit above the values.
        list: Rect::new(
            zones[1].x,
            zones[1].y.saturating_add(2),
            zones[1].width,
            zones[1].height.saturating_sub(2),
        ),
        ok: clip(Rect::new(zones[2].x + 1, zones[2].y, ok_w, 1)),
        cancel: clip(Rect::new(zones[2].x + 2 + ok_w, zones[2].y, cancel_w, 1)),
    };
}

fn render_columns_view(frame: &mut Frame, app: &mut App, theme: &Theme, full_area: Rect) {
    frame.render_widget(Clear, full_area);

    let chunks = Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(full_area);

    let (search_text, search_style) = if app.columns_view.searching {
        (
            format!(" Search: {}_ ", app.columns_view.query),
            Style::default().bg(theme.bg_alt).fg(theme.fg),
        )
    } else if app.columns_view.query.is_empty() {
        (
            " press / to search ".to_string(),
            Style::default().bg(theme.bg_alt).fg(theme.fg_dim),
        )
    } else {
        (
            format!(" Search: {} (press / to edit) ", app.columns_view.query),
            Style::default().bg(theme.bg_alt).fg(theme.fg_dim),
        )
    };
    frame.render_widget(Paragraph::new(search_text).style(search_style), chunks[0]);

    let (bar_text, bar_style) = get_bar(app, theme);
    frame.render_widget(Paragraph::new(bar_text).style(bar_style), chunks[2]);

    let head = Style::default().fg(theme.info).add_modifier(Modifier::BOLD);
    let header = Row::new(PROFILE_HEADERS.iter().enumerate().map(|(i, &name)| {
        // Number columns of the list have their heading at the right, over the digits.
        let line = if PROFILE_RIGHT[i] {
            Line::from(name).right_aligned()
        } else {
            Line::from(name)
        };
        Cell::from(line).style(head)
    }))
    .style(Style::default().bg(theme.bg_alt))
    .bottom_margin(1);

    let layout = &app.layout;
    // Every cell as text first, so each column can be as wide as what it holds.
    let texts: Vec<(usize, [String; 10])> = app
        .columns_view
        .filtered
        .iter()
        .filter_map(|&idx| {
            app.columns_view
                .profile
                .get(idx)
                .map(|p| (idx, profile_texts(p, column_mark(layout, idx))))
        })
        .collect();
    let caps = [40, 14, 10, 10, 10, 20, 22, 22, 18, 18];
    let mut widths_n = [0usize; 10];
    for (i, name) in PROFILE_HEADERS.iter().enumerate() {
        widths_n[i] = name.chars().count();
    }
    for (_, cells) in &texts {
        for (i, text) in cells.iter().enumerate() {
            widths_n[i] = widths_n[i].max(text.chars().count()).min(caps[i]);
        }
    }
    // Too wide for the pane: min and max give way first, then the other statistics,
    // so the column names stay whole.
    let room = (chunks[1].width as usize).saturating_sub(2 + widths_n.len());
    for (col, floor) in [(6, 8), (7, 8), (5, 8), (8, 8), (9, 8), (0, 12)] {
        let total: usize = widths_n.iter().sum();
        if total <= room {
            break;
        }
        widths_n[col] = widths_n[col].saturating_sub(total - room).max(floor);
    }
    let rows: Vec<Row> = texts
        .iter()
        .enumerate()
        .map(|(i, (idx, cells))| {
            let p = &app.columns_view.profile[*idx];
            profile_row(p, cells, &widths_n, i, theme)
        })
        .collect();
    let widths: Vec<Constraint> = widths_n
        .iter()
        .map(|&w| Constraint::Length(w as u16))
        .chain([Constraint::Fill(1)])
        .collect();

    let title = format!(
        " Column Inspector — {} ({}/{} matched) ",
        app.file_path,
        app.columns_view.filtered.len(),
        app.columns_view.profile.len()
    );

    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .title(title)
                .title_style(
                    Style::default()
                        .fg(theme.success)
                        .add_modifier(Modifier::BOLD),
                )
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border_idle))
                .style(Style::default().bg(theme.bg)),
        )
        .row_highlight_style(
            Style::default()
                .bg(theme.success)
                .fg(theme.bg)
                .add_modifier(Modifier::BOLD),
        );

    frame.render_stateful_widget(table, chunks[1], &mut app.columns_view.state);
}

/// How a column stands in the layout, for the column inspector.
fn column_mark(layout: &crate::app::ColumnLayout, col: usize) -> &'static str {
    if layout.hidden.contains(&col) {
        "  (hidden)"
    } else if layout.pinned.contains(&col) {
        "  (pinned)"
    } else {
        ""
    }
}

const PROFILE_HEADERS: [&str; 10] = [
    "Column", "Type", "Count", "Nulls", "Unique", "Sum", "Min", "Max", "Mean", "Median",
];
/// Which columns of the list hold numbers, right-aligned so the digits line up. Min
/// and max are right-aligned only on the rows of number columns.
const PROFILE_RIGHT: [bool; 10] = [
    false, false, true, true, true, true, false, false, true, true,
];

/// A statistic as it reads best: thousands grouped, no decimals on a whole number of
/// a whole-number column, two decimals otherwise.
fn stat_text(value: Option<f64>, integer: bool) -> String {
    match value {
        None => "—".to_string(),
        Some(v) if integer && v.fract() == 0.0 => crate::app::group_digits(&format!("{:.0}", v)),
        Some(v) => crate::app::group_digits(&format!("{:.2}", v)),
    }
}

/// The ten cells of a column's line in the list, as text.
fn profile_texts(p: &ColumnProfile, mark: &str) -> [String; 10] {
    let group = |n: usize| crate::app::group_digits(&n.to_string());
    [
        format!("{}{}", p.name, mark),
        p.dtype.clone(),
        group(p.count),
        group(p.null_count),
        group(p.unique),
        stat_text(p.sum, p.integer),
        p.min.clone(),
        p.max.clone(),
        stat_text(p.mean, false),
        stat_text(p.median, p.integer),
    ]
}

fn profile_row<'a>(
    p: &ColumnProfile,
    cells: &[String; 10],
    widths: &[usize; 10],
    idx: usize,
    theme: &Theme,
) -> Row<'a> {
    let bg = if idx % 2 == 0 { theme.bg } else { theme.bg_alt };
    let fg = |i: usize| match i {
        0 if cells[0].ends_with("(hidden)") => theme.fg_muted,
        3 if p.null_count > 0 => theme.error,
        1 | 6 | 7 => theme.fg_dim,
        5 | 8 | 9 => theme.accent,
        _ => theme.fg,
    };
    Row::new(cells.iter().enumerate().map(|(i, text)| {
        let text = fit_text(text, widths[i]);
        let right = PROFILE_RIGHT[i] || (p.numeric && (i == 6 || i == 7));
        let line = if i == 0 {
            // The name, then its mark (hidden, pinned) in another colour.
            let cut = text
                .char_indices()
                .nth(p.name.chars().count())
                .map_or(text.len(), |(b, _)| b);
            let (name, mark) = text.split_at(cut);
            Line::from(vec![
                Span::styled(name.to_string(), Style::default().fg(fg(0))),
                Span::styled(mark.to_string(), Style::default().fg(theme.warn)),
            ])
        } else if right {
            Line::from(text).right_aligned()
        } else {
            Line::from(text)
        };
        Cell::from(line).style(Style::default().fg(fg(i)))
    }))
    .style(Style::default().bg(bg))
}

fn series_color(idx: usize, theme: &Theme) -> Color {
    theme.series[idx % theme.series.len()]
}

fn downsample(data: Vec<(f64, f64)>, max_points: usize) -> Vec<(f64, f64)> {
    if data.len() <= max_points {
        return data;
    }
    let step = data.len() as f64 / max_points as f64;
    (0..max_points)
        .map(|i| data[(i as f64 * step) as usize])
        .collect()
}

fn compute_histogram(app: &App, y_idx: usize) -> Result<Vec<(f64, f64)>, String> {
    let col = app
        .view
        .column(&app.headers[y_idx])
        .map_err(|e| format!("Column error: {}", e))?;
    let y_f64 = series_to_f64(col).ok_or_else(|| {
        format!(
            "'{}' is not a numeric column (int or float required)",
            app.headers[y_idx]
        )
    })?;
    let values: Vec<f64> = y_f64
        .f64()
        .map(|ca| ca.into_iter().flatten().collect())
        .unwrap_or_default();
    if values.is_empty() {
        return Err(format!(
            "'{}' contains no non-null numeric values",
            app.headers[y_idx]
        ));
    }
    let n = values.len();
    // Sturges' rule, clamped to a sensible range.
    let n_bins = ((n as f64).log2().ceil() as usize + 1).clamp(5, 50);
    let min = values.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    if (max - min).abs() < f64::EPSILON {
        return Ok(vec![(min, n as f64)]);
    }
    let bin_w = (max - min) / n_bins as f64;
    let mut counts = vec![0u64; n_bins];
    for v in &values {
        let bin = ((v - min) / bin_w) as usize;
        counts[bin.min(n_bins - 1)] += 1;
    }
    Ok(counts
        .iter()
        .enumerate()
        .map(|(i, &c)| (min + (i as f64 + 0.5) * bin_w, c as f64))
        .collect())
}

fn render_histogram(frame: &mut Frame, app: &App, theme: &Theme, y_idx: usize, full_area: Rect) {
    let zones = Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(full_area);
    let chart_area = zones[0];
    let bar_area = zones[1];

    let bar_text =
        " Histogram chart  |  t cycle line/bar/histogram  |  Esc / p to close ".to_string();
    frame.render_widget(
        Paragraph::new(bar_text).style(Style::default().bg(theme.bg_alt).fg(theme.fg_dim)),
        bar_area,
    );

    let data = match compute_histogram(app, y_idx) {
        Ok(d) => d,
        Err(msg) => {
            let paragraph = Paragraph::new(format!(" {} ", msg))
                .block(
                    Block::default()
                        .title(" Plot Error ")
                        .title_style(
                            Style::default()
                                .fg(theme.error)
                                .add_modifier(Modifier::BOLD),
                        )
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(Style::default().fg(theme.error)),
                )
                .style(Style::default().bg(theme.bg).fg(theme.fg));
            frame.render_widget(paragraph, chart_area);
            return;
        }
    };

    let x_min = data.first().map(|p| p.0).unwrap_or(0.0);
    let x_max = data.last().map(|p| p.0).unwrap_or(1.0);
    let y_max = data.iter().map(|p| p.1).fold(0.0f64, f64::max);
    let y_pad = y_max * config::Y_AXIS_PADDING;

    // Three evenly-spaced X labels showing the data range.
    let x_mid = (x_min + x_max) / 2.0;
    let x_labels = vec![
        ratatui::text::Span::raw(format!("{:.2}", x_min)),
        ratatui::text::Span::raw(format!("{:.2}", x_mid)),
        ratatui::text::Span::raw(format!("{:.2}", x_max)),
    ];

    let dataset = Dataset::default()
        .name(app.headers[y_idx].as_str())
        .marker(symbols::Marker::Braille)
        .graph_type(GraphType::Bar)
        .style(Style::default().fg(theme.info))
        .data(&data);

    let chart = Chart::new(vec![dataset])
        .block(
            Block::default()
                .title(format!(" Distribution of {} ", app.headers[y_idx]))
                .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border_idle))
                .style(Style::default().bg(theme.bg)),
        )
        .x_axis(
            Axis::default()
                .title(app.headers[y_idx].as_str())
                .style(Style::default().fg(theme.fg_dim))
                .labels(x_labels)
                .bounds([x_min, x_max]),
        )
        .y_axis(
            Axis::default()
                .title("Count")
                .style(Style::default().fg(theme.fg_dim))
                .labels(numeric_axis_labels(
                    0.0,
                    y_max + y_pad,
                    config::Y_AXIS_TICKS,
                ))
                .bounds([0.0, y_max + y_pad]),
        );

    frame.render_widget(chart, chart_area);
}

fn compute_x_bounds(app: &App, y_cols_all: &[usize], max_points: usize) -> [f64; 2] {
    let x_min = y_cols_all
        .iter()
        .flat_map(|&y_idx| {
            let (raw, _) = match app.plot.x_col {
                Some(x_idx) => extract_plot_data(app, x_idx, y_idx),
                None => (extract_plot_data_indexed(app, y_idx), false),
            };
            downsample(raw, max_points).into_iter().map(|p| p.0)
        })
        .fold(f64::INFINITY, f64::min);
    let x_max = y_cols_all
        .iter()
        .flat_map(|&y_idx| {
            let (raw, _) = match app.plot.x_col {
                Some(x_idx) => extract_plot_data(app, x_idx, y_idx),
                None => (extract_plot_data_indexed(app, y_idx), false),
            };
            downsample(raw, max_points).into_iter().map(|p| p.0)
        })
        .fold(f64::NEG_INFINITY, f64::max);
    if x_min == f64::INFINITY || x_max == f64::NEG_INFINITY {
        [0.0, 1.0]
    } else {
        [x_min, x_max]
    }
}

fn render_plot(frame: &mut Frame, app: &App, theme: &Theme, full_area: Rect) {
    frame.render_widget(Clear, full_area);

    if app.plot.y_cols.is_empty() {
        return;
    }

    let dual = !app.plot.y2_cols.is_empty();

    // Histogram only in single-panel, single-column mode.
    if matches!(app.plot.plot_type, PlotType::Histogram) && !dual {
        render_histogram(frame, app, theme, app.plot.y_cols[0], full_area);
        return;
    }

    let max_points = (full_area.width as usize * 2).max(200);

    // Rotated categorical X labels are only shown in single-panel mode.
    let (x_labels, label_height) = if !dual {
        let all_series: Vec<(Vec<(f64, f64)>, bool)> = app
            .plot
            .y_cols
            .iter()
            .map(|&y_idx| {
                let (raw, cat) = match app.plot.x_col {
                    Some(x_idx) => extract_plot_data(app, x_idx, y_idx),
                    None => (extract_plot_data_indexed(app, y_idx), false),
                };
                (downsample(raw, max_points), cat)
            })
            .collect();
        let x_is_categorical = all_series.iter().any(|(_, cat)| *cat);
        let first_len = all_series
            .iter()
            .find(|(d, _)| !d.is_empty())
            .map(|(d, _)| d.len())
            .unwrap_or(0);
        let labels = match (x_is_categorical, app.plot.x_col) {
            (true, Some(x_idx)) => collect_all_x_labels(app, x_idx, first_len),
            _ => vec![],
        };
        let max_label_len = labels.iter().map(|s| s.chars().count()).max().unwrap_or(0);
        let lh = (max_label_len as u16).min(full_area.height / 3);
        (labels, lh)
    } else {
        (vec![], 0)
    };

    let zones = Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(label_height),
            Constraint::Length(1),
        ])
        .split(full_area);
    let chart_area = zones[0];
    let label_area = zones[1];
    let bar_area = zones[2];

    let cycle_hint = if app.plot.y_cols.len() > 1 || dual {
        "t cycle line/bar"
    } else {
        "t cycle line/bar/histogram"
    };
    let type_label = if dual && matches!(app.plot.plot_type, PlotType::Histogram) {
        "Bar"
    } else {
        app.plot_type_label()
    };
    frame.render_widget(
        Paragraph::new(format!(
            " {} chart  |  {}  |  Esc / p to close ",
            type_label, cycle_hint
        ))
        .style(Style::default().bg(theme.bg_alt).fg(theme.fg_dim)),
        bar_area,
    );

    if dual {
        let all_y_cols: Vec<usize> = app
            .plot
            .y_cols
            .iter()
            .chain(app.plot.y2_cols.iter())
            .copied()
            .collect();
        let x_bounds = compute_x_bounds(app, &all_y_cols, max_points);
        let panels = Layout::default()
            .direction(ratatui::layout::Direction::Vertical)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(chart_area);
        render_plot_panel(
            frame,
            app,
            theme,
            &app.plot.y_cols,
            panels[0],
            max_points,
            x_bounds,
        );
        render_plot_panel(
            frame,
            app,
            theme,
            &app.plot.y2_cols,
            panels[1],
            max_points,
            x_bounds,
        );
    } else {
        let x_bounds = compute_x_bounds(app, &app.plot.y_cols, max_points);
        render_plot_panel(
            frame,
            app,
            theme,
            &app.plot.y_cols,
            chart_area,
            max_points,
            x_bounds,
        );
        if !x_labels.is_empty() && label_area.height > 0 {
            // Compute y_label_width for rotated-label alignment (single-panel only).
            let all_series: Vec<(Vec<(f64, f64)>, bool)> = app
                .plot
                .y_cols
                .iter()
                .map(|&y_idx| {
                    let (raw, _cat) = match app.plot.x_col {
                        Some(x_idx) => extract_plot_data(app, x_idx, y_idx),
                        None => (extract_plot_data_indexed(app, y_idx), false),
                    };
                    (downsample(raw, max_points), false)
                })
                .collect();
            let nonempty: Vec<(usize, &Vec<(f64, f64)>)> = all_series
                .iter()
                .enumerate()
                .filter(|(_, (d, _))| !d.is_empty())
                .map(|(i, (d, _))| (i, d))
                .collect();
            let first_len = nonempty.first().map(|(_, d)| d.len()).unwrap_or(0);
            let y_min = nonempty
                .iter()
                .flat_map(|(_, d)| d.iter().map(|p| p.1))
                .fold(f64::INFINITY, f64::min);
            let y_max = nonempty
                .iter()
                .flat_map(|(_, d)| d.iter().map(|p| p.1))
                .fold(f64::NEG_INFINITY, f64::max);
            let y_pad = (y_max - y_min).abs() * config::Y_AXIS_PADDING;
            let y_bounds = [y_min - y_pad, y_max + y_pad];
            let y_labels = numeric_axis_labels(y_bounds[0], y_bounds[1], config::Y_AXIS_TICKS);
            let y_label_width = max_label_width(&y_labels);
            render_vertical_x_labels(
                frame,
                &x_labels,
                first_len,
                chart_area,
                label_area,
                y_label_width,
                theme.fg_dim,
            );
        }
    }
}

fn render_plot_panel(
    frame: &mut Frame,
    app: &App,
    theme: &Theme,
    y_cols: &[usize],
    area: Rect,
    max_points: usize,
    x_bounds: [f64; 2],
) {
    let all_series: Vec<(Vec<(f64, f64)>, bool)> = y_cols
        .iter()
        .map(|&y_idx| {
            let (raw, cat) = match app.plot.x_col {
                Some(x_idx) => extract_plot_data(app, x_idx, y_idx),
                None => (extract_plot_data_indexed(app, y_idx), false),
            };
            (downsample(raw, max_points), cat)
        })
        .collect();

    let nonempty: Vec<(usize, &Vec<(f64, f64)>)> = all_series
        .iter()
        .enumerate()
        .filter(|(_, (d, _))| !d.is_empty())
        .map(|(i, (d, _))| (i, d))
        .collect();

    if nonempty.is_empty() {
        let msg = Paragraph::new(" No data to plot. Y columns must be numeric (int or float). ")
            .block(
                Block::default()
                    .title(" Plot Error ")
                    .title_style(
                        Style::default()
                            .fg(theme.error)
                            .add_modifier(Modifier::BOLD),
                    )
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(theme.error)),
            )
            .style(Style::default().bg(theme.bg).fg(theme.fg));
        frame.render_widget(msg, area);
        return;
    }

    let y_min = nonempty
        .iter()
        .flat_map(|(_, d)| d.iter().map(|p| p.1))
        .fold(f64::INFINITY, f64::min);
    let y_max = nonempty
        .iter()
        .flat_map(|(_, d)| d.iter().map(|p| p.1))
        .fold(f64::NEG_INFINITY, f64::max);

    let y_pad = (y_max - y_min).abs() * config::Y_AXIS_PADDING;
    let y_bounds = [y_min - y_pad, y_max + y_pad];

    let graph_type = match app.plot.plot_type {
        PlotType::Line => GraphType::Line,
        _ => GraphType::Bar,
    };

    let datasets: Vec<Dataset<'_>> = nonempty
        .iter()
        .map(|(series_idx, data)| {
            Dataset::default()
                .marker(symbols::Marker::Braille)
                .graph_type(graph_type)
                .style(Style::default().fg(series_color(*series_idx, theme)))
                .data(data)
        })
        .collect();

    let title_y = y_cols
        .iter()
        .map(|&i| app.headers[i].as_str())
        .collect::<Vec<_>>()
        .join(", ");

    let y_labels = numeric_axis_labels(y_bounds[0], y_bounds[1], config::Y_AXIS_TICKS);

    let x_header: &str = app
        .plot
        .x_col
        .map(|i| app.headers[i].as_str())
        .unwrap_or("row index");

    let chart = Chart::new(datasets)
        .block(
            Block::default()
                .title(format!(" {} vs {} ", title_y, x_header))
                .title_style(
                    Style::default()
                        .fg(series_color(0, theme))
                        .add_modifier(Modifier::BOLD),
                )
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border_idle))
                .style(Style::default().bg(theme.bg)),
        )
        .x_axis(
            Axis::default()
                .title(x_header)
                .style(Style::default().fg(theme.fg_dim))
                .bounds(x_bounds),
        )
        .y_axis(
            Axis::default()
                .title(if y_cols.len() == 1 {
                    app.headers[y_cols[0]].as_str()
                } else {
                    "Value"
                })
                .style(Style::default().fg(theme.fg_dim))
                .labels(y_labels)
                .bounds(y_bounds),
        );

    frame.render_widget(chart, area);

    if y_cols.len() > 1 {
        render_plot_legend(frame, app, theme, y_cols, area);
    }
}

fn render_plot_legend(
    frame: &mut Frame,
    app: &App,
    theme: &Theme,
    y_cols: &[usize],
    chart_area: Rect,
) {
    let legend_inner_w = y_cols
        .iter()
        .map(|&i| app.headers[i].chars().count() + 3)
        .max()
        .unwrap_or(4) as u16;
    let legend_w = legend_inner_w + 2;
    let legend_h = y_cols.len() as u16 + 2;

    let legend_x = chart_area
        .x
        .saturating_add(chart_area.width)
        .saturating_sub(legend_w)
        .saturating_sub(1);
    let legend_y = chart_area.y + 1;

    if legend_w > chart_area.width || legend_h > chart_area.height {
        return;
    }

    let legend_area = Rect {
        x: legend_x,
        y: legend_y,
        width: legend_w,
        height: legend_h,
    };

    let lines: Vec<Line<'_>> = y_cols
        .iter()
        .enumerate()
        .map(|(i, &y_idx)| {
            Line::from(vec![
                Span::styled("● ", Style::default().fg(series_color(i, theme))),
                Span::styled(app.headers[y_idx].as_str(), Style::default().fg(theme.fg)),
            ])
        })
        .collect();

    let legend = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_idle))
            .style(Style::default().bg(theme.bg)),
    );
    frame.render_widget(legend, legend_area);
}

/// Format a numeric axis tick. `range` is the span of the axis; it drives
/// decimal precision so labels stay readable across very different magnitudes.
/// Values >= 1e6 use an "M" suffix, >= 1e3 use "k"; otherwise decimals scale
/// with the range so small spans get more precision.
fn format_axis_tick(value: f64, range: f64) -> String {
    if !value.is_finite() {
        return String::from("–");
    }
    let abs = value.abs();
    if abs >= 1e6 {
        return format!("{:.1}M", value / 1e6);
    }
    if abs >= 1e3 {
        return format!("{:.1}k", value / 1e3);
    }
    if range >= 100.0 {
        format!("{:.0}", value)
    } else if range >= 1.0 {
        format!("{:.2}", value)
    } else {
        format!("{:.3}", value)
    }
}

/// Build `ticks` evenly spaced axis labels across `[min, max]`. Ratatui's
/// `Axis::labels` distributes them along the axis, so the first lands at `min`
/// and the last at `max`.
fn numeric_axis_labels(min: f64, max: f64, ticks: usize) -> Vec<Span<'static>> {
    let ticks = ticks.max(2);
    let range = (max - min).abs();
    (0..ticks)
        .map(|i| {
            let t = i as f64 / (ticks - 1) as f64;
            let v = min + (max - min) * t;
            Span::raw(format_axis_tick(v, range))
        })
        .collect()
}

/// Widest label width in cells — used to mirror ratatui's internal Y-label
/// gutter so overlays (like rotated X labels) can align with the plot area.
fn max_label_width(labels: &[Span<'_>]) -> u16 {
    labels
        .iter()
        .map(|s| s.content.chars().count() as u16)
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
pub fn extract_plot_data_pub(app: &App, x_idx: usize, y_idx: usize) -> (Vec<(f64, f64)>, bool) {
    extract_plot_data(app, x_idx, y_idx)
}

#[cfg(test)]
pub fn compute_histogram_pub(app: &App, y_idx: usize) -> Result<Vec<(f64, f64)>, String> {
    compute_histogram(app, y_idx)
}

fn series_to_f64(col: &polars::prelude::Column) -> Option<polars::prelude::Series> {
    let s = col.as_materialized_series();
    if s.dtype().is_primitive_numeric() || matches!(s.dtype(), DataType::Decimal(_, _)) {
        s.cast(&DataType::Float64).ok()
    } else {
        None
    }
}

/// Collect all string representations of an X column (for categorical axes).
fn collect_all_x_labels(app: &App, x_idx: usize, n_points: usize) -> Vec<String> {
    if n_points == 0 {
        return vec![];
    }
    let col = match app.view.column(&app.headers[x_idx]) {
        Ok(c) => c,
        Err(_) => return vec![],
    };
    let s = col.as_materialized_series();
    let str_series = match s.cast(&DataType::String) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    let str_ca = match str_series.str() {
        Ok(ca) => ca,
        Err(_) => return vec![],
    };
    (0..n_points)
        .map(|i| str_ca.get(i).unwrap_or("").to_string())
        .collect()
}

/// Render x-axis labels rotated 90° into `label_area` (one char per row).
/// Samples down to `plot_width` labels if there are more than that many columns.
///
/// `y_label_gutter` is the width ratatui reserves on the left of the inner
/// chart area for the Y-axis labels. We mirror its layout here so each rotated
/// label column lines up with its data point.
fn render_vertical_x_labels(
    frame: &mut Frame,
    labels: &[String],
    n_data_points: usize,
    chart_area: Rect,
    label_area: Rect,
    y_label_gutter: u16,
    color: Color,
) {
    if labels.is_empty() || n_data_points == 0 || label_area.height == 0 {
        return;
    }

    // Ratatui's chart reserves: 1 border + y_label_gutter + 1 axis column on the
    // left (the +1 axis only when y-axis labels are present, which they always
    // are since we added the numeric scale).
    let left_reserved =
        config::CHART_BORDER_WIDTH + y_label_gutter + if y_label_gutter > 0 { 1 } else { 0 };
    let plot_x = chart_area.x + left_reserved;
    let plot_w = chart_area
        .width
        .saturating_sub(left_reserved + config::CHART_BORDER_WIDTH);
    if plot_w == 0 {
        return;
    }

    // Show all labels if they fit (one column each); otherwise sample evenly.
    let n_slots = plot_w as usize;
    let display: Vec<&str> = if labels.len() <= n_slots {
        labels.iter().map(|s| s.as_str()).collect()
    } else {
        let n = n_slots;
        (0..n)
            .map(|i| {
                let idx = if n <= 1 {
                    0
                } else {
                    i * (labels.len() - 1) / (n - 1)
                };
                labels[idx].as_str()
            })
            .collect()
    };

    let n = display.len();
    if n == 0 {
        return;
    }

    let style = Style::default().fg(color);
    let buf = frame.buffer_mut();

    for (i, label) in display.iter().enumerate() {
        let col_x = if n == 1 {
            plot_x
        } else {
            plot_x + (i as u16) * (plot_w - 1) / (n as u16 - 1)
        };
        if col_x >= chart_area.x + chart_area.width {
            continue;
        }
        for (row, ch) in label.chars().enumerate() {
            let cell_y = label_area.y + row as u16;
            if cell_y >= label_area.y + label_area.height {
                break;
            }
            if let Some(cell) = buf.cell_mut(Position::new(col_x, cell_y)) {
                cell.set_char(ch);
                cell.set_style(style);
            }
        }
    }
}

/// Extract (row_index, y_value) pairs for plotting against the implicit row
/// index. Null Y values are skipped, so gaps in the data appear as gaps in the
/// plot rather than being drawn as 0. Returns an empty vec if the column is
/// non-numeric.
fn extract_plot_data_indexed(app: &App, y_idx: usize) -> Vec<(f64, f64)> {
    let Some(ys) = app
        .view
        .column(&app.headers[y_idx])
        .ok()
        .and_then(series_to_f64)
    else {
        return vec![];
    };
    let yca = ys.f64().unwrap();
    yca.into_iter()
        .enumerate()
        .filter_map(|(i, y)| Some((i as f64, y?)))
        .collect()
}

fn extract_plot_data(app: &App, x_idx: usize, y_idx: usize) -> (Vec<(f64, f64)>, bool) {
    let x_series = app
        .view
        .column(&app.headers[x_idx])
        .ok()
        .and_then(series_to_f64);
    let y_series = app
        .view
        .column(&app.headers[y_idx])
        .ok()
        .and_then(series_to_f64);

    match (x_series, y_series) {
        (Some(xs), Some(ys)) => {
            let xca = xs.f64().unwrap();
            let yca = ys.f64().unwrap();
            let points = xca
                .into_iter()
                .zip(yca)
                .filter_map(|(x, y)| Some((x?, y?)))
                .collect();
            (points, false)
        }
        (None, Some(ys)) => {
            let yca = ys.f64().unwrap();
            let points: Vec<(f64, f64)> = yca
                .into_iter()
                .enumerate()
                .filter_map(|(i, y)| Some((i as f64, y?)))
                .collect();
            (points, true)
        }
        _ => (vec![], false),
    }
}

/// The narrowest the value list gets: its buttons and their note fit.
const UNIQUE_POPUP_MIN_WIDTH: u16 = 34;

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Percentage((100 - percent_y) / 2),
        Constraint::Percentage(percent_y),
        Constraint::Percentage((100 - percent_y) / 2),
    ])
    .split(area);

    Layout::horizontal([
        Constraint::Percentage((100 - percent_x) / 2),
        Constraint::Percentage(percent_x),
        Constraint::Percentage((100 - percent_x) / 2),
    ])
    .split(vertical[1])[1]
}

#[cfg(test)]
mod histogram_tests {
    use super::*;
    use crate::app::App;
    use polars::prelude::*;

    fn make_numeric_app() -> App {
        let df = df! {
            "val" => [1.0f64, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
        }
        .unwrap();
        App::new(df, "test.csv".to_string(), crate::theme::default_theme())
    }

    #[test]
    fn test_compute_histogram_numeric_returns_ok() {
        let app = make_numeric_app();
        let result = compute_histogram_pub(&app, 0);
        assert!(result.is_ok());
        let data = result.unwrap();
        assert!(!data.is_empty());
        // All counts must be non-negative
        assert!(data.iter().all(|(_, count)| *count >= 0.0));
        // Bin centres must be within the data range
        assert!(data.iter().all(|(x, _)| *x >= 1.0 && *x <= 10.0));
    }

    #[test]
    fn test_compute_histogram_non_numeric_returns_err() {
        let df = df! {
            "name" => ["alice", "bob", "charlie"],
        }
        .unwrap();
        let app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        let result = compute_histogram_pub(&app, 0);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("numeric"));
    }

    #[test]
    fn test_compute_histogram_single_unique_value() {
        // All values identical — bin_w would be ~0, special-cased to one bar
        let df = df! {
            "val" => [5.0f64, 5.0, 5.0],
        }
        .unwrap();
        let app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        let result = compute_histogram_pub(&app, 0);
        assert!(result.is_ok());
        let data = result.unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0], (5.0, 3.0));
    }

    #[test]
    fn test_compute_histogram_total_count_equals_row_count() {
        let app = make_numeric_app();
        let data = compute_histogram_pub(&app, 0).unwrap();
        let total: f64 = data.iter().map(|(_, c)| c).sum();
        assert_eq!(total as usize, 10);
    }

    #[test]
    fn test_compute_histogram_decimal_returns_ok() {
        let s = Series::new("price".into(), &[1.5f64, 2.5, 3.5])
            .cast(&DataType::Decimal(Some(10), Some(2)))
            .unwrap();
        let df = DataFrame::new(vec![s.into()]).unwrap();
        let app = App::new(
            df,
            "test.parquet".to_string(),
            crate::theme::default_theme(),
        );
        let result = compute_histogram_pub(&app, 0);
        assert!(
            result.is_ok(),
            "Decimal column should be plottable: {:?}",
            result
        );
    }
}

#[cfg(test)]
mod axis_label_tests {
    use super::*;

    #[test]
    fn test_format_axis_tick_small_range() {
        assert_eq!(format_axis_tick(0.5, 1.0), "0.50");
        assert_eq!(format_axis_tick(0.001, 0.01), "0.001");
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn test_format_axis_tick_integer_range() {
        assert_eq!(format_axis_tick(42.0, 500.0), "42");
        assert_eq!(format_axis_tick(3.14, 50.0), "3.14");
    }

    #[test]
    fn test_format_axis_tick_k_and_m_suffix() {
        assert_eq!(format_axis_tick(1_500.0, 10_000.0), "1.5k");
        assert_eq!(format_axis_tick(2_500_000.0, 5_000_000.0), "2.5M");
        assert_eq!(format_axis_tick(-1_500.0, 10_000.0), "-1.5k");
    }

    #[test]
    fn test_format_axis_tick_non_finite() {
        assert_eq!(format_axis_tick(f64::NAN, 1.0), "–");
        assert_eq!(format_axis_tick(f64::INFINITY, 1.0), "–");
    }

    #[test]
    fn test_numeric_axis_labels_endpoints_and_count() {
        let labels = numeric_axis_labels(0.0, 100.0, 5);
        assert_eq!(labels.len(), 5);
        assert_eq!(labels[0].content, "0");
        assert_eq!(labels[4].content, "100");
        // Midpoint must be 50 (range 100 → integer format).
        assert_eq!(labels[2].content, "50");
    }

    #[test]
    fn test_numeric_axis_labels_minimum_tick_count() {
        // Passing 0 or 1 should clamp to 2 (min + max only).
        let labels = numeric_axis_labels(0.0, 10.0, 1);
        assert_eq!(labels.len(), 2);
    }
}

#[cfg(test)]
mod indexed_plot_tests {
    use super::*;
    use crate::app::App;
    use polars::prelude::*;

    #[test]
    fn test_extract_plot_data_indexed_numeric() {
        let df = df! {
            "val" => [10.0f64, 20.0, 30.0],
        }
        .unwrap();
        let app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        let data = extract_plot_data_indexed(&app, 0);
        assert_eq!(data, vec![(0.0, 10.0), (1.0, 20.0), (2.0, 30.0)]);
    }

    #[test]
    fn test_extract_plot_data_indexed_skips_nulls() {
        // Nulls must be dropped but row indices must reflect the ORIGINAL
        // position so gaps are visually preserved.
        let s = Series::new("val".into(), &[Some(10.0f64), None, Some(30.0)]);
        let df = DataFrame::new(vec![s.into()]).unwrap();
        let app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        let data = extract_plot_data_indexed(&app, 0);
        assert_eq!(data, vec![(0.0, 10.0), (2.0, 30.0)]);
    }

    #[test]
    fn test_extract_plot_data_indexed_non_numeric_returns_empty() {
        let df = df! {
            "name" => ["alice", "bob"],
        }
        .unwrap();
        let app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        assert!(extract_plot_data_indexed(&app, 0).is_empty());
    }
}

#[cfg(test)]
mod count_visible_tests {
    use super::*;

    #[test]
    fn test_all_columns_fit() {
        // Three 10-wide columns, 32 available: 10 + 11 + 11 = 32 — all fit.
        let widths = vec![10u16, 10, 10];
        assert_eq!(count_visible_from(&widths, 0, 32), 3);
    }

    #[test]
    fn test_only_first_fits() {
        // First column (20) fits; second would need 21 more (20+1 spacing).
        let widths = vec![20u16, 20, 20];
        assert_eq!(count_visible_from(&widths, 0, 20), 1);
    }

    #[test]
    fn test_offset_skips_leading_columns() {
        // Start at index 1; widths[1]=5, widths[2]=5 → 5+6=11 fit in 12.
        let widths = vec![100u16, 5, 5];
        assert_eq!(count_visible_from(&widths, 1, 12), 2);
    }

    #[test]
    fn test_returns_at_least_one_even_when_column_wider_than_available() {
        let widths = vec![100u16];
        assert_eq!(count_visible_from(&widths, 0, 5), 1);
    }

    #[test]
    fn test_empty_widths_returns_one() {
        let widths: Vec<u16> = vec![];
        // No columns to show; count.max(1) should still return 1.
        assert_eq!(count_visible_from(&widths, 0, 80), 1);
    }

    #[test]
    fn test_start_beyond_end_returns_one() {
        let widths = vec![10u16, 10];
        // start=5 is past the end of widths; loop never runs → count=0 → max(1).
        assert_eq!(count_visible_from(&widths, 5, 80), 1);
    }

    #[test]
    fn test_exactly_two_fit() {
        // widths[0]=10, widths[1]=10 → need 10+11=21. available=21 → 2 fit; widths[2] needs 11 more → 32 > 21.
        let widths = vec![10u16, 10, 10];
        assert_eq!(count_visible_from(&widths, 0, 21), 2);
    }
}

#[cfg(test)]
mod null_render_tests {
    use super::*;
    use crate::app::App;
    use polars::prelude::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    #[test]
    fn test_null_cell_renders_glyph_with_muted_fg() {
        // One column, three rows: a value, an empty string, a real null.
        let s = Series::new("col".into(), &[Some("alice"), Some(""), None]);
        let df = DataFrame::new(vec![s.into()]).unwrap();
        let mut app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());

        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| ui(frame, &mut app, frame.area()))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let expected_fg = crate::theme::default_theme().fg_muted;

        let area = buffer.area;
        let mut null_cells = 0;
        for y in 0..area.height {
            for x in 0..area.width {
                let cell = buffer.cell(Position::new(x, y)).unwrap();
                if cell.symbol() == NULL_GLYPH {
                    null_cells += 1;
                    assert_eq!(
                        cell.fg, expected_fg,
                        "null glyph at ({x},{y}) should use the muted foreground"
                    );
                }
            }
        }
        // Exactly one null in the data → exactly one ∅ glyph in the buffer.
        assert_eq!(null_cells, 1, "expected one ∅ in the rendered buffer");
    }

    /// Regression: polars backs any length-1 column with a `Scalar` rather than a
    /// `Series`, and `Column::as_series()` is a downcast that returns `None` for it.
    /// The renderer used to treat that `None` as "no data" and paint the whole row
    /// with the null glyph, so a single-row CSV displayed as ∅ in every cell.
    #[test]
    fn test_single_row_frame_renders_values_not_null_glyphs() {
        let a = Series::new("a".into(), &["hello"]);
        let b = Series::new("b".into(), &[1i64]);
        let df = DataFrame::new(vec![a.into(), b.into()]).unwrap();
        let mut app = App::new(df, "one.csv".to_string(), crate::theme::default_theme());

        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| ui(frame, &mut app, frame.area()))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let text: String = (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer.cell(Position::new(x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");

        assert!(text.contains("hello"), "single-row value missing:\n{text}");
        assert!(text.contains('1'), "single-row value missing:\n{text}");
        assert!(
            !text.contains(NULL_GLYPH),
            "no nulls in the data, so no ∅ should render:\n{text}"
        );
    }

    #[test]
    fn test_empty_string_does_not_render_null_glyph() {
        // Empty strings must stay blank — only real nulls get the glyph.
        let s = Series::new("col".into(), &[Some("alice"), Some(""), Some("bob")]);
        let df = DataFrame::new(vec![s.into()]).unwrap();
        let mut app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());

        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| ui(frame, &mut app, frame.area()))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let area = buffer.area;
        for y in 0..area.height {
            for x in 0..area.width {
                let cell = buffer.cell(Position::new(x, y)).unwrap();
                assert_ne!(
                    cell.symbol(),
                    NULL_GLYPH,
                    "no ∅ glyph should appear when every value is a real string"
                );
            }
        }
    }

    #[test]
    fn test_numeric_null_renders_glyph() {
        // Numeric nulls go through the same cast-to-String path; they must also
        // render as ∅ rather than a blank cell.
        let s = Series::new("val".into(), &[Some(1i64), None, Some(3)]);
        let df = DataFrame::new(vec![s.into()]).unwrap();
        let mut app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());

        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| ui(frame, &mut app, frame.area()))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let null_count = (0..buffer.area.height)
            .flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                buffer
                    .cell(Position::new(x, y))
                    .is_some_and(|c| c.symbol() == NULL_GLYPH)
            })
            .count();
        assert_eq!(null_count, 1, "one numeric null should render as one ∅");
    }
}

#[cfg(test)]
mod cell_layout_tests {
    use super::*;
    use crate::app::App;
    use polars::prelude::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    /// The text of screen line `y`, without the border.
    fn line(terminal: &Terminal<TestBackend>, y: u16) -> String {
        let buffer = terminal.backend().buffer();
        (1..buffer.area.width - 1)
            .map(|x| {
                buffer
                    .cell(Position::new(x, y))
                    .unwrap()
                    .symbol()
                    .to_string()
            })
            .collect()
    }

    fn drawn(df: DataFrame) -> Terminal<TestBackend> {
        let mut app = App::new(df, "t.csv".to_string(), crate::theme::default_theme());
        let mut terminal = Terminal::new(TestBackend::new(60, 10)).unwrap();
        terminal
            .draw(|frame| ui(frame, &mut app, frame.area()))
            .unwrap();
        terminal
    }

    #[test]
    fn numbers_sit_at_the_right_and_text_at_the_left() {
        let df = df!("name" => ["ann", "bo"], "qty" => [7i64, 1234]).unwrap();
        let terminal = drawn(df);
        // Columns are 15 wide and one apart: name in cells 0..15, qty in 16..31.
        let header = line(&terminal, 1);
        assert!(header.starts_with("name "), "{header:?}");
        assert_eq!(&header[16..31], "            qty", "{header:?}");
        let first = line(&terminal, 3);
        assert!(first.starts_with("ann "), "{first:?}");
        assert_eq!(&first[16..31], "              7", "{first:?}");
        assert_eq!(&line(&terminal, 4)[16..31], "           1234");
    }

    #[test]
    fn an_id_is_never_reformatted_and_a_long_one_keeps_its_leading_digits() {
        // 20 digits in a column of 15: cut at the right with the mark, not at the left.
        let df = df!("user_id" => [1234567890123i64], "big" => ["12345678901234567890"]).unwrap();
        let big = df
            .clone()
            .lazy()
            .with_column(col("big").cast(DataType::Decimal(Some(38), Some(0))))
            .collect()
            .unwrap();
        let terminal = drawn(big);
        let row = line(&terminal, 3);
        assert_eq!(&row[0..15], "  1234567890123", "{row:?}");
        let cut: String = row.chars().skip(16).take(15).collect();
        assert_eq!(cut, "12345678901234…", "{row:?}");
    }

    #[test]
    fn a_long_text_is_cut_with_the_mark() {
        assert_eq!(fit_text("abcdef", 6), "abcdef");
        assert_eq!(fit_text("abcdefg", 6), "abcde…");
        assert_eq!(fit_text("añb", 2), "a…");
        assert_eq!(fit_text("abc", 0), "…");
    }
}
