mod app;
mod clipboard;
mod config;
mod ctl;
mod events;
mod export;
mod glance;
mod info;
mod kind;
mod maps;
mod plot;
mod row_card;
mod sql;
mod tabs;
mod theme;
mod theme_picker;
mod ui;
mod value_view;

use app::App;
use clap::{Parser, Subcommand};
use events::run_app;
use polars::prelude::*;
use std::path::Path;

#[derive(Parser)]
#[command(
    name = "cuadro",
    version,
    about = "The results grid of a SQL console, as a terminal pane beside your editor"
)]
struct Cli {
    /// Path to a CSV, TSV, Parquet, JSON, or NDJSON file (omit to read from stdin)
    file: Option<String>,
    /// Field delimiter for CSV/TSV input (e.g. ',' '\t' '|' ';').
    /// Defaults to '\t' for .tsv files and ',' for everything else.
    #[arg(short = 'd', long, value_name = "CHAR")]
    delimiter: Option<String>,
    /// Color theme: mocha (default), latte, frappe, macchiato, gruvbox-dark, nord, dracula, solarized-dark, tokyo-night,
    /// one of your own from the themes directory, or the path of a theme file (.toml)
    #[arg(long, global = true)]
    theme: Option<String>,
    /// Without --theme, cuadro follows the system's light or dark setting: the theme for
    /// light mode, unless one was kept with T (default latte)
    #[arg(long, global = true, value_name = "THEME")]
    light_theme: Option<String>,
    /// The theme for dark mode, unless one was kept with T (default mocha)
    #[arg(long, global = true, value_name = "THEME")]
    dark_theme: Option<String>,
    /// Leave the mouse to the terminal (text selection) instead of scrolling and clicking in the table
    #[arg(long, global = true)]
    no_mouse: bool,
    /// Name the ctl socket NAME.sock instead of <pid>.sock, so the program that starts a viewer can
    /// reach it: `cuadro --socket-name NAME file.csv`, then `cuadro ctl --socket-name NAME open ...`
    #[arg(long, global = true, value_name = "NAME")]
    socket_name: Option<String>,
    /// Name of the file's tab, instead of the file's name. A tab strip shows once there are two tabs or a pinned one
    #[arg(long, value_name = "TEXT")]
    title: Option<String>,
    /// When the table was made (any text, such as 14:55:02): shown on its tab once the tab is pinned
    #[arg(long, value_name = "TEXT")]
    at: Option<String>,
    /// The file holds only the first rows of a longer result (the sender cut it at a row limit):
    /// the status line says so
    #[arg(long)]
    partial: bool,
    /// Print a Claude Code skill that teaches an agent `cuadro ctl`, then exit.
    /// Install: cuadro --skill > ~/.claude/skills/cuadro/SKILL.md
    #[arg(long)]
    skill: bool,
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Read and drive a running cuadro from another terminal (JSON over a Unix socket)
    #[command(after_long_help = ctl::HELP)]
    Ctl {
        /// One of: state, rows, filter, clear_filters, sort, goto, export
        method: String,
        /// The method's parameters as a JSON object, e.g. '{"limit":20}'
        params: Option<String>,
        /// Socket of the session to drive. Defaults to $CUADRO_SOCKET, else the only one running.
        #[arg(long)]
        socket: Option<std::path::PathBuf>,
    },
}

#[derive(Debug, PartialEq)]
enum StdinFormat {
    Json,
    Ndjson,
    Csv,
}

fn detect_format(buf: &[u8]) -> StdinFormat {
    match buf.iter().find(|&&b| !b.is_ascii_whitespace()).copied() {
        Some(b'[') => StdinFormat::Json,
        Some(b'{') => StdinFormat::Ndjson,
        _ => StdinFormat::Csv,
    }
}

fn parse_delimiter(s: &str) -> Result<u8, String> {
    match s {
        r"\t" => Ok(b'\t'),
        s if s.len() == 1 => Ok(s.as_bytes()[0]),
        _ => Err(format!("delimiter must be a single character, got {:?}", s)),
    }
}

/// Lines starting with `#` before the header: a note such as `# weekly report` on top of an exported file.
/// They are skipped, or the note would be read as a header of one column.
fn leading_comment_lines(head: &[u8]) -> usize {
    head.split(|&b| b == b'\n')
        .take_while(|line| line.first() == Some(&b'#'))
        .count()
}

/// The first bytes of a file, enough to see the notes above its header.
fn file_head(file_path: &str) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(file_path)?
        .take(64 * 1024)
        .read_to_end(&mut head)?;
    Ok(head)
}

fn csv_options(delimiter: u8, head: &[u8]) -> CsvReadOptions {
    // Date detection is handled by `try_parse_date_columns` post-load so the
    // ambiguity guard (MM/DD vs DD/MM) applies consistently.
    // 10_000-row sample catches sparse columns whose first non-null value
    // appears beyond the default 100-row window, without the 50x+ startup
    // cost of None (full-file scan) on large CSVs.
    CsvReadOptions::default()
        .with_skip_lines(leading_comment_lines(head))
        .with_infer_schema_length(Some(10_000))
        .with_parse_options(CsvParseOptions::default().with_separator(delimiter))
}

pub(crate) fn parse_buf(
    buf: Vec<u8>,
    delimiter: Option<u8>,
) -> Result<DataFrame, Box<dyn std::error::Error>> {
    let df = match detect_format(&buf) {
        StdinFormat::Json => JsonReader::new(std::io::Cursor::new(buf))
            .with_json_format(JsonFormat::Json)
            .finish()?,
        StdinFormat::Ndjson => JsonLineReader::new(std::io::Cursor::new(buf)).finish()?,
        StdinFormat::Csv => csv_options(delimiter.unwrap_or(b','), &buf)
            .into_reader_with_file_handle(std::io::Cursor::new(buf))
            .finish()?,
    };
    Ok(try_parse_date_columns(nested_as_text(df)))
}

pub(crate) fn load_dataframe(
    file_path: &str,
    delimiter: Option<u8>,
) -> Result<DataFrame, Box<dyn std::error::Error>> {
    let ext = Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");

    let head = || file_head(file_path);
    let df = match ext {
        "csv" => csv_options(delimiter.unwrap_or(b','), &head()?)
            .try_into_reader_with_file_path(Some(file_path.into()))?
            .finish()?,
        "tsv" => csv_options(delimiter.unwrap_or(b'\t'), &head()?)
            .try_into_reader_with_file_path(Some(file_path.into()))?
            .finish()?,
        "parquet" => ParquetReader::new(std::fs::File::open(file_path)?).finish()?,
        "json" => JsonReader::new(std::fs::File::open(file_path)?)
            .with_json_format(JsonFormat::Json)
            .finish()?,
        "ndjson" | "jsonl" => JsonLineReader::new(std::fs::File::open(file_path)?).finish()?,
        // No extension to go on — e.g. `<(cmd)` hands us /dev/fd/63, a pipe that can
        // only be read once — so sniff the content the same way stdin does.
        "" => return parse_buf(std::fs::read(file_path)?, delimiter),
        _ => {
            if let Some(sep) = delimiter {
                csv_options(sep, &head()?)
                    .try_into_reader_with_file_path(Some(file_path.into()))?
                    .finish()?
            } else {
                return Err(format!("Unsupported file format: .{}", ext).into());
            }
        }
    };
    Ok(try_parse_date_columns(nested_as_text(df)))
}

/// A map or a list read from Parquet or NDJSON (a struct or list column) becomes its
/// JSON text, as the same value arrives in a CSV, so the rest of cuadro sees a map or
/// a list as text: drawn as pairs, its keys read and opened (`crate::maps`).
pub(crate) fn nested_as_text(mut df: DataFrame) -> DataFrame {
    let nested: Vec<String> = df
        .get_columns()
        .iter()
        .filter(|c| c.dtype().is_nested())
        .map(|c| c.name().to_string())
        .collect();
    for name in nested {
        let text = df.column(&name).ok().and_then(json_text);
        if let Some(text) = text {
            let _ = df.with_column(text);
        }
    }
    df
}

/// A nested column as one JSON text per row, written by polars' own JSON writer; an
/// empty cell stays empty.
fn json_text(column: &Column) -> Option<Column> {
    const NAME: &str = "v";
    let mut one = DataFrame::new(vec![column.clone().with_name(NAME.into())]).ok()?;
    let mut buf = Vec::new();
    JsonWriter::new(&mut buf)
        .with_json_format(JsonFormat::JsonLines)
        .finish(&mut one)
        .ok()?;
    let text = String::from_utf8(buf).ok()?;
    let values: Vec<Option<String>> = text
        .lines()
        .map(|line| {
            let value = line.strip_prefix("{\"v\":")?.strip_suffix('}')?;
            (value != "null").then(|| value.to_string())
        })
        .collect();
    (values.len() == column.len()).then(|| Column::new(column.name().clone(), values))
}

fn load_stdin(delimiter: Option<u8>) -> Result<DataFrame, Box<dyn std::error::Error>> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::io::stdin().read_to_end(&mut buf)?;
    parse_buf(buf, delimiter)
}

/// Formats attempted for post-load date detection, in priority order.
/// ISO formats come first so unambiguous inputs resolve immediately; the
/// slash-separated American form is skipped when it conflicts with the
/// European form (see ambiguity guard in `pick_date_format`).
const DATE_FORMATS: &[&str] = &[
    "%Y-%m-%d", "%Y/%m/%d", "%m/%d/%Y", "%m-%d-%Y", "%d-%b-%Y", // e.g. 03-Jan-2024
    "%d %b %Y",
];

/// Scans string columns and replaces them with Date columns when every non-null
/// value parses cleanly under a known format. When both `%m/%d/%Y` and
/// `%d/%m/%Y` would succeed on every row (all values have day ≤ 12), the
/// column is left as String to avoid guessing the wrong calendar convention.
pub(crate) fn try_parse_date_columns(mut df: DataFrame) -> DataFrame {
    let names: Vec<String> = df
        .get_column_names()
        .iter()
        .map(|s| s.to_string())
        .collect();
    for name in &names {
        let Ok(column) = df.column(name) else {
            continue;
        };
        if column.dtype() != &DataType::String {
            continue;
        }
        let non_null = column.len() - column.null_count();
        if non_null == 0 {
            continue;
        }

        // Cheap byte-level pre-filter: a single non-null value tells us
        // whether the column could possibly be a date. Skips the per-column
        // lazy plan overhead on free-text and obviously-non-date columns.
        let Ok(str_col) = column.str() else { continue };
        let Some(probe) = (0..str_col.len()).find_map(|i| str_col.get(i)) else {
            continue;
        };
        if looks_like_datetime_candidate(probe) {
            if let Some(parsed) = parse_datetimes(column) {
                let _ = df.with_column(parsed);
            }
            continue;
        }
        if !looks_like_date_candidate(probe) {
            continue;
        }

        let Some(parsed) = pick_date_format(&df, name, non_null) else {
            continue;
        };
        if let Ok(new_df) = df.clone().lazy().with_column(parsed).collect() {
            df = new_df;
        }
    }
    df
}

/// Must contain at least one digit, one date-ish separator (`-`, `/`, or
/// space), and have a length plausibly matching one of the known formats.
fn looks_like_date_candidate(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 8 || b.len() > 20 {
        return false;
    }
    let mut has_digit = false;
    let mut has_sep = false;
    for &c in b {
        if c.is_ascii_digit() {
            has_digit = true;
        } else if matches!(c, b'-' | b'/' | b' ') {
            has_sep = true;
        }
    }
    has_digit && has_sep
}

/// A date with a time of day as SQL consoles write it: `2025-03-01 06:27:00`, with a
/// `T` or a space between, maybe a fraction of a second and a trailing ` UTC`.
fn looks_like_datetime_candidate(s: &str) -> bool {
    let b = s.as_bytes();
    (19..=33).contains(&b.len())
        && b[4] == b'-'
        && b[7] == b'-'
        && matches!(b[10], b' ' | b'T')
        && b[13] == b':'
        && b[16] == b':'
}

/// One date with a time as seconds since 1970 and nanoseconds, and the digits of its
/// fraction: `2025-03-01 06:27:00`, a `T` or a space between, maybe a fraction of a
/// second (`.000`, up to nine digits) and a trailing ` UTC`. `None` for anything else.
fn datetime_parts(s: &str) -> Option<(i64, i64, usize)> {
    let b = s.as_bytes();
    let b = b.strip_suffix(b" UTC").unwrap_or(b);
    if b.len() < 19 || !looks_like_datetime_candidate(s) {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        b[from..to].iter().try_fold(0i64, |n, c| {
            c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0'))
        })
    };
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let days_in_month = match mo {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1..=days_in_month).contains(&d) || h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    let (nanos, digits) = match &b[19..] {
        [] => (0, 0),
        [b'.', rest @ ..] if (1..=9).contains(&rest.len()) => {
            let n = num(20, b.len())?;
            (n * 10i64.pow(9 - rest.len() as u32), rest.len())
        }
        _ => return None,
    };
    let days = plot::timeline::days_from_civil(y, mo, d);
    Some((days * 86_400 + h * 3_600 + mi * 60 + sec, nanos, digits))
}

/// The column as dates with times when every filled value is one (see
/// [`datetime_parts`]). The unit keeps the longest fraction in the column:
/// milliseconds, so `06:27:00.000` reads back the same, or micro- or nanoseconds when
/// the file has more digits. ` UTC` is dropped: times read as they are written. One
/// pass, which stops at the first value that is not a time.
fn parse_datetimes(column: &Column) -> Option<Column> {
    let text = column.str().ok()?;
    let mut parts = Vec::with_capacity(text.len());
    let mut digits = 0;
    for value in text.iter() {
        parts.push(match value {
            Some(v) => {
                let (secs, nanos, d) = datetime_parts(v)?;
                digits = digits.max(d);
                Some((secs, nanos))
            }
            None => None,
        });
    }
    let (unit, per_sec) = match digits {
        0..=3 => (TimeUnit::Milliseconds, 1_000),
        4..=6 => (TimeUnit::Microseconds, 1_000_000),
        _ => (TimeUnit::Nanoseconds, 1_000_000_000),
    };
    let ticks: Int64Chunked = parts
        .into_iter()
        .map(|p| p.map(|(secs, nanos)| secs * per_sec + nanos / (1_000_000_000 / per_sec)))
        .collect();
    let ticks = ticks.with_name(column.name().clone());
    Some(ticks.into_datetime(unit, None).into_series().into())
}

/// Size of the sample used to pre-screen date formats. Small enough that a
/// sample parse is O(1) vs. the column's row count, large enough to be
/// representative (free-text values almost never look date-shaped).
const DATE_SAMPLE_SIZE: usize = 32;

fn pick_date_format(df: &DataFrame, name: &str, non_null: usize) -> Option<Expr> {
    let sample_df = df
        .clone()
        .lazy()
        .select([col(name).drop_nulls().head(Some(DATE_SAMPLE_SIZE))])
        .collect()
        .ok()?;
    let sample_n = sample_df.column(name).ok()?.len();
    if sample_n == 0 {
        return None;
    }

    let parses_all = |subject: &DataFrame, fmt: &str, expected: usize| -> bool {
        let options = StrptimeOptions {
            format: Some(fmt.into()),
            strict: false,
            exact: true,
            cache: true,
        };
        let expr = col(name).str().to_date(options).alias(name);
        let Ok(parsed) = subject.clone().lazy().select([expr]).collect() else {
            return false;
        };
        let Ok(c) = parsed.column(name) else {
            return false;
        };
        c.len() - c.null_count() == expected
    };

    // Ambiguity guard: MM/DD/YYYY and DD/MM/YYYY look identical when every
    // value has day ≤ 12. Check the sample first so non-slash columns pay
    // nothing; only escalate to a full-column pass when both survive.
    let ambiguous_slash = parses_all(&sample_df, "%m/%d/%Y", sample_n)
        && parses_all(&sample_df, "%d/%m/%Y", sample_n)
        && parses_all(df, "%m/%d/%Y", non_null)
        && parses_all(df, "%d/%m/%Y", non_null);

    for fmt in DATE_FORMATS {
        if ambiguous_slash && *fmt == "%m/%d/%Y" {
            continue;
        }
        if !parses_all(&sample_df, fmt, sample_n) {
            continue;
        }
        if parses_all(df, fmt, non_null) {
            let options = StrptimeOptions {
                format: Some((*fmt).into()),
                strict: false,
                exact: true,
                cache: true,
            };
            return Some(col(name).str().to_date(options).alias(name));
        }
    }
    None
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::IsTerminal;
    let cli = Cli::parse();

    // Neither draws anything, so a bad CUADRO_THEME must not stop them.
    if cli.skill {
        print!("{}", include_str!("ctl_skill.md"));
        return Ok(());
    }
    if let Some(Commands::Ctl {
        method,
        params,
        socket,
    }) = cli.command
    {
        // --socket is a path and wins; --socket-name is a viewer's name.
        let socket = match (socket, cli.socket_name.as_deref()) {
            (Some(path), _) => Some(path),
            (None, Some(name)) => Some(ctl::named_socket(name).unwrap_or_else(|message| {
                eprintln!("cuadro ctl: {message}");
                std::process::exit(2);
            })),
            (None, None) => None,
        };
        std::process::exit(ctl::run_client(&method, params.as_deref(), socket));
    }

    // A theme asked for by name stays; otherwise the theme follows the system's light or
    // dark setting, where cuadro can read it. Either way a theme picked with `T` is kept
    // for the mode the screen is in.
    let appearance = theme::system_appearance();
    let mut follow = None;
    let theme: &'static theme::Theme = {
        let env_theme = std::env::var("CUADRO_THEME").ok();
        let state = theme::state_path()
            .map(|p| theme::read_state_at(&p))
            .unwrap_or_default();
        let named = cli.theme.is_some() || env_theme.is_some();
        let state_theme = state.theme.clone();
        // Custom themes join the list before anything is looked up in it.
        let resolved = theme::collect_custom_themes(
            theme::themes_dir().as_deref(),
            cli.theme.as_deref(),
            env_theme,
        )
        .and_then(|custom| {
            for warning in &custom.warnings {
                eprintln!("warning: {}", warning);
            }
            theme::install_custom_themes(custom.themes);
            match appearance.filter(|_| !named) {
                Some(now) => {
                    let (light, dark) = theme::follow_pair(
                        &state,
                        cli.light_theme.as_deref(),
                        cli.dark_theme.as_deref(),
                    )?;
                    let pair = theme::Follow::new(light, dark, now);
                    let theme = pair.theme();
                    follow = Some(pair);
                    Ok(theme)
                }
                None => theme::resolve_theme(custom.cli.as_deref(), custom.env, state_theme),
            }
        });
        match resolved {
            Ok(t) => t,
            Err(msg) => {
                eprintln!("{}", msg);
                std::process::exit(2);
            }
        }
    };

    let delimiter = cli
        .delimiter
        .as_deref()
        .map(parse_delimiter)
        .transpose()
        .unwrap_or_else(|err| {
            eprintln!("Error: {}", err);
            std::process::exit(1);
        });

    let (df, title) = match cli.file {
        Some(ref path) => {
            let df = load_dataframe(path, delimiter).unwrap_or_else(|err| {
                eprintln!("Error loading file: {}", err);
                std::process::exit(1);
            });
            (df, path.clone())
        }
        None => {
            if std::io::stdin().is_terminal() {
                eprintln!("Error: no file path given and stdin is not a pipe.");
                eprintln!("Usage: cuadro <file.csv|file.tsv|file.parquet|file.json|file.ndjson>");
                eprintln!("       <command> | cuadro");
                std::process::exit(1);
            }
            let df = load_stdin(delimiter).unwrap_or_else(|err| {
                eprintln!("Error reading stdin: {}", err);
                std::process::exit(1);
            });
            (df, String::from(config::STDIN_LABEL))
        }
    };

    let mut app = App::new(df, title.clone(), theme);
    app.title = tabs::given_title(cli.title.as_deref());
    let tab_title = app.title.clone().unwrap_or_else(|| tabs::title_of(&title));
    app.autofit_all_columns();
    let (_socket, rx, warning) = open_socket(cli.socket_name.as_deref());
    app.status = warning;
    app.appearance = appearance;
    app.partial = cli.partial;
    let mut tabs = tabs::Tabs::new(app, tab_title, cli.at);
    if let Some(follow) = follow {
        tabs.follow_appearance(follow);
    }
    with_input_modes(!cli.no_mouse, || {
        ratatui::run(|terminal| run_app(terminal, tabs, rx))
    })
}

/// Run the TUI with the terminal reporting mouse events (when `mouse`) and marking
/// pasted text, and stop both afterwards however the TUI ends. A terminal left in that
/// state prints escape codes into the shell on every click or paste, so a panic has to
/// undo it too: `ratatui::run` installs its own hook in front of this one, which
/// restores the screen and then calls it.
///
/// A marked paste arrives as one piece of text, never as keys: pasting a list into the
/// table cannot run its letters as commands (`q` would quit).
fn with_input_modes<T>(mouse: bool, tui: impl FnOnce() -> T) -> T {
    use crossterm::event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    };
    let stop = move || {
        let mut out = std::io::stdout();
        let _ = crossterm::execute!(out, DisableBracketedPaste);
        if mouse {
            let _ = crossterm::execute!(out, DisableMouseCapture);
        }
    };
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        stop();
        previous(info);
    }));
    let _ = crossterm::execute!(std::io::stdout(), EnableBracketedPaste);
    if mouse {
        let _ = crossterm::execute!(std::io::stdout(), EnableMouseCapture);
    }
    let result = tui();
    stop();
    result
}

/// The ctl socket for a TUI that is about to start: the guard to keep alive, the
/// request channel, and a status-bar warning if it could not open. The TUI works
/// without it, and only Unix has one to miss.
fn open_socket(
    name: Option<&str>,
) -> (
    Option<ctl::Socket>,
    std::sync::mpsc::Receiver<ctl::Request>,
    Option<String>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    match ctl::listen(tx, name) {
        Ok(socket) => (Some(socket), rx, None),
        Err(e) => (
            None,
            rx,
            cfg!(unix).then(|| format!(" ✗ ctl socket: {} ", e)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_above_the_header_is_skipped() {
        let dir = std::env::temp_dir().join(format!("cuadro-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("noted.csv");
        std::fs::write(
            &path,
            "# weekly report\n# made up\na,b,c\r\n1,x,2.5\r\n3,y,4\r\n",
        )
        .unwrap();
        let df = load_dataframe(path.to_str().unwrap(), None).unwrap();
        assert_eq!(df.get_column_names(), ["a", "b", "c"]);
        assert_eq!(df.height(), 2);
        let df = parse_buf(std::fs::read(&path).unwrap(), None).unwrap();
        assert_eq!(df.width(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_lines_on_top_count_as_notes() {
        assert_eq!(leading_comment_lines(b"# a\n# b\nx,y\n#1,2\n"), 2);
        assert_eq!(leading_comment_lines(b"x,y\n# not a note\n"), 0);
    }

    // --- parse_delimiter ---

    #[test]
    fn an_unsigned_field_of_a_struct_keeps_every_digit_when_its_key_opens() {
        let fields = [
            Column::new("tracking".into(), [u64::MAX, 12_345_678_901_234_567]),
            Column::new("channel".into(), ["web", "app"]),
        ];
        let details = StructChunked::from_columns("details".into(), 2, &fields).unwrap();
        let df = DataFrame::new(vec![details.into_column()]).unwrap();
        let df = nested_as_text(df);
        let text = df.column("details").unwrap().str().unwrap().clone();
        let read = crate::maps::read::read(&text);
        let tracking = read.column("tracking").unwrap();
        assert_eq!(tracking.dtype(), &DataType::UInt64);
        let values: Vec<Option<u64>> = tracking.u64().unwrap().into_iter().collect();
        assert_eq!(values, [Some(u64::MAX), Some(12_345_678_901_234_567)]);
    }

    #[test]
    fn a_struct_or_list_column_loads_as_its_json_text() {
        let ndjson = concat!(
            r#"{"order":1,"details":{"channel":"web","total":12.5,"shipping":{"city":"Lyon"}},"tags":["gift","rush"]}"#,
            "\n",
            r#"{"order":2,"details":{"channel":"app","total":3,"shipping":{"city":"Porto"}},"tags":[]}"#,
            "\n",
            r#"{"order":3}"#,
            "\n",
        );
        let df = parse_buf(ndjson.as_bytes().to_vec(), None).unwrap();
        let details = df.column("details").unwrap();
        assert_eq!(details.dtype(), &DataType::String);
        let first = details.str().unwrap().get(0).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(first).unwrap();
        assert_eq!(parsed["channel"], "web");
        assert_eq!(parsed["shipping"]["city"], "Lyon");
        assert!(crate::maps::is_map_column(details));
        let tags = df.column("tags").unwrap();
        assert_eq!(tags.str().unwrap().get(0), Some(r#"["gift","rush"]"#));
        assert_eq!(tags.str().unwrap().get(1), Some("[]"));
        // A row without the value has an empty cell.
        assert_eq!(tags.str().unwrap().get(2), None);
        assert_eq!(details.str().unwrap().get(2), None);
        assert_eq!(df.column("order").unwrap().dtype(), &DataType::Int64);
    }

    #[test]
    fn test_parse_delimiter_tab_escape() {
        assert_eq!(parse_delimiter(r"\t"), Ok(b'\t'));
    }

    #[test]
    fn test_parse_delimiter_pipe() {
        assert_eq!(parse_delimiter("|"), Ok(b'|'));
    }

    #[test]
    fn test_parse_delimiter_semicolon() {
        assert_eq!(parse_delimiter(";"), Ok(b';'));
    }

    #[test]
    fn test_parse_delimiter_comma() {
        assert_eq!(parse_delimiter(","), Ok(b','));
    }

    #[test]
    fn test_parse_delimiter_multi_char_errors() {
        assert!(parse_delimiter("||").is_err());
        assert!(parse_delimiter("tab").is_err());
    }

    // --- detect_format ---

    #[test]
    fn test_detect_json_array() {
        assert_eq!(detect_format(b"[{\"a\":1}]"), StdinFormat::Json);
    }

    #[test]
    fn test_detect_json_array_leading_whitespace() {
        assert_eq!(detect_format(b"  \n  [{\"a\":1}]"), StdinFormat::Json);
    }

    #[test]
    fn test_detect_ndjson() {
        assert_eq!(detect_format(b"{\"a\":1}\n{\"a\":2}"), StdinFormat::Ndjson);
    }

    #[test]
    fn test_detect_ndjson_leading_whitespace() {
        assert_eq!(detect_format(b"\n{\"a\":1}"), StdinFormat::Ndjson);
    }

    #[test]
    fn test_detect_csv() {
        assert_eq!(detect_format(b"a,b,c\n1,2,3"), StdinFormat::Csv);
    }

    #[test]
    fn test_detect_empty_falls_back_to_csv() {
        assert_eq!(detect_format(b""), StdinFormat::Csv);
    }

    #[test]
    fn test_detect_whitespace_only_falls_back_to_csv() {
        assert_eq!(detect_format(b"   \n\t  "), StdinFormat::Csv);
    }

    // --- parse_buf: JSON array ---

    #[test]
    fn test_parse_buf_json_array_shape() {
        let json = br#"[{"name":"Alice","age":30},{"name":"Bob","age":25}]"#;
        let df = parse_buf(json.to_vec(), None).expect("should parse");
        assert_eq!(df.height(), 2);
        assert_eq!(df.width(), 2);
        assert!(df.column("name").is_ok());
        assert!(df.column("age").is_ok());
    }

    #[test]
    fn test_parse_buf_json_array_values() {
        let json = br#"[{"x":10},{"x":20},{"x":30}]"#;
        let df = parse_buf(json.to_vec(), None).expect("should parse");
        assert_eq!(df.height(), 3);
        let col = df.column("x").unwrap();
        assert_eq!(col.get(0).unwrap(), polars::prelude::AnyValue::Int64(10));
    }

    #[test]
    fn test_parse_buf_invalid_json_errors() {
        let bad = b"[not valid json".to_vec();
        assert!(parse_buf(bad, None).is_err());
    }

    // --- parse_buf: NDJSON ---

    #[test]
    fn test_parse_buf_ndjson_shape() {
        let ndjson = b"{\"name\":\"Alice\",\"age\":30}\n{\"name\":\"Bob\",\"age\":25}\n".to_vec();
        let df = parse_buf(ndjson, None).expect("should parse");
        assert_eq!(df.height(), 2);
        assert_eq!(df.width(), 2);
        assert!(df.column("name").is_ok());
        assert!(df.column("age").is_ok());
    }

    #[test]
    fn test_parse_buf_ndjson_values() {
        let ndjson = b"{\"score\":100}\n{\"score\":200}\n".to_vec();
        let df = parse_buf(ndjson, None).expect("should parse");
        assert_eq!(df.height(), 2);
    }

    // --- parse_buf: CSV with custom delimiter ---

    #[test]
    fn test_parse_buf_csv_default_delimiter() {
        let csv = b"name,age\nAlice,30\nBob,25\n".to_vec();
        let df = parse_buf(csv, None).expect("should parse");
        assert_eq!(df.height(), 2);
        assert_eq!(df.width(), 2);
        assert!(df.column("name").is_ok());
        assert!(df.column("age").is_ok());
    }

    #[test]
    fn test_parse_buf_tsv_delimiter() {
        let tsv = b"name\tage\nAlice\t30\nBob\t25\n".to_vec();
        let df = parse_buf(tsv, Some(b'\t')).expect("should parse");
        assert_eq!(df.height(), 2);
        assert_eq!(df.width(), 2);
        assert!(df.column("name").is_ok());
        assert!(df.column("age").is_ok());
    }

    #[test]
    fn test_parse_buf_pipe_delimiter() {
        let psv = b"name|age\nAlice|30\nBob|25\n".to_vec();
        let df = parse_buf(psv, Some(b'|')).expect("should parse");
        assert_eq!(df.height(), 2);
        assert_eq!(df.width(), 2);
    }

    #[test]
    fn test_parse_buf_csv_single_column() {
        let csv = b"value\n1\n2\n3\n".to_vec();
        let df = parse_buf(csv, None).expect("should parse");
        assert_eq!(df.height(), 3);
        assert_eq!(df.width(), 1);
    }

    // --- fixture smoke tests ---

    #[test]
    fn test_fixture_orders_csv() {
        let df = load_dataframe("tests/fixtures/orders.csv", None).expect("should load");
        assert_eq!(df.height(), 100);
        assert_eq!(df.width(), 12);
        assert!(df.column("order_id").is_ok());
        assert!(df.column("status").is_ok());
    }

    #[test]
    fn test_fixture_orders_tsv() {
        let df = load_dataframe("tests/fixtures/orders.tsv", None).expect("should load");
        assert_eq!(df.height(), 10);
        assert_eq!(df.width(), 12);
        assert!(df.column("order_id").is_ok());
        assert!(df.column("status").is_ok());
    }

    #[test]
    fn test_fixture_orders_json() {
        let df = load_dataframe("tests/fixtures/orders.json", None).expect("should load");
        assert_eq!(df.height(), 10);
        assert_eq!(df.width(), 12);
        assert!(df.column("order_id").is_ok());
        assert!(df.column("status").is_ok());
    }

    #[test]
    fn test_fixture_orders_ndjson() {
        let df = load_dataframe("tests/fixtures/orders.ndjson", None).expect("should load");
        assert_eq!(df.height(), 10);
        assert_eq!(df.width(), 12);
        assert!(df.column("order_id").is_ok());
        assert!(df.column("status").is_ok());
    }

    #[test]
    fn test_fixture_orders_parquet() {
        let df = load_dataframe("tests/fixtures/orders.parquet", None).expect("should load");
        assert_eq!(df.height(), 50);
        assert_eq!(df.width(), 6);
        assert!(df.column("id").is_ok());
        assert!(df.column("score").is_ok());
    }

    #[test]
    fn test_fixture_wide_csv() {
        let df = load_dataframe("tests/fixtures/wide.csv", None).expect("should load");
        assert_eq!(df.width(), 200);
        assert!(df.height() > 0);
    }

    #[test]
    fn test_fixture_unsupported_extension_errors() {
        assert!(load_dataframe("tests/fixtures/orders.csv.bak", None).is_err());
    }

    #[test]
    fn test_no_extension_sniffs_content() {
        // Stands in for `cuadro <(cmd)`, whose /dev/fd/N path has no extension (#30).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("orders");
        std::fs::copy("tests/fixtures/orders.json", &path).unwrap();
        let df = load_dataframe(path.to_str().unwrap(), None).expect("should sniff as JSON");
        let expected = load_dataframe("tests/fixtures/orders.json", None).unwrap();
        assert!(df.equals_missing(&expected));
    }

    #[test]
    fn test_try_parse_date_columns_mm_dd_yyyy() {
        // Non-ISO date strings like "12/25/2022" are sorted lexicographically
        // when left as strings (January lands before December of prior years).
        // The post-load detector promotes them to Date.
        let csv = b"id,ts\n1,01/01/2023\n2,12/25/2022\n3,12/31/2023\n".to_vec();
        let df = parse_buf(csv, Some(b',')).expect("load");
        assert_eq!(df.column("ts").unwrap().dtype(), &DataType::Date);
    }

    #[test]
    fn test_try_parse_date_columns_leaves_ambiguous_as_string() {
        // Every value has day ≤ 12, so MM/DD/YYYY and DD/MM/YYYY are
        // indistinguishable — keep the column as String rather than guess.
        let csv = b"id,ts\n1,01/02/2023\n2,03/04/2023\n".to_vec();
        let df = parse_buf(csv, Some(b',')).expect("load");
        assert_eq!(df.column("ts").unwrap().dtype(), &DataType::String);
    }

    #[test]
    fn test_try_parse_date_columns_leaves_mixed_as_string() {
        // Column has one value that matches no format — don't partial-parse,
        // keep the whole column as String.
        let csv = b"id,ts\n1,01/15/2023\n2,not-a-date\n3,02/20/2023\n".to_vec();
        let df = parse_buf(csv, Some(b',')).expect("load");
        assert_eq!(df.column("ts").unwrap().dtype(), &DataType::String);
    }

    /// A column of `values` (a header `at`, an id beside it), loaded as a CSV.
    fn load_times(values: &[&str]) -> DataFrame {
        let mut csv = String::from("id,at\n");
        for (i, v) in values.iter().enumerate() {
            csv += &format!("{i},{v}\n");
        }
        parse_buf(csv.into_bytes(), None).expect("load")
    }

    #[test]
    fn test_dates_with_times_load_as_times() {
        // Each shape a SQL console writes. Before, every one of them stayed text.
        let ms = DataType::Datetime(TimeUnit::Milliseconds, None);
        for (shape, shown) in [
            ("2025-03-01 06:27:00.000", "2025-03-01 06:27:00.000"),
            ("2025-03-01 06:27:00", "2025-03-01 06:27:00.000"),
            ("2025-03-01T06:27:00.000", "2025-03-01 06:27:00.000"),
            ("2025-03-01T06:27:00", "2025-03-01 06:27:00.000"),
            ("2025-03-01 06:27:00.000 UTC", "2025-03-01 06:27:00.000"),
            ("2025-03-01 06:27:00 UTC", "2025-03-01 06:27:00.000"),
            ("2025-03-01 06:27:00.5", "2025-03-01 06:27:00.500"),
        ] {
            let df = load_times(&[shape, "", "2024-12-31 23:59:59.999"]);
            assert_eq!(df.column("at").unwrap().dtype(), &ms, "{shape}");
            assert_eq!(
                clipboard::cell_text(&df, 0, 1).as_deref(),
                Some(shown),
                "{shape} is shown as"
            );
            assert_eq!(clipboard::cell_text(&df, 1, 1).as_deref(), Some(""));
            let t = plot::data::times(&df, "at").unwrap();
            // 2025-03-01 is day 20,148 since 1970.
            assert_eq!(t[0], Some(20_148 * 86_400 + 6 * 3_600 + 27 * 60), "{shape}");
        }
    }

    #[test]
    fn test_longer_fractions_keep_their_digits() {
        let df = load_times(&["2025-03-01 06:27:00.123456", "2025-03-01 06:27:00.000"]);
        assert_eq!(
            df.column("at").unwrap().dtype(),
            &DataType::Datetime(TimeUnit::Microseconds, None)
        );
        assert_eq!(
            clipboard::cell_text(&df, 0, 1).as_deref(),
            Some("2025-03-01 06:27:00.123456")
        );
        let df = load_times(&["2025-03-01 06:27:00.123456789"]);
        assert_eq!(
            clipboard::cell_text(&df, 0, 1).as_deref(),
            Some("2025-03-01 06:27:00.123456789")
        );
    }

    #[test]
    fn test_mixed_text_and_numbers_are_not_times() {
        let text = DataType::String;
        // One value that is not a time keeps the whole column as text.
        let df = load_times(&["2025-03-01 06:27:00.000", "soon"]);
        assert_eq!(df.column("at").unwrap().dtype(), &text);
        // A day that does not exist, an hour past 23, a stray suffix.
        for bad in [
            "2025-02-30 06:27:00",
            "2025-03-01 24:00:00",
            "2025-03-01 06:27:00 CET",
            "2025-03-01 06:27",
            "2025-03-01 06:27:00.",
        ] {
            let df = load_times(&["2025-03-01 06:27:00", bad]);
            assert_eq!(df.column("at").unwrap().dtype(), &text, "{bad}");
        }
        // Numbers stay numbers; plain dates stay dates.
        let df = load_times(&["20250301062700", "20250302062700"]);
        assert_eq!(df.column("at").unwrap().dtype(), &DataType::Int64);
        let df = load_times(&["2025-03-01", "2025-03-02"]);
        assert_eq!(df.column("at").unwrap().dtype(), &DataType::Date);
    }

    #[test]
    fn test_a_date_filter_keeps_a_day_of_times() {
        let df = load_times(&[
            "2025-03-01 23:59:59.999",
            "2025-03-02 00:00:00.000",
            "2025-03-02 18:00:00.000",
            "2025-03-03 00:00:00.000",
        ]);
        let mut app = App::new(df, "t".into(), crate::theme::default_theme());
        app.add_filter("at", ">= 2025-03-02").unwrap();
        app.add_filter("at", "< 2025-03-03").unwrap();
        assert_eq!(app.view.height(), 2);
    }

    #[test]
    fn test_looks_like_date_candidate() {
        assert!(looks_like_date_candidate("2023-01-15"));
        assert!(looks_like_date_candidate("01/15/2023"));
        assert!(looks_like_date_candidate("15 Jan 2023"));
        assert!(!looks_like_date_candidate("hello"));
        assert!(!looks_like_date_candidate("12345"));
        assert!(!looks_like_date_candidate("a"));
        assert!(!looks_like_date_candidate(
            "this is a very long string value"
        ));
    }

    #[test]
    fn test_fixture_unknown_ext_with_delimiter_loads_as_csv() {
        // copy of the TSV data but with a .dat extension — delimiter flag should save it
        let df = load_dataframe("tests/fixtures/orders.tsv", Some(b'\t'))
            .expect("should load with explicit delimiter");
        assert_eq!(df.height(), 10);
        assert_eq!(df.width(), 12);
    }

    // Verifies two things about infer_schema_length(None):
    // 1. Correctness: sparse columns (first non-null beyond row 100) get the right dtype.
    // 2. Performance: measures overhead vs the default Some(100) so we can track it.
    //    Run with `cargo test -- --nocapture` to see the timing output.
    #[test]
    fn test_infer_schema_length_none_correctness_and_perf() {
        use std::time::Instant;

        // 200K rows; sparse_val is null for the first 150 rows, then integers.
        // With infer_schema_length(Some(100)) all sampled rows are null → Null dtype.
        // With infer_schema_length(None) Polars sees the integers → Int64 dtype.
        const ROWS: usize = 200_000;
        const SPARSE_START: usize = 150;

        let mut csv = String::with_capacity(ROWS * 16);
        csv.push_str("id,sparse_val\n");
        for i in 0..ROWS {
            if i < SPARSE_START {
                csv.push_str(&format!("{},\n", i));
            } else {
                csv.push_str(&format!("{},{}\n", i, i * 2));
            }
        }
        let bytes = csv.into_bytes();

        let parse = |limit: Option<usize>| {
            CsvReadOptions::default()
                .with_infer_schema_length(limit)
                .with_parse_options(CsvParseOptions::default().with_separator(b','))
                .into_reader_with_file_handle(std::io::Cursor::new(bytes.clone()))
                .finish()
                .expect("parse failed")
        };

        let t0 = Instant::now();
        let df_full = parse(None);
        let dur_full = t0.elapsed();

        let t1 = Instant::now();
        let df_10k = parse(Some(10_000));
        let dur_10k = t1.elapsed();

        let t2 = Instant::now();
        let df_100 = parse(Some(100));
        let dur_100 = t2.elapsed();

        let dtype_full = df_full.column("sparse_val").unwrap().dtype().clone();
        let dtype_10k = df_10k.column("sparse_val").unwrap().dtype().clone();
        let dtype_100 = df_100.column("sparse_val").unwrap().dtype().clone();

        eprintln!(
            "infer_schema_length=None        {:>8.2?}  sparse_val = {:?}",
            dur_full, dtype_full
        );
        eprintln!(
            "infer_schema_length=Some(10000) {:>8.2?}  sparse_val = {:?}  (current)",
            dur_10k, dtype_10k
        );
        eprintln!(
            "infer_schema_length=Some(100)   {:>8.2?}  sparse_val = {:?}",
            dur_100, dtype_100
        );
        eprintln!(
            "None vs Some(10000): {:.1}x  |  None vs Some(100): {:.1}x",
            dur_full.as_secs_f64() / dur_10k.as_secs_f64().max(0.001),
            dur_full.as_secs_f64() / dur_100.as_secs_f64().max(0.001),
        );

        assert_eq!(dtype_full, DataType::Int64, "full scan must infer Int64");
        assert_eq!(
            dtype_10k,
            DataType::Int64,
            "10k scan must infer Int64 (sparse_start=150)"
        );
        assert_ne!(
            dtype_100,
            DataType::Int64,
            "100-row scan must miss sparse Int64"
        );
    }
}
