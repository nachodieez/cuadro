//! Terminal rendering for all modes and overlays.
//!
//! The top-level entry point is [`ui_named`], which routes to a full-screen renderer
//! ([`render_chart`]) or builds the main table view with overlays (the column list,
//! [`render_stats_popup`], [`render_help_popup`], [`render_unique_values_popup`]).
//!
//! Colors come from the active [`Theme`] resolved at startup; each renderer
//! receives `theme: &Theme` and reads semantic slots (`theme.bg`, `theme.accent`,
//! `theme.series[N]`, …). Viewport windowing is handled by [`count_visible_from`],
//! which computes how many columns fit a given terminal width starting from a
//! column offset.

use crate::app::{AggFunc, App, Mode, SortDirection};
use crate::config;
use crate::theme::Theme;
use polars::prelude::{DataType, Series};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Clear, Paragraph, Row, Table};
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

/// A column's name in its header, `width` cells wide, and whether it fits whole. The
/// first `folder` characters of a key column's name are its map's part (`details.` in
/// `details.channel`): drawn `dim`, and cut first, from their start, when the name does
/// not fit, so the key stays readable (`…ls.channel`, then `…channel`).
fn header_line(
    label: String,
    folder: Option<usize>,
    width: usize,
    dim: Style,
) -> (Line<'static>, bool) {
    let total = label.chars().count();
    let Some(part) = folder.filter(|&p| p > 0 && p < total) else {
        let fits = total <= width;
        return (Line::from(label), fits);
    };
    let map: String = label.chars().take(part).collect();
    let key: String = label.chars().skip(part).collect();
    if total <= width {
        return (
            Line::from(vec![Span::styled(map, dim), Span::raw(key)]),
            true,
        );
    }
    let key_width = total - part;
    if key_width < width {
        let keep = width - key_width - 1;
        let tail: String = map.chars().skip(part - keep).collect();
        let line = Line::from(vec![
            Span::styled(format!("{ELLIPSIS}{tail}"), dim),
            Span::raw(key),
        ]);
        return (line, true);
    }
    (Line::from(fit_text(&key, width)), key_width <= width)
}

/// One cell of the table, `width` cells wide.
///
/// None → muted ∅ glyph so a real null is distinguishable from an empty-string cell.
/// A number sits at the right edge of its column, so digits line up; the text is never
/// reformatted, so an id stays the plain full number. A value wider than its column is
/// cut at the right with `…`, numbers included: the leading digits are the ones to keep.
fn format_cell<'a>(
    value: Option<&str>,
    theme: &Theme,
    numeric: bool,
    width: usize,
    split: Option<&crate::maps::list::ListForm>,
) -> Cell<'a> {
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
        // A list too long for its column is said by how many items it has: in
        // brackets, or split at the separator chosen with `t`.
        Some(s) if !numeric && s.starts_with('[') => match crate::maps::list_line(s, width) {
            Some(items) => Cell::from(items).style(Style::default().fg(theme.fg_dim)),
            None => Cell::from(fit_text(s, width)),
        },
        Some(s) if split.is_some() => {
            match split.and_then(|form| crate::maps::list::list_line(s, width, form)) {
                Some(items) => Cell::from(items).style(Style::default().fg(theme.fg_dim)),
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

/// The screen of a table with no tab name to say: the tests draw it this way.
#[cfg(test)]
pub fn ui(frame: &mut Frame, app: &mut App, area: Rect) {
    ui_named(frame, app, area, None);
}

/// The screen of a table, `name` being its tab's name when no strip shows it (one tab,
/// not pinned). The table's frame says that name; a chart takes the frame away, so it
/// says it at the right of its status line.
pub fn ui_named(frame: &mut Frame, app: &mut App, area: Rect, name: Option<&str>) {
    let theme = app.theme;

    if matches!(app.mode, Mode::Plot) {
        render_chart(frame, app, theme, area, name);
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
            // The first column from which the cursor's column fits whole: counted from
            // where the window will start, as the columns there may be wider.
            while at
                >= app.viewport.col + count_visible_from(&scroll_widths, app.viewport.col, scroll_w)
            {
                app.viewport.col += 1;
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
            let dim = Style::default().fg(theme.fg_dim);
            let (line, fits) = header_line(label, app.folder_part(i), width as usize, dim);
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

    // The columns `t` made lists split at a separator.
    let splits: Vec<Option<crate::maps::list::ListForm>> = vis_cols
        .iter()
        .map(|&i| {
            let name = app.headers.get(i)?;
            app.info.separators.get(name)?;
            match app.info.chosen.get(name) {
                Some(crate::kind::Kind::List) => Some(app.form_of(name)),
                _ => None,
            }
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
                    .zip(&splits)
                    .map(|((s, (&width, &numeric)), split)| {
                        let opt = s
                            .as_ref()
                            .and_then(|series| series.str().ok())
                            .and_then(|ca| ca.get(i));
                        format_cell(opt, theme, numeric, width as usize, split.as_ref())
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
                .title(format!(
                    " {} ",
                    app.title.as_deref().unwrap_or(&app.file_path)
                ))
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
        // The separator prompt of `t` is typed in this line.
        Mode::Info if app.info.asking.is_some() => {
            let (bar_text, bar_style) = get_bar(app, theme);
            Paragraph::new(bar_text).style(bar_style)
        }
        // The card has the keys, and the line still says where the table stands.
        Mode::Normal | Mode::RowCard | Mode::Info => {
            Paragraph::new(normal_status(app, theme, chunks[1].width))
        }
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

    // The column list, also under an info box opened from it.
    if app.mode == Mode::ColumnsView || app.info.open.as_ref().is_some_and(|i| i.from_list) {
        crate::glance::render(frame, app, theme, chunks[0]);
    }

    if app.mode == Mode::Info {
        render_stats_popup(frame, app, theme, chunks[0]);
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
            let values = app.row_values();
            let maps = app.card_maps(&values);
            card.render(
                frame,
                theme,
                place,
                focused,
                title,
                &app.headers,
                &app.layout,
                &values,
                &maps,
                app.state.selected_column(),
            );
        }
        app.row_card = Some(card);
    }

    // Over the table only: the status line and the key bar stay in view.
    if let Some(view) = app.value_view.as_mut() {
        view.render(frame, theme, chunks[0]);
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

/// The info box of a column (`e`, [`crate::info`]), read again if the view changed. It
/// stays above the two bottom lines, which say what the keys do and where the table is.
fn render_stats_popup(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect) {
    app.refresh_info();
    if let Some(info) = app.info.open.as_mut() {
        info.render(frame, theme, area);
    }
}

fn render_help_popup(frame: &mut Frame, app: &mut App, theme: &Theme) {
    let text = help_text(theme);
    // As wide as its longest line, so no line is cut, within the frame.
    let full = frame.area();
    let widest = text.lines.iter().map(|l| l.width()).max().unwrap_or(0) as u16;
    let width = (widest + 4).max(40).min(full.width.saturating_sub(2));
    let height = (full.height * 4 / 5).max(10).min(full.height);
    let area = Rect::new(
        full.x + full.width.saturating_sub(width) / 2,
        full.y + full.height.saturating_sub(height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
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
    ranked_bar(NORMAL_KEYS, theme, width)
}

const NORMAL_KEYS: &[(&str, &str, u8)] = &[
    ("/", "Search", 9),
    ("f", "Filter", 9),
    ("s", "Sort", 8),
    ("b", "Group-by", 3),
    ("p", "Chart", 2),
    ("i", "Inspector", 4),
    ("u", "Unique", 8),
    ("(", "Open", 1),
    ("y", "Copy", 7),
    ("w", "Export", 5),
    ("?", "Help", 10),
    ("q", "Back", 10),
];

/// A key bar of `(key, what it does, rank)`: when the pane is too narrow for all of
/// them, the lowest rank is left out first and the rest keep their order.
fn ranked_bar<'a>(items: &[(&str, &str, u8)], theme: &Theme, width: u16) -> Line<'a> {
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
    let mut kept: Vec<(&str, &str, u8)> = items.to_vec();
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
        Mode::Info if app.info.asking.is_some() => {
            let keys = [
                ("type", "Separator", 8),
                ("Enter", "Split at it", 10),
                ("Esc", "Cancel", 10),
            ];
            return ranked_bar(&keys, theme, width);
        }
        Mode::Info => {
            return ranked_bar(&crate::info::key_bar(app.info.open.as_ref()), theme, width)
        }
        Mode::Search => (&[("Enter", "Jump"), ("Esc", "Cancel")], &[]),
        Mode::Filter => (&[("Enter", "Confirm"), ("Esc", "Cancel")], &[]),
        Mode::Export => (&[("Enter", "Write"), ("Esc", "Cancel")], &[]),
        Mode::Plot => {
            return match app.plot.chart.as_ref() {
                Some(chart) => ranked_bar(&chart.keys(), theme, width),
                None => Line::default(),
            }
        }
        Mode::ThemePicker => (
            &[("j / k", "Navigate"), ("Enter", "Keep"), ("Esc", "Cancel")],
            &[],
        ),
        Mode::MapKeys if app.map_keys.as_ref().is_some_and(|k| k.pick.is_some()) => {
            let verb = app
                .map_keys
                .as_ref()
                .and_then(|k| k.pick)
                .map_or("Pick", |p| p.verb());
            let keys = [
                ("type", "Narrow", 8),
                ("↑ ↓", "Move", 7),
                ("Enter", verb, 10),
                ("Esc", "Cancel", 10),
            ];
            return ranked_bar(&keys, theme, width);
        }
        Mode::MapKeys if app.map_keys.as_ref().is_some_and(|k| k.searching) => (
            &[("Tab", "Tick"), ("Enter", "Keep"), ("Esc", "Clear")][..],
            &[][..],
        ),
        Mode::MapKeys => {
            // Left out from the least needed when the pane is narrow.
            let keys = [
                ("Enter", "Values of the key", 9),
                ("c", "As a column", 8),
                ("f", "Filter", 6),
                ("p", "Chart", 6),
                ("Space", "Tick", 7),
                ("a", "All", 4),
                ("/", "Narrow", 3),
                ("y", "Copy", 5),
                ("M", "Copy list", 2),
                ("L", "Rows", 7),
                ("Esc", "Close", 10),
            ];
            return ranked_bar(&keys, theme, width);
        }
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
            Some(v) if v.searching && v.is_text() => {
                (&[("Enter", "Search"), ("Esc", "Cancel")][..], &[][..])
            }
            Some(v) if v.searching => (&[("Enter", "Keep"), ("Esc", "Clear")][..], &[][..]),
            // A plain value moves with Vim's keys; left out from the least needed when
            // the pane is narrow.
            Some(v) if v.is_selecting() => {
                let keys = [
                    ("h j k l w b e", "Grow", 8),
                    ("y", "Copy selection", 10),
                    ("Y", "Copy all", 5),
                    ("Esc", "Leave selection", 9),
                ];
                return ranked_bar(&keys, theme, width);
            }
            Some(v) if v.is_text() => {
                let (n, esc) = if v.has_search() {
                    (("n / N", "Next match", 8), ("Esc", "Clear search", 10))
                } else {
                    (("/", "Search", 8), ("Esc", "Close", 10))
                };
                let keys = [
                    ("h j k l", "Move", 9),
                    ("w b e", "Items", 5),
                    n,
                    ("v", "Select", 6),
                    ("y", "Copy item", 7),
                    ("Y", "Copy all", 4),
                    esc,
                ];
                return ranked_bar(&keys, theme, width);
            }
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
            let rows = match app.list_line() {
                Some(crate::glance::ListLine::Column(col)) => {
                    app.is_map_column(col) || app.list_form(col).is_some()
                }
                _ => false,
            };
            let keys = crate::glance::key_bar(app.columns_view.searching, rows);
            return ranked_bar(&keys, theme, width);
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
                // Left out from the least needed when the pane is narrow. A list's
                // elements share their rows: no sum per element.
                let keys: Vec<(&str, &str, u8)> = [
                    ("/", "Search", 3),
                    ("j / k", "Navigate", 1),
                    ("Space", "Tick", 8),
                    ("a", "All", 4),
                    ("m", "Sum a column", 5),
                    ("y", "Copy", 6),
                    ("M", "Copy list", 2),
                    ("C", "Copy as SQL", 7),
                    ("Enter", "Apply filter", 9),
                    ("Esc", "Close", 10),
                ]
                .into_iter()
                .filter(|(k, _, _)| *k != "m" || app.unique_values.list.is_none())
                .collect();
                return ranked_bar(&keys, theme, width);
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
/// first, always in the same place (with a filter on, the rows left of the whole table
/// and their share), then what shapes the view (group-by, search, filters, sort), each
/// in its own colour, and last that the result was cut, when it was. The file is named
/// in the table's title and the keys in the bar below, so neither is repeated here.
/// A line too long for `width` loses the keys after the parts first, then the end of
/// the parts; the row count and the cut are never shortened.
fn normal_status<'a>(app: &App, theme: &Theme, width: u16) -> Line<'a> {
    let base = Style::default().bg(theme.bg_alt);
    let dim = base.fg(theme.fg_dim);
    let sep = base.fg(theme.border_idle);
    let group = |n: usize| crate::app::group_digits(&n.to_string());
    let row = app
        .state
        .selected()
        .map_or(0, |i| i.saturating_add(1).min(app.view.height()));
    // A grouped view's rows are groups, not rows of the table: no share of them.
    let rows = if app.filter.filters.is_empty() || app.groupby.active {
        group(app.view.height())
    } else {
        crate::app::share_of_rows(app.view.height(), app.df.height())
    };
    let head = format!(" Row {}/{} | {}", group(row), rows, app.column_counter());
    // The parts: a label that can go when room is short, what each says, its colour,
    // and the key that undoes it.
    let mut parts: Vec<(&str, String, Color, &str)> = Vec::new();
    let mut part = |label: &'static str, text: String, fg: Color, keys: &'static str| {
        parts.push((label, text, fg, keys))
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
            .map(|(i, func)| format!("{}[{}]", app.groupby.saved_headers[*i], func.symbol()))
            .collect::<Vec<_>>()
            .join(" ");
        part(
            "",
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
            "",
            format!("Group by {}", keys),
            theme.warn,
            "b toggles a key · a picks the summary · B runs",
        );
    }
    if !app.search.results.is_empty() {
        part(
            "",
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
    if let Some(filters) = filters_text(app) {
        let filters = filters
            .strip_prefix("Filter ")
            .unwrap_or(&filters)
            .to_string();
        part("Filter ", filters, theme.info, "F clears");
    }
    if let Some(ref err) = app.sort.error {
        part("", format!("Sort error: {}", err), theme.error, "S clears");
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
        part("Sort: ", sorts, theme.info, "S clears");
    }
    let cut = app
        .partial
        .then(|| format!("first {} rows only", group(app.cut_rows())));

    // Shorten from the end: first the keys, then the labels (`Sort: amount▲` reads as
    // `amount▲`), then the end of the parts themselves.
    let cells = |text: &str| Span::raw(text).width();
    let fixed = cells(&head) + cut.as_deref().map_or(0, |c| 3 + cells(c));
    let total = |parts: &[(&str, String, Color, &str)]| {
        fixed
            + parts
                .iter()
                .map(|(label, text, _, k)| {
                    let keys = if k.is_empty() { 0 } else { 3 + cells(k) };
                    3 + cells(label) + cells(text) + keys
                })
                .sum::<usize>()
    };
    let room = width as usize;
    for i in (0..parts.len()).rev() {
        if total(&parts) <= room {
            break;
        }
        parts[i].3 = "";
    }
    for i in (0..parts.len()).rev() {
        if total(&parts) <= room {
            break;
        }
        parts[i].0 = "";
    }
    while let Some(over) = total(&parts).checked_sub(room).filter(|&o| o > 0) {
        let Some((_, text, _, _)) = parts.last_mut() else {
            break;
        };
        let length = text.chars().count();
        if length > over + 4 {
            *text = text.chars().take(length - over - 1).collect::<String>() + "…";
        } else {
            parts.pop();
        }
    }

    let mut spans = vec![Span::styled(head, dim)];
    for (label, text, fg, k) in parts {
        spans.push(Span::styled(" | ", sep));
        spans.push(Span::styled(format!("{label}{text}"), base.fg(fg)));
        if !k.is_empty() {
            spans.push(Span::styled(format!(" · {}", k), dim));
        }
    }
    if let Some(cut) = cut {
        spans.push(Span::styled(" | ", sep));
        spans.push(Span::styled(cut, base.fg(theme.warn)));
    }
    Line::from(spans).style(base)
}

/// `Filter region: North · amount: >= 10`, or `None` when nothing is filtered.
fn filters_text(app: &App) -> Option<String> {
    if app.filter.filters.is_empty() {
        return None;
    }
    let filters = app
        .filter
        .filters
        .iter()
        .map(|(col, q)| format!("{}: {}", col, app.filter_text(col, q)))
        .collect::<Vec<_>>()
        .join(" · ");
    Some(format!("Filter {}", filters))
}

/// A chart takes the table's place: the chart, then the status line (what is drawn,
/// and the filters that shape the rows it is drawn from, and at its right the tab's
/// `name` when no strip shows it), then its keys.
fn render_chart(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, name: Option<&str>) {
    let chunks = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(area);
    app.chart_all_rows();
    app.chart_map_keys();
    let Some(mut chart) = app.plot.chart.take() else {
        return;
    };
    chart.render(
        frame.buffer_mut(),
        theme,
        chunks[0],
        &app.view,
        app.view_version,
    );
    let base = Style::default().bg(theme.bg_alt);
    let dim = base.fg(theme.fg_dim);
    let mut parts: Vec<(Span, u8)> = chart
        .status()
        .into_iter()
        .map(|(text, rank)| (Span::styled(text, dim), rank))
        .collect();
    let filters = filters_text(app);
    if let Some(filters) = &filters {
        let body = filters.strip_prefix("Filter ").unwrap_or(filters);
        parts.push((Span::styled(" | ", base.fg(theme.border_idle)), 0));
        parts.push((
            Span::styled("Filter ", base.fg(theme.info)),
            STATUS_FILTER_LABEL,
        ));
        parts.push((Span::styled(body.to_string(), base.fg(theme.info)), 0));
    }
    // A cut result says so last, as on the table's status line, and is never cut away.
    if app.partial {
        let rows = crate::app::group_digits(&app.cut_rows().to_string());
        parts.push((Span::styled(" | ", base.fg(theme.border_idle)), 0));
        parts.push((
            Span::styled(format!("first {rows} rows only"), base.fg(theme.warn)),
            0,
        ));
    }
    let filters_at = filters
        .as_ref()
        .map(|_| parts.len() - 1 - if app.partial { 2 } else { 0 });
    let room = chunks[1].width as usize;
    let used = parts.iter().map(|(s, _)| s.width()).sum::<usize>();
    let mut spans = fit_status(parts, filters_at, room);
    if let Some((pad, name)) = name.and_then(|n| name_at_right(used, n, room)) {
        spans.push(Span::styled(" ".repeat(pad), base));
        spans.push(Span::styled(
            name,
            base.fg(theme.accent).add_modifier(Modifier::BOLD),
        ));
    }
    // Styled like the table's status line, so it keeps its shape when the chart opens.
    frame.render_widget(Paragraph::new(Line::from(spans).style(base)), chunks[1]);
    app.plot.chart = Some(chart);
    frame.render_widget(
        Paragraph::new(shortcut_bar(app, theme, chunks[2].width)),
        chunks[2],
    );
}

/// The fewest characters a tab's name is cut to at the right of a chart's status line,
/// not counting the `…`; with less room it is left out.
const MIN_NAME: usize = 6;

/// The tab's name at the right of a chart's status line whose parts take `used` cells
/// of `room`: the spaces before it and ` name `, one cell from the edge. It gives way
/// before every part: it keeps two cells from them, is cut first (`r7 · buy…`), back to
/// the last letter or digit so no blank or separator is left before the `…`, and is
/// left out below [`MIN_NAME`] characters or when the parts do not all fit.
fn name_at_right(used: usize, name: &str, room: usize) -> Option<(usize, String)> {
    let cells = |text: &str| Span::raw(text).width();
    // Two cells from the parts, and a space on each side of the name.
    let free = room.checked_sub(used + 2 + 2)?;
    let name = if cells(name) <= free {
        name.to_string()
    } else {
        let mut cut = String::new();
        for c in name.chars() {
            if cells(&cut) + cells(&c.to_string()) + 1 > free {
                break;
            }
            cut.push(c);
        }
        // `r8 · …` would end in a separator: the cut ends on a word's last character.
        cut.truncate(cut.trim_end_matches(|c: char| !c.is_alphanumeric()).len());
        if cut.chars().count() < MIN_NAME {
            return None;
        }
        cut.push(ELLIPSIS);
        cut
    };
    let text = format!(" {name} ");
    Some((room - used - cells(&text), text))
}

/// The rank of the `Filter ` label in a chart's status line: it goes after the mean
/// and the range, before the count of bins.
const STATUS_FILTER_LABEL: u8 = 4;

/// The status line of a chart in `room` cells: the parts of the lowest rank are left
/// out first, so no number is cut (rank 0 is never left out). Still too long, the
/// filters (the part at `filters`) lose their end, and nothing else is cut.
fn fit_status(
    mut parts: Vec<(Span<'static>, u8)>,
    mut filters: Option<usize>,
    room: usize,
) -> Vec<Span<'static>> {
    let total = |parts: &[(Span, u8)]| parts.iter().map(|(s, _)| s.width()).sum::<usize>();
    while total(&parts) > room {
        let Some(lowest) = (0..parts.len())
            .filter(|i| parts[*i].1 > 0)
            .min_by_key(|i| parts[*i].1)
        else {
            break;
        };
        parts.remove(lowest);
        // The filters are after the part left out: one place nearer the start.
        filters = filters.map(|f| if f > lowest { f - 1 } else { f });
    }
    let over = total(&parts).saturating_sub(room);
    if let Some(f) = filters.filter(|_| over > 0) {
        let span = &mut parts[f].0;
        let keep = span.width().saturating_sub(over + 1);
        span.content = (span.content.chars().take(keep).collect::<String>() + "…").into();
    }
    parts.into_iter().map(|(s, _)| s).collect()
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
        // Drawn by `render_chart`.
        Mode::Plot => (String::new(), Style::default().bg(theme.bg_alt)),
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
                match app.unique_values.list {
                    Some(_) => format!(" Elements of {} ", col),
                    None => format!(" Values of {} ", col),
                }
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
                    // A key of a map has two more words: has it, or not.
                    if app.is_key_column(filter_column(app)) {
                        format!(
                            " Filter {}: _   (has, no, a text, or > < >= <= = != and a number; or paste a list) ",
                            filter_column(app),
                        )
                    } else {
                        format!(
                            " Filter {}: _   (a text, or > < >= <= = != and a number; or paste a list) ",
                            filter_column(app),
                        )
                    },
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
        // `t` chose `list`: the separator, proposed and editable.
        Mode::Info if app.info.asking.is_some() => {
            let ask = app.info.asking.as_ref().expect("asking");
            (
                format!(
                    " List: split {} at {}_   (the separator found most often among | , ;) ",
                    ask.name, ask.text
                ),
                Style::default()
                    .bg(theme.info)
                    .fg(theme.bg)
                    .add_modifier(Modifier::BOLD),
            )
        }
        // Drawn by `normal_status`.
        Mode::Normal | Mode::RowCard | Mode::Info => {
            (String::new(), Style::default().bg(theme.bg_alt))
        }
    }
}

/// The logo for the top of the help: a gold frame around a table, and the name.
const LOGO: [&str; 7] = [
    "▄▄▄▄▄▄▄▄▄▄▄▄▄",
    "█   │       █                         ╷",
    "█───┼───────█   ╭───╴ ╷   ╷ ╶───╮ ╭───┤ ┌──╴ ╭───╮",
    "█   │       █   │     │   │ ╭───┤ │   │ │    │   │",
    "█───┼───────█   ╰───╴ ╰───╯ ╰───┘ ╰───┘ ╵    ╰───╯",
    "█   │       █",
    "▀▀▀▀▀▀▀▀▀▀▀▀▀",
];

/// The logo in the theme's colours: the frame in its yellow, the table inside dim, the
/// name in the text colour.
fn logo_lines(theme: &Theme) -> Vec<Line<'static>> {
    LOGO.iter()
        .map(|row| {
            let mut spans = vec![Span::raw(" ")];
            for (i, c) in row.chars().enumerate() {
                let fg = match c {
                    '▄' | '█' | '▀' => theme.warn,
                    _ if i < 13 => theme.fg_dim,
                    _ => theme.fg,
                };
                spans.push(Span::styled(c.to_string(), Style::default().fg(fg)));
            }
            Line::from(spans)
        })
        .collect()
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
    let mut lines = vec![Line::raw("")];
    lines.extend(logo_lines(theme));
    lines.extend([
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
        key(
            "i",
            "Every column at a glance; Enter goes to it, Space hides or",
        ),
        key("", "  shows, a shows all, ! pins, e its info, / searches"),
        key("K", "Row card: this row as a list of column and value"),
        key(
            "",
            "  there: / narrows, Enter goes to the column, l opens the value",
        ),
        key("Enter", "The whole value of this cell"),
        Line::raw(""),
        section("The whole value (Enter), with Vim's keys"),
        key("h j k l", "Character · wrapped line, keeping the column"),
        key(
            "w b e ge",
            "Next item, its start, its end, end of the one before",
        ),
        key("", "  an item ends at blanks | , ; = brackets and quotes:"),
        key("", "  on 12|7|305 w goes 12 → 7 → 305; 6.34 is one item"),
        key("W B E gE", "The same by words between blanks"),
        key(
            "0 ^ $",
            "Start, first letter, end of the line · g_ last letter",
        ),
        key("gg / G", "First / last line · 5G line 5 · gj gk as j k"),
        key("Ctrl-d / u", "Half a page down / up"),
        key("f t F T", "To a character (t: before it) · ; , again"),
        key(
            "/ ?  n N",
            "Search forward / back, plain text · next / previous",
        ),
        key("* #", "Search the item under the cursor, forward / back"),
        key("v", "Select with the same keys; y copies it"),
        key(
            "y / Y",
            "Copy the item under the cursor (or the next one) / all",
        ),
        key("5l 3w", "A count before a key repeats it"),
        key("Esc", "Leave the selection, then the search, then close"),
        key("Click / drag", "Place the cursor / select"),
        Line::raw(""),
        section("Maps (columns of key and value)"),
        key("(", "Open the map: its keys become columns in its place"),
        key("", "  the keys in 10% of the rows or more, at most 30; the"),
        key("", "  rest in one map.… column, which ( opens too; ( on a"),
        key("", "  key that holds maps opens it one level deeper"),
        key(")", "On a key: close its map, the map is back (U undoes)"),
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
        key("", "  filter by; Space ticks, c makes columns, y / M copy;"),
        key("", "  each key's type; p charts a key, f filters on it"),
        key(
            "f s b D",
            "On a closed map: which key? Type to narrow, Enter; the",
        ),
        key("", "  key's column comes beside the map and is filtered,"),
        key("", "  sorted, grouped or compared as any column"),
        key(
            "has / no",
            "In the filter of a key: rows whose map has it / not",
        ),
        key(
            "p",
            "On a closed map: a bar per key, its share of the rows;",
        ),
        key("", "  Tab the sums of number keys; Enter charts the key"),
        key("", "  (Esc back to the keys), f keeps the rows with it"),
        key(
            "i (",
            "On a map's line: a line per key under it; Space shows",
        ),
        key("", "  the key as a column, ) closes; e has a map's keys"),
        key(
            "K",
            "A map in the row card: a line per key; Enter goes to its",
        ),
        key("", "  column"),
        key(
            "L",
            "A map as rows, in a new tab: a row per key, with every",
        ),
        key(
            "",
            "  column of its row, map.key and map.value in its place;",
        ),
        key(
            "",
            "  also in u and in i on the map's line; q closes the tab",
        ),
        key(
            "",
            "  keyed by data (ids, dates as keys): ( refuses, L opens",
        ),
        key("", "  it; p sums the values per key (30 largest, or every"),
        key("", "  number key in key order, in ranges); Enter: its rows"),
        Line::raw(""),
        section("Lists ([1, 2], [\"a\"], [a, b])"),
        key("u", "Each element, with the rows that hold it; tick and"),
        key("", "  Enter keeps the rows holding any (holds [...]); all"),
        key(
            "",
            "  ticked but a few: holding none of them (holds none of)",
        ),
        key("L", "A row per item in a new tab: list.n and list.item"),
        key("p", "The elements by the rows that hold them"),
        key("i / e", "Items per list and the most common elements"),
        key("t", "In e: read a text as a list split at | , or ;"),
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
        key(
            "* / x",
            "Keep / drop the rows with the value under the cursor",
        ),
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
        key("a", "Cycle aggregation  [Σ μ # ↓ ↑ ½ ≠]"),
        key("", "  ½ median · ≠ different values"),
        key("B", "Execute / clear group-by"),
        Line::raw(""),
        section("Charts"),
        key("p", "Chart this column, or the block"),
        key("", "  number: histogram (bars for an id"),
        key("", "  or a category: t in e) · text: bars"),
        key("", "  date: rows per day"),
        key("v", "Versus: draw against a column"),
        key("", "  two numbers: scatter · number and"),
        key("", "  text: a box per value · two texts:"),
        key("", "  a grid of counts · with a date: over time"),
        key("b", "By: colour a scatter, split a time series"),
        key("Enter", "Keep the bin, bar, value, cell or time"),
        key("", "  scatter: go to the point's row"),
        key("o", "Go to a row of it"),
        key("Tab", "Another view: histogram → percentiles"),
        key("", "  → share curve → running total · boxes → histograms"),
        key("", "  · lines → shares · times → weekday × hour"),
        key("", "  · bars → values by rows · grid → shares"),
        key("", "  · scatter → the median in ranges"),
        key("h / l", "Bin, or time, before / after"),
        key("1-9", "Share curve: top 0.1% 0.5% 1% … 50%"),
        key("g / G", "First / last bin, bar or time"),
        key("j / k", "Bars, boxes, grid: next / previous"),
        key("m", "Bars, grid: rows, sum, mean, median"),
        key("s", "Bars: sort by the measure"),
        key("> / <", "Keep the rows from / up to the bin"),
        key("c", "Histogram: add a cutoff (typed, or at the bin)"),
        key("", "  it reads rows, percentile, share of the sum"),
        key("j / k  d", "Histogram: pick a cutoff · drop it"),
        key("", "  under the axis: the strip of p25–p75 █, p10–p90 ▒,"),
        key("", "  p1–p99 ░, rows beyond ·, median │, mean ◆"),
        key("+ / -", "More / fewer bins · time: the step"),
        key("h j k l", "Scatter: the next point · grid: the next cell"),
        key("V", "Scatter: a box to keep, grown with h j k l"),
        key("x / y", "Log scale along / up the side"),
        key("Y", "Copy the chart as text"),
        key("M", "Copy its numbers as a Markdown table"),
        key("Esc / p", "Back (to the chart before v) / close"),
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
        key("", "  a map's key is found there by its path, made or not;"),
        key("", "  on a closed map: which key? first"),
        key(
            "q q",
            "Close this tab (the last one quits); not a pinned tab",
        ),
        key("", "  the first q only says what the second does"),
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
        key(
            "Click in i",
            "Puts the cursor on the line; a double click goes",
        ),
        key("", "  there, as Enter; a click outside closes the list"),
        Line::raw(""),
        section("Other"),
        key("q", "Back one step: closes a popup, a chart, the value"),
        key("", "  or the card as Esc does; on a grouped table, back to"),
        key(
            "",
            "  the table as it was before the group-by (U groups again)",
        ),
        key(
            "U / Ctrl-r",
            "Undo / redo the last change: filter, sort, columns",
        ),
        key("u", "Unique values popup (searchable, Enter to filter)"),
        key(
            "",
            "  with each value's share of the rows; m sums a column too",
        ),
        key(
            "",
            "  C copies ticked values as SQL, y the value, M a table",
        ),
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
        key("", "  a map's key as element_at(map, 'key'), cast to a"),
        key("", "  number when compared with one; a deeper key through"),
        key("", "  json_extract_scalar"),
        key("M", "Copy the view (or the selection) as a Markdown table"),
        key("v", "Select a block: move to grow it, Esc ends it"),
        key("", "  the bottom line shows its count, and for numbers"),
        key("", "  the sum, median, min and max; else different values"),
        key("", "  y copies the block with column names, Y whole rows"),
        key("e", "Info box: the facts of the column for its kind"),
        key("", "  id, measure, category, flag, date; t switches it"),
        key("", "  j/k a line, Enter acts on it (go to, keep rows)"),
        key("", "  h/l pick a value on a line of several; Tab a column"),
        key("", "  y copies a value, M the box; with a filter: all rows"),
        key("?", "Toggle this help"),
        key("q q / Q", "Quit: q twice (the first only asks), Q at once"),
        Line::raw(""),
    ]);
    Text::from(lines)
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
    // A list's values are its elements, each counted by the rows that hold it.
    let list = app.unique_values.list.is_some();
    let title = format!(
        " {}: {} ({} shown{}) ",
        if list { "Elements" } else { "Unique" },
        col_name,
        app.unique_values.filtered.len(),
        truncated_note
    );

    // As wide as what it holds: the longest value and count, or the title, within the
    // frame; as tall as its rows, up to most of the frame. Measured on every value, not
    // only the narrowed ones, so the popup keeps its size while typing a search.
    let uv = &app.unique_values;
    // A list's lines for no element and for an empty element are said in words.
    let value_w = uv
        .values
        .iter()
        .map(|(v, _)| match (uv.list.is_some(), v.as_str()) {
            (true, "(null)") => "(no items)".len(),
            (true, "") => "(empty element)".len(),
            _ => v.chars().count(),
        })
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
    let value_head = match (numeric, list) {
        (true, _) => Line::from("Value").right_aligned(),
        (false, true) => Line::from("Element"),
        (false, false) => Line::from("Value"),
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
                match (numeric, list && val.is_empty()) {
                    (true, _) => Cell::from(Line::from(val.clone()).right_aligned())
                        .style(Style::default().fg(theme.fg)),
                    // An element with no text (`[, x]`) still has a line to tick.
                    (false, true) => Cell::from(Line::from("(empty element)"))
                        .style(Style::default().fg(theme.fg_dim)),
                    // The rows whose list has no element: an empty cell or `[]`.
                    (false, false) if list && val == "(null)" => {
                        Cell::from(Line::from("(no items)"))
                            .style(Style::default().fg(theme.fg_dim))
                    }
                    (false, false) => {
                        Cell::from(Line::from(val.clone())).style(Style::default().fg(theme.fg))
                    }
                },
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

/// A statistic as it reads best: thousands grouped, no decimals on a whole number of
/// a whole-number column, two decimals otherwise.
pub(crate) fn stat_text(value: Option<f64>, integer: bool) -> String {
    match value {
        None => "—".to_string(),
        Some(v) if integer && v.fract() == 0.0 => crate::app::group_digits(&format!("{:.0}", v)),
        Some(v) => crate::app::group_digits(&format!("{:.2}", v)),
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
    use ratatui::layout::Position;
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
    use ratatui::layout::Position;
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

    /// 1,000 orders: a quarter closed, cities in turn, amounts 0 to 999.
    fn orders() -> App {
        let n = 1000;
        let df = df!(
            "status" => (0..n).map(|i| ["open", "closed", "open", "paid"][i % 4]).collect::<Vec<_>>(),
            "city" => (0..n).map(|i| ["Lyon", "Nice", "Metz", "Brest", "Lille"][i % 5]).collect::<Vec<_>>(),
            "amount" => (0..n as i64).collect::<Vec<_>>()
        )
        .unwrap();
        App::new(df, "orders.csv".to_string(), crate::theme::default_theme())
    }

    fn status_text(app: &App, width: u16) -> String {
        let line = normal_status(app, crate::theme::default_theme(), width);
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn with_a_filter_the_status_line_says_the_rows_left_and_their_share() {
        let mut app = orders();
        assert_eq!(status_text(&app, 150), " Row 1/1,000 | Col 1/3");
        app.add_filter("status", "= closed").unwrap();
        // i % 4 == 1: 250 of 1,000 rows. i % 5 == 1 too: i % 20 == 1, 50 rows.
        assert!(status_text(&app, 150)
            .starts_with(" Row 1/250 of 1,000 rows (25.0%) | Col 1/3 | Filter status: = closed"));
        app.add_filter("city", "= Nice").unwrap();
        assert!(status_text(&app, 150).starts_with(" Row 1/50 of 1,000 rows (5.0%) | Col 1/3"));
    }

    #[test]
    fn a_long_status_line_is_shortened_from_the_end_and_keeps_the_row_count() {
        let mut app = orders();
        app.add_filter("status", "= closed").unwrap();
        app.add_filter("city", "in [\"Nice\",\"Lyon\"]").unwrap();
        app.state.select_column(Some(2));
        app.sort_by_column();
        app.sort_by_column();
        let full = status_text(&app, 400);
        assert_eq!(
            full,
            " Row 1/100 of 1,000 rows (10.0%) | Col 3/3 | Filter status: = closed · city: \
             in [\"Nice\",\"Lyon\"] · F clears | Sort: amount▼ · S clears"
        );
        // 100 cells: the keys go first, from the end, then the labels.
        let short = status_text(&app, 100);
        assert_eq!(
            short,
            " Row 1/100 of 1,000 rows (10.0%) | Col 3/3 | status: = closed · city: \
             in [\"Nice\",\"Lyon\"] | amount▼"
        );
        // Narrower: the end of the parts goes, never the row count.
        let narrow = status_text(&app, 70);
        assert_eq!(narrow.chars().count(), 70, "{narrow}");
        assert!(narrow.starts_with(" Row 1/100 of 1,000 rows (10.0%) | Col 3/3 | status: = closed"));
        assert!(narrow.ends_with('…'), "{narrow}");
    }

    #[test]
    fn a_sort_and_two_filters_are_named_in_a_pane_of_a_hundred() {
        let n = 61_000;
        let df = df!(
            "order_id" => (0..n as i64).collect::<Vec<_>>(),
            "status" => (0..n).map(|i| ["open", "closed"][i % 2]).collect::<Vec<_>>(),
            "city" => (0..n).map(|i| ["Lyon", "Nice", "Metz", "Brest", "Lille"][i % 5]).collect::<Vec<_>>(),
            "amount" => (0..n as i64).map(|i| i * 7 % 1000).collect::<Vec<_>>()
        )
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.add_filter("status", "= closed").unwrap();
        app.add_filter("city", "= Nice").unwrap();
        app.state.select_column(Some(3));
        app.sort_by_column();
        app.state.select(Some(1203));
        // Odd and i % 5 == 1: i % 10 == 1, 6,100 rows; 6,100 / 61,000 = 10.0%. The keys
        // and the label of the sort make room for the rest.
        assert_eq!(
            status_text(&app, 100),
            " Row 1,204/6,100 of 61,000 rows (10.0%) | Col 4/4 | Filter status: = closed · city: = Nice \
             | amount▲"
        );
    }

    #[test]
    fn a_cut_result_says_so_at_the_end_of_the_status_line() {
        let mut app = orders();
        app.partial = true;
        assert_eq!(
            status_text(&app, 150),
            " Row 1/1,000 | Col 1/3 | first 1,000 rows only"
        );
        app.add_filter("status", "= closed").unwrap();
        app.add_filter("city", "= Nice").unwrap();
        app.state.select_column(Some(2));
        app.sort_by_column();
        // Shortened, the notice stays at the end.
        let short = status_text(&app, 100);
        assert!(short.chars().count() <= 100, "{short}");
        assert!(short.ends_with(" | first 1,000 rows only"), "{short}");
        assert!(
            short.starts_with(" Row 1/50 of 1,000 rows (5.0%) | Col 3/3 | "),
            "{short}"
        );
    }

    /// The screen as lines of text.
    fn screen_lines(app: &mut App, w: u16, h: u16) -> Vec<String> {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| ui(frame, app, frame.area())).unwrap();
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn a_chart_and_the_info_box_on_a_cut_result_say_so() {
        let mut app = orders();
        app.partial = true;
        app.add_filter("status", "= closed").unwrap();
        app.add_filter("city", "= Nice").unwrap();
        app.state.select_column(Some(2));
        let key = |app: &mut App, c: char| {
            crate::events::dispatch_viewer_key(
                app,
                &crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Char(c),
                    crossterm::event::KeyModifiers::NONE,
                ),
            )
        };
        // The chart's status line ends with the notice, at both sizes; the parts before
        // it are shortened, never the notice.
        key(&mut app, 'p');
        for (w, h) in [(150, 30), (100, 25), (60, 25)] {
            let lines = screen_lines(&mut app, w, h);
            let status = lines[h as usize - 2].trim_end().to_string();
            assert!(
                status.ends_with(" | first 1,000 rows only"),
                "{w}: {status}"
            );
        }
        crate::events::dispatch_viewer_key(
            &mut app,
            &crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Esc,
                crossterm::event::KeyModifiers::NONE,
            ),
        );
        // The info box's second column is of the first 1,000 rows, not of all rows.
        key(&mut app, 'e');
        let text = screen_lines(&mut app, 100, 30).join("\n");
        assert!(text.contains("these rows  first 1,000 rows"), "{text}");
        assert!(!text.contains("all rows"), "{text}");
    }

    #[test]
    fn a_grouped_view_counts_groups_without_a_share() {
        let mut app = orders();
        app.add_filter("city", "= Nice").unwrap();
        app.toggle_groupby_key();
        app.state.select_column(Some(2));
        app.cycle_groupby_agg();
        app.apply_groupby();
        let text = status_text(&app, 150);
        assert!(
            text.starts_with(" Row 1/3 | Col 1/2 | ◆ Grouped by status"),
            "{text}"
        );
    }

    #[test]
    fn a_long_text_is_cut_with_the_mark() {
        assert_eq!(fit_text("abcdef", 6), "abcdef");
        assert_eq!(fit_text("abcdefg", 6), "abcde…");
        assert_eq!(fit_text("añb", 2), "a…");
        assert_eq!(fit_text("abc", 0), "…");
    }
}

#[cfg(test)]
mod chart_status_tests {
    use super::*;

    fn fitted(parts: &[(&str, u8)], filters: Option<usize>, room: usize) -> String {
        let parts = parts
            .iter()
            .map(|(t, r)| (Span::raw(t.to_string()), *r))
            .collect();
        fit_status(parts, filters, room)
            .iter()
            .map(|s| s.content.to_string())
            .collect()
    }

    #[test]
    fn a_chart_status_line_too_long_leaves_out_whole_parts_and_never_cuts_a_number() {
        use crate::plot::measure::{
            STATUS_BINS, STATUS_MEAN, STATUS_MEDIAN, STATUS_RANGE, STATUS_WHY_LOG,
        };
        let parts = [
            (" Histogram", 0),
            (" · 18 bins", STATUS_BINS),
            (" · log X", 0),
            (" (max 289 × median)", STATUS_WHY_LOG),
            (" | median 5.07", STATUS_MEDIAN),
            (" (p10 0 · p90 116.08)", STATUS_RANGE),
            (" · mean 51.69", STATUS_MEAN),
            (" | ", 0),
            ("Filter ", STATUS_FILTER_LABEL),
            ("status: = paid", 0),
            (" | ", 0),
            ("first 3,000 rows only", 0),
        ];
        let at = |room| fitted(&parts, Some(9), room);
        // 143 cells: whole at 150.
        assert_eq!(
            at(150),
            " Histogram · 18 bins · log X (max 289 × median) | median 5.07 (p10 0 · p90 \
             116.08) · mean 51.69 | Filter status: = paid | first 3,000 rows only"
        );
        // 100: why the log, the range, then the mean go.
        assert_eq!(
            at(100),
            " Histogram · 18 bins · log X | median 5.07 | Filter status: = paid | first 3,000 \
             rows only"
        );
        // 80: the word Filter, then the count of bins.
        assert_eq!(
            at(80),
            " Histogram · log X | median 5.07 | status: = paid | first 3,000 rows only"
        );
        // 60: the median too; the filters and the cut stay.
        assert_eq!(
            at(60),
            " Histogram · log X | status: = paid | first 3,000 rows only"
        );
        // Last of all, the filters lose their end.
        assert_eq!(at(50), " Histogram · log X | stat… | first 3,000 rows only");
    }

    /// The chart's status line with the tab's name at its right, as `render_chart`
    /// puts them together.
    fn named(left: &str, name: &str, room: usize) -> String {
        let used = Span::raw(left).width();
        match name_at_right(used, name, room) {
            Some((pad, text)) => format!("{left}{}{text}", " ".repeat(pad)),
            None => left.to_string(),
        }
    }

    #[test]
    fn the_tab_name_sits_at_the_right_and_gives_way_before_every_part() {
        let bars = " Bars · sorted by rows | first 100 rows only";
        // Whole, ending one cell from the edge, at every pane size of the screen tests.
        for room in [220, 150, 100, 80] {
            let line = named(bars, "r7 · buyers", room);
            assert_eq!(Span::raw(line.as_str()).width(), room, "{room}");
            assert!(
                line.starts_with(bars) && line.ends_with("  r7 · buyers "),
                "{line:?}"
            );
        }
        // Short of room, the name is cut first and keeps two cells from the parts.
        let long = "r8 · the buyers of march by store";
        assert_eq!(named(bars, long, 64), format!("{bars}   r8 · the buyers… "));
        // The cut ends on a word's last character, never on a blank or a separator.
        assert_eq!(
            named(bars, long, 65),
            format!("{bars}    r8 · the buyers… ")
        );
        assert_eq!(named(bars, long, 58), format!("{bars}    r8 · the… "));
        // Below six characters, the `…` not counted, it is left out, and the parts are as
        // they were: `r8 · ` is `r8`.
        assert_eq!(named(bars, long, 54), bars);
        assert_eq!(named(bars, "abcdefghij", 55), format!("{bars}   abcdef… "));
        assert_eq!(named(bars, "abcdefghij", 54), bars);
        assert_eq!(named(bars, long, 53), bars);
        assert_eq!(named(bars, long, 44), bars);
        // A short name that fits whole is shown however short the room for a cut one.
        assert_eq!(named(bars, "r7", 50), format!("{bars}   r7 "));
        assert_eq!(named(bars, "r7", 49), bars);
        // Parts that do not all fit leave no room for it.
        assert_eq!(name_at_right(90, "r7", 80), None);
        // Wide characters take two cells each.
        assert_eq!(
            name_at_right(10, "東京の注文の一覧", 28),
            Some((3, " 東京の注文の… ".to_string()))
        );
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    fn parts(label: &str, folder: Option<usize>, width: usize) -> (Vec<(String, bool)>, bool) {
        let dim = Style::default().fg(Color::DarkGray);
        let (line, fits) = header_line(label.to_string(), folder, width, dim);
        let spans = line
            .spans
            .iter()
            .map(|s| (s.content.to_string(), s.style == dim))
            .collect();
        (spans, fits)
    }

    #[test]
    fn a_key_columns_map_part_is_dim_and_cut_first() {
        let name = "details.shipping.method";
        let pair = |text: &str, dim: bool| (text.to_string(), dim);
        assert_eq!(
            parts(name, Some(17), 30),
            (
                vec![pair("details.shipping.", true), pair("method", false)],
                true
            )
        );
        // Narrow: the map's part loses its start first; the key stays whole.
        assert_eq!(
            parts(name, Some(17), 12),
            (vec![pair("…ping.", true), pair("method", false)], true)
        );
        assert_eq!(
            parts(name, Some(17), 7),
            (vec![pair("…", true), pair("method", false)], true)
        );
        // Narrower than the key: the key is cut as any name is.
        assert_eq!(parts(name, Some(17), 4), (vec![pair("met…", false)], false));
        // Any other column is one plain span.
        assert_eq!(
            parts("customer", None, 5),
            (vec![pair("customer", false)], false)
        );
    }
}
