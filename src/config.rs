//! Application-wide constants.
//!
//! Centralising magic numbers here makes tuning straightforward and keeps the
//! constants discoverable in one place.

pub const DEFAULT_COLUMN_WIDTH: u16 = 15;
pub const MIN_COLUMN_WIDTH: u16 = 6;
/// How much `-` / `+` change the selected column's width per press.
pub const COLUMN_WIDTH_STEP: u16 = 4;
pub const PAGE_SCROLL_AMOUNT: u16 = 20;
/// Rows one notch of the mouse wheel moves.
pub const MOUSE_SCROLL_ROWS: u16 = 3;
pub const Y_AXIS_PADDING: f64 = 0.05;
pub const Y_AXIS_TICKS: usize = 5;
pub const CHART_BORDER_WIDTH: u16 = 1;
pub const MAX_UNIQUE: usize = 500;

/// Cap on the byte slice the text viewer will load from a single file.
/// Files larger than this are read up to this point and shown with a
/// "truncated, X MB total" banner — nothing beyond the cap is read.
pub const MAX_TEXT_BYTES: usize = 10 * 1024 * 1024;

/// Placeholder shown in place of a file path when the DataFrame came from stdin.
/// `crate::export` special-cases it so the suggested export name stays a legal,
/// pleasant filename.
pub const STDIN_LABEL: &str = "<stdin>";

/// Largest block of cells `y` copies from a selection. The copy travels through the
/// terminal as one escape sequence, and terminals drop one that is too long.
pub const MAX_COPY_CELLS: usize = 200_000;

/// How long the event loops wait for a key before answering waiting `datasight ctl`
/// requests: an idle TUI wakes 20 times a second, and a request waits at most this long.
pub const CTL_POLL: std::time::Duration = std::time::Duration::from_millis(50);
