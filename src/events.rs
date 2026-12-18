//! Main event loop and key-dispatch logic.
//!
//! [`run_app`] drives the terminal: it draws a frame via [`crate::ui::ui_named`] then
//! blocks on the next crossterm key event. The outer `match` branches on
//! [`crate::app::Mode`]; each arm delegates to small, focused helper functions
//! (`enter_search_mode`, `go_to_next_search_result`, etc.) or mutates [`crate::app::App`]
//! state directly for one-liner transitions.

use crate::app::{App, Mode, TableHit, UniqueValuesHit};
use crate::config;
use crate::glance::{ListHit, ListLine};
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
            // The system went light or dark: the theme follows.
            if tabs.check_appearance() {
                draw(&mut tabs)?;
            }
            // A drag held past an edge keeps scrolling.
            if !tabs.should_quit && tabs.app().drag_tick() {
                draw(&mut tabs)?;
            }
            // The column list reads the lines it has not read yet.
            if !tabs.should_quit && tabs.app().columns_tick() {
                draw(&mut tabs)?;
            }
            // A map read off the screen's thread is in: do what it was read for.
            if !tabs.should_quit && tabs.app().maps_tick() {
                draw(&mut tabs)?;
            }
            // A first q's notice goes when a second q would no longer close.
            if tabs.quit_tick() {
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
            event::Event::Paste(text) => {
                paste(&mut tabs, &text);
                redraw = true;
            }
            _ => redraw = true,
        }
        // Whatever the event changed in the view is one step for `U`.
        tabs.app().checkpoint();
    }
    Ok(())
}

/// The values of a pasted list: one per line (a column copied from a spreadsheet or
/// an editor), one per tab (a row copied from a spreadsheet), or a SQL list such as
/// `('a', 'b')` (what `C` copies). Quotes around a value and a comma after it are taken
/// off. `None` for text that is not a list of two or more values (a SQL list of one is
/// a list).
pub(crate) fn pasted_list(text: &str) -> Option<Vec<String>> {
    // A terminal sends a pasted line break as a carriage return.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    let unquote = |v: &str| -> String {
        let v = v.trim().trim_end_matches(',').trim();
        for q in ['\'', '"'] {
            if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
                return v[1..v.len() - 1].replace(&format!("{q}{q}"), &q.to_string());
            }
        }
        v.to_string()
    };
    if let Some(inner) = text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        // Split on the commas outside quotes.
        let (mut items, mut item, mut quote) = (Vec::new(), String::new(), None);
        for c in inner.chars() {
            match (c, quote) {
                ('\'' | '"', None) => quote = Some(c),
                (c, Some(q)) if c == q => quote = None,
                (',', None) => {
                    items.push(std::mem::take(&mut item));
                    continue;
                }
                _ => {}
            }
            item.push(c);
        }
        items.push(item);
        let values: Vec<String> = items
            .iter()
            .map(|v| unquote(v))
            .filter(|v| !v.is_empty())
            .collect();
        return (!values.is_empty()).then_some(values);
    }
    let separator = if text.contains('\n') {
        '\n'
    } else if text.contains('\t') {
        '\t'
    } else {
        return None;
    };
    let values: Vec<String> = text
        .split(separator)
        .map(unquote)
        .filter(|v| !v.is_empty())
        .collect();
    (values.len() >= 2).then_some(values)
}

/// Pasted text. On the table, a paste opens the filter on the cursor's column with it,
/// so nothing pasted is ever read as keys. In the filter prompt a list becomes an
/// `in [...]` filter (`Enter` keeps it, `Esc` drops it); in any other prompt the first
/// line is typed. A popup that takes no text ignores it.
pub(crate) fn paste(tabs: &mut crate::tabs::Tabs, text: &str) {
    if tabs.comparing() {
        return;
    }
    let renaming = tabs.renaming();
    let app = tabs.app();
    if !renaming && app.mode == Mode::Normal && !app.show_help && !app.df.is_empty() {
        enter_filter_mode(app);
    }
    if !renaming && app.mode == Mode::Filter {
        if let Some(values) = pasted_list(text) {
            let list: Vec<Option<&str>> = values.iter().map(|v| Some(v.as_str())).collect();
            app.filter.query = crate::app::value_list_query(&list, false);
            app.update_filter();
            return;
        }
    }
    if !renaming && !app.is_typing() {
        return;
    }
    let line = text.trim().split(['\r', '\n']).next().unwrap_or("");
    for c in line.chars().filter(|c| !c.is_control()) {
        let key = event::KeyEvent::new(event::KeyCode::Char(c), event::KeyModifiers::NONE);
        if !tabs.handle_key(&key) {
            dispatch_viewer_key(tabs.app(), &key);
            tabs.after_key();
        }
    }
}

/// Dispatch a mouse event to the viewer App. Returns whether it did anything, so
/// the caller can skip the redraw for the many events that do not (the pointer
/// moving, a button coming up, a click on nothing).
///
/// Positions are resolved against what the last frame drew: [`App::table_hit`]
/// and [`App::unique_values_hit`] read the layouts `ui` recorded.
///
/// A press that closes a popup (a click outside it, or on its button) may be the
/// first half of a double click. The second half was aimed at the popup, not at the
/// table it uncovered, so the next press within `DOUBLE_CLICK_MS` is dropped.
pub(crate) fn dispatch_viewer_mouse(app: &mut App, mouse: &event::MouseEvent) -> bool {
    let press = matches!(mouse.kind, event::MouseEventKind::Down(_));
    if press {
        let at = app.popup_closed_at.take();
        if at.is_some_and(|at| at.elapsed().as_millis() <= config::DOUBLE_CLICK_MS) {
            return false;
        }
    }
    let popup = matches!(
        app.mode,
        Mode::ColumnsView | Mode::UniqueValues | Mode::ValueView | Mode::MapKeys | Mode::Info
    );
    let before = std::mem::discriminant(&app.mode);
    let changed = act_on_mouse(app, mouse);
    if press && popup && std::mem::discriminant(&app.mode) != before {
        app.popup_closed_at = Some(std::time::Instant::now());
    }
    changed
}

fn act_on_mouse(app: &mut App, mouse: &event::MouseEvent) -> bool {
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
    // In a plain value of the value viewer, a drag selects characters.
    if app.mode == Mode::ValueView && matches!(kind, Kind::Drag(_) | Kind::Up(_)) {
        let Some(view) = app.value_view.as_mut() else {
            return false;
        };
        return view.handle_mouse(mouse).1;
    }
    // Holding the left button and moving selects a block of cells.
    match kind {
        Kind::Drag(MouseButton::Left) => {
            let changed = app.drag_to(x, y);
            // The pointer left the cell: this is a drag, not a double click.
            app.double_click_pending &= !changed;
            return changed;
        }
        Kind::Up(MouseButton::Left) => {
            app.end_drag();
            // A double click opens the whole value, once the button is let go.
            if std::mem::take(&mut app.double_click_pending) && app.mode == Mode::Normal {
                app.open_value_view();
                return true;
            }
            return false;
        }
        Kind::Down(_) => {
            app.end_drag();
            app.double_click_pending = false;
        }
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

    // The row card, when it is on screen, takes what lands on it.
    if matches!(app.mode, Mode::Normal | Mode::RowCard) && !app.show_help {
        if let Some(card) = app.row_card.as_mut() {
            match card.hit(x, y) {
                Some(field) => {
                    match kind {
                        Kind::ScrollDown => card.wheel(true),
                        Kind::ScrollUp => card.wheel(false),
                        Kind::Down(MouseButton::Left) => {
                            if let Some(field) = field {
                                card.select(field);
                            }
                            app.mode = Mode::RowCard;
                        }
                        _ => return false,
                    }
                    return true;
                }
                // A click on the table gives it the keys back, and then acts there.
                None if app.mode == Mode::RowCard => app.leave_row_card(),
                None => {}
            }
        }
    }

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
                    app.selection_anchor = None;
                    let now = std::time::Instant::now();
                    let double = app.last_click.is_some_and(|(at, r, c)| {
                        (r, c) == (row, col)
                            && now.duration_since(at).as_millis() <= config::DOUBLE_CLICK_MS
                    });
                    // A click ends a selection; a drag from here starts one. The second
                    // click of a double click may still turn into a drag, so the value
                    // opens when the button comes up (see `Kind::Up` above).
                    app.double_click_pending = double;
                    app.last_click = (!double).then_some((now, row, col));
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
            Kind::Down(MouseButton::Left) => match app.columns_view.hit(x, y) {
                // A click puts the cursor on the line, as in the info box; a second
                // click there does what Enter does, as a double click on a cell.
                ListHit::Line(at) => {
                    app.columns_view.state.select(Some(at));
                    if app.columns_view.clicked(at, std::time::Instant::now()) {
                        jump_to_selected_column(app);
                    }
                }
                // Closed, also while a name is typed (where Esc only ends the typing),
                // as the value list is.
                ListHit::Outside => {
                    app.columns_view.searching = false;
                    app.mode = Mode::Normal;
                }
                // Only two clicks on the same line make a double click.
                ListHit::Popup => {
                    app.columns_view.last_click = None;
                    return false;
                }
            },
            _ => return false,
        },
        Mode::ValueView => {
            let Some(view) = app.value_view.as_mut() else {
                return false;
            };
            let (outcome, changed) = view.handle_mouse(mouse);
            value_view_outcome(app, outcome);
            return changed;
        }
        Mode::MapKeys => {
            let Some(keys) = app.map_keys.as_mut() else {
                return false;
            };
            let (outcome, changed) = keys.handle_mouse(mouse);
            map_keys_outcome(app, outcome);
            return changed;
        }
        Mode::Info => return crate::info::handle_mouse(app, mouse),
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
    // A key between two presses: they are no double click.
    app.popup_closed_at = None;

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
                | K::Char(
                    'j' | 'k'
                        | 'h'
                        | 'l'
                        | 'g'
                        | 'G'
                        | 'y'
                        | 'Y'
                        | 'C'
                        | 'M'
                        | '*'
                        | 'x'
                        | 'v'
                        | '0'
                        | '$'
                )
                // A chart of a block reads the block; closing the chart finds it still there.
                | K::Char('p')
        );
        if !keeps {
            // Esc backs out one step: a selection goes first, and the search stays.
            let had_selection = app.selection().is_some();
            app.clear_selection();
            if had_selection && key.code == K::Esc {
                return;
            }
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
            event::KeyCode::Char('?') | event::KeyCode::Esc | event::KeyCode::Char('q') => {
                app.show_help = false;
                app.help_scroll = 0;
            }
            _ => {}
        },
        Mode::Normal => match key.code {
            // q backs out one level: a grouping first, back to the table as it was
            // before it (U groups again).
            event::KeyCode::Char('q') if app.groupby.active => app.leave_groupby(),
            // Over the plain table `Tabs::handle_key` asks for a second q first.
            event::KeyCode::Char('q') => app.should_quit = true,
            // Esc ends a search, as it ends a search highlight in the editor.
            event::KeyCode::Esc if !app.search.results.is_empty() => {
                from_search_to_normal_mode(app)
            }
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
            event::KeyCode::Enter => app.open_value_view(),
            event::KeyCode::Char('K') => app.toggle_row_card(),
            event::KeyCode::Char('0') => app.select_first_column(),
            event::KeyCode::Char('$') => app.select_last_column(),
            event::KeyCode::Char('H') => {
                if let Some(col) = app.state.selected_column() {
                    app.hide_column(col);
                }
            }
            event::KeyCode::Char('!') => {
                if let Some(col) = app.state.selected_column() {
                    app.toggle_pin(col);
                }
            }
            event::KeyCode::Char('v') => app.toggle_selection(),
            event::KeyCode::Char('y') if app.selection().is_some() => app.copy_selection(false),
            event::KeyCode::Char('Y') if app.selection().is_some() => app.copy_selection(true),
            event::KeyCode::Char('y') => app.copy_cell(),
            event::KeyCode::Char('Y') => app.copy_row(),
            event::KeyCode::Char('C') => app.copy_sql_list(),
            event::KeyCode::Char('W') => app.copy_sql_where(),
            event::KeyCode::Char('M') => app.copy_markdown(),
            event::KeyCode::Char('*') => app.filter_by_cell(),
            event::KeyCode::Char('x') => app.drop_by_cell(),
            event::KeyCode::Char('U') => app.undo(),
            event::KeyCode::Char('r') if key.modifiers.contains(event::KeyModifiers::CONTROL) => {
                app.redo()
            }
            event::KeyCode::Char('_') => autofit_column(app),
            event::KeyCode::Char('-') => app.shrink_selected_column(),
            event::KeyCode::Char('+') => app.grow_selected_column(),
            event::KeyCode::Char('/') => enter_search_mode(app),
            event::KeyCode::Char('n') => go_to_next_search_result(app),
            event::KeyCode::Char('N') => go_to_previous_search_result(app),
            // On a closed map, f, s and b first ask which key.
            event::KeyCode::Char('f') if app.pick_on_map(crate::maps::Pick::Filter) => {}
            event::KeyCode::Char('f') => enter_filter_mode(app),
            event::KeyCode::Char('F') => clear_filters(app),
            event::KeyCode::Char('s') if app.pick_on_map(crate::maps::Pick::Sort) => {}
            event::KeyCode::Char('s') => app.sort_by_column(),
            event::KeyCode::Char('S') => app.clear_sorts(),
            event::KeyCode::Char('e') => app.open_info(),
            event::KeyCode::Char('b') if app.pick_on_map(crate::maps::Pick::Group) => {}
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
            event::KeyCode::Char('p') => open_chart(app),
            event::KeyCode::Char('i') if !app.df.is_empty() => app.open_columns_list(),
            event::KeyCode::Char('u') => open_unique_values(app),
            event::KeyCode::Char('(') => {
                if let Some(col) = app.state.selected_column() {
                    app.open_map(col);
                }
            }
            event::KeyCode::Char(')') => {
                if let Some(col) = app.state.selected_column() {
                    app.close_map(col);
                }
            }
            // A map or a list as rows, in a new tab.
            event::KeyCode::Char('L') => app.open_rows(),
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
                        // Kept for the light or the dark screen, whichever is on, when
                        // cuadro follows them.
                        if let Some(path) = crate::theme::state_path() {
                            if let Err(e) = crate::theme::write_state_theme_at(
                                &path,
                                app.theme.name,
                                app.appearance,
                            ) {
                                eprintln!("warning: could not save theme to {:?}: {}", path, e);
                            }
                        }
                        if let Some(appearance) = app.appearance {
                            app.status = Some(format!(
                                " ✓ {} is the theme for {} mode ",
                                app.theme.display_name,
                                appearance.label()
                            ));
                        }
                        app.picker = None;
                        app.mode = Mode::Normal;
                    }
                    event::KeyCode::Esc | event::KeyCode::Char('q') => {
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
        Mode::Plot => {
            // q does what Esc does: back to the chart before, then close.
            let esc = event::KeyEvent::new(event::KeyCode::Esc, event::KeyModifiers::NONE);
            let key = if key.code == event::KeyCode::Char('q') && !app.is_typing() {
                &esc
            } else {
                key
            };
            // What is an id, for `m` and `v` (never summed), by the kinds the info box uses.
            if matches!(
                key.code,
                event::KeyCode::Char('m' | 'v') | event::KeyCode::Enter
            ) {
                let ids = app.number_ids();
                if let Some(chart) = app.plot.chart.as_mut() {
                    chart.ids = ids;
                }
            }
            app.chart_all_rows();
            app.chart_map_keys();
            let outcome = app.plot.handle_key(key, &app.view, app.view_version);
            plot_outcome(app, outcome);
        }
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
                    event::KeyCode::Esc | event::KeyCode::Char('q') => app.mode = Mode::Normal,
                    event::KeyCode::Enter => apply_unique_value_filter(app),
                    event::KeyCode::Char(' ') | event::KeyCode::Tab => {
                        toggle_selected_unique_value(app)
                    }
                    event::KeyCode::Char('a') => app.toggle_all_unique_values(),
                    event::KeyCode::Char('C') => app.copy_unique_values_as_sql(),
                    event::KeyCode::Char('y') => app.copy_unique_value(),
                    event::KeyCode::Char('M') => app.copy_unique_values_markdown(),
                    event::KeyCode::Char('m') if app.unique_values.list.is_some() => {
                        app.status = Some(
                            " ✗ m sums a column per value: a list's elements share their rows "
                                .to_string(),
                        )
                    }
                    event::KeyCode::Char('m') => app.cycle_unique_measure(),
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
                    _ => {}
                }
            }
        }
        Mode::ColumnsView => {
            if app.columns_view.searching {
                match key.code {
                    event::KeyCode::Esc => app.columns_view.searching = false,
                    event::KeyCode::Enter => jump_to_selected_column(app),
                    // Space is a character here, so Tab hides and shows while typing.
                    event::KeyCode::Tab => toggle_listed(app),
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
                    event::KeyCode::Esc | event::KeyCode::Char('i') | event::KeyCode::Char('q') => {
                        app.mode = Mode::Normal
                    }
                    event::KeyCode::Enter => jump_to_selected_column(app),
                    event::KeyCode::Char(' ') => toggle_listed(app),
                    event::KeyCode::Char('!') => {
                        if let Some(col) = listed_column(app) {
                            app.toggle_pin(col);
                        }
                    }
                    event::KeyCode::Char('a') => app.show_all_columns(),
                    event::KeyCode::Char('e') => match app.list_line() {
                        Some(ListLine::Column(col)) => app.open_info_from_list(col),
                        Some(ListLine::Key { map, key }) => app.open_key_info_from_list(map, &key),
                        None => {}
                    },
                    event::KeyCode::Char('(') => app.open_map_in_list(),
                    event::KeyCode::Char(')') => app.close_map_in_list(),
                    // A map's or a list's line: its rows view, in a new tab.
                    event::KeyCode::Char('L') => {
                        if let Some(ListLine::Column(col)) = app.list_line() {
                            match app.rows_tab(col) {
                                Ok(tab) => {
                                    app.mode = Mode::Normal;
                                    app.new_tab = Some(Box::new(tab));
                                }
                                Err(why) => app.status = Some(format!(" ✗ {why} ")),
                            }
                        }
                    }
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
        Mode::ValueView => {
            if let Some(view) = app.value_view.as_mut() {
                let outcome = view.handle_key(key);
                value_view_outcome(app, outcome);
            } else {
                app.mode = Mode::Normal;
            }
        }
        Mode::MapKeys => {
            if let Some(keys) = app.map_keys.as_mut() {
                let outcome = keys.handle_key(key);
                map_keys_outcome(app, outcome);
            } else {
                app.mode = Mode::Normal;
            }
        }
        Mode::Info => crate::info::handle_key(app, key),
        Mode::RowCard => {
            use crate::row_card::Outcome;
            let Some(card) = app.row_card.as_mut() else {
                app.mode = Mode::Normal;
                return;
            };
            match card.handle_key(key) {
                Outcome::Stay => {}
                Outcome::Close => app.toggle_row_card(),
                Outcome::Leave => app.leave_row_card(),
                Outcome::GoTo(col) => {
                    // Going to a hidden column shows it.
                    app.show_column(col);
                    app.state.select_column(Some(col));
                    app.leave_row_card();
                }
                Outcome::OpenValue(col) => app.open_value_view_of(col),
                Outcome::GoToKey(map, path) => {
                    let made = match &path[..] {
                        [key] => app.add_key_column(map, key),
                        _ => app.add_path_column(map, &path),
                    };
                    if let Some(col) = made {
                        app.show_column(col);
                        app.state.select_column(Some(col));
                        app.leave_row_card();
                    }
                }
                Outcome::OpenKey(map, path, value) => app.open_key_value(map, path, value),
                Outcome::CopyText(text, what) => app.copy_text(&text, &what),
                Outcome::Copy(col) => {
                    let row = app.state.selected().unwrap_or(0);
                    let value = app.cell_value(row, col).flatten().unwrap_or_default();
                    let name = app.headers[col].clone();
                    app.copy_text(&value, &name);
                }
            }
        }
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

/// `p`: what the cursor's column, or the selected block, can be drawn as. A number
/// column gives a histogram, or its bars when its kind is a category, a flag or an id
/// (opened on "values by rows"); a text column its bars, a date column its rows over time;
/// a block of two columns the chart `v` would draw for them (`plot::cross`), and a
/// third column of text one line per value. Anything else is said in the status line,
/// with what works.
fn open_chart(app: &mut App) {
    if app.view.height() == 0 {
        app.status = Some(" ✗ No rows to chart ".to_string());
        return;
    }
    let mut block: Vec<usize> = app.selection_columns();
    if block.len() < 2 {
        block = app.state.selected_column().into_iter().collect();
    }
    // A closed map draws its keys; a list its elements.
    if let [col] = block[..] {
        if !app.groupby.active && app.is_map_column(col) {
            return app.chart_map(col);
        }
        if app.list_form(col).is_some() {
            return app.chart_list(col);
        }
    }
    open_chart_on(app, block);
}

/// `p` on the columns `block`: see [`open_chart`].
fn open_chart_on(app: &mut App, block: Vec<usize>) {
    use crate::plot::data::{self, Kind as Col};
    use crate::plot::Kind;
    let names: Vec<String> = block.iter().map(|&c| app.headers[c].clone()).collect();
    let kinds: Vec<Col> = names
        .iter()
        .map(|n| data::column_kind(&app.view, n))
        .collect();
    let is_time = |k: &Col| matches!(k, Col::Date | Col::Datetime);
    let is_number = |k: &Col| matches!(k, Col::Number { .. });
    let is_label = |k: &Col| matches!(k, Col::Text | Col::Bool);
    let find = |f: &dyn Fn(&Col) -> bool| kinds.iter().position(f).map(|i| names[i].clone());
    let refuse = |app: &mut App, why: String| app.status = Some(format!(" ✗ {why} "));
    let kind = match kinds.as_slice() {
        [] => return,
        [k] if is_time(k) => Kind::Timeline {
            time: names[0].clone(),
            value: None,
            by: None,
        },
        [k] if is_label(k) => Kind::Bars {
            col: names[0].clone(),
        },
        [_] => {
            // A number goes by its kind (the guess, or the one chosen with `t`): a
            // measure draws its histogram, a category, a flag or an id its bars.
            let as_kind = app.column_kind(block[0]);
            use crate::kind::Kind as K;
            if matches!(as_kind, K::Category | K::Flag | K::Id) {
                let col = names[0].clone();
                app.plot.open_as(Kind::Bars { col }, as_kind);
                app.mode = Mode::Plot;
                return;
            }
            match data::refusal(&app.view, &names[0]) {
                Some(why) => return refuse(app, why),
                None => {
                    let col = names[0].clone();
                    app.plot.open_as(Kind::Histogram { col }, as_kind);
                    app.mode = Mode::Plot;
                    return;
                }
            }
        }
        [a, b] if is_number(a) && is_number(b) => Kind::Scatter {
            x: names[0].clone(),
            y: names[1].clone(),
        },
        [a, b] if kinds.iter().any(is_time) && (is_number(a) || is_number(b)) => Kind::Timeline {
            time: find(&is_time).unwrap_or_default(),
            value: find(&is_number),
            by: None,
        },
        [a, b] if kinds.iter().any(is_time) && (is_label(a) || is_label(b)) => Kind::Timeline {
            time: find(&is_time).unwrap_or_default(),
            value: None,
            by: find(&is_label),
        },
        [_, _] => match crate::plot::cross(&app.view, &names[0], &names[1]) {
            Ok((_, Some(crate::plot::Measure::Sum(s)))) if app.number_ids().contains(&s) => {
                return refuse(app, format!("{s} is an id: a sum of ids says nothing"))
            }
            Ok((kind, measure)) => {
                app.plot.open_with(kind, measure);
                app.mode = Mode::Plot;
                return;
            }
            Err(why) => return refuse(app, why),
        },
        [_, _, _]
            if kinds.iter().filter(|k| is_time(k)).count() == 1
                && kinds.iter().filter(|k| is_number(k)).count() == 1
                && kinds.iter().filter(|k| is_label(k)).count() == 1 =>
        {
            Kind::Timeline {
                time: find(&is_time).unwrap_or_default(),
                value: find(&is_number),
                by: find(&is_label),
            }
        }
        [_, _, _] => {
            return refuse(
                app,
                "Three columns chart as a date, a number and a text column (a line per value)"
                    .to_string(),
            )
        }
        _ => {
            return refuse(
                app,
                format!(
                    "A chart takes one column, or a block of two or three: this block has {}",
                    names.len()
                ),
            )
        }
    };
    // A time series that cannot be drawn (too many values for lines) says so here.
    if let Kind::Timeline { time, value, by } = &kind {
        if let Err(why) = data::timeline(&app.view, time, value.as_deref(), by.as_deref()) {
            return refuse(app, why);
        }
    }
    app.plot.open(kind);
    app.mode = Mode::Plot;
}

/// Act on what a key in a chart asked for.
fn plot_outcome(app: &mut App, outcome: crate::plot::Outcome) {
    use crate::plot::Outcome;
    // A chart opened from the key list goes back to it when it closes, and away with it
    // when it acts on the table. Charting a key stacks a chart over it: still the list's.
    if !matches!(
        outcome,
        Outcome::Stay
            | Outcome::Say(_)
            | Outcome::Copy { .. }
            | Outcome::Close
            | Outcome::ChartKey { .. }
    ) {
        app.map_keys = None;
    }
    match outcome {
        Outcome::Stay => {}
        Outcome::Say(message) => app.status = Some(message),
        Outcome::Copy { text, what } => app.copy_text(&text, &what),
        Outcome::Close => {
            app.plot.close();
            app.mode = match app.map_keys {
                Some(_) => Mode::MapKeys,
                None => Mode::Normal,
            };
        }
        Outcome::ChartKey { map, key } => {
            if let Some(map_col) = app.headers.iter().position(|h| *h == map) {
                chart_key(app, map_col, &key);
            }
        }
        Outcome::KeepKey { map, key } => {
            app.plot.close();
            app.mode = Mode::Normal;
            app.clear_selection();
            if let Some(map_col) = app.headers.iter().position(|h| *h == map) {
                app.keep_rows_with_key(map_col, &key);
            }
        }
        Outcome::KeyRows { map, filters, what } => {
            app.plot.close();
            app.mode = Mode::Normal;
            app.clear_selection();
            if let Some(map_col) = app.headers.iter().position(|h| *h == map) {
                app.open_rows_of_key(map_col, &filters, &what);
            }
        }
        Outcome::KeepElement { list, element } => {
            app.plot.close();
            app.mode = Mode::Normal;
            app.clear_selection();
            if let Some(col) = app.headers.iter().position(|h| *h == list) {
                app.keep_rows_holding(col, &[Some(element.as_str())]);
            }
        }
        Outcome::GoToRow(row) => {
            app.plot.close();
            app.mode = Mode::Normal;
            app.clear_selection();
            app.state.select(Some(row));
            app.status = Some(format!(" ✓ Row {} ", crate::plot::scale::count(row + 1)));
        }
        Outcome::Filter { col, queries, what } => {
            let filters = queries.into_iter().map(|q| (col.clone(), q)).collect();
            plot_outcome(app, Outcome::Filters { filters, what });
        }
        Outcome::Filters { filters, what } => {
            app.plot.close();
            app.mode = Mode::Normal;
            app.clear_selection();
            for (col, query) in &filters {
                if let Err(e) = app.add_filter(col, query) {
                    app.status = Some(format!(" ✗ {e} "));
                    return;
                }
            }
            let rows = app.view.height();
            app.status = Some(format!(
                " ✓ {what}: {} {} ",
                crate::plot::scale::count(rows),
                if rows == 1 { "row" } else { "rows" }
            ));
        }
    }
}

/// The chart `p` draws for the key `key` of the map column `map_col`: its column is
/// made (shown beside the map, the cursor where it was) and charted as any column. Over
/// a chart already open (the keys of the map), `Esc` goes back to it; from the key list,
/// closing goes back to the list. When the key cannot be charted, the chart before
/// stays and says why.
fn chart_key(app: &mut App, map_col: usize, key: &str) {
    let under = app.plot.chart.take();
    let mode = match (&under, &app.map_keys) {
        (Some(_), _) => Mode::Plot,
        (None, Some(_)) => Mode::MapKeys,
        (None, None) => Mode::Normal,
    };
    let cursor = app.state.selected_column();
    let Some(col) = app.add_key_column(map_col, key) else {
        app.plot.chart = under;
        return;
    };
    app.state.select_column(cursor);
    app.mode = Mode::Normal;
    // As p charts the column: a key that holds maps draws its own keys.
    if app.is_map_column(col) {
        app.chart_map(col);
    } else {
        open_chart_on(app, vec![col]);
    }
    if app.mode != Mode::Plot {
        // Refused: the reason is in the status line.
        app.plot.chart = under;
        app.mode = mode;
        return;
    }
    if let Some(under) = under {
        app.plot.stack(under);
    }
}

fn enter_export_mode(app: &mut App) {
    app.mode = Mode::Export;
    app.export_path = crate::export::default_filename(&app.file_path);
}

/// Act on what a key or a click in the value viewer asked for.
fn value_view_outcome(app: &mut App, outcome: crate::value_view::Outcome) {
    use crate::value_view::Outcome;
    match outcome {
        Outcome::Stay => {}
        Outcome::Close => app.close_value_view(),
        Outcome::Copy { text, what } => app.copy_text(&text, &what),
        Outcome::Say(message) => app.status = Some(message),
        Outcome::AsColumn(path) => {
            let Some(map_col) = app.value_view_col else {
                return;
            };
            if !app.is_map_column(map_col) {
                app.status = Some(format!(
                    " ✗ {} is not a column of maps: its keys cannot become columns ",
                    app.headers[map_col]
                ));
                return;
            }
            // A key's value opened from the row card: its path starts at the map.
            let mut full = std::mem::take(&mut app.value_view_path);
            full.extend(path);
            app.close_value_view();
            app.add_path_column(map_col, &full);
        }
    }
}

/// Act on what a key or a click in the key list of a map column asked for.
fn map_keys_outcome(app: &mut App, outcome: crate::maps::Outcome) {
    use crate::maps::Outcome;
    let Some(map_col) = app.map_keys.as_ref().map(|keys| keys.column) else {
        app.mode = Mode::Normal;
        return;
    };
    match outcome {
        Outcome::Stay => {}
        Outcome::Close => {
            app.map_keys = None;
            app.mode = Mode::Normal;
        }
        // The key becomes a column, and its values open to be ticked: the filter is
        // then an ordinary one, on a column with a name.
        Outcome::Values(key) => {
            if let Some(col) = app.add_key_column(map_col, &key) {
                app.map_keys = None;
                app.state.select_column(Some(col));
                app.build_unique_values();
                app.mode = Mode::UniqueValues;
            }
        }
        Outcome::Copy(text, what) => {
            app.status = Some(match crate::clipboard::copy(&text) {
                Ok(()) => format!(" ✓ Copied {what} "),
                Err(e) => format!(" ✗ Clipboard copy failed: {e} "),
            });
        }
        Outcome::Say(message) => app.status = Some(message),
        Outcome::Picked(pick, key) => app.run_on_key(map_col, pick, &key),
        Outcome::Rows => match app.rows_tab(map_col) {
            Ok(tab) => {
                app.map_keys = None;
                app.mode = Mode::Normal;
                app.new_tab = Some(Box::new(tab));
            }
            Err(why) => app.status = Some(format!(" ✗ {why} ")),
        },
        Outcome::Chart(key) => {
            if app.view.height() == 0 {
                app.status = Some(" ✗ No rows to chart ".to_string());
                return;
            }
            chart_key(app, map_col, &key);
        }
        Outcome::AddColumns(keys) => {
            let added = app.add_key_columns(map_col, &keys);
            if let Some(&first) = added.first() {
                app.map_keys = None;
                app.mode = Mode::Normal;
                app.state.select_column(Some(first));
                app.status = Some(match added.len() {
                    1 => format!(" ✓ {} is now a column ", app.headers[first]),
                    n => format!(
                        " ✓ {n} keys are now columns, after {} ",
                        app.headers[map_col]
                    ),
                });
            }
        }
    }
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
    app.join_pick();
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
    // After a pick, the key column it made goes too.
    app.drop_pick();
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

/// The column of the line under the cursor of the column list: a column's, or for a
/// key line its key's column, made and shown beside the map when it has none.
fn listed_column(app: &mut App) -> Option<usize> {
    match app.list_line()? {
        ListLine::Column(col) => Some(col),
        ListLine::Key { map, key } => app.add_key_column(map, &key),
    }
}

/// `Space` in the list: the column hidden or shown; a key's column shown beside its
/// map, or hidden.
fn toggle_listed(app: &mut App) {
    match app.list_line() {
        Some(ListLine::Column(col)) => app.toggle_hidden(col),
        Some(ListLine::Key { map, key }) => app.toggle_key_column(map, &key),
        None => {}
    }
}

fn jump_to_selected_column(app: &mut App) {
    if let Some(col) = listed_column(app) {
        // Going to a hidden column shows it.
        app.show_column(col);
        app.state.select_column(Some(col));
    }
    app.mode = Mode::Normal;
}

/// The values of the cursor's column with their counts; for a column of maps, where
/// every whole map is different, its keys.
fn open_unique_values(app: &mut App) {
    if app.df.is_empty() {
        return;
    }
    let col = app.state.selected_column().unwrap_or(0);
    if !app.groupby.active && app.is_map_column(col) {
        return app.open_map_keys(col);
    }
    // A list's values are its elements.
    if let Some(form) = app.list_form(col) {
        app.build_list_values(form);
        app.mode = Mode::UniqueValues;
        return;
    }
    app.build_unique_values();
    app.mode = Mode::UniqueValues;
}

/// Tick or untick the value under the cursor. The cursor stays on it.
fn toggle_selected_unique_value(app: &mut App) {
    if let Some(idx) = app.unique_values.state.selected() {
        app.toggle_unique_value(idx);
    }
}

fn apply_unique_value_filter(app: &mut App) {
    let query = app.unique_values_query();
    let replaces = app.unique_values.replaces.take();
    if let Some(col_name) = app.headers.get(app.unique_values.col).cloned() {
        let result = match (&replaces, &query) {
            (Some(old), _) => app.replace_filter(old, &col_name, query.as_deref()),
            (None, Some(q)) => app.add_filter(&col_name, q),
            (None, None) => Ok(()),
        };
        // `filter.error` only renders in Filter mode, so report on the status bar.
        app.status = match result {
            Err(e) => Some(format!(" ✗ {} ", e)),
            Ok(()) if query.is_none() && replaces.is_some() => Some(format!(
                " Every value is ticked: the filter on {} is gone ",
                col_name
            )),
            Ok(()) if query.is_none() && !app.unique_values.checked.is_empty() => {
                Some(" Every value is ticked: nothing to filter ".to_string())
            }
            Ok(()) => app.status.take(),
        };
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
        // eng, hr, ops: tick eng, skip hr, tick ops. Space leaves the cursor where it is.
        type_keys(&mut app, "u ");
        assert_eq!(app.unique_values.state.selected(), Some(0));
        type_keys(&mut app, "jj ");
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
    fn reopening_the_list_shows_the_kept_values_ticked_and_enter_replaces_the_filter() {
        let mut app = make_dept_app();
        app.add_filter("sal", "> 1").unwrap();
        // eng (2 left after sal > 1), hr 2, ops 1: keep eng and ops.
        type_keys(&mut app, "u jj ");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.view.height(), 3);
        // Reopened: every value the other filter leaves, the kept ones ticked.
        type_keys(&mut app, "u");
        let uv = &app.unique_values;
        assert_eq!(uv.values.len(), 3);
        assert_eq!(uv.values[0], ("eng".to_string(), 2));
        let ticked: std::collections::HashSet<&str> =
            uv.checked.iter().map(|s| s.as_str()).collect();
        assert_eq!(ticked, std::collections::HashSet::from(["eng", "ops"]));
        assert_eq!(uv.state.selected(), Some(0));
        // The table under the list is as it was.
        assert_eq!(app.view.height(), 3);
        // Esc changes nothing.
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.filter.filters.len(), 2);
        // Tick hr, untick ops: the filter is replaced, not added to.
        type_keys(&mut app, "uj j ");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.filter.filters,
            [
                ("sal".to_string(), "> 1".to_string()),
                ("dept".to_string(), r#"in ["eng","hr"]"#.to_string())
            ]
        );
        assert_eq!(app.view.height(), 4);
        // Every value ticked: the filter on the column goes.
        type_keys(&mut app, "ujj ");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.filter.filters, [("sal".to_string(), "> 1".to_string())]);
        assert!(app.status.as_deref().unwrap().contains("is gone"));
        assert_eq!(app.view.height(), 5);
    }

    #[test]
    fn a_reopened_all_but_filter_shows_the_rest_ticked() {
        let mut app = make_dept_app();
        type_keys(&mut app, "ua ");
        press(&mut app, KeyCode::Enter);
        type_keys(&mut app, "u");
        let ticked: std::collections::HashSet<&str> = app
            .unique_values
            .checked
            .iter()
            .map(|s| s.as_str())
            .collect();
        assert_eq!(ticked, std::collections::HashSet::from(["hr", "ops"]));
        assert_eq!(app.unique_values.state.selected(), Some(1));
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
    fn a_double_click_that_closes_a_popup_leaves_the_table_behind_alone() {
        // The popup, the table it opens over, and the keys that open it.
        type Case = (Mode, fn() -> App, fn(&mut App));
        let cases: [Case; 4] = [
            (Mode::UniqueValues, make_dept_app, |app| type_keys(app, "u")),
            (Mode::ValueView, make_map_app, |app| {
                press(app, KeyCode::Enter)
            }),
            (Mode::MapKeys, make_map_app, |app| type_keys(app, "u")),
            (Mode::Info, make_dept_app, |app| type_keys(app, "e")),
        ];
        for (popup, make, open) in cases {
            let mut app = make();
            draw(&mut app);
            // The first column's header: a click there opens its values.
            let (x, y) = (app.table_layout.columns[0].0, app.table_layout.area.y + 1);
            let column = app.state.selected_column();
            open(&mut app);
            assert_eq!(app.mode, popup);
            draw(&mut app);
            // A double click outside: the first press closes, the second is dropped.
            assert!(click(&mut app, x, y), "{popup:?}");
            assert_eq!(app.mode, Mode::Normal, "{popup:?}");
            draw(&mut app);
            assert!(!click(&mut app, x, y), "{popup:?}");
            assert_eq!(app.mode, Mode::Normal, "{popup:?}");
            assert_eq!(app.state.selected_column(), column, "{popup:?}");
            // The press after it is a click of its own.
            assert!(click(&mut app, x, y), "{popup:?}");
            assert_eq!(app.mode, Mode::UniqueValues, "{popup:?}");
            assert_eq!(app.state.selected_column(), Some(0), "{popup:?}");
        }
    }

    #[test]
    fn a_press_after_a_double_clicks_time_or_after_a_key_acts_on_the_table() {
        let late = std::time::Duration::from_millis(config::DOUBLE_CLICK_MS as u64 + 50);
        for key_between in [false, true] {
            let mut app = make_dept_app();
            draw(&mut app);
            let (x, y) = cell_xy(&app, 2, 1);
            type_keys(&mut app, "u");
            draw(&mut app);
            // Cancel closes the list as a click outside does.
            let layout = app.unique_values.layout;
            assert!(click(&mut app, layout.cancel.x + 1, layout.cancel.y));
            assert_eq!(app.mode, Mode::Normal);
            draw(&mut app);
            if key_between {
                press(&mut app, KeyCode::Esc);
            } else {
                app.popup_closed_at = app.popup_closed_at.map(|at| at - late);
            }
            assert!(click(&mut app, x, y), "key between: {key_between}");
            assert_eq!(app.state.selected(), Some(2));
            assert_eq!(app.state.selected_column(), Some(1));
        }
        // At once and without a key, the press on the cell is dropped.
        let mut app = make_dept_app();
        draw(&mut app);
        let (x, y) = cell_xy(&app, 2, 1);
        type_keys(&mut app, "u");
        draw(&mut app);
        let layout = app.unique_values.layout;
        assert!(click(&mut app, layout.cancel.x + 1, layout.cancel.y));
        draw(&mut app);
        assert!(!click(&mut app, x, y));
        assert_eq!(app.state.selected_column(), Some(0));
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
    fn the_bottom_line_fits_the_kind_of_the_selection() {
        let mut app = make_dept_app();
        app.state.select(Some(1));
        // Rows 1 to 3 of dept (text) and sal (2, 3, 4): not all measures, so counted
        // with their different values (eng, hr, 2, 3, 4), and not summed.
        type_keys(&mut app, "vjjl");
        let status = app.status.clone().unwrap();
        assert!(status.contains("3 rows × 2 columns"), "{status}");
        assert!(
            status.contains("count 6 · 5 different values ·"),
            "{status}"
        );
        assert!(!status.contains("sum"), "{status}");
        // Text only: the same.
        type_keys(&mut app, "h");
        let status = app.status.clone().unwrap();
        assert!(
            status.contains("count 3 · 2 different values ·"),
            "{status}"
        );
    }

    #[test]
    fn a_block_of_measures_gives_its_sum_median_min_and_max() {
        // An amount that repeats: a measure. Rows 0 to 4 hold 5, 0, 5, 40, 2.
        let df = df!(
            "amount" => [5i64, 0, 5, 40, 2, 7, 7],
            "qty" => [1i64, 2, 2, 1, 3, 2, 1],
        )
        .unwrap();
        let mut app = App::new(df, "f.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        type_keys(&mut app, "vjjjj");
        let stats = app.selection_stats().unwrap();
        assert_eq!(stats.numbers, Some(vec![0.0, 2.0, 5.0, 5.0, 40.0]));
        assert_eq!(
            stats.label(),
            " · count 5 · sum 52 · median 5 · min 0 · max 40"
        );
        // Two measures at once: 5, 0, 5, 40, 2 and 1, 2, 2, 1, 3. The median is the 5th
        // of 10 sorted values (0 1 1 2 2 2 3 5 5 40).
        type_keys(&mut app, "l");
        assert_eq!(
            app.selection_stats().unwrap().label(),
            " · count 10 · sum 61 · median 2 · min 0 · max 40"
        );
    }

    #[test]
    fn the_selection_line_leaves_out_the_keys_in_a_narrow_pane() {
        let df = df!("amount" => [12.25f64, 0.5, 2.0, 2.0, 7.25]).unwrap();
        let mut app = App::new(df, "f.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        app.viewport.width = 98;
        type_keys(&mut app, "vjjjj");
        let status = app.status.clone().unwrap();
        assert!(status.chars().count() <= 100, "{status}");
        assert!(status.contains("· y copy"), "{status}");
        assert!(!status.contains("Esc clear"), "{status}");
        app.viewport.width = 60;
        app.status = None;
        app.show_selection_status();
        let status = app.status.clone().unwrap();
        assert!(status.contains("max 12.25 "), "{status}");
        assert!(!status.contains("y copy"), "{status}");
    }

    #[test]
    fn selection_stats_skip_empty_cells_and_keep_decimals() {
        let df = df!("x" => [Some(1.5), None, Some(1000000.25)]).unwrap();
        let mut app = App::new(df, "f.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        type_keys(&mut app, "vjj");
        let stats = app.selection_stats().unwrap();
        assert_eq!(stats.filled, 2);
        assert_eq!(
            stats.label(),
            " · count 2 · sum 1,000,001.75 · median 1.5 · min 1.5 · max 1,000,000.25"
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

    /// `n` text columns c0..c(n-1) and three rows; the cell of column c and row r is "c.r".
    fn make_wide_app(n: usize) -> App {
        let columns: Vec<Column> = (0..n)
            .map(|c| {
                let values: Vec<String> = (0..3).map(|r| format!("{c}.{r}")).collect();
                Column::new(format!("c{c}").into(), values)
            })
            .collect();
        let df = DataFrame::new(columns).unwrap();
        App::new(df, "wide.csv".to_string(), crate::theme::default_theme())
    }

    /// The columns on screen, left to right, after a draw.
    fn drawn_columns(app: &mut App) -> Vec<usize> {
        draw(app);
        app.table_layout.columns.iter().map(|c| c.2).collect()
    }

    #[test]
    fn capital_h_hides_the_column_and_movement_skips_it() {
        let mut app = make_wide_app(4);
        type_keys(&mut app, "l");
        assert_eq!(app.state.selected_column(), Some(1));
        type_keys(&mut app, "H");
        // The cursor takes the column that moved into the place.
        assert_eq!(app.state.selected_column(), Some(2));
        assert_eq!(app.layout.display(), [0, 2, 3]);
        assert_eq!(drawn_columns(&mut app), [0, 2, 3]);
        assert_eq!(app.column_counter(), "Col 2/3 · 1 hidden");
        assert!(app.status.as_deref().unwrap().contains("Hid c1"));
        type_keys(&mut app, "h");
        assert_eq!(app.state.selected_column(), Some(0));
        type_keys(&mut app, "l");
        assert_eq!(app.state.selected_column(), Some(2));
    }

    #[test]
    fn the_column_after_the_last_whole_one_is_drawn_cut_at_the_edge() {
        // 80 cells: four columns of 15 fit whole, and 14 cells are left for the fifth.
        let mut app = make_wide_app(20);
        assert_eq!(drawn_columns(&mut app), [0, 1, 2, 3, 4]);
        let last = app.table_layout.columns[4];
        assert_eq!(last.1 - last.0, 14);
        // Going onto it scrolls, so the cursor's column is always whole.
        type_keys(&mut app, "llll");
        let columns = drawn_columns(&mut app);
        let at = columns.iter().position(|&c| c == 4).unwrap();
        let cursor = app.table_layout.columns[at];
        assert_eq!(cursor.1 - cursor.0, 15);
        // A few cells are not worth a column: 4 whole ones in 67 cells leave 2.
        let mut app = make_wide_app(20);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(68, 12)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        assert_eq!(app.table_layout.columns.len(), 4);
    }

    #[test]
    fn the_last_column_drawn_cannot_be_hidden() {
        let mut app = make_wide_app(2);
        type_keys(&mut app, "HH");
        assert_eq!(app.layout.display().len(), 1);
        assert!(app.status.as_deref().unwrap().contains("cannot be hidden"));
    }

    #[test]
    fn zero_and_dollar_go_to_the_first_and_last_column_drawn() {
        let mut app = make_wide_app(6);
        type_keys(&mut app, "$");
        assert_eq!(app.state.selected_column(), Some(5));
        type_keys(&mut app, "H$");
        assert_eq!(app.state.selected_column(), Some(4));
        type_keys(&mut app, "0");
        assert_eq!(app.state.selected_column(), Some(0));
        // Both keep a selection, as the other movement keys do.
        type_keys(&mut app, "v$");
        assert_eq!(app.selection_columns(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_pinned_column_stays_at_the_left_while_the_others_scroll() {
        let mut app = make_wide_app(20);
        type_keys(&mut app, "lll!");
        assert_eq!(app.layout.pinned, [3]);
        assert_eq!(&app.layout.display()[..3], [3, 0, 1]);
        // The cursor stays on the pinned column, now the first on screen.
        assert_eq!(app.state.selected_column(), Some(3));
        type_keys(&mut app, "$");
        let columns = drawn_columns(&mut app);
        assert_eq!(columns.first(), Some(&3));
        assert_eq!(columns.last(), Some(&19));
        assert!(!columns.contains(&0), "{columns:?}");
        // A line follows the pinned block.
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        let gap = app.table_layout.columns[0].1;
        let (_, y) = cell_xy(&app, 0, 0);
        assert_eq!(terminal.backend().buffer()[(gap, y)].symbol(), "│");
        // `!` again unpins: the column goes back to its place.
        type_keys(&mut app, "0!");
        assert!(app.layout.pinned.is_empty());
        assert_eq!(&app.layout.display()[..4], [0, 1, 2, 3]);
    }

    #[test]
    fn a_pinned_block_wider_than_the_pane_is_ignored_so_the_table_still_scrolls() {
        let mut app = make_wide_app(8);
        app.column_widths[0] = 200;
        type_keys(&mut app, "!$");
        let columns = drawn_columns(&mut app);
        assert!(columns.contains(&7), "{columns:?}");
    }

    #[test]
    fn a_block_across_the_pin_is_copied_in_the_order_on_screen() {
        let mut app = make_wide_app(4);
        // Pin c2: the screen reads c2 | c0 c1 c3.
        type_keys(&mut app, "ll!");
        assert_eq!(app.layout.display(), [2, 0, 1, 3]);
        type_keys(&mut app, "vlj");
        assert_eq!(app.selection(), Some((0, 1, 0, 1)));
        assert_eq!(app.selection_columns(), [2, 0]);
        assert_eq!(
            crate::clipboard::block_text(&app.view, 0..=1, app.selection_columns()).unwrap(),
            "c2\tc0\n2.0\t0.0\n2.1\t0.1"
        );
        let status = app.status.clone().unwrap();
        assert!(status.contains("2 rows × 2 columns"), "{status}");
        // Whole rows: every column that is drawn, and no hidden one.
        press(&mut app, KeyCode::Esc);
        type_keys(&mut app, "$H0vjY");
        let status = app.status.clone().unwrap();
        assert!(status.contains("Copied 2 rows × 3 columns"), "{status}");
    }

    #[test]
    fn dragging_from_a_pinned_column_into_the_scrolled_ones_selects_what_is_on_screen() {
        let mut app = make_wide_app(20);
        type_keys(&mut app, "!$");
        draw(&mut app);
        let first = app.table_layout.columns[0];
        let second = app.table_layout.columns[1];
        assert_eq!(first.2, 0);
        let y = app.table_layout.area.y + 3;
        assert!(click(&mut app, first.0, y));
        assert!(drag(&mut app, second.0, y + 1));
        assert_eq!(app.selection_columns().first(), Some(&0));
        assert_eq!(app.selection_columns().last(), Some(&second.2));
    }

    #[test]
    fn the_column_list_hides_shows_and_pins_and_enter_shows_a_hidden_column() {
        let mut app = make_wide_app(5);
        // i opens the list on the first column; j goes to c1.
        type_keys(&mut app, "ij ");
        assert!(app.layout.hidden.contains(&1));
        type_keys(&mut app, "j!");
        assert_eq!(app.layout.pinned, [2]);
        // While typing a search, Space is a character and Tab hides.
        type_keys(&mut app, "/c4");
        press(&mut app, KeyCode::Tab);
        assert!(app.layout.hidden.contains(&4));
        assert_eq!(app.columns_view.query, "c4");
        // Enter goes to the column and shows it again.
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.state.selected_column(), Some(4));
        assert!(!app.layout.hidden.contains(&4));
        assert_eq!(app.layout.display(), [2, 0, 3, 4]);
    }

    #[test]
    fn copying_a_row_leaves_hidden_columns_behind() {
        let mut app = make_wide_app(4);
        type_keys(&mut app, "lHY");
        assert_eq!(app.status.as_deref(), Some(" ✓ Copied row — 3 columns "));
        assert_eq!(
            crate::clipboard::row_text(&app.view, 0, app.layout.display().iter().copied()).unwrap(),
            "0.0\t2.0\t3.0"
        );
    }

    /// Draw on a pane wide enough for the row card to sit beside the table.
    fn draw_wide(app: &mut App) {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(200, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, app, area);
            })
            .unwrap();
    }

    #[test]
    fn capital_k_opens_the_row_card_beside_the_table_and_esc_keeps_it_open() {
        let mut app = make_wide_app(6);
        type_keys(&mut app, "K");
        assert_eq!(app.mode, Mode::RowCard);
        draw_wide(&mut app);
        // The table gave up the right part of the pane.
        assert_eq!(app.table_layout.area.width, 140);
        let card = app.row_card.as_ref().unwrap();
        assert!(!card.popup);
        assert_eq!(card.area.x, 140);
        // The keys move in the card, not in the table.
        type_keys(&mut app, "jj");
        assert_eq!(app.state.selected(), Some(0));
        assert_eq!(app.row_card.as_ref().unwrap().current(), Some(2));
        // Esc gives the keys back; the card stays and follows the cursor's column.
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.row_card.is_some());
        type_keys(&mut app, "lll");
        draw_wide(&mut app);
        assert_eq!(app.row_card.as_ref().unwrap().current(), Some(3));
        // K closes it from the table too.
        type_keys(&mut app, "K");
        assert!(app.row_card.is_none());
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn in_a_narrow_pane_the_row_card_is_a_popup_that_closes_when_left() {
        let mut app = make_wide_app(6);
        type_keys(&mut app, "K");
        draw(&mut app);
        assert!(app.row_card.as_ref().unwrap().popup);
        // The table keeps the whole pane under it.
        assert_eq!(app.table_layout.area.width, 80);
        press(&mut app, KeyCode::Esc);
        assert!(app.row_card.is_none());
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn the_row_card_goes_to_a_column_opens_a_value_and_copies_it() {
        let mut app = make_wide_app(6);
        app.hide_column(4);
        type_keys(&mut app, "jK");
        draw_wide(&mut app);
        // y copies the value of the field: row 1 of c2.
        type_keys(&mut app, "jjy");
        assert_eq!(app.status.as_deref(), Some(" ✓ Copied c2 "));
        // l opens it in the value viewer, and closing that comes back to the card.
        type_keys(&mut app, "l");
        assert_eq!(app.mode, Mode::ValueView);
        assert_eq!(app.value_view.as_ref().unwrap().title, "c2 · row 2");
        assert_eq!(app.value_view.as_ref().unwrap().raw, "2.1");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::RowCard);
        // The hidden column is the last field; Enter goes to it and shows it.
        type_keys(&mut app, "G");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.state.selected_column(), Some(4));
        assert!(app.layout.hidden.is_empty());
        assert!(app.row_card.is_some());
    }

    #[test]
    fn the_mouse_moves_between_the_row_card_and_the_table() {
        let mut app = make_wide_app(6);
        type_keys(&mut app, "K");
        press(&mut app, KeyCode::Esc);
        draw_wide(&mut app);
        let card = app.row_card.as_ref().unwrap().area;
        // A click on the third field gives the card the keys, on that field.
        assert!(click(&mut app, card.x + 3, card.y + 3));
        assert_eq!(app.mode, Mode::RowCard);
        assert_eq!(app.row_card.as_ref().unwrap().current(), Some(2));
        // The wheel over the card moves its fields, not the rows.
        assert!(mouse(
            &mut app,
            event::MouseEventKind::ScrollDown,
            card.x + 3,
            card.y + 3
        ));
        assert_eq!(app.state.selected(), Some(0));
        assert_eq!(app.row_card.as_ref().unwrap().current(), Some(5));
        // A click on a cell of the table gives it the keys back and goes there.
        let (x, y) = cell_xy(&app, 2, 1);
        assert!(click(&mut app, x, y));
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            (app.state.selected(), app.state.selected_column()),
            (Some(2), Some(1))
        );
        assert!(app.row_card.is_some());
    }

    #[test]
    fn typing_a_search_in_the_row_card_counts_as_typing() {
        let mut app = make_wide_app(6);
        type_keys(&mut app, "K");
        assert!(!app.is_typing());
        type_keys(&mut app, "/c");
        assert!(app.is_typing());
        // q is a character of the search, not a quit.
        type_keys(&mut app, "q");
        assert!(!app.should_quit);
        assert_eq!(app.row_card.as_ref().unwrap().query, "cq");
    }

    fn make_map_app() -> App {
        let df = df! {
            "id" => [1i64, 2],
            "attrs" => [r#"{"plan":"pro","count":1200}"#, r#"{"plan":"basic"}"#],
        }
        .unwrap();
        let mut app = App::new(df, "maps.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(1));
        app
    }

    /// Three rows with a map column between two plain ones.
    fn make_maps_app() -> App {
        let df = df! {
            "id" => [1i64, 2, 3],
            "attrs" => [
                Some(r#"{"plan":"pro","count":"1200"}"#),
                Some(r#"{"plan":"basic","count":"80"}"#),
                Some(r#"{"plan":"pro"}"#),
            ],
            "note" => ["a", "b", "c"],
        }
        .unwrap();
        let mut app = App::new(df, "maps.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(1));
        app
    }

    #[test]
    fn u_on_a_map_column_lists_its_keys_and_on_another_column_its_values() {
        let mut app = make_maps_app();
        type_keys(&mut app, "u");
        assert_eq!(app.mode, Mode::MapKeys);
        let keys = app.map_keys.as_ref().unwrap();
        assert_eq!((keys.column, keys.name.as_str()), (1, "attrs"));
        assert_eq!(keys.current().unwrap().key, "plan");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.map_keys.is_none());
        type_keys(&mut app, "lu");
        assert_eq!(app.mode, Mode::UniqueValues);
    }

    #[test]
    fn enter_on_a_key_makes_it_a_column_and_ticking_a_value_filters_the_rows() {
        let mut app = make_maps_app();
        type_keys(&mut app, "u");
        press(&mut app, KeyCode::Enter);
        // The key is a column now, drawn right after its map, and its values are open.
        assert_eq!(app.headers, ["id", "attrs", "note", "attrs.plan"]);
        assert_eq!(app.layout.display(), [0, 1, 3, 2]);
        assert_eq!(app.state.selected_column(), Some(3));
        assert_eq!(app.mode, Mode::UniqueValues);
        assert_eq!(
            app.unique_values.values,
            [("pro".to_string(), 2), ("basic".to_string(), 1)]
        );
        // Tick pro and keep it: an ordinary filter on the new column.
        type_keys(&mut app, " ");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.filter.filters,
            [("attrs.plan".to_string(), "= pro".to_string())]
        );
        assert_eq!(app.view.height(), 2);
        // F clears it like any filter; the column stays.
        type_keys(&mut app, "F");
        assert_eq!(app.view.height(), 3);
        assert_eq!(app.headers.len(), 4);
    }

    #[test]
    fn c_in_the_key_list_adds_the_ticked_keys_as_columns_once() {
        let mut app = make_maps_app();
        type_keys(&mut app, "uac");
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.headers,
            ["id", "attrs", "note", "attrs.plan", "attrs.count"]
        );
        // Both sit after the map, in the order of the list; the cursor is on the first.
        assert_eq!(app.layout.display(), [0, 1, 3, 4, 2]);
        assert_eq!(app.state.selected_column(), Some(3));
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("2 keys are now columns"));
        // count holds whole numbers, so it is a number column: empty where it is missing.
        assert_eq!(
            app.view.column("attrs.count").unwrap().dtype(),
            &DataType::Int64
        );
        assert_eq!(app.cell_value(2, 4), Some(None));
        // Asking again adds nothing.
        type_keys(&mut app, "hhuac");
        assert_eq!(app.headers.len(), 5);
    }

    #[test]
    fn c_in_the_value_viewer_makes_the_key_under_the_cursor_a_column() {
        let mut app = make_maps_app();
        press(&mut app, KeyCode::Enter);
        draw(&mut app);
        // count is the first key in the viewer.
        type_keys(&mut app, "c");
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.headers.last().unwrap(), "attrs.count");
        assert_eq!(app.state.selected_column(), Some(3));
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ attrs.count is now a column ")
        );
    }

    #[test]
    fn a_key_column_follows_the_rows_through_filters_and_is_saved_with_them() {
        let mut app = make_maps_app();
        app.add_filter("id", "> 1").unwrap();
        assert_eq!(app.view.height(), 2);
        // Added while filtered: every row of the table gets its value.
        let col = app.add_key_column(1, "plan").unwrap();
        assert_eq!(app.view.height(), 2);
        assert_eq!(app.cell_value(0, col), Some(Some("basic".to_string())));
        type_keys(&mut app, "F");
        assert_eq!(app.cell_value(0, col), Some(Some("pro".to_string())));
        // A grouped table has no maps to take a key from.
        app.groupby.active = true;
        assert_eq!(app.add_key_column(1, "count"), None);
        assert!(app.status.as_deref().unwrap().contains("Ungroup first"));
    }

    #[test]
    fn a_map_cell_is_drawn_as_pairs_and_not_as_json() {
        let mut app = make_maps_app();
        app.column_widths[1] = 40;
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 10)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        let (x, y) = cell_xy(&app, 0, 1);
        let buffer = terminal.backend().buffer();
        let cell: String = (x..x + 40).map(|x| buffer[(x, y)].symbol()).collect();
        // The pairs come in the order the map is written (the viewer sorts them).
        assert_eq!(cell.trim_end(), "plan: pro · count: 1200");
        // What is copied stays the raw value.
        type_keys(&mut app, "y");
        assert_eq!(
            crate::clipboard::cell_text(&app.view, 0, 1).unwrap(),
            r#"{"plan":"pro","count":"1200"}"#
        );
    }

    #[test]
    fn enter_opens_the_value_of_the_cell_and_y_copies_from_it() {
        let mut app = make_map_app();
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.mode, Mode::ValueView);
        draw(&mut app);
        let view = app.value_view.as_ref().unwrap();
        assert_eq!(view.title, "attrs · row 1");
        assert!(view.structured);
        // The first key in order is count.
        type_keys(&mut app, "y");
        assert_eq!(app.status.as_deref(), Some(" ✓ Copied count "));
        // The viewer takes the keys: j does not move the table.
        type_keys(&mut app, "j");
        assert_eq!(app.state.selected(), Some(0));
        assert!(!app.is_typing());
        type_keys(&mut app, "/");
        assert!(app.is_typing());
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.value_view.is_none());
    }

    #[test]
    fn enter_on_a_null_cell_says_null() {
        let df = df!("a" => [None::<i64>, Some(2)]).unwrap();
        let mut app = App::new(df, "n.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.cell_value(0, 0), Some(None));
        assert_eq!(app.cell_value(1, 0), Some(Some("2".to_string())));
        assert_eq!(app.cell_value(2, 0), None);
        let view = app.value_view.as_ref().unwrap();
        assert!(view.null && view.raw.is_empty());
    }

    #[test]
    fn q_does_what_esc_does_in_every_popup_and_is_a_letter_in_prompts() {
        let mut app = make_dept_app();
        // Help.
        type_keys(&mut app, "?q");
        assert!(!app.show_help);
        // Unique values: q closes; typed after /, it is a letter.
        type_keys(&mut app, "uq");
        assert_eq!(app.mode, Mode::Normal);
        type_keys(&mut app, "u/q");
        assert_eq!(app.unique_values.query, "q");
        press(&mut app, KeyCode::Esc);
        type_keys(&mut app, "q");
        assert_eq!(app.mode, Mode::Normal);
        // The column list.
        type_keys(&mut app, "iq");
        assert_eq!(app.mode, Mode::Normal);
        // The theme picker puts the theme back, as Esc does.
        let theme = app.theme.name;
        type_keys(&mut app, "Tjq");
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.theme.name, theme);
        // The info box.
        type_keys(&mut app, "eq");
        assert_eq!(app.mode, Mode::Normal);
        // The filter and search prompts take q as a letter.
        type_keys(&mut app, "fq");
        assert_eq!(app.filter.query, "q");
        press(&mut app, KeyCode::Esc);
        type_keys(&mut app, "/q");
        assert_eq!(app.search.query, "q");
        press(&mut app, KeyCode::Esc);
        // The row card gives the keys back to the table and stays open, as Esc does.
        type_keys(&mut app, "K");
        assert_eq!(app.mode, Mode::RowCard);
        type_keys(&mut app, "q");
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.row_card.is_some());
        // The value viewer: q leaves the selection, then closes.
        press(&mut app, KeyCode::Enter);
        type_keys(&mut app, "vq");
        assert_eq!(app.mode, Mode::ValueView);
        type_keys(&mut app, "q");
        assert_eq!(app.mode, Mode::Normal);
        assert!(!app.should_quit);
    }

    #[test]
    fn a_plain_value_moves_with_vim_keys_and_a_drag_selects_what_y_copies() {
        let df = df!("ids" => ["12|75|3|48", "5"]).unwrap();
        let mut app = App::new(df, "ids.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.state.select_column(Some(0));
        press(&mut app, KeyCode::Enter);
        draw(&mut app);
        let screen = |app: &mut App| {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
            terminal
                .draw(|frame| crate::ui::ui(frame, app, frame.area()))
                .unwrap();
            let buffer = terminal.backend().buffer();
            (0..24)
                .map(|y| (0..80).map(|x| buffer[(x, y)].symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let shown = screen(&mut app);
        assert!(shown.contains("Copy item"), "{shown}");
        assert!(shown.contains("item 1 of 4 · character 1 of 10"), "{shown}");
        // w goes from item to item, and y copies the one under the cursor.
        type_keys(&mut app, "wy");
        assert_eq!(app.status.as_deref(), Some(" ✓ Copied 75 — item 2 of 4 "));
        // A drag across 75|3 selects it, and y copies the selection.
        let popup = app.value_view.as_ref().unwrap().popup;
        let (x, y) = (popup.x + 1, popup.y + 1);
        click(&mut app, x + 3, y);
        let drag = event::MouseEventKind::Drag(event::MouseButton::Left);
        assert!(mouse(&mut app, drag, x + 6, y));
        assert!(app.value_view.as_ref().unwrap().is_selecting());
        let up = event::MouseEventKind::Up(event::MouseButton::Left);
        assert!(!mouse(&mut app, up, x + 6, y));
        let shown = screen(&mut app);
        assert!(shown.contains("Copy selection"), "{shown}");
        type_keys(&mut app, "y");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 4 characters · 2 items ")
        );
        // Esc closes once nothing is selected or searched.
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn a_double_click_opens_the_value_and_a_click_outside_closes_it() {
        let mut app = make_map_app();
        draw(&mut app);
        let (x, y) = cell_xy(&app, 1, 1);
        let release = |app: &mut App, x: u16, y: u16| {
            mouse(
                app,
                event::MouseEventKind::Up(event::MouseButton::Left),
                x,
                y,
            )
        };
        assert!(click(&mut app, x, y));
        assert!(!release(&mut app, x, y));
        assert_eq!(app.mode, Mode::Normal);
        // The value opens when the second click is let go.
        assert!(click(&mut app, x, y));
        assert_eq!(app.mode, Mode::Normal);
        assert!(release(&mut app, x, y));
        assert_eq!(app.mode, Mode::ValueView);
        assert_eq!(app.value_view.as_ref().unwrap().title, "attrs · row 2");
        assert!(app.drag_anchor.is_none());
        draw(&mut app);
        assert!(click(&mut app, 0, 0));
        assert_eq!(app.mode, Mode::Normal);
        // Two clicks on different cells are two clicks.
        let (x2, y2) = cell_xy(&app, 0, 0);
        click(&mut app, x, y);
        release(&mut app, x, y);
        click(&mut app, x2, y2);
        release(&mut app, x2, y2);
        assert_eq!(app.mode, Mode::Normal);
        // A click, then at once a press on the same cell and a drag away: a
        // selection, not a double click.
        app.last_click = None;
        click(&mut app, x2, y2);
        release(&mut app, x2, y2);
        click(&mut app, x2, y2);
        assert!(drag(&mut app, x, y));
        release(&mut app, x, y);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.selection(), Some((0, 1, 0, 1)));
    }

    #[test]
    fn fitting_every_column_stops_at_the_limit_and_one_column_fits_whole() {
        let long = "x".repeat(300);
        let df = df!("id" => [1i64], "attrs" => [long.as_str()]).unwrap();
        let mut app = App::new(df, "w.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(1));
        type_keys(&mut app, "=");
        assert_eq!(app.column_widths[1], crate::config::FIT_ALL_MAX_WIDTH);
        assert_eq!(app.column_widths[0], crate::config::MIN_COLUMN_WIDTH);
        // The cut value ends in the mark.
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 10)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        let (x, y) = cell_xy(&app, 0, 1);
        let last = x + crate::config::FIT_ALL_MAX_WIDTH - 1;
        assert_eq!(terminal.backend().buffer()[(last, y)].symbol(), "…");
        // `_` on the column fits it to what the pane can show.
        type_keys(&mut app, "_");
        assert!(app.column_widths[1] > crate::config::FIT_ALL_MAX_WIDTH);
    }

    #[test]
    fn capital_c_copies_the_column_or_the_block_as_a_sql_list() {
        let mut app = make_dept_app();
        // No selection: every row of the column, each value once.
        type_keys(&mut app, "C");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 3 values of dept as a SQL list ")
        );
        // Only the rows the filters leave.
        app.add_filter("sal", "> 4").unwrap();
        type_keys(&mut app, "C");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 2 values of dept as a SQL list ")
        );
        press(&mut app, KeyCode::Esc);
        type_keys(&mut app, "F");
        // A block: its values, and the selection stays.
        type_keys(&mut app, "vjlC");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 3 values as a SQL list ")
        );
        assert!(app.selection().is_some());
    }

    #[test]
    fn star_keeps_the_rows_with_the_value_under_the_cursor_and_the_cursor_stays_on_its_row() {
        let mut app = make_dept_app();
        // Row 4 is hr (sal 5): two hr rows, and the cursor lands on the second.
        type_keys(&mut app, "jjjj*");
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), "= hr".to_string())]
        );
        assert_eq!(app.view.height(), 2);
        assert_eq!(app.state.selected(), Some(1));
        assert_eq!(app.cell_value(1, 1), Some(Some("5".to_string())));
        // A number column: `= 5` is a number filter.
        type_keys(&mut app, "l*");
        assert_eq!(
            app.filter.filters[1],
            ("sal".to_string(), "= 5".to_string())
        );
        assert_eq!(app.view.height(), 1);
        assert_eq!(app.state.selected(), Some(0));
    }

    #[test]
    fn star_with_a_selection_keeps_every_value_of_the_selected_rows() {
        let mut app = make_dept_app();
        // Rows 2 to 3 are eng and hr.
        type_keys(&mut app, "jjvj*");
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), r#"in ["eng","hr"]"#.to_string())]
        );
        assert_eq!(app.view.height(), 5);
        assert!(app.selection().is_none());
        // The cursor was on row 3 (hr), the fourth row kept.
        assert_eq!(app.state.selected(), Some(3));
    }

    /// A key, and the step the event loop records after every event.
    fn step(app: &mut App, keys: &str) {
        type_keys(app, keys);
        app.checkpoint();
    }

    fn ctrl_r(app: &mut App) {
        dispatch_viewer_key(
            app,
            &KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
        );
        app.checkpoint();
    }

    #[test]
    fn x_drops_the_rows_with_the_value_and_x_again_adds_to_the_same_filter() {
        let mut app = make_dept_app();
        // Row 1 is eng: the three eng rows go, and hr (sal 4) takes the cursor's place.
        step(&mut app, "jx");
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), "!= eng".to_string())]
        );
        assert_eq!(app.view.height(), 3);
        assert_eq!(app.state.selected(), Some(0));
        assert_eq!(app.cell_value(0, 1), Some(Some("4".to_string())));
        step(&mut app, "x");
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), r#"not in ["eng","hr"]"#.to_string())]
        );
        assert_eq!(app.view.height(), 1);
        // U takes back the last x only.
        step(&mut app, "U");
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), "!= eng".to_string())]
        );
        assert_eq!(
            app.status.as_deref(),
            Some(r#" ✓ undid: filter dept not in ["eng","hr"] "#)
        );
    }

    #[test]
    fn x_with_a_selection_drops_the_values_of_the_block() {
        let mut app = make_dept_app();
        // Rows 2 to 3 are eng and hr: only ops is left.
        step(&mut app, "jjvjx");
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), r#"not in ["eng","hr"]"#.to_string())]
        );
        assert_eq!(app.view.height(), 1);
        assert!(app.selection().is_none());
    }

    #[test]
    fn capital_u_undoes_and_ctrl_r_redoes() {
        let mut app = make_dept_app();
        step(&mut app, "jjjj*"); // dept = hr
        step(&mut app, "ls"); // sal ▲
        step(&mut app, "U");
        assert_eq!(app.status.as_deref(), Some(" ✓ undid: sort sal ▲ "));
        assert!(app.sort.sorts.is_empty());
        step(&mut app, "U");
        assert_eq!(app.status.as_deref(), Some(" ✓ undid: filter dept = hr "));
        assert_eq!(app.view.height(), 6);
        // The cursor is back on the row it was on before the filter: row 4.
        assert_eq!(app.state.selected(), Some(4));
        ctrl_r(&mut app);
        assert_eq!(app.status.as_deref(), Some(" ✓ redid: filter dept = hr "));
        assert_eq!(app.view.height(), 2);
        ctrl_r(&mut app);
        assert_eq!(app.sort.sorts.len(), 1);
        ctrl_r(&mut app);
        assert_eq!(app.status.as_deref(), Some(" ✗ Nothing to redo "));
    }

    #[test]
    fn a_filter_typed_with_f_is_one_step_and_u_is_typed_in_a_prompt() {
        let mut app = make_dept_app();
        for c in "fUng".chars() {
            step(&mut app, &c.to_string());
        }
        // The prompt took the U as text, and nothing was recorded while typing.
        assert_eq!(app.filter.query, "Ung");
        assert!(app.history_is_empty());
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        step(&mut app, "eng");
        press(&mut app, KeyCode::Enter);
        app.checkpoint();
        assert_eq!(app.view.height(), 3);
        step(&mut app, "U");
        assert_eq!(app.status.as_deref(), Some(" ✓ undid: filter dept eng "));
        assert_eq!(app.view.height(), 6);
    }

    #[test]
    fn star_on_an_empty_cell_keeps_the_empty_ones() {
        let df = df!("a" => [Some("x"), None, Some("y"), None]).unwrap();
        let mut app = App::new(df, "n.csv".to_string(), crate::theme::default_theme());
        type_keys(&mut app, "jjj*");
        assert_eq!(app.filter.filters[0].1, "= (null)");
        assert_eq!(app.view.height(), 2);
        assert_eq!(app.state.selected(), Some(1));
    }

    #[test]
    fn a_pasted_list_is_read_from_lines_tabs_or_a_sql_list() {
        let v = |items: &[&str]| Some(items.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(pasted_list("eng\nhr\n\nops\n"), v(&["eng", "hr", "ops"]));
        assert_eq!(pasted_list("'eng',\r\n'hr'"), v(&["eng", "hr"]));
        assert_eq!(pasted_list("eng\thr"), v(&["eng", "hr"]));
        // A terminal sends line breaks as carriage returns.
        assert_eq!(pasted_list("eng\rhr"), v(&["eng", "hr"]));
        assert_eq!(
            pasted_list("('eng', 'o''neil', 'a,b', 7)"),
            v(&["eng", "o'neil", "a,b", "7"])
        );
        assert_eq!(pasted_list("('eng')"), v(&["eng"]));
        // One line of text is text, not a list.
        assert_eq!(pasted_list("North"), None);
        assert_eq!(pasted_list("eng\n"), None);
    }

    #[test]
    fn a_paste_on_the_table_opens_the_filter_with_the_list_and_never_runs_keys() {
        let mut tabs = crate::tabs::Tabs::new(make_dept_app(), "t".to_string(), None);
        // q would quit if it were read as a key.
        paste(&mut tabs, "hr\nops\nq");
        let app = tabs.app();
        assert!(!app.should_quit);
        assert_eq!(app.mode, Mode::Filter);
        assert_eq!(app.filter.query, r#"in ["hr","ops","q"]"#);
        // The table already shows what the filter keeps; Enter keeps it.
        assert_eq!(app.view.height(), 3);
        press(app, KeyCode::Enter);
        assert_eq!(
            app.filter.filters,
            [("dept".to_string(), r#"in ["hr","ops","q"]"#.to_string())]
        );
        // One line of text pasted in a prompt is typed there.
        type_keys(tabs.app(), "/");
        paste(&mut tabs, "op");
        assert_eq!(tabs.app().search.query, "op");
    }

    #[test]
    fn a_paste_over_a_popup_that_takes_no_text_does_nothing() {
        let mut tabs = crate::tabs::Tabs::new(make_dept_app(), "t".to_string(), None);
        type_keys(tabs.app(), "u");
        paste(&mut tabs, "q\nq");
        assert_eq!(tabs.app().mode, Mode::UniqueValues);
        assert!(!tabs.app().should_quit);
    }

    #[test]
    fn e_shows_the_facts_of_the_column_for_its_kind_and_esc_closes_them() {
        let mut app = make_dept_app();
        type_keys(&mut app, "le");
        assert_eq!(app.mode, Mode::Info);
        let info = app.info.open.as_ref().unwrap();
        // 1 to 6, every value different and in a run: an id.
        assert_eq!(info.kind, crate::kind::Kind::Id);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        let screen: String = (0..24)
            .map(|y| {
                (0..80)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(screen.contains("╭ sal · id · 6 rows "), "{screen}");
        assert!(screen.contains("Appear once"), "{screen}");
        assert!(!screen.contains("Mean"), "{screen}");
        // A text column with few values: its mix.
        type_keys(&mut app, "h");
        let info = app.info.open.as_ref().unwrap();
        assert_eq!(info.kind, crate::kind::Kind::Category);
        assert_eq!(info.lines[0].fact.label, "eng");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn the_value_list_shows_each_value_share_of_the_rows() {
        let mut app = make_dept_app();
        type_keys(&mut app, "u");
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        let screen: String = (0..24)
            .map(|y| {
                (0..80)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        let eng = screen
            .lines()
            .find(|l| l.contains("eng") && l.contains('%'))
            .unwrap();
        assert!(eng.contains("3  50.0%"), "{eng}");
        let ops = screen
            .lines()
            .find(|l| l.contains("ops") && l.contains('%'))
            .unwrap();
        assert!(ops.contains("1  16.7%"), "{ops}");
        assert!(screen.contains("% rows"), "{screen}");
    }

    #[test]
    fn capital_c_in_the_value_list_copies_the_ticked_values_as_sql() {
        let mut app = make_dept_app();
        // Nothing ticked: the value under the cursor.
        type_keys(&mut app, "uC");
        assert_eq!(app.mode, Mode::UniqueValues);
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 1 value of dept as a SQL list ")
        );
        type_keys(&mut app, " jj C");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 2 values of dept as a SQL list ")
        );
        assert_eq!(
            app.unique_values_sql(),
            Some(("('eng', 'ops')".to_string(), 2))
        );
    }

    #[test]
    fn m_in_the_value_list_sums_a_number_column_for_each_value() {
        let mut app = make_dept_app();
        type_keys(&mut app, "u ");
        type_keys(&mut app, "m");
        assert_eq!(app.unique_values.measure, Some(1));
        let (sums, total) = app.unique_values.sums.clone().unwrap();
        assert_eq!(
            (sums["eng"], sums["hr"], sums["ops"], total),
            (6.0, 9.0, 6.0, 21.0)
        );
        // The tick stays.
        assert!(app.unique_values.checked.contains("eng"));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                crate::ui::ui(frame, &mut app, area);
            })
            .unwrap();
        let screen: String = (0..24)
            .map(|y| {
                (0..80)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(screen.contains("Σ sal"), "{screen}");
        let hr = screen
            .lines()
            .find(|l| l.contains("hr") && l.contains('%'))
            .unwrap();
        assert!(hr.contains("9  42.9%"), "{hr}");
        // Again: the next number column; there is none, so no sum.
        type_keys(&mut app, "m");
        assert_eq!(app.unique_values.measure, None);
        assert!(app.unique_values.sums.is_none());
        // Over the rows the counts are over: a reopened list leaves out its own filter.
        press(&mut app, KeyCode::Enter);
        type_keys(&mut app, "um");
        assert_eq!(app.unique_values.sums.as_ref().unwrap().1, 21.0);
        assert_eq!(app.view.height(), 3);
    }

    #[test]
    fn capital_m_copies_the_view_or_the_block_as_markdown() {
        let mut app = make_dept_app();
        type_keys(&mut app, "M");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 6 rows × 2 columns as a Markdown table ")
        );
        type_keys(&mut app, "vjM");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied 2 rows × 1 column as a Markdown table ")
        );
        assert!(app.selection().is_some());
    }

    #[test]
    fn capital_w_copies_the_filters_as_a_where() {
        let mut app = make_dept_app();
        type_keys(&mut app, "W");
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("No filters to copy"));
        app.add_filter("dept", r#"in ["eng","hr"]"#).unwrap();
        app.add_filter("sal", "> 1").unwrap();
        type_keys(&mut app, "W");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ Copied the 2 filters as a SQL WHERE ")
        );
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

    #[test]
    fn narrowing_the_values_puts_the_value_typed_first_and_enter_keeps_it() {
        let df = df! {
            "channel" => ["webshop", "webshop", "webshop", "web", "store"],
        }
        .unwrap();
        let mut app = App::new(df, "test.csv".to_string(), crate::theme::default_theme());
        app.state.select_column(Some(0));
        type_keys(&mut app, "u/WEB");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.filter.filters,
            [("channel".to_string(), "= web".to_string())]
        );
    }
}
