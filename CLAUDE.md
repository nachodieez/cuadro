# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What cuadro is

The results grid of a SQL console, as a terminal pane beside the editor: the user asks in
the editor (Neovim), the answer lands here, and they look at it and take what they need.
It started as a fork of datasight (SpollaL, MIT) and is now its own project. Judge a
change against these rules:

- An answer, not a file: results arrive through `cuadro ctl`, replace each other, and the
  kept ones are pinned, named tabs.
- Everything on screen can leave: a cell, a block with its column names, a CSV.
- Spreadsheet habits work at first touch (click, drag, tick, sums); Vim keys too.
- One job: it never runs queries and never changes data. No file browser, no cloud
  storage, no editor inside the tool.
- Instant and calm: opens at once, colours from the theme.

## Feel

How cuadro feels matters as much as what it does. A feature that works but feels
clumsy is not finished, and it does not ship. Find these problems yourself, before the
owner does: look at the screen, do not stop at the tests.

Rules:

- Nothing jumps. A filter, a sort, a search or a tick never moves, recolours or reorders
  what was already on screen: the bars keep one shape, the cursor stays where the user
  put it, and things added for a state go at the end.
- One thing, one place. No key or fact is said twice on screen (the key bar names the
  keys; the status line says where the table stands and what shapes it).
- Sized to the content. Columns fit their values and names when a table opens; popups
  are as wide as what they hold; numbers are right-aligned everywhere, popups included.
- Every action shows its effect at once and can be seen again: what is ticked, filtered
  or sorted stays visible and reopens as it was left.
- Spreadsheet first touch: Space ticks in place, a click goes where it lands, a drag
  selects, Esc backs out one step without losing work.
- Empty space stays empty: no shading or colour runs past the last row or column.

The check, for every change that touches the screen, before it counts as done:

1. Start it in a hidden Rex session (as `qa.sh` does) at a common pane size, such as
   150×30 and 100×25, on a made-up file shaped like real results (10 to 60 rows, a
   date, small numbers, a text column; a wide one with maps for wide features).
2. Do the everyday path by hand: move, `u` and tick, `Enter`, `u` again, sort, search,
   select, copy, clear. Capture the screen after each step (`rex capture`; with
   `--format=html` the colours can be checked too) and compare it with the step before.
   Anything that moved, changed colour or appeared twice for no reason is a bug.
3. Fix what feels wrong, add a `qa.sh` case that pins the fix, then report what was
   found and fixed along with the feature.

## Setup

After cloning, activate the git hook (`pre-commit`: fmt + clippy):

```bash
git config core.hooksPath .githooks
```

## Commands

```bash
cargo build                                             # debug build
cargo run -- <file.csv|file.parquet>                    # run with a file
cargo test                                              # run tests
cargo clippy -- -D warnings                             # lint (CI enforces warnings as errors)
cargo fmt                                               # format
cargo fmt --check                                       # check formatting (CI)
cargo install --path .                                  # install the binary into ~/.cargo/bin
mdbook serve manual                                     # preview the user manual
```

## Commits

There are no releases and no changelog. Commit subjects follow Conventional Commits
(`feat:`, `fix:`, `refactor:`, `docs:`, `chore:`) and say what changed for the user.
Never add a co-author line to a commit.

## TUI QA

```bash
cargo build && bash qa.sh
```

`qa.sh` drives the binary through Rex, the terminal cuadro is written for: every app under
test runs in a Rex session of its own that no window shows (`rex new`, `rex send`,
`rex send-key`, `rex capture`, and the block methods `resize` and `clipboard_read`), with a
home folder of its own so the real themes, kept theme and sockets are untouched. It covers
every mode, every keybinding, all file formats, edge cases (0-row views, wide.csv) and the
null fixture (`tests/fixtures/orders_nulls.csv`). It needs a running Rex, so CI does not run
it: run it before a commit that changes what is on screen. Nothing uses tmux. Every session gets
`CUADRO_APPEARANCE=dark` (`QA_APPEARANCE` changes it), so the theme does not depend on the
machine's light or dark mode. A paste is sent as the terminal sends it, between
`\e[200~` and `\e[201~`, with line breaks as `\r`. Suite FOLD (a generated shop file
with maps: `(` and `)`, the `map.…` column, nested maps, JSON in text, `{}`, a map keyed by
data, undo, the narrow header, the key list's separators, NDJSON structs) covers maps as
folders of columns; Suite CLOSED (the same file, at 150×30, 100×25 and 80×24) a closed map:
`f` `s` `b` picking a key, `has`, one undo step, `Esc` at the prompt after a pick, `p`
and its keys (the sums' title at each size, an id left out), the key list's type,
`p` and `f`, the column list's map line and `(`, the info box, the row card's keys and a
JSON list cell. Suites J
(histogram; J8 the strip, the readout's percentiles, the table of percentiles, cutoffs,
the log scale a long tail opens on and all rows behind a filter, at 100×25 and 150×30), J2 (scatter), J3 (time series), J4 (bars), J5 (versus, a box per value,
`Tab`), J6 (running total, share curve, steps, shares of the period, weekday by hour, `Y`
and `M`) and J7 (grid of counts, `b` in the scatter and the time series, the median in
ranges, the box filter, values by rows, times in a saved CSV) cover the charts, at 100×25
and 150×30 too; J4 and J5 read `tests/fixtures/shop.parquet`
(600 orders: a long-tailed amount, a status, hundreds of customers, a date and time), J6
`tests/fixtures/sales_times.csv` (2,000 orders whose times are written as SQL consoles write
them, `2025-03-03 06:27:00.000`), J7 `tests/fixtures/shop_mix.csv` (1,500 orders: a plan, a
status, 173 cities, emails mostly seen once, a long-tailed amount, a discount, a time);
G the info box (on a generated result shaped like a real one, at both sizes too; G2 a
measure's lines, the values picked with `h`/`l`, and the ten-rows rule on 56 and 12,000
rows), SEL
the selection line, H2 the column list's lines (with `e` from the list, `a`, a
narrow pane and a wide result of 30,000 rows), and VIM the value viewer's Vim keys on a
generated list of 230 ids joined by `|` and a long sentence (at 150×30 and 100×25).

When implementing a new feature that changes keybindings, adds modes, or modifies existing TUI interactions, update `qa.sh` to cover the new behaviour — and update the user manual in `manual/src/` (the feature's chapter and `cheat-sheet.md`). The README is only a pitch that links to the manual; user-facing docs live in the manual.

Start every app in a test with `start_app` (or `launch` for a full shell command such as a
stdin pipe). Both start a fresh session and poll until the TUI has actually painted — never send
keys after a bare `sleep`, because cuadro ignores ctrl-c and every prompt that accepts
typed text (search, filter, export) takes `q` as a character rather than as a
quit. A wheel notch in a test is a press only (`mouse 65 …`): a release would count as a
second notch.

## Terminal

cuadro targets current terminals, Rex first, and may rely on what they offer. No fallbacks
for tmux or old terminals. Rex 1.0.1 answers these (probed with DECRQM and the protocols'
own queries): Kitty keyboard protocol, Kitty graphics, synchronized output (2026),
colour-scheme reports (2031, and `CSI ? 996 n`), SGR and pixel mouse (1006, 1016), focus
events (1004), bracketed paste (2004), in-band resize (2048), cell size in pixels
(`CSI 16 t`), OSC 52 copy.

In use today: OSC 52 (copy), SGR mouse, synchronized output around every frame. Planned:
Kitty graphics for charts, colour-scheme reports so the theme follows light and dark by
itself, the Kitty keyboard protocol (Shift with arrows to select), bracketed paste (a
pasted list as a filter), focus events (dim the cursor in a pane without focus).

## Architecture

Source files under `src/`:

- **`main.rs`** — CLI parsing via `clap`, file loading (CSV/TSV/Parquet/JSON/NDJSON via `polars`), wires `App` into `ratatui::run`. `try_parse_date_columns` turns text columns of dates into `Date` (strptime per format) and of dates with times into `Datetime` (`parse_datetimes`: one pass of a byte parser, the unit from the longest fraction, so `06:27:00.000` reads back the same).
- **`app.rs`** — All application state and data-manipulation logic. `App` holds two DataFrames: `df` (the original, never mutated after load) and `view` (the current filtered/sorted/grouped result). State is decomposed into focused sub-structs: `SearchState`, `FilterState`, `SortState`, `GroupByState`, `PlotState`, `UniqueValuesState`, `ColumnsViewState`, `ViewportState`, `ColumnLayout`. The `Mode` enum drives which keybindings are active. `History` is the table's undo: `App::shape` is what shapes the view (filters, sorts, layout, grouping, map-key columns, open maps; never the data), `App::checkpoint` records a step when it changed, and `undo` / `redo` (`U` / `Ctrl-r`) put a shape back through `restore`, which finds the cursor's row again by its row in the loaded table (`view_row_ids`) or, across a grouping, by its keys. `partial` marks a result the sender cut (`ctl open` with `partial`).
- **`app_tests.rs`** — Unit tests for `app.rs`, loaded via `#[path]` so they share `app`'s private scope (`FilterQuery`, `parse_operator`, etc.) without requiring visibility changes.
- **`config.rs`** — Application-wide constants (`DEFAULT_COLUMN_WIDTH`, `FIT_ALL_MAX_WIDTH`, `PAGE_SCROLL_AMOUNT`, `STDIN_LABEL`, etc.).
- **`export.rs`** — CSV export of `App::view`; a date-with-time column is written as the screen shows it (`times_as_shown`, each column in its own unit), not with polars' `T`. `resolve_path` is a pure function of the typed path (it appends `.csv` so the extension cannot lie about the contents); `write_csv` is the only part that touches the filesystem, and stages through a `<dest>.tmp` sibling so a dtype CSV cannot represent never truncates an existing file.
- **`tabs.rs`** — `Tabs`: several tables in one plain viewer, each `Tab` owning a whole `App` (so `app.rs` knows nothing about tabs), plus `title`, `at` and `pinned`. `open` is the whole rule: a new table replaces the newest tab that is not pinned, or becomes a new tab when there is none or the user is typing in it, and takes the screen unless the user is typing. `handle_key` owns `[` `]` `P` `R` `D` `Q`, and `q` when no group-by is on (see Gotchas), and acts only when the active table is in `Mode::Normal` with no help open; `R` opens the rename prompt (`Tabs::rename`, drawn in the strip row), which then takes every key until `Enter` or `Esc` and counts as typing in `Tabs::is_typing`; `D` opens the compare prompt the same way (`compare_with` adds an `in`/`not in` filter from the same column of another tab's view); `after_key` turns the table's `should_quit` (`q`) into closing that tab (refused on a pinned one) and copies a picked theme to every tab (and into `Follow`, the light and dark pair, when cuadro follows the system); `check_appearance` switches every tab when the system goes light or dark. `render` draws the one-row strip (only for 2+ tabs or a pin) and records where each label is for `hit`.
- **`events.rs`** — The main event loop (`run_app`), which drives a `Tabs`: tab keys first, then `dispatch_viewer_key` on the active tab's `App`, then `App::checkpoint` once per event (and `ctl::serve_tabs` once per request), so whatever an event changed is one step for `U`. Reads crossterm key events and dispatches to `App` methods or small helper functions based on `app.mode`. `dispatch_viewer_mouse` is its mouse twin: it resolves a position against the layouts `ui` recorded on the last frame (`App::table_layout`, `UniqueValuesState::layout`) through `App::table_hit` / `App::unique_values_hit`, and returns whether anything changed so the loops skip the redraw for pointer-motion events. Mouse capture and bracketed paste are switched on and off in `main.rs::with_input_modes` (`--no-mouse` skips the mouse). A paste is `Event::Paste`, never keys: `paste` opens the filter on the table, turns a list (`pasted_list`: lines, tabs, or a SQL list) into `in [...]`, types the first line into other prompts, and does nothing elsewhere.
- **`ui.rs`** — All ratatui rendering. Resolves colors from the active `&'static Theme` (`app.theme`) — no hardcoded palette references. `count_visible_from()` handles horizontal viewport windowing over the scrolling columns (`viewport.col` counts over `layout.scrolling()`; the pinned ones are drawn first), and the column after the last whole one is drawn cut at the edge. Numbers are right-aligned and a cut value ends in `…` (`format_cell`); a JSON list too long for its column is `[3 items]` (`maps::list_line`). The table's frame shows `App::title` (a title given with `--title`, `ctl open` or a rename) or else the file. `normal_status` is the status line: with a filter on, `Row 1/1,204 of 61,000 rows (2.0%)` (`app::share_of_rows`), and `first N rows only` last for a partial result; too long for the pane, it loses the keys after the parts, then the `Filter ` and `Sort: ` labels, then the end of the parts, never the row count or the cut. `ViewportState` tracks `row`/`col` offsets so large files stay fast.
- **`theme.rs`** — Base16 theme system. Owns 9 built-in `Base16Scheme` constants, the semantic `Theme` struct (slot-based: `bg`, `bg_alt`, `accent`, `error`, `series[6]`, etc.), state file I/O at `~/.config/cuadro/state.toml`, and the `resolve_theme(cli, env, state)` precedence function (CLI > env > state file > `mocha`) for a theme asked for by name. Otherwise cuadro follows the system: `system_appearance` (macOS `defaults`, or `CUADRO_APPEARANCE`), `follow_pair` (kept with `T` > `--light-theme`/`--dark-theme` > the old single theme where it suits > `latte`/`mocha`) and `Follow`, checked every `config::APPEARANCE_CHECK`. `T` keeps a theme for the mode the screen is in (`theme_light`/`theme_dark` in `state.toml`). Custom themes are Base16 palettes in TOML: `collect_custom_themes` reads every `*.toml` in `themes_dir()` (next to `state.toml`) plus a `--theme` / `CUADRO_THEME` value ending in `.toml`, and `main.rs` hands them to `install_custom_themes` once, before `resolve_theme`. `list_themes()` is the built-ins until then, so unit tests never see the user's themes.
- **`theme_picker.rs`** — `ThemePicker` state (cursor + original theme name) and `render_picker()` popup helper, used by `App`.
- **`ctl.rs`** — `cuadro ctl`: the agent control API. Server side, `listen` binds `<runtime dir>/cuadro/<pid>.sock` (0700 dir, 0600 socket) and relays each JSON line to the UI thread over an `mpsc` channel; both event loops poll it every `config::CTL_POLL` through `serve`, which runs requests against the `App` on the UI thread, so there is no locking. `respond` is the pure line-in/line-out core the tests drive; `respond_tabs` is its twin for the plain viewer, where `TAB_METHODS` (`open`, `tabs`, `tab`, `pin`, `rename`, `close_tab`, `quit`) act on the `Tabs` and every other method on the active tab. `open` loads the file on the UI thread. `--socket-name NAME` (global) names the socket `NAME.sock` on both sides, so a program that starts a viewer can reach it. Client side, `run_client` finds the socket (`--socket` > `$CUADRO_SOCKET` > the only live one) and prints the reply. `HELP` is the `ctl --help` text; `main.rs::open_socket` binds it just before `ratatui::run`, so a load error never leaves a stale socket.
- **`value_view.rs`** — The value viewer (`Enter`, double click): one cell whole, wrapped and scrollable, drawn over the table's area so the bars stay in view; a JSON map or list as one line per key (`entries_of`), narrowed with `/`, with counts and `Ctrl-d`/`Ctrl-u`. Any other value that is not NULL (`ValueView::is_text`) has a character cursor (`pos`) moved with Vim's keys: `value_view/text.rs` holds the motions as pure functions over the characters. A character is a grapheme (`text::units`, through `unicode-segmentation`): `text` keeps a stand-in `char` for each (a line break for `\r\n`), `starts` where it begins in `raw`, `cells` its width on screen (`Span::width`, so CJK and emoji take two; a control or zero-width one is drawn as a space). `segments` are the wrapped lines, wrapped by cells, which count as lines for `j` `k` `gg` `G`; `want` and the mouse are cell columns (`at_column`, `column_of`); a line break ends a line for `0` `^` `$` `h` `l` `f`; an item is a run of characters between separators (`text::is_separator`: blanks, `|` `,` `;` `=`, brackets, quotes) for `w` `b` `e` `ge`, `y`, `*` `#` and the position line, a word a run of non-blanks for `W` `B` `E` `gE`; `w` `b` `ge` stop on an empty line, `e` does not, as in Vim; `find_all` is the `/` `?` search, smartcase, as literal text. `g` waits for the next key (`after_g`, `g_key`), and a key that makes no `g` motion does nothing. A search prompt is edited by `edit_prompt` (Ctrl-u, Ctrl-w, Backspace on empty leaves). `v` (or a drag, routed from `dispatch_viewer_mouse`) sets `anchor`; `y` copies the selection or the item, `Y` the whole value. `Esc` backs out: a count, the selection, the search, then the viewer. The bottom line (`text_bottom`) shortens the left part (`text_hint` gives its forms, longest first) before the position loses its item, so it does not move when `v` or `/` is pressed. It owns its state, keys, mouse and drawing; `App` holds it in `value_view` while `Mode::ValueView` and `events.rs` acts on its `Outcome`.
- **`row_card.rs`** — The row card (`K`): the cursor's row as column and value (`fields`: a map column of `App::card_maps` as a line per key, in the order of its reader, nested maps indented down to `MAX_DEPTH`; a key line's `Target::Key` asks for its column, `add_key_column` or `add_path_column`, or opens its value with `App::value_view_path` so `c` there keeps the path), beside the table when the pane is at least `SIDE_MIN_WIDTH` wide (`side_split`), else a popup while it has the keys. `Mode::RowCard` is "the card has the keys"; the card can stay open in `Mode::Normal`, where it follows the cursor.
- **`maps.rs`** — Map columns (text holding JSON objects; a struct or list column from Parquet or NDJSON is turned into its JSON text on load, `main.rs::nested_as_text`): `preview`/`cell_line` draw a cell as `key: value · …` reading only as much of the map as fits; `is_map_column` samples a column (`{}` counts as an empty map); `KeyList` is the popup of `u` on a map column (`Mode::MapKeys`), its numbers from the reader (`MapRead::summary`, over the view's rows when filtered; `summarize` re-reads the text only for a map keyed by data); `key_name` spells a key column's name (`map.key`, `map["odd key"]`). `MapsState` (in `App::maps`) keeps the reads by column name for the tab's life, the read running off the screen's thread (`Job`, one at a time, finished by `App::maps_tick` from the event loop's idle poll; a map over `config::MAP_READ_BACKGROUND_BYTES` of text), what the user asked of maps not read yet (`waiting`, done in order once each read is in, dropped when the column is no longer drawn), the open folders and the `map.…` columns. `maps/read.rs` is the reader: one pass over every row, split over the cores with rayon, parses each cell once and makes a typed column of every key (whole → decimal → text over all rows, numbers written as text count, `"007"` stays text, `true`/`false` a flag, a nested map or JSON in text kept as text so it reads as a map again; no digit is lost: whole numbers past i64 make a UInt64 column or text, `long_numbers_as_text` keeps JSON numbers past 64 bits as text, and in a text column a value that was text keeps its spelling); more than `config::MAP_OPEN_MAX` keys and, on top, more than `config::MAP_DATA_KEYS` or keys mostly ids/dates (`data_like`) make it keyed by data, which keeps only counts (`read_one` makes one key on demand). `maps/fold.rs` is `impl App` for maps as folders of columns: `(` (`open_map`) adds the key columns it needs (those in `config::MAP_OPEN_SHARE`% of the rows, at most `config::MAP_OPEN_MAX`, the rest in a `map.…` column), draws them in the map's place and folds the map (`ColumnLayout::folded`); `)` (`close_map`) folds the keys of the nearest open map and of the maps opened inside it; `add_key_columns` (key list `c`, in list order) and `add_path_column` (value viewer `c`, nested too) go through the same reads; `made_column` makes a column again for undo; `folder_part` is the dim part of a header (`ui::header_line`). `maps/closed.rs` is `impl App` for working with a closed map: `f` `s` `b` on it ask which key (`pick_on_map` opens the `KeyList` in pick-one mode, `KeyList::pick`, typed into at once; `run_on_key` makes the key's column after the map, puts the cursor there and runs the command; a grouped table, a map sorted by its text for `s` and a map that is a group key for `b` keep the old behaviour), `p` draws its keys (`chart_map`, `plot::Kind::Keys`; the bars come from the reader over `view_row_ids`, `key_bars`, handed to the chart by `chart_map_keys` before every key and frame, as `chart_all_rows` does; a map keyed by data is refused), and `keep_rows_with_key` (the key's column filtered with `has`). `KeyType` is a key's type for the key list, the info box and the bars (number, text, flag, map, list: by the column's type, a text column of JSON maps or lists named for them). `has` and `no` in a filter on a key column (`App::is_key_column`) are kept as `!= (null)` and `= (null)` (`app::presence_query`, applied in `App::add_filter` and to the filter typed) and read `has` / `no` in the bar and the undo label (`app::filter_words`, `App::filter_text`). `App::checkpoint` records nothing while `Mode::Filter`: a key column made for the prompt and the filter typed there are one step.
- **`kind.rs`** — What a column is: `guess` reads the values of the view and says id, measure, category, flag, date (also dates written as text, `parse_stamp`), map or other; the rule is the table at the top of the file, and its tests are the column shapes it was tuned on. `allowed` lists the kinds a type can be switched to.
- **`info.rs`** — The info box (`e`, `Mode::Info`): `facts` gives the lines of one kind over one set of rows (a map's, from its reader: `map_facts`, its keys with their type and share, `MAP_KEYS` at most, `Action::KeepKey`), `compose` puts all rows beside them while a filter is on (not on a grouped table; headed `first N rows` for a partial result), and `InfoBox` draws them, with a cursor. Each `Fact` carries its `Action` for `Enter` (go to a row, or a filter through `App::add_filter`). A line of several values (a measure's `Median · p10 · p90`, its ends, Smallest, Largest, Most common) holds `Part`s, each with its own `Action` and copy: `h`/`l` pick one (`InfoBox::part`, marked in the line; `Tab` still moves the box), and beside all rows the parts are matched by `Part::key` under `Fact::compare_label`. A measure's percentiles follow `plot::ladder` (nearest rank, the ten-rows rule for the tails); its lines are the median with p10 and p90, the mean, the low and high ends, the middle without zeros (from a fifth of zeros), the five smallest and largest values with their rows (`Values` with fewer than ten rows), the three most common values other than 0, and the share of the sum of the top 1% and 10% (the top 1% from 100 rows, the top 10% from ten, else the largest row); NaN and infinities are counted on a line of their own and left out of the rest, as the chart leaves them. Values are written as `ladder::spell` writes them, the mean by `ladder::mean_text`. Too wide for the pane, `InfoBox::render` leaves out the last values of a line whole (`InfoBox::shown`, which `h`/`l` keep to), and beside all rows puts the units into the labels before it cuts a label; `compose` keeps a measure's ends that only all rows support, `—` for these rows. `InfoState` (in `App::info`) keeps the guessed kinds per view version, the kinds chosen with `t` by column name, and the facts over all rows. `impl App` there holds `column_kind` (also used by the selection line) and the box's keys.
- **`glance.rs`** — The column list (`i`, `Mode::ColumnsView`) at a glance: `glance` reads one column's line for its kind (different values and a `Shape`: bars over the values or the span with words, shares of the values, or words; a measure's words are `median 12 (0 to 120) · mean 61.4`, the range p10 to p90), `spread` chooses equal ranges of the values or of their log, `fit` cuts a shape to its room (the words after bars are never cut: the `Part::Spare` groups go whole first, a measure's range, then its mean), `widths` gives the list's columns in a pane (the shape is cut, then dropped, before the name), and `render` draws the list inside the table's frame (never over its title), sized to its lines, with `1–20 of 40` in its bottom border when it scrolls and the cut notice in its title for a partial result. `ColumnProfile` holds only what is known at once (name, empty cells); `App::read_columns` reads the other lines per column, those on screen first, within a time budget, and keeps them in `ColumnsViewState::read` per view version and chosen kind; `App::columns_tick` reads the rest from the event loop while no key is pressed. A map's line names its keys with their share of the rows (`Shape::Keys`, from `App::map_summary` over the view's rows; a map keyed by data says so) and its `empty` counts `{}` too (`Glance::empty`); a large map's line waits for its read. `(` on a map's line opens it in the list (`ColumnsViewState::open`, by name, kept between openings): the cursor is on `ColumnsViewState::lines` (`ListLine::Column` or `ListLine::Key`), built by `App::list_lines` from the columns (`filtered`, the column lines only) and the keys of the maps open in the list; a key column of such a map is shown as its key line, not a line of its own. A key line is read like a column (`App::read_key_line`, from the key's column when it has one, else from the reader over `view_row_ids`; kept in `key_read`), its `empty` the rows without the key. `Space`, `Enter`, `!` on a key line make the key's column (after its map) first; `e` opens the key's box without making it (`InfoBox::key`), and acting on a line of that box makes it. The list leaves out folded columns and lists a key column after its map (`ColumnLayout::order_of`). `e` there opens the info box with `InfoBox::from_list`: `h`/`l` move along the list and closing goes back to it.
- **`sql.rs`** — The filters as SQL: `condition` writes one filter as the condition that keeps the same rows (lists with cuadro's empty-cell rule, patterns as `regexp_like`, through `CAST(… AS varchar)` on a number or date column; `Kind::of` a column's type, and a value of a date column as `DATE '…'` or `TIMESTAMP '…'` for every operator), `column_expr` writes a key column as the map's element, `where_clause` joins them. `C` (`App::copy_sql_list`, `clipboard::sql_list`) copies values as an `IN` list; `W` (`App::copy_sql_where`) copies the `WHERE`.
- **`plot/`** — Charts drawn in text cells. `ladder.rs` is the one percentile rule of the app (nearest rank through `app::nearest_rank`, which reads `ceil(q · n)` a hair under so float error never moves a rank; `supported` is the ten-rows rule: a tail percentile only with ten rows beyond it; `read` and `rank_label` place a value among the rows: rows at or above, the share of the sum, `p98.4`; `spell` and `mean_text` write a value and a mean the same way on every screen). `measure.rs` is what the histogram says about a measure beyond its bars: the strip under the axis (`strip`: p25–p75, p10–p90, p1–p99 bands, rows beyond as dots, the median and the mean), the table of percentiles (the `Percentiles` view), the cutoffs (`c` types a value into `Chart::asking`, so `is_typing` covers it; `Chart::cutoffs` are kept in `Kept`; `j`/`k` pick one, `d` drops it; from the first one they take `CUTOFF_LINES` under the strip, so the bars keep their height; a table too wide for the pane leaves out whole columns, `measure::droppable` first) and all rows beside a filtered view (`Chart::set_all`, given `df` by `App::chart_all_rows` before every draw and key while a filter leaves fewer rows; not drawn behind when the filter is on the column itself, `AllRows::own`; called `first N rows` on a cut result, `AllRows::name`). A histogram opened for the first time on a long tail (the largest value fifty times the median or more) opens on the log scale (`Chart::auto_log`, kept in `Kept` and said in the status line until `x`). `Chart::status` gives the status line in ranked parts; `ui::fit_status` leaves out the lowest first, so no number is cut. `mod.rs` holds `Chart` (state, keys → `Outcome`, drawing), `PlotState` (`chart`, and `kept`: how each chart was left, so it reopens the same way; `handle_key` opens the chart `v` picked, with `Esc` back to the one before) and `cross`, the table of what two columns draw (number × number scatter, number × text a box per value, text × number bars of the sum, text × text a grid of counts, anything × date a time series); `p` on one column and on a block of two goes through the same table. `p` on a number goes by its kind (`App::column_kind`, the guess or `t`): a measure draws the histogram, a category, a flag or an id the bars, an id opened on "values by rows" (`PlotState::open_as`; `Kept::as_kind` keeps a chart left under another kind from coming back). `Chart::ids` (number columns whose kind is id, set by `events.rs` before `m`, `v` and `Enter`) are never summed. The keys mean the same in every chart: `v` versus (a list of every other column with its kind, ids last, narrowed with `/`), `b` by (a list of text columns, fewest values first: a scatter's colours, a time series' lines; what it picked is `Kept::by`, kept under the name the chart was opened with too, `Chart::keep_in`), `Enter` keeps what the cursor reads as filters (`Outcome::Filter` on one column, `Outcome::Filters` on several: a grid cell, a scatter box), `o` goes to a row of it, `Tab` the next of `Chart::views` (a name per view; a new view is a name there and an arm in `render`; `enter_view` puts the new view's cursor on what the last one was on), `Y` the chart as text (`render` into an off-screen buffer of the last frame's size, `table::chart_text`) and `M` its numbers (`Chart::table`, `table::markdown`), both handed back as `Outcome::Copy`. `data.rs` takes the numbers out of `view` (and says why a column cannot be drawn: `refusal`); `bars.rs` the bars of a text column — rows from the value list's `every_value_count`, sums from its `value_sums`, means and medians from `data::groups` — with `Measure` (`m`), the order (`s`), the `other` line, and "values by rows" (`repeats`: how many values have 1, 2, 3 rows, the 1-2-5 ladder past 12 counts; bars open on it when 90% of values appear once and the chart was never open, `Kept::seen`); `grid.rs` the grid of counts (12 values each way and `other`, shaded with `draw::shade_ramp`, which the weekday-by-hour grid uses too: the background mixed with the theme's info colour at four rising strengths, the strongest still 4.5:1 against the text; totals at the edges, `Measure`, `Show` for the shares of `Tab`, the readout, `window` for scrolling sideways with the first column fixed); `boxes.rs` a box per value (nearest-rank percentiles, the shared axis, the small histograms of `Tab`); `scale.rs` maps values to an axis (linear or symmetric log), the 1-2-2.5-5 step ladder with exact decimal multiples, and axis text; `hist.rs` bins (Freedman–Diaconis in symlog space, 10 to 120, `√n` when most values are equal; on a log axis over zeros and values above zero, a bin of zero alone, `Bins::zero`), the readout (the bin, its percentiles, at or above, the share of the sum; `Readout::fit` drops the least needed in a narrow pane), the running total's sentence and the filters a bin makes; `curve.rs` the share curve (the cut is a value; its sentence counts every row at or above it, ties included; the digit ladder); `scatter.rs` the Braille raster and the crosshair's moves, the colours of `b` (six values, a cell takes its most common one), the median in ranges (the histogram's bins joined to `min_range_rows`), Spearman's rank correlation (ties averaged) and the points in a box (`V`); `timeline.rs` time steps (calendar arithmetic, no extra crate; `+`/`-` through `STEPS` and the step the room picks), rows counted per step (or each line's share of the step), the weekday-by-hour counts, Braille lines that keep spikes (a dot column draws its whole range), and the cursor's slots; `draw.rs` eighth blocks (up and on their side), Braille, clipped text; `keys.rs` the keys of a closed map (`Kind::Keys`: a bar per key, its share of the rows, `Tab` the sums of number keys; `Enter` is `Outcome::ChartKey`, which `events::chart_key` turns into the key's chart over this one, so `Esc` comes back; `f` is `Outcome::KeepKey`). A chart reads `view` once and again only when `App::view_version` has moved.
- **`ctl_skill.md`** — The Claude Code skill `cuadro --skill` prints (`include_str!`). It points agents at `ctl --help` rather than repeating the methods.

### State sub-structs

| Struct | Fields |
|---|---|
| `SearchState` | `query`, `results`, `cursor` |
| `FilterState` | `filters`, `query`, `error`, `col` |
| `SortState` | `column`, `direction`, `error` |
| `GroupByState` | `keys`, `aggs`, `active`, `saved_headers`, `saved_column_widths` |
| `PlotState` (in `plot/`) | `chart`, `kept` |
| `UniqueValuesState` | `col`, `values`, `filtered`, `query`, `state`, `truncated`, `checked`, `all_but`, `layout` |
| `ColumnsViewState` | `profile`, `filtered`, `query`, `searching`, `state`, `rows`, `version`, `read`, `wide`, `on_screen`, `open`, `lines`, `all_lines`, `keys`, `key_read` |
| `ColumnLayout` | `pinned`, `hidden`, `folded`, `order`, `display` (derived by `rebuild`) |
| `ViewportState` | `row`, `col` |

### Mode state machine

`Mode` variants (defined in `app.rs`): `Normal`, `Search`, `Filter`, `Plot`, `ColumnsView`, `UniqueValues`, `ThemePicker`, `Export`, `ValueView`, `RowCard`, `MapKeys`, `Info`. The event loop in `events.rs` matches on `app.mode` first; `ui.rs` branches on mode to render the appropriate full-screen view or popup overlay.

### Data flow

1. `main.rs` loads the file into a `polars::DataFrame`.
2. `App::new` stores it as `df` and sets `view = df.clone()`.
3. User actions (filter, sort, group-by) call methods on `App` that recompute `view` from `df`.
4. `ui()` renders only the visible window of `view` using `ViewportState.row`/`col` offsets.

### Gotchas

- Columns are named by their index in `view` everywhere (cursor, filters, sorts, group-by). What is *drawn* goes through `App::layout` (`ColumnLayout`): `display()` is the order on screen (pinned first, hidden left out), `position(col)` where a column is drawn. Anything that walks "the columns on screen" (movement, selection, copy, export, drag) must use `display()`, never `0..n`. `App::selection()` returns positions on screen; `selection_columns()` the columns
- Undo needs nothing from a new way to change the view: the checkpoint after every event sees the change. A new piece of state that shapes the view must go into `App::shape` and `App::restore`, or `U` will not put it back. Sorts are stable and grouped columns and groups come out in a fixed order, because `restore` names columns by index and finds rows by building the view again
- `App::view_version` grows by one wherever `view` is assigned (`update_filter`, `sort_by_column`). A new place that assigns `view` must bump it, or an open chart keeps drawing the old rows
- A filter made from a chart goes through `App::add_filter` like any other; the filter text takes one operator, so a histogram bin is two filters (`>= lo`, `< hi`), written with the exact edges the bin was counted with, and a period of a time series two filters on dates (`>= 2025-03-02`, `< 2025-03-03`: on a date column `>` `<` `>=` `<=` take a date, compared as ISO text, which `sql::condition` writes as `DATE '…'` or `TIMESTAMP '…'`)
- A chart's list of columns is typed into after `/`: `Chart::is_typing` is part of `App::is_typing`, and `q` quits from a chart only when it is not typing
- `App::add_columns` is the only place a column is added (a map key made a column). The new columns are the last ones in the data, so no stored index moves; `ColumnLayout::place_after` puts them after their map on screen. A key column is never dropped by closing its map: it is folded (`ColumnLayout::folded`, not drawn, not counted as hidden, left out of the column list and the row card), so its filters and sorts keep their index; only an undo past the step that made it drops it (`restore_added`, last columns only), and a redo makes it again from the kept read (`made_column`), at the same index
- A real column is never taken for a key column: `key_columns` names the made ones, and a key whose plain name is taken is spelled `map["key"]` (`fold.rs::key_column_name`)
- A new popup with its own keys is a module that owns state, keys, mouse and drawing and returns an `Outcome` (see `value_view.rs`, `row_card.rs`, `maps.rs`); `App` holds it in an `Option`, a `Mode` variant routes the keys, and `App::is_typing` must cover its search
- A double click opens the value when the second click is *released* without a drag (`App::double_click_pending`): the second press may be the start of a selection
- Any new viewer mode that accepts typed text must be added to `App::is_typing`, or ctl changes the view under the user's cursor instead of answering `busy`
- `App::add_filter` is the only way a filter gets committed (the `f` prompt, unique values, ctl). It dry-runs the filter on a zero-row frame first, because a filter that fails inside `update_filter` falls back to the unfiltered frame and silently drops *every* filter
- A set of values is one filter, `in ["a","b"]` / `not in [...]` (`ValueList` in `app.rs`): a JSON array after the keyword, compared as text, built with polars `is_in`. Anything that does not parse as that array stays a regex, so `inch` and `in stock` mean what they did. The `u` checklist commits its ticks through `App::unique_values_query`, which is also where "tick all, untick a few" becomes `not in`
- A new clickable thing needs its `Rect` recorded while drawing and a variant in `TableHit` / `UniqueValuesHit`; never recompute a layout in `events.rs`
- A new ctl method goes in `ctl::METHODS`, the `dispatch` match and `ctl::HELP`; `every_method_is_documented_and_dispatched` fails if one is missing. A method about tabs goes in `ctl::TAB_METHODS` and `tab_dispatch` instead
- `q` in the plain viewer no longer ends the loop: `App::should_quit` is read by `Tabs::after_key`, and the loop ends on `Tabs::should_quit`. A ctl request can set it too, so `run_app` checks it before blocking on the next key
- `q` is "back one level", never an instant quit: in a popup, list, chart, value viewer, row card or prompt that is not typed into it does what `Esc` does there (a new popup must map it the same way); on a grouped table it is `App::leave_groupby`, which restores the last ungrouped shape among the steps of `History` and the cursor, scroll and unmarked widths `GroupByState::before` kept (from the first mark, `marked_at`, when the table has not changed since), one step for `U`; over the plain table `Tabs::handle_key` takes it: the first `q` sets `Tabs::quit_asked` and says "q again closes this tab" (or "q again quits"; a pinned tab gets its notice at once), a second within `config::QUIT_AGAIN` closes the tab, any other key forgets it, and `Tabs::quit_tick` (from the event loop's idle poll) takes the notice away when it expires. `Q` quits at once
- A new single key over the table must not be `[`, `]`, `P`, `R` or `Q`: `Tabs::handle_key` takes them first

