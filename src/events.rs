//! Main event loop and key-dispatch logic.
//!
//! [`run_app`] drives the terminal: it draws a frame via [`crate::ui::ui`] then
//! blocks on the next crossterm key event. The outer `match` branches on
//! [`crate::app::Mode`]; each arm delegates to small, focused helper functions
//! (`enter_search_mode`, `go_to_next_search_result`, etc.) or mutates [`crate::app::App`]
//! state directly for one-liner transitions.

use crate::app::{App, Mode, PlotType, TableHit, UniqueValuesHit};
use crate::config;
use crate::tabs::Tabs;
use crossterm::event;

pub fn run_app(
    terminal: &mut ratatui::DefaultTerminal,
    mut tabs: Tabs,
    rx: std::sync::mpsc::Receiver<crate::ctl::Request>,
) -> Result<(), Box<dyn std::error::Error>> {
    // A mouse that only moves changes nothing, and with capture on the terminal
    // reports every cell it crosses: those events must not each cost a frame.
    let mut redraw = true;
    // A fast drag reports many cells at once. Only the last one is worth a frame,
    // or the selection trails behind the pointer.
    let mut dragging = false;
    while !tabs.should_quit {
        // The terminal holds the screen back until the whole frame has arrived
        // (synchronized output), so a redraw never shows half painted. A terminal
        // that does not know the mode ignores the two sequences.
        let mut draw = |tabs: &mut Tabs| {
            use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
            let _ = crossterm::execute!(std::io::stdout(), BeginSynchronizedUpdate);
            let drawn = terminal
                .draw(|frame| tabs.render(frame, frame.area()))
                .map(drop);
            let _ = crossterm::execute!(std::io::stdout(), EndSynchronizedUpdate);
            drawn
        };
        if redraw && !(dragging && event::poll(std::time::Duration::ZERO)?) {
            draw(&mut tabs)?;
            redraw = false;
        }
        dragging = false;
        // Answer `cuadro ctl` while waiting for a key. A request can close the
        // viewer (`quit`, or `close_tab` on the last tab): then there is no key to wait for.
        while !tabs.should_quit && !event::poll(config::CTL_POLL)? {
            if crate::ctl::serve_tabs(&rx, &mut tabs) && !tabs.should_quit {
                draw(&mut tabs)?;
            }
            // A drag held past an edge keeps scrolling.
            if !tabs.should_quit && tabs.app().drag_tick() {
                draw(&mut tabs)?;
            }
        }
        if tabs.should_quit {
            break;
        }
        match event::read()? {
            event::Event::Key(key) => {
                // Windows terminals report both Press and Release for every key;
                // Unix reports only Press. Without this guard each keystroke would
                // be handled twice on Windows, so toggles cancel themselves out.
                if key.kind != event::KeyEventKind::Press {
                    continue;
                }
                // The tab keys first; any other key goes to the table of the active tab.
                if !tabs.handle_key(&key) {
                    dispatch_viewer_key(tabs.app(), &key);
                    tabs.after_key();
                }
                redraw = true;
            }
            event::Event::Mouse(mouse) => {
                // A drag that started in the table stays the table's, also over the tabs.
                let in_drag = tabs.app().drag_anchor.is_some()
                    && matches!(
                        mouse.kind,
                        event::MouseEventKind::Drag(_) | event::MouseEventKind::Up(_)
                    );
                dragging = in_drag;
                redraw |= (!in_drag && tabs.handle_mouse(&mouse))
                    || dispatch_viewer_mouse(tabs.app(), &mouse);
            }
            _ => redraw = true,
        }
    }
    Ok(())
}

/// Dispatch a mouse event to the viewer App. Returns whether it did anything, so
/// the caller can skip the redraw for the many events that do not (the pointer
/// moving, a button coming up, a click on nothing).
///
/// Positions are resolved against what the last frame drew: [`App::table_hit`]
/// and [`App::unique_values_hit`] read the layouts `ui` recorded.
pub(crate) fn dispatch_viewer_mouse(app: &mut App, mouse: &event::MouseEvent) -> bool {
    use event::{MouseButton, MouseEventKind as Kind};

    let (x, y) = (mouse.column, mouse.row);
    // Shift turns the wheel sideways, for a mouse without a horizontal one.
    let kind = match mouse.kind {
        Kind::ScrollDown if mouse.modifiers.contains(event::KeyModifiers::SHIFT) => {
            Kind::ScrollRight
        }
        Kind::ScrollUp if mouse.modifiers.contains(event::KeyModifiers::SHIFT) => Kind::ScrollLeft,
        kind => kind,
    };
    // Holding the left button and moving selects a block of cells.
    match kind {
        Kind::Drag(MouseButton::Left) => return app.drag_to(x, y),
        Kind::Up(MouseButton::Left) => {
            app.end_drag();
            return false;
        }
        Kind::Down(_) => app.end_drag(),
        _ => {}
    }
    if !matches!(
        kind,
        Kind::Down(_) | Kind::ScrollDown | Kind::ScrollUp | Kind::ScrollLeft | Kind::ScrollRight
    ) {
        return false;
    }
    let step = config::MOUSE_SCROLL_ROWS;
    // Like a key, a mouse action ends the life of a transient message.
    app.status = None;

    match app.mode {
        Mode::Normal if app.show_help => match kind {
            Kind::ScrollDown => app.help_scroll = app.help_scroll.saturating_add(step),
            Kind::ScrollUp => app.help_scroll = app.help_scroll.saturating_sub(step),
            _ => return false,
        },
        Mode::Normal => match kind {
            Kind::ScrollDown => app.scroll_down_rows(step),
            Kind::ScrollUp => app.scroll_up_rows(step),
            Kind::ScrollRight => app.select_next_column(),
            Kind::ScrollLeft => app.select_previous_column(),
            Kind::Down(MouseButton::Left) => match app.table_hit(x, y) {
                Some(TableHit::Cell(row, col)) => {
                    app.state.select(Some(row));
                    app.state.select_column(Some(col));
                    // A click ends a selection; a drag from here starts one.
                    app.selection_anchor = None;
                    app.drag_anchor = Some((row, col));
                }
                // The header is where a spreadsheet keeps its filter button.
                Some(TableHit::Header(col)) => {
                    app.clear_selection();
                    app.state.select_column(Some(col));
                    open_unique_values(app);
                }
                None => return false,
            },
            Kind::Down(MouseButton::Right) => match app.table_hit(x, y) {
                Some(TableHit::Header(col)) => {
                    app.clear_selection();
                    app.state.select_column(Some(col));
                    app.sort_by_column();
                }
                _ => return false,
            },
            _ => return false,
        },
        Mode::UniqueValues => match kind {
            Kind::ScrollDown => app.unique_values.state.select_next(),
            Kind::ScrollUp => app.unique_values.state.select_previous(),
            Kind::Down(MouseButton::Left) => match app.unique_values_hit(x, y) {
                UniqueValuesHit::Value(idx) => {
                    app.unique_values.state.select(Some(idx));
                    app.toggle_unique_value(idx);
                }
                UniqueValuesHit::All => app.toggle_all_unique_values(),
                UniqueValuesHit::Ok => apply_unique_value_filter(app),
                UniqueValuesHit::Cancel | UniqueValuesHit::Outside => {
                    app.unique_values.searching = false;
                    app.mode = Mode::Normal;
                }
                UniqueValuesHit::Popup => return false,
            },
            _ => return false,
        },
        Mode::ColumnsView => match kind {
            Kind::ScrollDown => app.columns_view.state.select_next(),
            Kind::ScrollUp => app.columns_view.state.select_previous(),
            _ => return false,
        },
        // Prompts take typed text only, and a chart has nothing to point at.
        _ => return false,
    }
    app.show_selection_status();
    true
}

/// Dispatch a single key event to the viewer App based on its current mode.
/// All mode-specific key handling lives here.
pub(crate) fn dispatch_viewer_key(app: &mut App, key: &event::KeyEvent) {
    // Transient messages live for exactly one keystroke.
    app.status = None;
    app.end_drag();

    // A selection lasts while the cursor moves and while it is copied. Any other key
    // may change the rows or the columns under it, so it ends the selection.
    if app.mode == Mode::Normal && !app.show_help {
        use event::KeyCode as K;
        let keeps = matches!(
            key.code,
            K::Down
                | K::Up
                | K::Left
                | K::Right
                | K::Tab
                | K::BackTab
                | K::PageDown
                | K::PageUp
                | K::Home
                | K::End
                | K::Char('j' | 'k' | 'h' | 'l' | 'g' | 'G' | 'y' | 'Y' | 'v')
        );
        if !keeps {
            app.clear_selection();
        }
    }
    dispatch_viewer_key_in_mode(app, key);
    app.show_selection_status();
}

fn dispatch_viewer_key_in_mode(app: &mut App, key: &event::KeyEvent) {
    match app.mode {
        Mode::Normal if app.show_help => match key.code {
            event::KeyCode::Char('j') | event::KeyCode::Down => {
                app.help_scroll = app.help_scroll.saturating_add(1)
            }
            event::KeyCode::Char('k') | event::KeyCode::Up => {
                app.help_scroll = app.help_scroll.saturating_sub(1)
            }
            event::KeyCode::PageDown => {
                app.help_scroll = app.help_scroll.saturating_add(config::PAGE_SCROLL_AMOUNT)
            }
            event::KeyCode::PageUp => {
                app.help_scroll = app.help_scroll.saturating_sub(config::PAGE_SCROLL_AMOUNT)
            }
            event::KeyCode::Char('?') | event::KeyCode::Esc => {
                app.show_help = false;
                app.help_scroll = 0;
            }
            _ => {}
        },
        Mode::Normal => match key.code {
            event::KeyCode::Char('q') => app.should_quit = true,
            event::KeyCode::Down => app.select_next_row(),
            event::KeyCode::Up => app.select_previous_row(),
            event::KeyCode::Left | event::KeyCode::BackTab => app.select_previous_column(),
            event::KeyCode::Right | event::KeyCode::Tab => app.select_next_column(),
            event::KeyCode::Char('j') => app.select_next_row(),
            event::KeyCode::Char('k') => app.select_previous_row(),
            event::KeyCode::Char('h') => app.select_previous_column(),
            event::KeyCode::Char('l') => app.select_next_column(),
            event::KeyCode::Char('g') => app.select_first_row(),
            event::KeyCode::Char('G') => app.select_last_row(),
            event::KeyCode::PageDown => app.scroll_down_rows(config::PAGE_SCROLL_AMOUNT),
            event::KeyCode::PageUp => app.scroll_up_rows(config::PAGE_SCROLL_AMOUNT),
            event::KeyCode::Home => app.select_first_row(),
            event::KeyCode::End => app.select_last_row(),
            event::KeyCode::Char('v') => app.toggle_selection(),
            event::KeyCode::Char('y') if app.selection().is_some() => app.copy_selection(false),
            event::KeyCode::Char('Y') if app.selection().is_some() => app.copy_selection(true),
            event::KeyCode::Char('y') => app.copy_cell(),
            event::KeyCode::Char('Y') => app.copy_row(),
            event::KeyCode::Char('_') => autofit_column(app),
            event::KeyCode::Char('-') => app.shrink_selected_column(),
            event::KeyCode::Char('+') => app.grow_selected_column(),
            event::KeyCode::Char('/') => enter_search_mode(app),
            event::KeyCode::Char('n') => go_to_next_search_result(app),
            event::KeyCode::Char('N') => go_to_previous_search_result(app),
            event::KeyCode::Char('f') => enter_filter_mode(app),
            event::KeyCode::Char('F') => clear_filters(app),
            event::KeyCode::Char('s') => app.sort_by_column(),
            event::KeyCode::Char('S') => app.clear_sorts(),
            event::KeyCode::Char('e') => app.show_stats = !app.show_stats,
            event::KeyCode::Char('b') => app.toggle_groupby_key(),
            event::KeyCode::Char('a') => app.cycle_groupby_agg(),
            event::KeyCode::Char('B') => {
                if app.groupby.active {
                    app.clear_groupby();
                } else {
                    app.apply_groupby();
                }
            }
            event::KeyCode::Char('?') => app.show_help = !app.show_help,
            event::KeyCode::Esc => app.show_help = false,
            event::KeyCode::Char('=') => app.autofit_all_columns(),
            event::KeyCode::Char('p') if !app.df.is_empty() => {
                app.plot.y_cols.clear();
                app.plot.y2_cols.clear();
                if let Some(col) = app.state.selected_column() {
                    app.plot.y_cols.push(col);
                }
                app.mode = Mode::PlotPickY;
            }
            event::KeyCode::Char('i') if !app.df.is_empty() => {
                app.build_columns_profile();
                app.mode = Mode::ColumnsView;
            }
            event::KeyCode::Char('u') => open_unique_values(app),
            event::KeyCode::Char('w') => enter_export_mode(app),
            event::KeyCode::Char('T') => {
                app.picker = Some(crate::theme_picker::ThemePicker::open(app.theme));
                app.mode = Mode::ThemePicker;
            }
            _ => {}
        },
        Mode::ThemePicker => {
            if let Some(picker) = app.picker.as_mut() {
                match key.code {
                    event::KeyCode::Char('j') | event::KeyCode::Down => {
                        app.theme = picker.move_down();
                    }
                    event::KeyCode::Char('k') | event::KeyCode::Up => {
                        app.theme = picker.move_up();
                    }
                    event::KeyCode::Enter => {
                        if let Some(path) = crate::theme::state_path() {
                            if let Err(e) =
                                crate::theme::write_state_theme_at(&path, app.theme.name)
                            {
                                eprintln!("warning: could not save theme to {:?}: {}", path, e);
                            }
                        }
                        app.picker = None;
                        app.mode = Mode::Normal;
                    }
                    event::KeyCode::Esc => {
                        app.theme = picker.original_theme();
                        app.picker = None;
                        app.mode = Mode::Normal;
                    }
                    _ => {}
                }
            }
        }
        Mode::Search => match key.code {
            event::KeyCode::Backspace => pop_char_from_search_query(app),
            event::KeyCode::Enter => to_first_search_query_result(app),
            event::KeyCode::Char(c) => push_char_to_search_query(app, c),
            event::KeyCode::Esc => from_search_to_normal_mode(app),
            _ => {}
        },
        Mode::PlotPickY => match key.code {
            event::KeyCode::Left | event::KeyCode::Char('h') | event::KeyCode::BackTab => {
                app.select_previous_column()
            }
            event::KeyCode::Right | event::KeyCode::Char('l') | event::KeyCode::Tab => {
                app.select_next_column()
            }
            event::KeyCode::Char(' ') => {
                if let Some(col) = app.state.selected_column() {
                    // mutual exclusion: remove from y2 if present
                    if let Some(pos) = app.plot.y2_cols.iter().position(|&c| c == col) {
                        app.plot.y2_cols.remove(pos);
                    }
                    if let Some(pos) = app.plot.y_cols.iter().position(|&c| c == col) {
                        app.plot.y_cols.remove(pos);
                    } else {
                        app.plot.y_cols.push(col);
                    }
                }
            }
            event::KeyCode::Char('2') => {
                if let Some(col) = app.state.selected_column() {
                    // refuse if this would leave y_cols empty
                    let already_in_y1 = app.plot.y_cols.contains(&col);
                    let would_drain_y1 = already_in_y1 && app.plot.y_cols.len() == 1;
                    if !would_drain_y1 {
                        if let Some(pos) = app.plot.y_cols.iter().position(|&c| c == col) {
                            app.plot.y_cols.remove(pos);
                        }
                        if let Some(pos) = app.plot.y2_cols.iter().position(|&c| c == col) {
                            app.plot.y2_cols.remove(pos);
                        } else {
                            app.plot.y2_cols.push(col);
                        }
                    }
                }
            }
            event::KeyCode::Enter if !app.plot.y_cols.is_empty() => {
                app.mode = Mode::PlotPickX;
            }
            event::KeyCode::Char('i') if !app.plot.y_cols.is_empty() => {
                app.plot.x_col = None;
                app.mode = Mode::Plot;
            }
            event::KeyCode::Esc => {
                app.plot.y_cols.clear();
                app.plot.y2_cols.clear();
                app.mode = Mode::Normal;
            }
            _ => {}
        },
        Mode::PlotPickX => match key.code {
            event::KeyCode::Left | event::KeyCode::Char('h') | event::KeyCode::BackTab => {
                app.select_previous_column()
            }
            event::KeyCode::Right | event::KeyCode::Char('l') | event::KeyCode::Tab => {
                app.select_next_column()
            }
            event::KeyCode::Enter => {
                app.plot.x_col = app.state.selected_column();
                app.mode = Mode::Plot;
            }
            event::KeyCode::Esc => {
                app.mode = Mode::PlotPickY;
            }
            _ => {}
        },
        Mode::Plot => match key.code {
            event::KeyCode::Char('t') => {
                app.plot.plot_type = if app.plot.y_cols.len() > 1 || !app.plot.y2_cols.is_empty() {
                    match app.plot.plot_type {
                        PlotType::Line => PlotType::Bar,
                        _ => PlotType::Line,
                    }
                } else {
                    match app.plot.plot_type {
                        PlotType::Line => PlotType::Bar,
                        PlotType::Bar => PlotType::Histogram,
                        PlotType::Histogram => PlotType::Line,
                    }
                };
            }
            event::KeyCode::Esc | event::KeyCode::Char('p') => app.mode = Mode::Normal,
            event::KeyCode::Char('q') => app.should_quit = true,
            _ => {}
        },
        Mode::UniqueValues => {
            if app.unique_values.searching {
                match key.code {
                    event::KeyCode::Esc => app.unique_values.searching = false,
                    event::KeyCode::Enter => apply_unique_value_filter(app),
                    // Space is a character here, so Tab ticks while typing.
                    event::KeyCode::Tab => toggle_selected_unique_value(app),
                    event::KeyCode::Down => app.unique_values.state.select_next(),
                    event::KeyCode::Up => app.unique_values.state.select_previous(),
                    event::KeyCode::Home => app.unique_values.state.select_first(),
                    event::KeyCode::End => app.unique_values.state.select_last(),
                    event::KeyCode::Backspace => {
                        app.unique_values.query.pop();
                        app.filter_unique_values();
                    }
                    event::KeyCode::Char(c) => {
                        app.unique_values.query.push(c);
                        app.filter_unique_values();
                    }
                    _ => {}
                }
            } else {
                match key.code {
                    event::KeyCode::Esc => app.mode = Mode::Normal,
                    event::KeyCode::Enter => apply_unique_value_filter(app),
                    event::KeyCode::Char(' ') | event::KeyCode::Tab => {
                        toggle_selected_unique_value(app)
                    }
                    event::KeyCode::Char('a') => app.toggle_all_unique_values(),
                    event::KeyCode::Down | event::KeyCode::Char('j') => {
                        app.unique_values.state.select_next()
                    }
                    event::KeyCode::Up | event::KeyCode::Char('k') => {
                        app.unique_values.state.select_previous()
                    }
                    event::KeyCode::Char('g') | event::KeyCode::Home => {
                        app.unique_values.state.select_first()
                    }
                    event::KeyCode::Char('G') | event::KeyCode::End => {
                        app.unique_values.state.select_last()
                    }
                    event::KeyCode::Char('/') => {
                        app.unique_values.query.clear();
                        app.unique_values.searching = true;
                        app.filter_unique_values();
                    }
                    event::KeyCode::Char('q') => app.should_quit = true,
                    _ => {}
                }
            }
        }
        Mode::ColumnsView => {
            if app.columns_view.searching {
                match key.code {
                    event::KeyCode::Esc => app.columns_view.searching = false,
                    event::KeyCode::Enter => jump_to_selected_column(app),
                    event::KeyCode::Down => app.columns_view.state.select_next(),
                    event::KeyCode::Up => app.columns_view.state.select_previous(),
                    event::KeyCode::Home => app.columns_view.state.select_first(),
                    event::KeyCode::End => app.columns_view.state.select_last(),
                    event::KeyCode::Backspace => {
                        app.columns_view.query.pop();
                        app.filter_columns_profile();
                    }
                    event::KeyCode::Char(c) => {
                        app.columns_view.query.push(c);
                        app.filter_columns_profile();
                    }
                    _ => {}
                }
            } else {
                match key.code {
                    event::KeyCode::Esc | event::KeyCode::Char('i') => app.mode = Mode::Normal,
                    event::KeyCode::Enter => jump_to_selected_column(app),
                    event::KeyCode::Down | event::KeyCode::Char('j') => {
                        app.columns_view.state.select_next()
                    }
                    event::KeyCode::Up | event::KeyCode::Char('k') => {
                        app.columns_view.state.select_previous()
                    }
                    event::KeyCode::Char('g') | event::KeyCode::Home => {
                        app.columns_view.state.select_first()
                    }
                    event::KeyCode::Char('G') | event::KeyCode::End => {
                        app.columns_view.state.select_last()
                    }
                    event::KeyCode::Char('/') => {
                        app.columns_view.query.clear();
                        app.columns_view.searching = true;
                        app.filter_columns_profile();
                    }
                    event::KeyCode::Char('q') => app.should_quit = true,
                    _ => {}
                }
            }
        }
        Mode::Filter => match key.code {
            event::KeyCode::Backspace => pop_char_from_filter_query(app),
            event::KeyCode::Enter => to_normal_mode_with_filter(app),
            event::KeyCode::Char(c) => push_char_to_filter_query(app, c),
            event::KeyCode::Esc => from_filter_to_normal_mode(app),
            _ => {}
        },
        Mode::Export => match key.code {
            event::KeyCode::Backspace => {
                app.export_path.pop();
            }
            // A blank path has nothing to resolve, so Enter stays in the prompt.
            event::KeyCode::Enter if !app.export_path.trim().is_empty() => {
                let path = std::mem::take(&mut app.export_path);
                app.export_view(&path);
                app.mode = Mode::Normal;
            }
            event::KeyCode::Char(c) => app.export_path.push(c),
            event::KeyCode::Esc => {
                app.export_path.clear();
                app.mode = Mode::Normal;
            }
            _ => {}
        },
    }
}

fn enter_export_mode(app: &mut App) {
    app.mode = Mode::Export;
    app.export_path = crate::export::default_filename(&app.file_path);
}

fn autofit_column(app: &mut App) {
    app.autofit_selected_column();
}

fn enter_search_mode(app: &mut App) {
    app.mode = Mode::Search;
    app.search.results = Vec::new();
    app.search.query = String::new();
}

fn enter_filter_mode(app: &mut App) {
    app.mode = Mode::Filter;
    app.filter.query = String::new();
    app.filter.col = app.state.selected_column();
}

fn push_char_to_search_query(app: &mut App, c: char) {
    app.search.query.push(c);
    app.update_search();
}

fn push_char_to_filter_query(app: &mut App, c: char) {
    app.filter.query.push(c);
    app.update_filter();
}

fn pop_char_from_search_query(app: &mut App) {
    app.search.query.pop();
    app.update_search();
}

fn pop_char_from_filter_query(app: &mut App) {
    app.filter.query.pop();
    app.update_filter();
}

fn to_first_search_query_result(app: &mut App) {
    if app.search.results.is_empty() {
        return;
    }
    app.state
        .select(Some(app.search.results[app.search.cursor]));
    app.mode = Mode::Normal;
}

fn to_normal_mode_with_filter(app: &mut App) {
    if app.filter.error.is_some() {
        return;
    }
    // Taken before `add_filter` so its `update_filter` stops applying the
    // in-progress copy on top of the committed one.
    let query = std::mem::take(&mut app.filter.query);
    let col_name = app.headers.get(app.filter.col.unwrap_or(0)).cloned();
    if let (false, Some(col_name)) = (query.is_empty(), col_name) {
        if let Err(e) = app.add_filter(&col_name, &query) {
            // Stay in the prompt with the reason, as Export does with a blank path.
            app.filter.query = query;
            app.filter.error = Some(e);
            return;
        }
    }
    app.mode = Mode::Normal;
}

fn from_search_to_normal_mode(app: &mut App) {
    app.mode = Mode::Normal;
    app.search.results = Vec::new();
    app.search.query = String::new();
    app.search.cursor = 0;
}

fn from_filter_to_normal_mode(app: &mut App) {
    app.mode = Mode::Normal;
    app.filter.query = String::new();
    // The view was narrowed live while typing; rebuild it without the discarded query.
    app.update_filter();
}

fn clear_filters(app: &mut App) {
    app.filter.query = String::new();
    app.filter.filters = Vec::new();
    app.update_filter();
}

fn go_to_next_search_result(app: &mut App) {
    if app.search.results.is_empty() {
        return;
    }
    app.search.cursor = if app.search.cursor < app.search.results.len() - 1 {
        app.search.cursor + 1
    } else {
        0
    };
    app.state
        .select(Some(app.search.results[app.search.cursor]));
}

fn go_to_previous_search_result(app: &mut App) {
    if app.search.results.is_empty() {
        return;
    }
    app.search.cursor = if app.search.cursor > 0 {
        app.search.cursor - 1
    } else {
        app.search.results.len() - 1
    };
    app.state
        .select(Some(app.search.results[app.search.cursor]));
}

fn jump_to_selected_column(app: &mut App) {
    if let Some(sel) = app.columns_view.state.selected() {
        if let Some(&col) = app.columns_view.filtered.get(sel) {
            app.state.select_column(Some(col));
        }
    }
    app.mode = Mode::Normal;
}

fn open_unique_values(app: &mut App) {
    if app.df.is_empty() {
        return;
    }
    app.build_unique_values();
    app.mode = Mode::UniqueValues;
}

/// Tick the value under the cursor and step down, so a run of values is a run of presses.
fn toggle_selected_unique_value(app: &mut App) {
    if let Some(idx) = app.unique_values.state.selected() {
        app.toggle_unique_value(idx);
        if idx + 1 < app.unique_values.filtered.len() {
            app.unique_values.state.select(Some(idx + 1));
        }
    }
}

fn apply_unique_value_filter(app: &mut App) {
    match app.unique_values_query() {
        Some(filter) => {
            if let Some(col_name) = app.headers.get(app.unique_values.col).cloned() {
                // `filter.error` only renders in Filter mode, so report on the status bar.
                if let Err(e) = app.add_filter(&col_name, &filter) {
                    app.status = Some(format!(" ✗ {} ", e));
                }
            }
        }
        None if !app.unique_values.checked.is_empty() => {
            app.status = Some(" Every value is ticked: nothing to filter ".to_string());
        }
        None => {}
    }
    app.unique_values.searching = false;
    app.mode = Mode::Normal;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use polars::prelude::*;

    fn make_app() -> App {
        let df = df! {
            "a" => [1i64, 2],
            "b" => [3i64, 4],
            "c" => [5i64, 6],
        }
        .unwrap();
        let mut app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        app
    }

    fn press(app: &mut App, code: KeyCode) {
        let modifiers = if code == KeyCode::BackTab {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::NONE
        };
        dispatch_viewer_key(app, &KeyEvent::new(code, modifiers));
    }

    #[test]
    fn tab_and_shift_tab_move_between_columns() {
        let mut app = make_app();
        press(&mut app, KeyCode::Tab);
        assert_eq!(app.state.selected_column(), Some(1));
        press(&mut app, KeyCode::Tab);
        assert_eq!(app.state.selected_column(), Some(2));
        press(&mut app, KeyCode::BackTab);
        assert_eq!(app.state.selected_column(), Some(1));
    }

    #[test]
    fn tab_stops_at_the_last_column_and_shift_tab_at_the_first() {
        let mut app = make_app();
        press(&mut app, KeyCode::BackTab);
        assert_eq!(app.state.selected_column(), Some(0));
        for _ in 0..5 {
            press(&mut app, KeyCode::Tab);
        }
        assert_eq!(app.state.selected_column(), Some(2));
    }

    #[test]
    fn tab_moves_between_columns_while_picking_plot_axes() {
        let mut app = make_app();
        for mode in [Mode::PlotPickY, Mode::PlotPickX] {
            app.mode = mode;
            app.state.select_column(Some(0));
            press(&mut app, KeyCode::Tab);
            assert_eq!(app.state.selected_column(), Some(1));
            press(&mut app, KeyCode::BackTab);
            assert_eq!(app.state.selected_column(), Some(0));
        }
    }

    #[test]
    fn tab_is_not_typed_into_a_prompt() {
        let mut app = make_app();
        app.mode = Mode::Filter;
        app.filter.col = Some(0);
        press(&mut app, KeyCode::Tab);
        assert_eq!(app.filter.query, "");
        assert_eq!(app.state.selected_column(), Some(0));
    }
    fn make_dept_app() -> App {
        let df = df! {
            "dept" => ["eng", "eng", "eng", "hr", "hr", "ops"],
            "sal" => [1i64, 2, 3, 4, 5, 6],
        }
        .unwrap();
        let mut app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        app
    }

    fn type_keys(app: &mut App, keys: &str) {
        for c in keys.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    #[test]
    fn space_ticks_values_and_enter_keeps_them() {
        let mut app = make_dept_app();
        // eng, hr, ops: tick eng, skip hr, tick ops.
        type_keys(&mut app, "u j ");
        assert_eq!(app.unique_values.checked.len(), 2);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), r#"in ["eng","ops"]"#.to_string())]
        );
        assert_eq!(app.view.height(), 4);
    }

    #[test]
    fn enter_with_nothing_ticked_still_keeps_the_value_under_the_cursor() {
        let mut app = make_dept_app();
        type_keys(&mut app, "uj");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), "= hr".to_string())]
        );
    }

    #[test]
    fn a_ticks_everything_and_enter_then_filters_nothing() {
        let mut app = make_dept_app();
        type_keys(&mut app, "ua");
        assert!(app.all_unique_values_checked());
        press(&mut app, KeyCode::Enter);
        assert!(app.filter.filters.is_empty());
        assert!(app.status.as_deref().unwrap().contains("nothing to filter"));
        // All but one: the filter names the one left out.
        type_keys(&mut app, "ua ");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), "!= eng".to_string())]
        );
    }

    #[test]
    fn tab_ticks_while_typing_a_search_and_space_is_typed() {
        let mut app = make_dept_app();
        type_keys(&mut app, "u/h");
        press(&mut app, KeyCode::Tab);
        assert!(app.unique_values.checked.contains("hr"));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.unique_values.query, "h ");
        assert_eq!(app.unique_values.checked.len(), 1);
    }

    fn mouse(app: &mut App, kind: event::MouseEventKind, x: u16, y: u16) -> bool {
        let event = event::MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        dispatch_viewer_mouse(app, &event)
    }

    fn click(app: &mut App, x: u16, y: u16) -> bool {
        mouse(
            app,
            event::MouseEventKind::Down(event::MouseButton::Left),
            x,
            y,
        )
    }

    /// Draw one frame so the layouts the mouse is resolved against exist.
    fn draw(app: &mut App) {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, app, area);
            })
            .unwrap();
    }

    #[test]
    fn wheel_scrolls_rows_and_sideways_wheel_moves_columns() {
        let mut app = make_dept_app();
        assert!(mouse(&mut app, event::MouseEventKind::ScrollDown, 5, 5));
        assert_eq!(app.state.selected(), Some(3));
        assert!(mouse(&mut app, event::MouseEventKind::ScrollUp, 5, 5));
        assert_eq!(app.state.selected(), Some(0));
        assert!(mouse(&mut app, event::MouseEventKind::ScrollRight, 5, 5));
        assert_eq!(app.state.selected_column(), Some(1));
        assert!(mouse(&mut app, event::MouseEventKind::ScrollLeft, 5, 5));
        assert_eq!(app.state.selected_column(), Some(0));
    }

    #[test]
    fn events_that_change_nothing_ask_for_no_redraw() {
        let mut app = make_dept_app();
        draw(&mut app);
        app.status = Some("kept".to_string());
        assert!(!mouse(&mut app, event::MouseEventKind::Moved, 5, 5));
        assert!(!mouse(
            &mut app,
            event::MouseEventKind::Up(event::MouseButton::Left),
            5,
            5
        ));
        assert_eq!(app.status.as_deref(), Some("kept"));
        // The bottom border is not a cell.
        assert!(!click(&mut app, 5, 21));
    }

    #[test]
    fn click_goes_to_the_cell() {
        let mut app = make_dept_app();
        draw(&mut app);
        // Columns are 15 wide and one apart: `sal` starts at x 17. Rows start at y 3.
        assert!(click(&mut app, 18, 5));
        assert_eq!(app.state.selected(), Some(2));
        assert_eq!(app.state.selected_column(), Some(1));
    }

    #[test]
    fn click_on_a_header_opens_that_columns_values() {
        let mut app = make_dept_app();
        draw(&mut app);
        assert!(click(&mut app, 18, 1));
        assert_eq!(app.mode, Mode::UniqueValues);
        assert_eq!(app.unique_values.col, 1);
        assert_eq!(app.unique_values.values.len(), 6);
    }

    #[test]
    fn right_click_on_a_header_sorts_by_it() {
        let mut app = make_dept_app();
        draw(&mut app);
        assert!(mouse(
            &mut app,
            event::MouseEventKind::Down(event::MouseButton::Right),
            18,
            1
        ));
        assert_eq!(app.sort.sorts.len(), 1);
        assert_eq!(app.sort.sorts[0].0, 1);
    }

    #[test]
    fn clicks_tick_values_and_ok_keeps_them() {
        let mut app = make_dept_app();
        type_keys(&mut app, "u");
        draw(&mut app);
        let layout = app.unique_values.layout;
        // eng, hr, ops from the top of the list.
        assert!(click(&mut app, layout.list.x + 4, layout.list.y));
        assert!(click(&mut app, layout.list.x + 4, layout.list.y + 2));
        assert_eq!(app.unique_values.checked.len(), 2);
        assert_eq!(app.unique_values.state.selected(), Some(2));
        // A second click on a value unticks it.
        assert!(click(&mut app, layout.list.x + 4, layout.list.y + 2));
        assert!(click(&mut app, layout.list.x + 4, layout.list.y + 1));
        assert!(click(&mut app, layout.ok.x, layout.ok.y));
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), r#"in ["eng","hr"]"#.to_string())]
        );
    }

    #[test]
    fn click_on_the_header_box_ticks_every_value() {
        let mut app = make_dept_app();
        type_keys(&mut app, "u");
        draw(&mut app);
        let layout = app.unique_values.layout;
        assert!(click(&mut app, layout.header.x, layout.header.y));
        assert!(app.all_unique_values_checked());
        assert!(click(&mut app, layout.header.x, layout.header.y));
        assert!(app.unique_values.checked.is_empty());
    }

    #[test]
    fn cancel_and_a_click_outside_close_without_filtering() {
        for outside in [false, true] {
            let mut app = make_dept_app();
            type_keys(&mut app, "u ");
            draw(&mut app);
            let layout = app.unique_values.layout;
            if outside {
                assert!(click(&mut app, 0, 0));
            } else {
                assert!(click(&mut app, layout.cancel.x + 1, layout.cancel.y));
            }
            assert_eq!(app.mode, Mode::Normal);
            assert!(app.filter.filters.is_empty());
        }
    }

    #[test]
    fn wheel_moves_through_the_values() {
        let mut app = make_dept_app();
        type_keys(&mut app, "u");
        assert!(mouse(&mut app, event::MouseEventKind::ScrollDown, 0, 0));
        assert_eq!(app.unique_values.state.selected(), Some(1));
        assert!(mouse(&mut app, event::MouseEventKind::ScrollUp, 0, 0));
        assert_eq!(app.unique_values.state.selected(), Some(0));
    }

    fn drag(app: &mut App, x: u16, y: u16) -> bool {
        mouse(
            app,
            event::MouseEventKind::Drag(event::MouseButton::Left),
            x,
            y,
        )
    }

    /// Screen position of a cell of the frame `draw` made.
    fn cell_xy(app: &App, row: usize, col: usize) -> (u16, u16) {
        let layout = &app.table_layout;
        (layout.columns[col].0, layout.area.y + 3 + row as u16)
    }

    #[test]
    fn dragging_selects_a_block_and_y_copies_it_with_the_column_names() {
        let mut app = make_dept_app();
        draw(&mut app);
        let (x0, y0) = cell_xy(&app, 1, 0);
        let (x1, y1) = cell_xy(&app, 3, 1);
        assert!(click(&mut app, x0, y0));
        assert_eq!(app.selection(), None);
        assert!(drag(&mut app, x1, y1));
        assert_eq!(app.selection(), Some((1, 3, 0, 1)));
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("3 rows × 2 columns"));
        // The same cell again changes nothing, so no redraw.
        assert!(!drag(&mut app, x1, y1));
        // Letting go keeps the selection; moving the pointer afterwards does not grow it.
        assert!(!mouse(
            &mut app,
            event::MouseEventKind::Up(event::MouseButton::Left),
            x1,
            y1
        ));
        assert!(!drag(&mut app, x0, y0));
        assert_eq!(app.selection(), Some((1, 3, 0, 1)));

        type_keys(&mut app, "y");
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("Copied 3 rows × 2 columns"));
        assert_eq!(
            crate::clipboard::block_text(&app.view, 1..=3, 0..=1).unwrap(),
            "dept\tsal\neng\t2\neng\t3\nhr\t4"
        );
        // A copy keeps the selection; a click ends it.
        assert_eq!(app.selection(), Some((1, 3, 0, 1)));
        assert!(click(&mut app, x0, y0));
        assert_eq!(app.selection(), None);
    }

    #[test]
    fn the_selected_block_is_shaded_and_nothing_else() {
        let mut app = make_dept_app();
        app.state.select(Some(1));
        type_keys(&mut app, "vjl");
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        let sel = crate::ui::selection_color(app.theme);
        let bg = |row: usize, col: usize| {
            let (x, y) = cell_xy(&app, row, col);
            terminal.backend().buffer()[(x, y)].bg
        };
        // Rows 1 to 2 of both columns; the cursor is at row 2 of the second column.
        assert_eq!(bg(1, 0), sel);
        assert_eq!(bg(1, 1), sel);
        // The cursor's own row is shaded too, up to the cursor, drawn in the accent.
        assert_eq!(bg(2, 0), sel);
        assert_eq!(bg(2, 1), app.theme.accent);
        // The gap between the two columns belongs to the block.
        let gap = (app.table_layout.columns[0].1, cell_xy(&app, 1, 0).1);
        assert_eq!(terminal.backend().buffer()[gap].bg, sel);
        for col in 0..2 {
            assert_ne!(bg(0, col), sel);
            assert_ne!(bg(3, col), sel);
        }
    }

    #[test]
    fn a_drag_held_past_the_bottom_keeps_scrolling_without_the_pointer_moving() {
        let df = df!("n" => (0..200i64).collect::<Vec<_>>()).unwrap();
        let mut app = App::new(df, "long.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        draw(&mut app);
        let (x0, y0) = cell_xy(&app, 2, 0);
        click(&mut app, x0, y0);
        // Inside the rows a tick does nothing.
        drag(&mut app, x0, y0 + 2);
        assert!(!app.drag_tick());
        // Past the last row every tick takes one more row.
        assert!(drag(&mut app, x0, 23));
        let mut last = app.state.selected().unwrap();
        for _ in 0..5 {
            draw(&mut app);
            assert!(app.drag_tick());
            let now = app.state.selected().unwrap();
            assert_eq!(now, last + 1);
            last = now;
        }
        assert_eq!(app.selection(), Some((2, last, 0, 0)));
        // Letting go stops it.
        mouse(
            &mut app,
            event::MouseEventKind::Up(event::MouseButton::Left),
            x0,
            23,
        );
        assert!(!app.drag_tick());
    }

    #[test]
    fn dragging_back_to_the_first_cell_leaves_no_selection() {
        let mut app = make_dept_app();
        draw(&mut app);
        let (x0, y0) = cell_xy(&app, 1, 0);
        let (x1, y1) = cell_xy(&app, 2, 1);
        click(&mut app, x0, y0);
        drag(&mut app, x1, y1);
        assert!(drag(&mut app, x0, y0));
        assert_eq!(app.selection(), None);
        assert_eq!(app.state.selected(), Some(1));
    }

    #[test]
    fn dragging_past_an_edge_stays_inside_the_table() {
        let mut app = make_dept_app();
        draw(&mut app);
        let (x0, y0) = cell_xy(&app, 2, 0);
        click(&mut app, x0, y0);
        // Far below and to the right: the last row and the last column.
        assert!(drag(&mut app, 79, 23));
        assert_eq!(app.selection(), Some((2, 5, 0, 1)));
        // Above the first row and left of the first column.
        assert!(drag(&mut app, 0, 0));
        assert_eq!(app.selection(), Some((0, 2, 0, 0)));
    }

    #[test]
    fn v_selects_with_the_keys_and_other_keys_end_the_selection() {
        let mut app = make_dept_app();
        app.state.select(Some(0));
        type_keys(&mut app, "vjjl");
        assert_eq!(app.selection(), Some((0, 2, 0, 1)));
        // Y copies every column of the selected rows.
        app.state.select_column(Some(0));
        type_keys(&mut app, "Y");
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("Copied 3 rows × 2 columns"));
        // Sorting moves the rows, so the selection ends.
        type_keys(&mut app, "s");
        assert_eq!(app.selection(), None);
        type_keys(&mut app, "vj");
        assert!(app.selection().is_some());
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.selection(), None);
        // A selection of one cell copies the value alone, without the column name.
        type_keys(&mut app, "vy");
        assert!(app.status.as_deref().unwrap().contains("Copied cell"));
        press(&mut app, KeyCode::Esc);
        // v a second time ends it too.
        type_keys(&mut app, "vjv");
        assert_eq!(app.selection(), None);
        // Without a selection y and Y copy the cell and the row as before.
        type_keys(&mut app, "y");
        assert!(app.status.as_deref().unwrap().contains("Copied cell"));
    }

    #[test]
    fn the_bottom_line_counts_sums_and_averages_the_selection() {
        let mut app = make_dept_app();
        app.state.select(Some(1));
        // Rows 1 to 3 of dept (text) and sal (2, 3, 4).
        type_keys(&mut app, "vjjl");
        let status = app.status.clone().unwrap();
        assert!(status.contains("3 rows × 2 columns"), "{status}");
        assert!(status.contains("count 6 · sum 9 · avg 3.00"), "{status}");
        // Text only: a count and nothing else.
        type_keys(&mut app, "h");
        let status = app.status.clone().unwrap();
        assert!(status.contains("count 3 ·"), "{status}");
        assert!(!status.contains("sum"), "{status}");
    }

    #[test]
    fn selection_stats_skip_empty_cells_and_keep_decimals() {
        let df = df!("x" => [Some(1.5), None, Some(1000000.25)]).unwrap();
        let mut app = App::new(df, "f.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        type_keys(&mut app, "vjj");
        let stats = app.selection_stats().unwrap();
        assert_eq!((stats.filled, stats.numbers), (2, 2));
        assert_eq!(
            stats.label(),
            " · count 2 · sum 1,000,001.75 · avg 500,000.88"
        );
    }

    #[test]
    fn a_selection_too_large_is_not_copied() {
        let n = crate::config::MAX_COPY_CELLS + 1;
        let df = df!("a" => (0..n as i64).collect::<Vec<_>>()).unwrap();
        let mut app = App::new(df, "big.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        type_keys(&mut app, "vGy");
        assert!(app.status.as_deref().unwrap().contains("Too much to copy"));
    }

    #[test]
    fn the_mouse_does_nothing_while_a_prompt_is_open() {
        let mut app = make_dept_app();
        draw(&mut app);
        app.mode = Mode::Filter;
        assert!(!click(&mut app, 18, 5));
        assert!(!mouse(&mut app, event::MouseEventKind::ScrollDown, 5, 5));
        assert_eq!(app.state.selected(), Some(0));
    }
}
