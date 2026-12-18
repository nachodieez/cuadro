//! Application-wide constants.
//!
//! Centralising magic numbers here makes tuning straightforward and keeps the
//! constants discoverable in one place.

pub const DEFAULT_COLUMN_WIDTH: u16 = 15;
pub const MIN_COLUMN_WIDTH: u16 = 6;
/// How much `-` / `+` change the selected column's width per press.
pub const COLUMN_WIDTH_STEP: u16 = 4;
pub const PAGE_SCROLL_AMOUNT: u16 = 20;
/// The column after the last whole one is drawn, cut at the pane's edge, when at least
/// this many cells are left for it.
pub const MIN_PARTIAL_COLUMN_WIDTH: u16 = 4;
/// Rows measured when every column is fitted at once (on open and with `=`).
pub const FIT_ALL_SAMPLE_ROWS: usize = 5_000;
/// Fitting every column at once (on open and with `=`) stops here, so one huge column,
/// such as a map, cannot take the whole screen. Fitting a single column (`_`) is not
/// limited by this.
pub const FIT_ALL_MAX_WIDTH: u16 = 40;
/// How often the system's light or dark setting is read, to follow it.
pub const APPEARANCE_CHECK: std::time::Duration = std::time::Duration::from_secs(2);
/// Two clicks on the same cell within this time are a double click.
pub const DOUBLE_CLICK_MS: u128 = 400;
/// A second `q` over the plain table within this time closes the tab (quits on the
/// last one); after it the notice the first `q` gave goes away.
pub const QUIT_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);
/// Rows one notch of the mouse wheel moves.
pub const MOUSE_SCROLL_ROWS: u16 = 3;
pub const MAX_UNIQUE: usize = 500;

/// Placeholder shown in place of a file path when the DataFrame came from stdin.
/// `crate::export` special-cases it so the suggested export name stays a legal,
/// pleasant filename.
pub const STDIN_LABEL: &str = "<stdin>";

/// Largest block of cells `y` copies from a selection. The copy travels through the
/// terminal as one escape sequence, and terminals drop one that is too long.
pub const MAX_COPY_CELLS: usize = 200_000;
/// A Markdown table longer than this is not something to paste into a note.
pub const MAX_MARKDOWN_ROWS: usize = 500;

/// `(` opens the keys of a map found in at least this share of the rows, in percent…
pub const MAP_OPEN_SHARE: usize = 10;
/// …and at most this many of them; the other keys stay together in one `map.…` column.
/// A map with this many keys or fewer is never taken for a map keyed by data.
pub const MAP_OPEN_MAX: usize = 30;
/// A map with more distinct keys than this is keyed by data (ids, dates, codes), and so
/// is one with more than [`MAP_OPEN_MAX`] keys mostly written like data: its keys are
/// counted, never made columns all at once.
pub const MAP_DATA_KEYS: usize = 200;
/// `p` on a map keyed by data whose keys are words or ids draws the keys with the
/// largest sums (or the most rows), at most this many; keys that are numbers are all
/// drawn, in key order.
pub const DATA_KEY_BARS: usize = 30;
/// A map column whose text is longer than this (in bytes) is read off the screen's
/// thread, with a `reading …` line; a shorter one is read at once.
pub const MAP_READ_BACKGROUND_BYTES: usize = 8 << 20;

/// How long the event loops wait for a key before answering waiting `cuadro ctl`
/// requests: an idle TUI wakes 20 times a second, and a request waits at most this long.
pub const CTL_POLL: std::time::Duration = std::time::Duration::from_millis(50);
