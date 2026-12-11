# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Setup

After cloning, activate the git hooks (`pre-commit`: fmt + clippy; `commit-msg`: Conventional Commits):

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
cargo build --profile dist                              # release/distribution build (thin LTO)
vhs demo.tape                                           # regenerate .github/assets/demo.gif (requires vhs + ttyd)
mdbook serve manual                                     # preview the user manual (deployed to GitHub Pages by docs.yml)
```

## Releases

Releases are automatic — never bump the version or push a tag by hand. On every push to
main, `ci.yml` runs the tests, clippy, fmt and the TUI QA suite. When all pass and a commit
since the last tag is a `feat`, `fix`, `perf` or breaking change (`type!:`), its `release`
job runs `.github/release.sh` (bumps `Cargo.toml` + `Cargo.lock`, writes the CHANGELOG
section) and pushes a `chore(release): vX.Y.Z` commit and tag to main with the
`RELEASE_DEPLOY_KEY` deploy key; the tag starts `release.yml` (binaries, GitHub release,
crates.io). Pre-1.0, `feat` and breaking changes bump the minor version and `fix`/`perf`
the patch.

main is protected by `.github/ruleset-main.json`, imported by hand under Settings → Rules →
Rulesets: no direct or force pushes, changes land as squash-merged PRs once the CI jobs are
green, and only the release deploy key gets past it. Renaming a CI job means updating the
ruleset's required checks, or every PR waits on a check that never reports.

The changelog is generated from commit subjects — for a squash merge, the PR title — so
write them as Conventional Commits that read well to a user: `feat` → Added, `fix` → Fixed,
`perf` → Changed. The `commit-msg` hook and `pr-title.yml` enforce the format. Do not edit
`CHANGELOG.md` by hand: there is no `[Unreleased]` section, and the release job fails if one
has entries.

## TUI QA

```bash
cargo build && bash qa.sh
```

`qa.sh` creates a tmux session named `qa` (or reuses one if it exists) and drives the binary
through all 7 modes, every keybinding, all file formats, edge cases (0-row views, wide.csv),
and the null fixture (`tests/fixtures/orders_nulls.csv`). CI runs it on every PR and push,
and a release waits for it.

When implementing a new feature that changes keybindings, adds modes, or modifies existing TUI interactions, update `qa.sh` to cover the new behaviour before opening the PR — and update the user manual in `manual/src/` (the feature's chapter and `cheat-sheet.md`). The README is only a pitch that links to the manual; user-facing docs live in the manual.

Start every app in a test with `start_app` (or `launch` for a full shell command such as a
stdin pipe). Both respawn the pane and poll until the TUI has actually painted — never send
keys after a bare `sleep`, because datasight ignores ctrl-c and every prompt that accepts
typed text (search, filter, export) takes `q` as a character rather than as a
quit, so a previous app can still own the screen and the assertions will read the wrong
frame.

## Architecture

Source files under `src/`:

- **`main.rs`** — CLI parsing via `clap`, file loading (CSV/TSV/Parquet/JSON/NDJSON via `polars`), wires `App` into `ratatui::run`.
- **`app.rs`** — All application state and data-manipulation logic. `App` holds two DataFrames: `df` (the original, never mutated after load) and `view` (the current filtered/sorted/grouped result). State is decomposed into focused sub-structs: `SearchState`, `FilterState`, `SortState`, `GroupByState`, `PlotState`, `UniqueValuesState`, `ColumnsViewState`, `ViewportState`. The `Mode` enum drives which keybindings are active.
- **`app_tests.rs`** — Unit tests for `app.rs`, loaded via `#[path]` so they share `app`'s private scope (`FilterQuery`, `parse_operator`, etc.) without requiring visibility changes.
- **`config.rs`** — Application-wide constants (`DEFAULT_COLUMN_WIDTH`, `PAGE_SCROLL_AMOUNT`, `STDIN_LABEL`, etc.).
- **`export.rs`** — CSV export of `App::view`. `resolve_path` is a pure function of the typed path (it appends `.csv` so the extension cannot lie about the contents); `write_csv` is the only part that touches the filesystem, and stages through a `<dest>.tmp` sibling so a dtype CSV cannot represent never truncates an existing file. `remote_scheme` is `pub` because `ui.rs` warns using the same prefix list `write_csv` refuses on — do not duplicate the prefixes.
- **`tabs.rs`** — `Tabs`: several tables in one plain viewer, each `Tab` owning a whole `App` (so `app.rs` knows nothing about tabs), plus `title`, `at` and `pinned`. `open` is the whole rule: a new table replaces the newest tab that is not pinned, or becomes a new tab when there is none or the user is typing in it, and takes the screen unless the user is typing. `handle_key` owns `[` `]` `P` `R` `Q` and acts only when the active table is in `Mode::Normal` with no help open; `R` opens the rename prompt (`Tabs::rename`, drawn in the strip row), which then takes every key until `Enter` or `Esc` and counts as typing in `Tabs::is_typing`; `after_key` turns the table's `should_quit` (`q`) into closing that tab (refused on a pinned one) and copies a picked theme to every tab. `render` draws the one-row strip (only for 2+ tabs or a pin) and records where each label is for `hit`. Browse mode has no tabs.
- **`events.rs`** — The main event loop (`run_app`), which drives a `Tabs`: tab keys first, then `dispatch_viewer_key` on the active tab's `App`. Reads crossterm key events and dispatches to `App` methods or small helper functions based on `app.mode`. `dispatch_viewer_mouse` is its mouse twin, also reused by browse mode: it resolves a position against the layouts `ui` recorded on the last frame (`App::table_layout`, `UniqueValuesState::layout`) through `App::table_hit` / `App::unique_values_hit`, and returns whether anything changed so the loops skip the redraw for pointer-motion events. Mouse capture is switched on and off in `main.rs::with_mouse` (`--no-mouse` skips it).
- **`ui.rs`** — All ratatui rendering. Resolves colors from the active `&'static Theme` (`app.theme`) — no hardcoded palette references. `count_visible_from()` handles horizontal viewport windowing; `ViewportState` tracks `row`/`col` offsets so large files stay fast.
- **`theme.rs`** — Base16 theme system. Owns 9 built-in `Base16Scheme` constants, the semantic `Theme` struct (slot-based: `bg`, `bg_alt`, `accent`, `error`, `series[6]`, etc.), state file I/O at `~/.config/datasight/state.toml`, and the `resolve_theme(cli, env, state)` precedence function (CLI > env > state file > `mocha`). Custom themes are Base16 palettes in TOML: `collect_custom_themes` reads every `*.toml` in `themes_dir()` (next to `state.toml`) plus a `--theme` / `DATASIGHT_THEME` value ending in `.toml`, and `main.rs` hands them to `install_custom_themes` once, before `resolve_theme`. `list_themes()` is the built-ins until then, so unit tests never see the user's themes.
- **`theme_picker.rs`** — `ThemePicker` state (cursor + original theme name) and `render_picker()` popup helper, used by `App`.
- **`ctl.rs`** — `datasight ctl`: the agent control API. Server side, `listen` binds `<runtime dir>/datasight/<pid>.sock` (0700 dir, 0600 socket) and relays each JSON line to the UI thread over an `mpsc` channel; both event loops poll it every `config::CTL_POLL` through `serve`, which runs requests against the `App` on the UI thread, so there is no locking. `respond` is the pure line-in/line-out core the tests drive; `respond_tabs` is its twin for the plain viewer, where `TAB_METHODS` (`open`, `tabs`, `tab`, `pin`, `rename`, `close_tab`, `quit`) act on the `Tabs` and every other method on the active tab. `open` loads the file on the UI thread. `--socket-name NAME` (global) names the socket `NAME.sock` on both sides, so a program that starts a viewer can reach it. Client side, `run_client` finds the socket (`--socket` > `$DATASIGHT_SOCKET` > the only live one) and prints the reply. `HELP` is the `ctl --help` text; `main.rs::open_socket` binds it just before `ratatui::run`, so a load error never leaves a stale socket.
- **`ctl_skill.md`** — The Claude Code skill `datasight --skill` prints (`include_str!`). It points agents at `ctl --help` rather than repeating the methods.

### State sub-structs

| Struct | Fields |
|---|---|
| `SearchState` | `query`, `results`, `cursor` |
| `FilterState` | `filters`, `query`, `error`, `col` |
| `SortState` | `column`, `direction`, `error` |
| `GroupByState` | `keys`, `aggs`, `active`, `saved_headers`, `saved_column_widths` |
| `PlotState` | `y_cols`, `x_col`, `plot_type` |
| `UniqueValuesState` | `col`, `values`, `filtered`, `query`, `state`, `truncated`, `checked`, `all_but`, `layout` |
| `ColumnsViewState` | `profile`, `state` |
| `ViewportState` | `row`, `col` |

### Mode state machine

`Mode` variants (defined in `app.rs`): `Normal`, `Search`, `Filter`, `PlotPickY`, `PlotPickX`, `Plot`, `ColumnsView`, `UniqueValues`, `ThemePicker`, `Export`. The event loop in `events.rs` matches on `app.mode` first; `ui.rs` branches on mode to render the appropriate full-screen view or popup overlay. In browse mode (`BrowserApp`), the picker is gated by an `Option<ThemePicker>` field instead of a mode variant, and `BrowserApp` propagates its `&'static Theme` to the viewer's `App` on file load and on every picker key event so live preview stays in sync across both panes.

### Data flow

1. `main.rs` loads the file into a `polars::DataFrame`.
2. `App::new` stores it as `df` and sets `view = df.clone()`.
3. User actions (filter, sort, group-by) call methods on `App` that recompute `view` from `df`.
4. `ui()` renders only the visible window of `view` using `ViewportState.row`/`col` offsets.

### Gotchas

- Any new viewer mode that accepts typed text must be added to `App::is_typing`, or ctl changes the view under the user's cursor instead of answering `busy`
- `App::add_filter` is the only way a filter gets committed (the `f` prompt, unique values, ctl). It dry-runs the filter on a zero-row frame first, because a filter that fails inside `update_filter` falls back to the unfiltered frame and silently drops *every* filter
- A set of values is one filter, `in ["a","b"]` / `not in [...]` (`ValueList` in `app.rs`): a JSON array after the keyword, compared as text, built with polars `is_in`. Anything that does not parse as that array stays a regex, so `inch` and `in stock` mean what they did. The `u` checklist commits its ticks through `App::unique_values_query`, which is also where "tick all, untick a few" becomes `not in`
- A new clickable thing needs its `Rect` recorded while drawing and a variant in `TableHit` / `UniqueValuesHit`; never recompute a layout in `events.rs`
- A new ctl method goes in `ctl::METHODS`, the `dispatch` match and `ctl::HELP`; `every_method_is_documented_and_dispatched` fails if one is missing. A method about tabs goes in `ctl::TAB_METHODS` and `tab_dispatch` instead
- `q` in the plain viewer no longer ends the loop: `App::should_quit` is read by `Tabs::after_key`, and the loop ends on `Tabs::should_quit`. A ctl request can set it too, so `run_app` checks it before blocking on the next key
- A new single key over the table must not be `[`, `]`, `P`, `R` or `Q`: `Tabs::handle_key` takes them first

