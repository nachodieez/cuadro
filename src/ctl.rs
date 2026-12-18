//! `cuadro ctl`: a control socket so an agent in another pane can read and drive the
//! table the user is looking at.
//!
//! One JSON object per line over a Unix socket at `<runtime or cache dir>/cuadro/<pid>.sock`.
//! Request `{"id","method","params"}`, reply `{"id","result"}` or `{"id","error":{"code","message"}}`.
//!
//! [`listen`] runs on background threads and only moves lines: each request goes to the UI
//! thread over a channel, and [`respond`] answers it there, with the `App` the UI owns, so
//! nothing is locked. [`run_client`] is the `cuadro ctl` side.

use crate::app::{App, SortDirection};
use crate::tabs::Tabs;
use polars::prelude::*;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};

/// A request line, and where its reply goes.
pub type Request = (String, Sender<String>);

/// Every method `respond` knows; `unknown_method` lists them.
pub const METHODS: &[&str] = &[
    "state",
    "rows",
    "filter",
    "clear_filters",
    "sort",
    "goto",
    "export",
    "keys",
    "close",
];

/// Methods that act on the tabs, not on one table: [`respond_tabs`] runs them.
pub const TAB_METHODS: &[&str] = &[
    "open",
    "tabs",
    "tab",
    "pin",
    "rename",
    "close_tab",
    "quit",
    "long",
];

/// `rows` refuses more than this per call: past it, `export` and read the file.
const MAX_ROWS: usize = 1000;

pub const HELP: &str = r#"Read and drive a running cuadro from another terminal.

Examples:
  cuadro ctl state
  cuadro ctl filter '{"column":"region","query":"= North"}'
  cuadro ctl rows '{"offset":0,"limit":20}'

Methods (PARAMS_JSON is a JSON object; leave it out when there is nothing to pass):
  state                                 file, columns and dtypes, filters, sorts, hidden,
                                        folded and pinned columns, open maps, cursor,
                                        partial. A column made from a map's key says
                                        its "map" and "path"; a column of maps or lists
                                        says "holds"
  rows           {"offset":0,"limit":50}
                                        rows of the current view, at most 1000 per call
  filter         {"column":"region","query":"= North"}
                                        add a filter, as the f key does; filters add up
  clear_filters                         remove every filter
  sort           {"column":"total_amount","direction":"desc"}
                                        asc or desc, or none to drop that column's sort
  goto           {"row":0,"column":"region"}
                                        move the cursor; either key may be left out. An
                                        open map (drawn as its key columns) is refused
  export         {"path":"/tmp/view.csv"}
                                        write the current view as CSV (absolute path)
  Methods that change the view return the new state, as `state` does.

Maps (a column of JSON objects; a key is named by its path: details.total,
details.shipping.method, details["gift wrap"]):
  keys           {"column":"details","limit":200}
                                        the keys of a map over the rows in view: key,
                                        its column's name, shown, rows, share, type;
                                        by_data says it is keyed by data (ids or dates
                                        as keys). A key holding maps works too
  open           {"column":"details","keys":["total","channel"]}
                                        open the map as ( does: its common keys become
                                        columns in its place; with keys, only those. A
                                        map keyed by data opens only with keys
  close          {"column":"details"}  close an open map as ) does on one of its key
                                        columns: a nested map (details.shipping) alone,
                                        the outer map with every map open inside it; a
                                        key column closes the map it belongs to
  long           {"column":"qty_by_product"}
                                        one row per entry of a map or a list, in a new
                                        tab after the active one, as L does; returns
                                        its index, title and rows, with the tabs
  filter, sort and goto take a key path for column, shown or not: its column is
  made and shown beside its map, as f on a closed map does. keys, open and close
  take a key path too. A request that fails changes nothing on screen. On a
  grouped table the map methods and key paths answer "grouped": ungroup first.

Tabs (the plain viewer; every method here returns the list that `tabs` returns):
  tabs                                  the open tabs: index, title, file, pinned, rows,
                                        partial, and which one is active. Indexes start
                                        at 0
  open           {"path":"/tmp/r.csv","title":"orders","at":"14:55:02","partial":true}
                                        show a file (absolute path) in the viewer. It
                                        replaces the newest tab that is not pinned, or
                                        opens a new tab when there is none or the user
                                        is typing in it. title, at, partial and fit are
                                        optional: at is shown on the tab once pinned,
                                        partial says the result was cut at a row limit
                                        (the tab says "first N rows only"), fit sizes
                                        every column to its content
  tab            {"index":1}  or  {"step":-1}
                                        show that tab, or the one step tabs to the right
  pin            {"index":1,"pinned":true}
                                        pin or unpin a tab; without pinned, flip it;
                                        without index, the active tab
  rename         {"index":1,"title":"large orders"}
                                        name a tab (default: the active one)
  close_tab      {"index":1}            close a tab, pinned or not (default: the active
                                        one). Closing the last tab quits
  quit                                  close the viewer
  The other methods act on the active tab.

Filter queries (each applies to one column):
  = North     exact text match                 != North   anything but North
  = 500       exact number, numeric columns    > 500      also <, >=, <= (numeric columns)
  = (null)    empty cells                      != (null)  non-empty cells
  has / no    on a column of a map's key (details.coupon): the map has the key
              (a value, not null or empty text) / has not
  in ["North","South"]      one of these, compared as text; any column
  not in ["North", null]    none of these; null is an empty cell, and is kept
                            by "not in" unless listed
  Lap         regex match anywhere in the value, case-sensitive: lap misses Laptop,
              3.5 also matches 305, (?i)lap ignores case, ^500$ is an exact match
              that also works on numbers stored as text

Replies: the result goes to stdout (exit 0). An error goes to stderr as
{"code","message"} (exit 1). Codes: parse_error, unknown_method, invalid_params,
unknown_column, out_of_range, invalid_filter, folded, not_a_map, no_such_key,
keyed_by_data, already_open, not_open, grouped, busy, failed.
"busy" means the user is typing in a prompt, or a large map is being read: retry
in a second. While a prompt of the tabs is open (a tab's new name, the compare
line), the tab methods answer "busy" too; tabs, state, rows, keys and export
still answer.

Sessions: --socket PATH, else --socket-name NAME, else $CUADRO_SOCKET, else the
only cuadro running. Sockets are named <pid>.sock, or NAME.sock for a viewer that
was started with --socket-name NAME."#;

struct Error {
    code: &'static str,
    message: String,
}

fn err(code: &'static str, message: impl Into<String>) -> Error {
    Error {
        code,
        message: message.into(),
    }
}

#[derive(Deserialize)]
struct Req {
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Deserialize)]
struct RowsParams {
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct FilterParams {
    column: String,
    query: String,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Asc,
    Desc,
    None,
}

#[derive(Deserialize)]
struct SortParams {
    column: String,
    direction: Direction,
}

#[derive(Deserialize)]
struct GotoParams {
    row: Option<usize>,
    column: Option<String>,
}

#[derive(Deserialize)]
struct ExportParams {
    path: String,
}

#[derive(Deserialize)]
struct OpenParams {
    path: String,
    title: Option<String>,
    at: Option<String>,
    /// The sender cut the result at a row limit.
    #[serde(default)]
    partial: bool,
}

#[derive(Deserialize)]
struct TabParams {
    index: Option<usize>,
    step: Option<isize>,
}

#[derive(Deserialize)]
struct PinParams {
    index: Option<usize>,
    pinned: Option<bool>,
}

#[derive(Deserialize)]
struct RenameParams {
    index: Option<usize>,
    title: String,
}

#[derive(Deserialize)]
struct CloseParams {
    index: Option<usize>,
}

/// Answer every request waiting in `rx`. Returns whether any ran, so the caller knows
/// to redraw. A request may be about the tabs or about the table of the active tab.
pub fn serve_tabs(rx: &Receiver<Request>, tabs: &mut Tabs) -> bool {
    let mut served = false;
    for (line, reply) in rx.try_iter() {
        let _ = reply.send(respond_tabs(tabs, &line));
        // A change made from outside is one step for `U` too.
        tabs.app().checkpoint();
        served = true;
    }
    served
}

/// Answer one request line about a single table, without tabs.
#[cfg(test)]
pub fn respond(app: &mut App, line: &str) -> String {
    let typing = app.is_typing();
    reply(line, |method, params| {
        let before = app.snapshot();
        let result = if method == "open" && opens_a_map(&params)? {
            open_map(app, parse(params)?, typing)
        } else {
            dispatch(app, method, params, typing)
        };
        if result.is_err() {
            app.put_back(before);
        }
        result
    })
}

/// Methods that only read: they answer while the user types.
const READING: &[&str] = &["state", "rows", "export", "keys", "tabs"];

/// Answer one request line: a tab method acts on the tabs, any other on the table of
/// the active tab. A request that fails changes nothing on screen.
pub fn respond_tabs(tabs: &mut Tabs, line: &str) -> String {
    // The tabs' own prompts (a new name, the compare line) count as typing too, and
    // as they name a tab, no method may change the tabs under them either.
    let typing = tabs.is_typing();
    let prompt = tabs.prompt_open();
    reply(line, |method, params| {
        let known = METHODS.contains(&method) || TAB_METHODS.contains(&method);
        if prompt && known && !READING.contains(&method) {
            return Err(busy());
        }
        let active = tabs.active();
        let before = tabs.app().snapshot();
        let result = if method == "open" && opens_a_map(&params)? {
            open_map(tabs.app(), parse(params)?, typing)
        } else if method == "long" {
            long(tabs, parse(params)?)
        } else if TAB_METHODS.contains(&method) {
            tab_dispatch(tabs, method, params)
        } else {
            dispatch(tabs.app(), method, params, typing)
        };
        if result.is_err() && tabs.active() == active {
            tabs.app().put_back(before);
        }
        result
    })
}

/// Which `open` a request is: a map of the table (`column`) or a file (`path`). Both,
/// or neither, is a request that cannot be read.
fn opens_a_map(params: &Value) -> Result<bool, Error> {
    match (params.get("column").is_some(), params.get("path").is_some()) {
        (true, false) => Ok(true),
        (false, true) => Ok(false),
        (true, true) => Err(err(
            "invalid_params",
            "open takes column (a map to open) or path (a file to show), not both",
        )),
        (false, false) => Err(err(
            "invalid_params",
            "open needs column (a map to open) or path (a file to show)",
        )),
    }
}

/// Parse a request line, run it, and wrap what comes back as the reply line.
fn reply(line: &str, run: impl FnOnce(&str, Value) -> Result<Value, Error>) -> String {
    let (id, outcome) = match serde_json::from_str::<Req>(line) {
        Ok(req) => {
            let params = if req.params.is_null() {
                json!({})
            } else {
                req.params
            };
            (req.id, run(&req.method, params))
        }
        Err(e) => (Value::Null, Err(err("parse_error", e.to_string()))),
    };
    match outcome {
        Ok(result) => json!({ "id": id, "result": result }),
        Err(e) => json!({ "id": id, "error": { "code": e.code, "message": e.message } }),
    }
    .to_string()
}

fn tab_dispatch(tabs: &mut Tabs, method: &str, params: Value) -> Result<Value, Error> {
    let no_tab = |index: usize, tabs: &Tabs| {
        err(
            "out_of_range",
            format!(
                "no tab {index}; there are {} (indexes start at 0)",
                tabs.len()
            ),
        )
    };
    match method {
        "tabs" => {}
        "open" => open(tabs, parse(params)?)?,
        "tab" => {
            let p: TabParams = parse(params)?;
            match (p.index, p.step) {
                (Some(index), None) => {
                    if !tabs.select(index) {
                        return Err(no_tab(index, tabs));
                    }
                }
                (None, Some(step)) => tabs.step(step),
                _ => return Err(err("invalid_params", "tab needs index or step, not both")),
            }
        }
        "pin" => {
            let p: PinParams = parse(params)?;
            let index = p.index.unwrap_or(tabs.active());
            if tabs.set_pinned(index, p.pinned).is_none() {
                return Err(no_tab(index, tabs));
            }
        }
        "rename" => {
            let p: RenameParams = parse(params)?;
            let index = p.index.unwrap_or(tabs.active());
            if index >= tabs.len() {
                return Err(no_tab(index, tabs));
            }
            if !tabs.rename(index, &p.title) {
                return Err(err(
                    "invalid_params",
                    "rename needs a title that is not empty",
                ));
            }
        }
        "close_tab" => {
            let p: CloseParams = parse(params)?;
            let index = p.index.unwrap_or(tabs.active());
            if !tabs.close(index) {
                return Err(no_tab(index, tabs));
            }
        }
        "quit" => tabs.should_quit = true,
        _ => return Err(err("unknown_method", format!("unknown method '{method}'"))),
    }
    Ok(tab_list(tabs))
}

/// The file is read here, on the UI thread: a result of a few hundred MB takes about
/// a second, well inside the client's timeout.
fn open(tabs: &mut Tabs, p: OpenParams) -> Result<(), Error> {
    if !std::path::Path::new(&p.path).is_absolute() {
        return Err(err(
            "invalid_params",
            format!("open needs an absolute path (got '{}')", p.path),
        ));
    }
    let df = crate::load_dataframe(&p.path, None)
        .map_err(|e| err("failed", format!("cannot open {}: {e}", p.path)))?;
    let mut app = App::new(df, p.path.clone(), tabs.theme());
    // Every table opens fitted (a `fit` field from older callers is ignored).
    app.autofit_all_columns();
    app.partial = p.partial;
    app.title = crate::tabs::given_title(p.title.as_deref());
    let title = app
        .title
        .clone()
        .unwrap_or_else(|| crate::tabs::title_of(&p.path));
    tabs.open(app, title, p.at)
        .map(drop)
        .map_err(|message| err("failed", message))
}

fn tab_list(tabs: &Tabs) -> Value {
    let list: Vec<Value> = tabs
        .tabs()
        .iter()
        .enumerate()
        .map(|(index, tab)| {
            json!({
                "index": index,
                "title": tab.title,
                "file": tab.app.file_path,
                "pinned": tab.pinned,
                "at": tab.at,
                "rows": tab.app.view.height(),
                "partial": tab.app.partial,
            })
        })
        .collect();
    json!({ "active": tabs.active(), "tabs": list })
}

fn dispatch(app: &mut App, method: &str, params: Value, typing: bool) -> Result<Value, Error> {
    let unknown = || {
        err(
            "unknown_method",
            format!(
                "unknown method '{method}'; methods: {}, {}",
                METHODS.join(", "),
                TAB_METHODS.join(", ")
            ),
        )
    };
    if !METHODS.contains(&method) {
        return Err(unknown());
    }
    // A half-typed prompt would be applied along with our change, or wiped by it.
    if !matches!(method, "state" | "rows" | "export" | "keys") && typing {
        return Err(busy());
    }
    let done = match method {
        "state" => return Ok(state(app)),
        "rows" => return rows(app, parse(params)?),
        "export" => return export(app, parse(params)?),
        "keys" => return keys(app, parse(params)?),
        "close" => close_map(app, parse(params)?)?,
        "filter" => filter(app, parse(params)?)?,
        "clear_filters" => {
            app.filter.filters.clear();
            app.update_filter();
            "clear filters".to_string()
        }
        "sort" => sort(app, parse(params)?)?,
        "goto" => goto(app, parse(params)?)?,
        _ => return Err(unknown()),
    };
    app.status = Some(format!(" ✓ ctl: {done} "));
    Ok(state(app))
}

fn busy() -> Error {
    err("busy", "the user is typing in a prompt; retry shortly")
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, Error> {
    serde_json::from_value(params).map_err(|e| err("invalid_params", e.to_string()))
}

/// Index of `name` in what is on screen — the key path resolves columns the same way.
fn column(app: &App, name: &str) -> Result<usize, Error> {
    app.headers.iter().position(|h| h == name).ok_or_else(|| {
        err(
            "unknown_column",
            format!("no column '{name}'; columns: {}", app.headers.join(", ")),
        )
    })
}

/// The column a request that acts on it names: a column of the table, or a key of one
/// of its maps by its path (`details.total`, `details.shipping.method`,
/// `details["gift wrap"]`), made when it is not yet a column, whether or not the key is
/// shown. A key column of a closed map is shown beside the map, as a pick on the map
/// does; the cursor stays where it is.
fn target(app: &mut App, name: &str) -> Result<usize, Error> {
    if app.groupby.active && !app.headers.iter().any(|h| h == name) {
        // A key of a map, by its path or as a column made from it, is not in the groups.
        let of_a_map = app.is_key_column(name)
            || crate::maps::split_path(name).iter().any(|(map, _)| {
                app.groupby.saved_headers.contains(map) || app.key_columns.contains_key(map)
            });
        if of_a_map {
            return Err(grouped());
        }
    }
    if let Some(col) = app.headers.iter().position(|h| h == name) {
        let open = app.maps.folders.iter().any(|f| f.map == name);
        if app.layout.folded.contains(&col) && app.is_key_column(name) && !open {
            app.show_key_column(col);
        }
        return Ok(col);
    }
    for (map, path) in crate::maps::split_path(name) {
        if let Some(col) = app.headers.iter().position(|h| *h == map) {
            return app.key_path_column(col, &path).map_err(path_error);
        }
    }
    column(app, name)
}

/// A key path that names nothing, as the API's error.
fn path_error(miss: crate::maps::fold::PathMiss) -> Error {
    use crate::maps::fold::PathMiss;
    match miss {
        PathMiss::Reading(map) => err("busy", format!("{map} is being read; retry in a second")),
        PathMiss::NotAMap(name) => err("not_a_map", format!("column '{name}' holds no maps")),
        PathMiss::NoKey(name) => err(
            "no_such_key",
            format!("no row of its map has the key {name}; keys lists them"),
        ),
        PathMiss::Grouped => grouped(),
    }
}

/// A map method or a key path on a grouped table: the maps are in its rows, not in
/// its groups.
fn grouped() -> Error {
    err(
        "grouped",
        "the table is grouped: its maps and their keys are in the rows, not in the groups; ungroup first (q in the viewer)",
    )
}

/// Why a column is not a map, as the API's error: a list says how it opens.
fn not_a_map(app: &App, col: usize) -> Error {
    let name = &app.headers[col];
    if app.list_form(col).is_some() {
        err(
            "not_a_map",
            format!("column '{name}' holds lists, not maps: long opens it as rows"),
        )
    } else {
        err("not_a_map", format!("column '{name}' holds no maps"))
    }
}

/// The map column `col` read, or the error that says it is not yet: `busy` while a map
/// is being read off the screen's thread.
fn read_map(
    app: &mut App,
    col: usize,
) -> Result<std::sync::Arc<crate::maps::read::MapRead>, Error> {
    if !app.is_map_column(col) {
        return Err(not_a_map(app, col));
    }
    app.map_read(col, crate::maps::Then::List)
        .ok_or_else(|| match &app.maps.job {
            Some(job) => err(
                "busy",
                format!("{} is being read; retry in a second", job.name),
            ),
            None => not_a_map(app, col),
        })
}

#[derive(Deserialize)]
struct KeysParams {
    column: String,
    limit: Option<usize>,
}

/// `keys`: the keys of a map column (or of a key holding maps, by its path, made or
/// not) over the rows of the view, as the key list counts them. Reads, changes nothing.
fn keys(app: &mut App, p: KeysParams) -> Result<Value, Error> {
    if app.groupby.active {
        return Err(grouped());
    }
    let limit = p.limit.unwrap_or(200);
    let (name, summary, by_data) = match app.headers.iter().position(|h| *h == p.column) {
        Some(col) => {
            let read = read_map(app, col)?;
            let summary = app
                .map_summary(col)
                .ok_or_else(|| err("failed", format!("{} could not be counted", p.column)))?;
            (p.column.clone(), summary, read.by_data)
        }
        None => {
            let (map, path) = crate::maps::split_path(&p.column)
                .into_iter()
                .find(|(map, _)| app.headers.contains(map))
                .ok_or_else(|| column(app, &p.column).err().unwrap_or_else(busy))?;
            let map_col = app.headers.iter().position(|h| *h == map).unwrap_or(0);
            let name = app.key_path_name(map_col, &path).map_err(path_error)?;
            let (summary, by_data) = app
                .key_summary(&name)
                .ok_or_else(|| err("not_a_map", format!("key {name} holds no maps")))?;
            (name, summary, by_data)
        }
    };
    let parent = app.parent_of(&name);
    let keys: Vec<Value> = summary
        .keys
        .iter()
        .take(limit)
        .map(|k| {
            let column = app.key_column_name(&parent, &k.key);
            let shown = app
                .headers
                .iter()
                .position(|h| *h == column)
                .is_some_and(|c| app.layout.position(c).is_some());
            let share = if summary.rows == 0 {
                0.0
            } else {
                (k.rows as f64 / summary.rows as f64 * 10_000.0).round() / 10_000.0
            };
            json!({
                "key": k.key,
                "column": column,
                "shown": shown,
                "rows": k.rows,
                "share": share,
                "type": k.kind.word(),
            })
        })
        .collect();
    Ok(json!({
        "column": name,
        "rows": summary.rows,
        "maps": summary.maps,
        "by_data": by_data,
        "open": app.maps.folders.iter().any(|f| f.map == name),
        "total_keys": summary.keys.len(),
        "keys": keys,
    }))
}

#[derive(Deserialize)]
struct OpenMapParams {
    column: String,
    #[serde(default)]
    keys: Vec<String>,
}

/// `open` with a column: opens the map as `(` does, or as the columns of the keys named.
fn open_map(app: &mut App, p: OpenMapParams, typing: bool) -> Result<Value, Error> {
    if typing {
        return Err(busy());
    }
    if app.groupby.active {
        return Err(grouped());
    }
    let col = target(app, &p.column)?;
    let name = app.headers[col].clone();
    if app.maps.folders.iter().any(|f| f.map == name) {
        return Err(err(
            "already_open",
            format!("{name} is open already: close it first"),
        ));
    }
    let read = read_map(app, col)?;
    let mut wanted: Vec<String> = Vec::new();
    for key in p.keys {
        if !wanted.contains(&key) {
            wanted.push(key);
        }
    }
    let done = if wanted.is_empty() {
        if read.by_data {
            return Err(err(
                "keyed_by_data",
                format!(
                    "{name} has {} keys, keyed by data: long opens it as rows, or name the keys to open",
                    read.keys.len()
                ),
            ));
        }
        app.open_map(col);
        format!("open {name}")
    } else {
        let missing: Vec<&String> = wanted
            .iter()
            .filter(|k| !read.keys.iter().any(|(key, _)| key == *k))
            .collect();
        if !missing.is_empty() {
            let names: Vec<String> = missing
                .iter()
                .map(|k| crate::maps::key_name(&app.parent_of(&name), k))
                .collect();
            return Err(err(
                "no_such_key",
                format!("no row of {name} has {}; keys lists them", names.join(", ")),
            ));
        }
        app.open_keys(col, &wanted);
        format!("open {name} {}", wanted.join(", "))
    };
    if let Some(failed) = app.status.as_deref().filter(|s| s.contains('✗')) {
        return Err(err("failed", failed.trim().trim_start_matches("✗ ")));
    }
    app.status = Some(format!(" ✓ ctl: {done} "));
    Ok(state(app))
}

/// The params of a request about one column (`close`, `long`).
#[derive(Deserialize)]
struct ColumnParams {
    column: String,
}

/// `close`: closes the open map named, or the one a key column named belongs to, as `)`
/// does on one of its key columns: a nested map alone, the outer map with every map
/// open inside it.
fn close_map(app: &mut App, p: ColumnParams) -> Result<String, Error> {
    if app.groupby.active {
        return Err(grouped());
    }
    let Some(col) = app.headers.iter().position(|h| *h == p.column) else {
        let made = crate::maps::split_path(&p.column)
            .iter()
            .any(|(map, _)| app.headers.contains(map));
        return Err(if made {
            err(
                "not_open",
                format!("{} is not a column: no map of it is open", p.column),
            )
        } else {
            column(app, &p.column).err().unwrap_or_else(busy)
        });
    };
    let name = app.headers[col].clone();
    let key_of = |folders: &[crate::maps::Folder]| {
        folders
            .iter()
            .rev()
            .find(|f| f.map == name)
            .and_then(|f| f.columns.first().cloned())
    };
    // An open map is closed by its own key column first: a nested map that is also a
    // key column of the map around it closes alone.
    let key = key_of(&app.maps.folders).or_else(|| {
        app.maps
            .folders
            .iter()
            .any(|f| f.columns.contains(&name))
            .then(|| name.clone())
    });
    let Some(key) = key else {
        return Err(if app.is_map_column(col) || app.is_key_column(&name) {
            err("not_open", format!("{name} is not open"))
        } else {
            not_a_map(app, col)
        });
    };
    let Some(at) = app.headers.iter().position(|h| *h == key) else {
        return Err(err("failed", format!("{key} is gone")));
    };
    let cursor = app.state.selected_column();
    app.close_map(at);
    // `)` puts the cursor on the map; a request leaves it where it was, when it is drawn.
    if let Some(c) = cursor.filter(|&c| app.layout.position(c).is_some()) {
        app.state.select_column(Some(c));
    }
    Ok(format!("close {name}"))
}

/// `long`: the rows view of a map or a list (`L`), in a new tab right after the active
/// one; the reply says its index, title and rows, with the tabs.
fn long(tabs: &mut Tabs, p: ColumnParams) -> Result<Value, Error> {
    if tabs.is_typing() {
        return Err(busy());
    }
    if tabs.app().groupby.active {
        return Err(grouped());
    }
    let col = target(tabs.app(), &p.column)?;
    if tabs.len() >= crate::tabs::MAX_TABS {
        return Err(err(
            "failed",
            format!("{} tabs are open: close one first", crate::tabs::MAX_TABS),
        ));
    }
    let app = tabs.app();
    if !app.is_map_column(col) && app.list_form(col).is_none() {
        let name = &app.headers[col];
        return Err(err(
            "not_a_map",
            format!("column '{name}' holds neither maps nor lists"),
        ));
    }
    let new = app.rows_tab(col).map_err(|why| err("failed", why))?;
    // A key column made for it is a step of the source, apart from the new tab.
    app.checkpoint();
    tabs.open_rows(new);
    let index = tabs.active();
    let mut reply = tab_list(tabs);
    reply["index"] = json!(index);
    reply["title"] = json!(tabs.tabs()[index].title);
    reply["rows"] = json!(tabs.tabs()[index].app.view.height());
    Ok(reply)
}

/// A key column's map and path, from the map column of the table (or the column it was
/// made from in a rows tab's source).
fn key_path(app: &App, name: &str) -> Option<(String, Vec<String>)> {
    if let Some(crate::maps::Carried {
        origin: crate::maps::Origin::Key { map, path },
        ..
    }) = app.carried.get(name)
    {
        return Some((map.clone(), path.clone()));
    }
    let mut path = Vec::new();
    let mut at = name;
    while let Some((parent, key)) = app.key_columns.get(at) {
        path.insert(0, key.clone());
        at = parent;
    }
    (!path.is_empty()).then(|| (at.to_string(), path))
}

fn state(app: &App) -> Value {
    let columns: Vec<Value> = app
        .headers
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let dtype = app.view.column(h).map(|c| c.dtype().to_string());
            let mut column = json!({ "name": h, "dtype": dtype.unwrap_or_default() });
            // What a column made from a map is, and which columns hold maps or lists.
            if let Some((map, path)) = key_path(app, h) {
                column["map"] = json!(map);
                column["path"] = json!(path);
            } else if let Some((map, _)) = app.maps.rest.get(h) {
                column["rest_of"] = json!(map);
            }
            if !app.groupby.active {
                if app.is_map_column(i) {
                    column["holds"] = json!("maps");
                } else if app.list_form(i).is_some() {
                    column["holds"] = json!("lists");
                }
            }
            column
        })
        .collect();
    let open_maps: Vec<Value> = app
        .maps
        .folders
        .iter()
        .map(|f| json!({ "map": f.map, "columns": f.columns }))
        .collect();
    let filters: Vec<Value> = app
        .filter
        .filters
        .iter()
        .map(|(c, q)| json!({ "column": c, "query": q }))
        .collect();
    let sorts: Vec<Value> = app
        .sort
        .sorts
        .iter()
        .map(|(i, d)| {
            let dir = match d {
                SortDirection::Ascending => "asc",
                SortDirection::Descending => "desc",
            };
            json!({ "column": app.headers.get(*i), "direction": dir })
        })
        .collect();
    // `columns` lists every column; these say which are not drawn and which stay left.
    // A folded column is a map open as its key columns, or a key column of a closed map.
    let hidden: Vec<&String> = app
        .layout
        .hidden_shown()
        .into_iter()
        .filter_map(|c| app.headers.get(c))
        .collect();
    let mut folded: Vec<usize> = app.layout.folded.iter().copied().collect();
    folded.sort_unstable();
    let folded: Vec<&String> = folded
        .into_iter()
        .filter_map(|c| app.headers.get(c))
        .collect();
    let pinned: Vec<&String> = app
        .layout
        .pinned
        .iter()
        .filter_map(|&c| app.headers.get(c))
        .collect();
    let cursor = (app.view.height() > 0).then(|| {
        json!({
            "row": app.state.selected().unwrap_or(0),
            "column": app.headers.get(app.state.selected_column().unwrap_or(0)),
        })
    });
    json!({
        "file": app.file_path,
        "mode": format!("{:?}", app.mode),
        "rows": app.view.height(),
        "total_rows": app.df.height(),
        "partial": app.partial,
        "columns": columns,
        "filters": filters,
        "sorts": sorts,
        "hidden": hidden,
        "folded": folded,
        "pinned": pinned,
        "open_maps": open_maps,
        "grouped": app.groupby.active,
        "cursor": cursor,
    })
}

/// Values are cast to text the way the table renders them, so they match the screen.
/// Numbers and booleans go back to JSON numbers and booleans; decimals, dates and the
/// rest stay strings, so no precision is lost. Not polars' `JsonWriter`: it `todo!()`s
/// on dtypes such as Time, which would take the UI thread down.
fn rows(app: &App, p: RowsParams) -> Result<Value, Error> {
    let limit = p.limit.unwrap_or(50);
    if limit > MAX_ROWS {
        return Err(err(
            "invalid_params",
            format!("limit {limit} is over {MAX_ROWS}; export the view and read the file"),
        ));
    }
    let total = app.view.height();
    let page = app.view.slice(p.offset.min(total) as i64, limit);
    let cols: Vec<(bool, Option<Series>)> = page
        .get_columns()
        .iter()
        .map(|c| {
            let s = c.as_materialized_series();
            let raw = s.dtype().is_primitive_numeric() || s.dtype().is_bool();
            (raw, s.cast(&DataType::String).ok())
        })
        .collect();
    let rows: Vec<Vec<Value>> = (0..page.height())
        .map(|r| {
            cols.iter()
                .map(
                    |(raw, s)| match s.as_ref().and_then(|s| s.str().ok()?.get(r)) {
                        None => Value::Null,
                        // NaN and inf are not JSON numbers; they stay text.
                        Some(t) if *raw => serde_json::from_str(t).unwrap_or_else(|_| t.into()),
                        Some(t) => t.into(),
                    },
                )
                .collect()
        })
        .collect();
    Ok(json!({ "offset": p.offset, "total": total, "columns": app.headers, "rows": rows }))
}

fn filter(app: &mut App, p: FilterParams) -> Result<String, Error> {
    let col = target(app, &p.column)?;
    let name = app.headers[col].clone();
    app.add_filter(&name, &p.query)
        .map_err(|e| err("invalid_filter", format!("{e}; see cuadro ctl --help")))?;
    Ok(format!("filter {name} {}", p.query))
}

/// The direction changes in place, so a re-sorted column keeps its priority.
fn sort(app: &mut App, p: SortParams) -> Result<String, Error> {
    let idx = target(app, &p.column)?;
    let dir = match p.direction {
        Direction::Asc => Some(SortDirection::Ascending),
        Direction::Desc => Some(SortDirection::Descending),
        Direction::None => None,
    };
    let sorts = &mut app.sort.sorts;
    match (sorts.iter().position(|(c, _)| *c == idx), dir) {
        (Some(i), Some(d)) => sorts[i].1 = d,
        (Some(i), None) => {
            sorts.remove(i);
        }
        (None, Some(d)) => sorts.push((idx, d)),
        (None, None) => {}
    }
    app.update_filter();
    let name = match p.direction {
        Direction::Asc => "asc",
        Direction::Desc => "desc",
        Direction::None => "none",
    };
    Ok(format!("sort {} {name}", app.headers[idx]))
}

fn goto(app: &mut App, p: GotoParams) -> Result<String, Error> {
    if p.row.is_none() && p.column.is_none() {
        return Err(err("invalid_params", "goto needs row, column or both"));
    }
    let col = p.column.as_deref().map(|c| target(app, c)).transpose()?;
    if let Some(c) = col.filter(|c| app.layout.folded.contains(c)) {
        let open = app.maps.folders.iter().find(|f| f.map == app.headers[c]);
        let why = match open.and_then(|f| f.columns.first()) {
            Some(key) => format!("it is open as its key columns, such as '{key}'"),
            None => "it is a key of a map that is closed".to_string(),
        };
        return Err(err(
            "folded",
            format!("column '{}' is not drawn: {why}", app.headers[c]),
        ));
    }
    let height = app.view.height();
    if let Some(row) = p.row.filter(|&r| r >= height) {
        return Err(err(
            "out_of_range",
            format!("row {row} is past the end; the view has {height} rows"),
        ));
    }
    if let Some(row) = p.row {
        app.state.select(Some(row));
    }
    if let Some(c) = col {
        // Going to a hidden column shows it, as the column inspector does.
        app.show_column(c);
        app.state.select_column(Some(c));
    }
    let c = app.state.selected_column().unwrap_or(0);
    Ok(format!(
        "goto row {} {}",
        app.state.selected().unwrap_or(0),
        app.headers.get(c).map_or("", |h| h.as_str())
    ))
}

/// Relative paths are refused: they would resolve against cuadro's working
/// directory, not the agent's.
fn export(app: &mut App, p: ExportParams) -> Result<Value, Error> {
    let path = crate::export::resolve_path(&p.path)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            err(
                "invalid_params",
                format!("export needs an absolute path (got '{}')", p.path),
            )
        })?;
    let rows = app.view.height();
    crate::export::write_csv(&mut app.view, &path).map_err(|e| err("failed", e.to_string()))?;
    app.status = Some(format!(" ✓ ctl: wrote {rows} rows → {} ", path.display()));
    Ok(json!({ "path": path, "rows": rows }))
}

/// Removes the socket file when dropped, so a clean exit leaves nothing behind.
#[cfg_attr(not(unix), allow(dead_code))]
pub struct Socket(PathBuf);

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(unix)]
fn socket_dir() -> Option<PathBuf> {
    dirs::runtime_dir()
        .or_else(dirs::cache_dir)
        .map(|d| d.join("cuadro"))
}

/// The socket a viewer started with `--socket-name NAME` listens on. The name is a
/// file name in cuadro's own socket folder, never a path: that folder is the one
/// whose permissions protect the socket.
pub fn named_socket(name: &str) -> Result<PathBuf, String> {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !name.starts_with('.');
    if !plain {
        return Err(format!(
            "--socket-name takes letters, digits, '-', '_' and '.' (got '{name}')"
        ));
    }
    #[cfg(unix)]
    let dir = socket_dir();
    #[cfg(not(unix))]
    let dir: Option<PathBuf> = None;
    dir.map(|d| d.join(format!("{name}.sock")))
        .ok_or_else(|| "no runtime or cache directory".to_string())
}

/// Open this process's socket and answer it on background threads. Keep the returned
/// guard alive for as long as the TUI runs. The socket is `<pid>.sock`, or
/// `<name>.sock` so that whoever starts the viewer knows where to reach it.
#[cfg(unix)]
pub fn listen(tx: Sender<Request>, name: Option<&str>) -> io::Result<Socket> {
    let path = match name {
        Some(name) => named_socket(name).map_err(io::Error::other)?,
        None => socket_dir()
            .ok_or_else(|| io::Error::other("no runtime or cache directory"))?
            .join(format!("{}.sock", std::process::id())),
    };
    unix::bind(path, tx)
}

#[cfg(not(unix))]
pub fn listen(_tx: Sender<Request>, _name: Option<&str>) -> io::Result<Socket> {
    Err(io::ErrorKind::Unsupported.into())
}

/// `cuadro ctl <method> [params]`: send one request, print the reply. Returns the
/// process exit code.
pub fn run_client(method: &str, params: Option<&str>, socket: Option<PathBuf>) -> i32 {
    match call(method, params, socket) {
        Ok(reply) if reply.get("error").is_some() => {
            eprintln!("{}", reply["error"]);
            1
        }
        Ok(reply) => {
            println!("{}", reply["result"]);
            0
        }
        Err(message) => {
            eprintln!("cuadro ctl: {message}");
            1
        }
    }
}

#[cfg(unix)]
fn call(method: &str, params: Option<&str>, socket: Option<PathBuf>) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let params: Value = match params {
        Some(p) => serde_json::from_str(p).map_err(|e| format!("PARAMS_JSON is not JSON: {e}"))?,
        None => json!({}),
    };
    let stream = match socket.or_else(|| std::env::var_os("CUADRO_SOCKET").map(PathBuf::from)) {
        Some(path) => UnixStream::connect(&path)
            .map_err(|e| format!("cannot connect to {}: {e}", path.display()))?,
        None => unix::discover(&socket_dir().ok_or("no runtime or cache directory")?)?,
    };
    // Opening a large file happens on the UI thread, so a reply can take a while.
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let request = json!({ "id": 1, "method": method, "params": params });
    writeln!(&stream, "{request}").map_err(|e| format!("send failed: {e}"))?;
    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .map_err(|e| format!("no reply: {e}"))?;
    serde_json::from_str(&line).map_err(|e| format!("bad reply: {e}"))
}

#[cfg(not(unix))]
fn call(_: &str, _: Option<&str>, _: Option<PathBuf>) -> Result<Value, String> {
    Err("needs Unix sockets, which this platform does not have".into())
}

#[cfg(unix)]
mod unix {
    use super::{Request, Socket};
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Sender};

    pub fn bind(path: PathBuf, tx: Sender<Request>) -> io::Result<Socket> {
        let dir = path.parent().unwrap_or(Path::new("."));
        // The 0700 directory is the real protection: `export` writes files.
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        // A file with our pid is left over from a dead process that had it before.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        let socket = Socket(path);
        std::fs::set_permissions(&socket.0, std::fs::Permissions::from_mode(0o600))?;
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || connection(stream, tx));
            }
        });
        Ok(socket)
    }

    /// Relay each line to the UI thread and write its reply back, until either side goes.
    fn connection(stream: UnixStream, tx: Sender<Request>) {
        for line in BufReader::new(&stream).lines() {
            let Ok(line) = line else { return };
            if line.trim().is_empty() {
                continue;
            }
            let (reply_tx, reply_rx) = mpsc::channel();
            if tx.send((line, reply_tx)).is_err() {
                return;
            }
            let Ok(reply) = reply_rx.recv() else { return };
            if writeln!(&stream, "{reply}").is_err() {
                return;
            }
        }
    }

    /// The one live socket in `dir`. A socket that refuses the connection belongs to a
    /// cuadro that was killed, and is deleted on the way.
    pub fn discover(dir: &Path) -> Result<UnixStream, String> {
        let mut live = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension() != Some("sock".as_ref()) {
                continue;
            }
            match UnixStream::connect(&path) {
                Ok(stream) => live.push((path, stream)),
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                    let _ = std::fs::remove_file(&path);
                }
                Err(_) => {}
            }
        }
        match live.len() {
            0 => Err("no running cuadro found".into()),
            1 => Ok(live.remove(0).1),
            _ => Err(format!(
                "{} cuadro sessions are running; pick one with --socket:\n{}",
                live.len(),
                live.iter()
                    .map(|(p, _)| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Mode;

    fn make_app() -> App {
        let d = Series::new("d".into(), &[19000i32, 19001, 19002])
            .cast(&DataType::Date)
            .unwrap();
        let mut df = df! {
            "dept" => ["eng", "eng", "hr"],
            "sal"  => [Some(100i64), None, Some(150)],
            "ok"   => [true, false, true],
        }
        .unwrap();
        df.with_column(d).unwrap();
        App::new(df, "test.csv".to_string(), crate::theme::default_theme())
    }

    fn call(app: &mut App, method: &str, params: Value) -> Value {
        let line = json!({ "id": 7, "method": method, "params": params }).to_string();
        serde_json::from_str(&respond(app, &line)).unwrap()
    }

    fn code(reply: &Value) -> &str {
        reply["error"]["code"].as_str().unwrap_or("")
    }

    #[test]
    fn malformed_json_is_a_parse_error_with_a_null_id() {
        let reply: Value = serde_json::from_str(&respond(&mut make_app(), "{nope")).unwrap();
        assert_eq!(code(&reply), "parse_error");
        assert!(reply["id"].is_null());
    }

    #[test]
    fn state_names_hidden_and_pinned_columns_and_goto_shows_a_hidden_one() {
        let mut app = make_app();
        app.hide_column(1);
        app.toggle_pin(2);
        let s = call(&mut app, "state", json!({}));
        assert_eq!(s["result"]["hidden"], json!(["sal"]));
        assert_eq!(s["result"]["pinned"], json!(["ok"]));
        // Every column is still listed, and rows still carry every column.
        assert_eq!(s["result"]["columns"].as_array().unwrap().len(), 4);
        let r = call(&mut app, "rows", json!({}));
        assert_eq!(r["result"]["columns"], json!(["dept", "sal", "ok", "d"]));
        call(&mut app, "goto", json!({ "column": "sal" }));
        assert!(app.layout.hidden.is_empty());
        assert_eq!(app.state.selected_column(), Some(1));
    }

    #[test]
    fn unknown_method_echoes_the_id_and_lists_every_method() {
        let reply = call(&mut make_app(), "nope", json!({}));
        assert_eq!(code(&reply), "unknown_method");
        assert_eq!(reply["id"], 7);
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(METHODS.iter().all(|m| message.contains(m)), "{message}");
    }

    #[test]
    fn every_method_is_documented_and_dispatched() {
        for method in METHODS {
            assert!(HELP.contains(method), "{method} missing from HELP");
            let reply = call(&mut make_app(), method, json!({}));
            assert_ne!(code(&reply), "unknown_method", "{method}");
        }
    }

    fn make_tabs() -> Tabs {
        Tabs::new(make_app(), "test".to_string(), None)
    }

    fn tab_call(tabs: &mut Tabs, method: &str, params: Value) -> Value {
        let line = json!({ "id": 7, "method": method, "params": params }).to_string();
        serde_json::from_str(&respond_tabs(tabs, &line)).unwrap()
    }

    /// A made-up CSV in a folder that lives as long as the returned guard.
    fn csv(name: &str, body: &str) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, body).unwrap();
        (dir, path.to_string_lossy().into_owned())
    }

    #[test]
    fn every_tab_method_is_documented_and_dispatched() {
        for method in TAB_METHODS {
            assert!(HELP.contains(method), "{method} missing from HELP");
            let reply = tab_call(&mut make_tabs(), method, json!({}));
            assert_ne!(code(&reply), "unknown_method", "{method}");
        }
    }

    #[test]
    fn table_methods_reach_the_active_tab() {
        let mut tabs = make_tabs();
        let reply = tab_call(
            &mut tabs,
            "filter",
            json!({"column": "dept", "query": "= hr"}),
        );
        assert_eq!(reply["result"]["rows"], 1);
        assert_eq!(tab_call(&mut tabs, "state", json!({}))["result"]["rows"], 1);
    }

    #[test]
    fn open_and_rename_take_the_control_characters_out_of_a_title() {
        let (_dir, path) = csv("orders.csv", "id,city\n1,Rome\n2,Oslo\n");
        let mut tabs = make_tabs();
        let title = "ab\ncd\tef\u{1b}[31mred";
        let reply = tab_call(&mut tabs, "open", json!({"path": path, "title": title}));
        assert_eq!(reply["result"]["tabs"][0]["title"], "abcdef[31mred");
        assert_eq!(tabs.app().title.as_deref(), Some("abcdef[31mred"));
        // Nothing but control characters: the file names the tab, as with no title.
        let reply = tab_call(&mut tabs, "open", json!({"path": path, "title": "\n\t"}));
        assert_eq!(reply["result"]["tabs"][0]["title"], "orders.csv");
        assert_eq!(tabs.app().title, None);
        let reply = tab_call(&mut tabs, "rename", json!({"title": "r7\t· buyers\n"}));
        assert_eq!(reply["result"]["tabs"][0]["title"], "r7· buyers");
        assert_eq!(tabs.app().title.as_deref(), Some("r7· buyers"));
    }

    #[test]
    fn open_replaces_the_live_tab_and_keeps_a_pinned_one() {
        let (_dir, path) = csv("orders.csv", "id,city\n1,Rome\n2,Oslo\n");
        let mut tabs = make_tabs();
        let reply = tab_call(&mut tabs, "open", json!({"path": path, "title": "orders"}));
        let list = &reply["result"];
        assert_eq!(list["active"], 0);
        assert_eq!(list["tabs"].as_array().unwrap().len(), 1);
        assert_eq!(list["tabs"][0]["title"], "orders");
        assert_eq!(list["tabs"][0]["rows"], 2);
        assert_eq!(list["tabs"][0]["file"], path);
        // The table's frame shows the title given, not the path.
        assert_eq!(tabs.app().title.as_deref(), Some("orders"));

        tab_call(&mut tabs, "pin", json!({}));
        let reply = tab_call(
            &mut tabs,
            "open",
            json!({"path": path, "at": "10:00:05", "fit": true}),
        );
        let list = &reply["result"];
        assert_eq!(list["active"], 1);
        assert_eq!(list["tabs"][0]["pinned"], true);
        assert_eq!(list["tabs"][1]["pinned"], false);
        assert_eq!(
            list["tabs"][1]["title"], "orders.csv",
            "the file name when untitled"
        );
        assert_eq!(list["tabs"][1]["at"], "10:00:05");
        // Untitled, the frame shows the file as before.
        assert_eq!(tabs.app().title, None);
        tab_call(&mut tabs, "rename", json!({"title": "late orders"}));
        assert_eq!(tabs.app().title.as_deref(), Some("late orders"));
    }

    #[test]
    fn a_result_sent_as_partial_says_so_and_a_new_one_starts_its_own_history() {
        let (_dir, path) = csv("orders.csv", "id,city\n1,Rome\n2,Oslo\n3,Rome\n");
        let mut tabs = make_tabs();
        assert_eq!(
            tab_call(&mut tabs, "state", json!({}))["result"]["partial"],
            false
        );
        let reply = tab_call(&mut tabs, "open", json!({"path": path, "partial": true}));
        assert_eq!(reply["result"]["tabs"][0]["partial"], true);
        assert_eq!(
            tab_call(&mut tabs, "state", json!({}))["result"]["partial"],
            true
        );
        // A change from ctl is a step the user can take back, as serve_tabs records it.
        tab_call(
            &mut tabs,
            "filter",
            json!({"column": "city", "query": "= Rome"}),
        );
        tabs.app().checkpoint();
        tabs.app().undo();
        assert_eq!(
            tabs.app().status.as_deref(),
            Some(" ✓ undid: filter city = Rome ")
        );
        assert_eq!(tabs.app().view.height(), 3);
        // The next result replaces it: not partial unless it says so, and nothing to undo.
        let reply = tab_call(&mut tabs, "open", json!({"path": path}));
        assert_eq!(reply["result"]["tabs"][0]["partial"], false);
        tabs.app().undo();
        assert_eq!(tabs.app().status.as_deref(), Some(" ✗ Nothing to undo "));
    }

    #[test]
    fn open_refuses_a_relative_path_and_reports_a_file_it_cannot_read() {
        let mut tabs = make_tabs();
        let reply = tab_call(&mut tabs, "open", json!({"path": "orders.csv"}));
        assert_eq!(code(&reply), "invalid_params");
        let reply = tab_call(
            &mut tabs,
            "open",
            json!({"path": "/nonexistent/orders.csv"}),
        );
        assert_eq!(code(&reply), "failed");
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.app().file_path, "test.csv", "the tab is untouched");
    }

    #[test]
    fn tab_selects_by_index_or_step() {
        let (_dir, path) = csv("b.csv", "x\n1\n");
        let mut tabs = make_tabs();
        tab_call(&mut tabs, "pin", json!({"index": 0, "pinned": true}));
        tab_call(&mut tabs, "open", json!({"path": path}));
        assert_eq!(
            tab_call(&mut tabs, "tab", json!({"index": 0}))["result"]["active"],
            0
        );
        assert_eq!(
            tab_call(&mut tabs, "tab", json!({"step": 1}))["result"]["active"],
            1
        );
        assert_eq!(
            tab_call(&mut tabs, "tab", json!({"step": 1}))["result"]["active"],
            0
        );
        assert_eq!(
            code(&tab_call(&mut tabs, "tab", json!({"index": 5}))),
            "out_of_range"
        );
        assert_eq!(
            code(&tab_call(&mut tabs, "tab", json!({}))),
            "invalid_params"
        );
        let both = json!({"index": 0, "step": 1});
        assert_eq!(code(&tab_call(&mut tabs, "tab", both)), "invalid_params");
    }

    #[test]
    fn pin_flips_or_sets_and_close_tab_closes_even_a_pinned_tab() {
        let (_dir, path) = csv("b.csv", "x\n1\n");
        let mut tabs = make_tabs();
        assert_eq!(
            tab_call(&mut tabs, "pin", json!({}))["result"]["tabs"][0]["pinned"],
            true
        );
        assert_eq!(
            tab_call(&mut tabs, "pin", json!({}))["result"]["tabs"][0]["pinned"],
            false
        );
        tab_call(&mut tabs, "pin", json!({"index": 0, "pinned": true}));
        assert_eq!(
            code(&tab_call(&mut tabs, "pin", json!({"index": 3}))),
            "out_of_range"
        );
        tab_call(&mut tabs, "open", json!({"path": path}));
        let reply = tab_call(&mut tabs, "close_tab", json!({"index": 0}));
        assert_eq!(reply["result"]["tabs"].as_array().unwrap().len(), 1);
        assert_eq!(reply["result"]["tabs"][0]["title"], "b.csv");
        assert!(!tabs.should_quit);
        tab_call(&mut tabs, "close_tab", json!({}));
        assert!(tabs.should_quit, "closing the last tab quits");
    }

    #[test]
    fn rename_names_the_active_tab_or_the_one_given() {
        let (_dir, path) = csv("b.csv", "x\n1\n");
        let mut tabs = make_tabs();
        tab_call(&mut tabs, "pin", json!({}));
        tab_call(&mut tabs, "open", json!({"path": path}));
        let reply = tab_call(&mut tabs, "rename", json!({"title": "large orders"}));
        assert_eq!(reply["result"]["tabs"][1]["title"], "large orders");
        let reply = tab_call(&mut tabs, "rename", json!({"index": 0, "title": "before"}));
        assert_eq!(reply["result"]["tabs"][0]["title"], "before");
        let empty = tab_call(&mut tabs, "rename", json!({"title": "  "}));
        assert_eq!(code(&empty), "invalid_params");
        let missing = tab_call(&mut tabs, "rename", json!({"index": 9, "title": "x"}));
        assert_eq!(code(&missing), "out_of_range");
        assert_eq!(
            code(&tab_call(&mut tabs, "rename", json!({}))),
            "invalid_params"
        );
    }

    #[test]
    fn quit_closes_the_viewer() {
        let mut tabs = make_tabs();
        tab_call(&mut tabs, "quit", json!({}));
        assert!(tabs.should_quit);
    }

    #[test]
    fn a_socket_name_is_a_plain_file_name() {
        for bad in ["", "../x", "a/b", ".hidden", "a b", "é"] {
            assert!(named_socket(bad).is_err(), "{bad:?}");
        }
        #[cfg(unix)]
        {
            let path = named_socket("nvim-123").unwrap();
            assert!(path.ends_with("cuadro/nvim-123.sock"), "{path:?}");
        }
    }

    #[test]
    fn missing_null_and_empty_params_are_all_accepted() {
        let mut app = make_app();
        for line in [
            r#"{"id":1,"method":"state"}"#,
            r#"{"id":1,"method":"state","params":null}"#,
            r#"{"id":1,"method":"state","params":{}}"#,
        ] {
            let reply: Value = serde_json::from_str(&respond(&mut app, line)).unwrap();
            assert_eq!(reply["result"]["rows"], 3, "{line}");
        }
    }

    #[test]
    fn state_describes_the_view() {
        let s = &call(&mut make_app(), "state", json!({}))["result"];
        assert_eq!(s["file"], "test.csv");
        assert_eq!(s["mode"], "Normal");
        assert_eq!(s["total_rows"], 3);
        assert_eq!(s["columns"][0], json!({ "name": "dept", "dtype": "str" }));
        assert_eq!(s["columns"][3]["dtype"], "date");
        assert_eq!(s["filters"], json!([]));
        assert_eq!(s["grouped"], false);
        assert_eq!(s["cursor"], json!({ "row": 0, "column": "dept" }));
    }

    #[test]
    fn rows_keep_json_types_and_page() {
        let mut app = make_app();
        let r = &call(&mut app, "rows", json!({}))["result"];
        assert_eq!(r["total"], 3);
        assert_eq!(r["columns"], json!(["dept", "sal", "ok", "d"]));
        assert_eq!(r["rows"][0], json!(["eng", 100, true, "2022-01-08"]));
        assert_eq!(r["rows"][1][1], Value::Null);

        let r = &call(&mut app, "rows", json!({ "offset": 2, "limit": 5 }))["result"];
        assert_eq!(r["rows"].as_array().unwrap().len(), 1);
        let r = &call(&mut app, "rows", json!({ "offset": 99 }))["result"];
        assert_eq!(r["rows"], json!([]));

        let reply = call(&mut app, "rows", json!({ "limit": 1001 }));
        assert_eq!(code(&reply), "invalid_params");
    }

    #[test]
    fn view_changes_are_busy_while_the_user_types() {
        let mut app = make_app();
        app.mode = Mode::Filter;
        assert_eq!(code(&call(&mut app, "clear_filters", json!({}))), "busy");
        assert!(call(&mut app, "state", json!({}))["result"].is_object());
    }

    #[test]
    fn filter_commits_and_reports_on_the_status_bar() {
        let mut app = make_app();
        let s = &call(
            &mut app,
            "filter",
            json!({ "column": "dept", "query": "= eng" }),
        )["result"];
        assert_eq!(s["rows"], 2);
        assert_eq!(
            s["filters"][0],
            json!({ "column": "dept", "query": "= eng" })
        );
        assert!(app
            .status
            .as_deref()
            .unwrap()
            .contains("ctl: filter dept = eng"));

        // Same filter again is not stacked.
        call(
            &mut app,
            "filter",
            json!({ "column": "dept", "query": "= eng" }),
        );
        assert_eq!(app.filter.filters.len(), 1);
    }

    #[test]
    fn filter_errors_teach() {
        let mut app = make_app();
        let bad = |app: &mut App, column: &str, query: &str| {
            call(app, "filter", json!({ "column": column, "query": query }))
        };
        assert_eq!(code(&bad(&mut app, "nope", "x")), "unknown_column");
        let reply = bad(&mut app, "sal", "> abc");
        assert_eq!(code(&reply), "invalid_filter");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .ends_with("see cuadro ctl --help"));
        assert_eq!(code(&bad(&mut app, "dept", "> 5")), "invalid_filter");
        assert_eq!(code(&bad(&mut app, "dept", "(")), "invalid_filter");
        assert_eq!(code(&call(&mut app, "filter", json!({}))), "invalid_params");
        assert!(app.filter.filters.is_empty());
    }

    #[test]
    fn clear_filters_removes_them_all() {
        let mut app = make_app();
        app.add_filter("dept", "= eng").unwrap();
        let s = &call(&mut app, "clear_filters", json!({}))["result"];
        assert_eq!(s["rows"], 3);
        assert_eq!(s["filters"], json!([]));
    }

    #[test]
    fn sort_sets_changes_in_place_and_removes() {
        let mut app = make_app();
        let sort = |app: &mut App, column: &str, direction: &str| {
            call(
                app,
                "sort",
                json!({ "column": column, "direction": direction }),
            )["result"]["sorts"]
                .clone()
        };
        sort(&mut app, "dept", "asc");
        sort(&mut app, "sal", "asc");
        // dept stays the primary sort when its direction flips.
        assert_eq!(
            sort(&mut app, "dept", "desc"),
            json!([
                { "column": "dept", "direction": "desc" },
                { "column": "sal", "direction": "asc" },
            ])
        );
        assert_eq!(
            app.view.column("dept").unwrap().str().unwrap().get(0),
            Some("hr")
        );
        assert_eq!(
            sort(&mut app, "dept", "none"),
            json!([{ "column": "sal", "direction": "asc" }])
        );
        let reply = call(
            &mut app,
            "sort",
            json!({ "column": "dept", "direction": "up" }),
        );
        assert_eq!(code(&reply), "invalid_params");
    }

    #[test]
    fn goto_moves_the_cursor_or_refuses_without_moving() {
        let mut app = make_app();
        let s = &call(&mut app, "goto", json!({ "row": 2, "column": "sal" }))["result"];
        assert_eq!(s["cursor"], json!({ "row": 2, "column": "sal" }));
        let reply = call(&mut app, "goto", json!({ "row": 3, "column": "dept" }));
        assert_eq!(code(&reply), "out_of_range");
        assert_eq!(
            app.state.selected_column(),
            Some(1),
            "a refused goto must not move"
        );
        assert_eq!(code(&call(&mut app, "goto", json!({}))), "invalid_params");
    }

    #[test]
    fn goto_refuses_a_folded_column_and_state_names_it() {
        let df = df! {
            "order" => [1i64, 2],
            "details" => [r#"{"channel":"web","items":2}"#, r#"{"channel":"app","items":1}"#],
        }
        .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app.open_map(1);
        let s = &call(&mut app, "state", json!({}))["result"];
        assert_eq!(s["folded"], json!(["details"]));
        assert_eq!(s["hidden"], json!([]));
        // The open map is not drawn: the cursor does not go there.
        let reply = call(&mut app, "goto", json!({ "column": "details" }));
        assert_eq!(code(&reply), "folded");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("details.channel"));
        assert_ne!(app.state.selected_column(), Some(1));
        // Closed, its key columns are the folded ones.
        app.close_map(
            app.headers
                .iter()
                .position(|h| h == "details.items")
                .unwrap(),
        );
        let s = &call(&mut app, "state", json!({}))["result"];
        assert_eq!(s["folded"], json!(["details.channel", "details.items"]));
        // A key of the closed map is shown beside it, and the cursor goes there.
        let reply = call(&mut app, "goto", json!({ "column": "details.items" }));
        assert_eq!(reply["result"]["cursor"]["column"], "details.items");
        assert_eq!(reply["result"]["folded"], json!(["details.channel"]));
    }

    #[test]
    fn export_writes_absolute_paths_only() {
        let mut app = make_app();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("out");
        let r = &call(&mut app, "export", json!({ "path": path }))["result"];
        assert_eq!(r["rows"], 3);
        let written = PathBuf::from(r["path"].as_str().unwrap());
        assert_eq!(written, dir.path().join("out.csv"));
        assert!(std::fs::read_to_string(written)
            .unwrap()
            .starts_with("dept,sal,ok,d\n"));

        let reply = call(&mut app, "export", json!({ "path": "out.csv" }));
        assert_eq!(code(&reply), "invalid_params");
    }

    #[test]
    fn grouped_views_resolve_columns_by_what_is_on_screen() {
        let mut app = make_app();
        app.state.select_column(Some(0));
        app.toggle_groupby_key(); // dept
        app.state.select_column(Some(1));
        app.cycle_groupby_agg(); // sal → sum
        app.apply_groupby();
        let agg = app.headers[1].clone();

        let s = &call(
            &mut app,
            "filter",
            json!({ "column": agg, "query": "> 120" }),
        )["result"];
        assert_eq!(s["rows"], 1);
        assert_eq!(s["grouped"], true);
        let reply = call(
            &mut app,
            "filter",
            json!({ "column": "ok", "query": "true" }),
        );
        assert_eq!(code(&reply), "unknown_column");
    }

    #[cfg(unix)]
    #[test]
    fn a_client_reaches_a_listening_socket_and_dead_ones_are_cleaned_up() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::{UnixListener, UnixStream};

        let dir = tempfile::TempDir::new().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let socket = unix::bind(dir.path().join("1.sock"), tx).unwrap();

        // A socket nobody listens on any more: bound, then its listener dropped.
        let dead = dir.path().join("2.sock");
        drop(UnixListener::bind(&dead).unwrap());

        let stream = unix::discover(dir.path()).unwrap();
        assert!(!dead.exists(), "the dead socket should be deleted");

        // Play the UI thread on this one.
        let ui = std::thread::spawn(move || {
            let mut app = make_app();
            let (line, reply) = rx.recv().unwrap();
            reply.send(respond(&mut app, &line)).unwrap();
        });
        writeln!(&stream, r#"{{"id":3,"method":"state"}}"#).unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        ui.join().unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], 3);
        assert_eq!(reply["result"]["total_rows"], 3);

        let path = socket.0.clone();
        drop(socket);
        assert!(!path.exists(), "dropping the guard removes the socket file");
        assert!(UnixStream::connect(&path).is_err());
    }

    // --- maps: keys, open, close, long, and key paths in the other methods ---

    /// The made-up shop of the map tests, with a map keyed by product codes, a list of
    /// tags and a plain status.
    fn shop() -> App {
        let base = crate::maps::fold::tests::shop();
        let qty: Vec<String> = (0..12)
            .map(|i| {
                format!(
                    r#"{{"P-{:04}":1,"P-{:04}":2,"P-{:04}":"3"}}"#,
                    3 * i,
                    3 * i + 1,
                    3 * i + 2
                )
            })
            .collect();
        let tags: Vec<&str> = (0..12)
            .map(|i| [r#"["gift"]"#, r#"["rush","gift"]"#, "[]"][i % 3])
            .collect();
        let status: Vec<&str> = (0..12).map(|i| ["paid", "sent"][i % 2]).collect();
        let mut df = base.df.clone();
        df.with_column(Series::new("qty_by_product".into(), qty))
            .unwrap();
        df.with_column(Series::new("tags".into(), tags)).unwrap();
        df.with_column(Series::new("status".into(), status))
            .unwrap();
        let mut app = App::new(df, "orders.csv".to_string(), crate::theme::default_theme());
        app.state.select(Some(0));
        app
    }

    fn names(reply: &Value, field: &str) -> Vec<String> {
        reply["result"][field]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn drawn(app: &App) -> Vec<&str> {
        app.layout
            .display()
            .iter()
            .map(|&c| app.headers[c].as_str())
            .collect()
    }

    #[test]
    fn keys_lists_a_maps_keys_with_rows_share_and_type_and_changes_nothing() {
        let mut app = shop();
        let before = app.headers.clone();
        let r = &call(&mut app, "keys", json!({ "column": "details" }))["result"];
        assert_eq!(r["column"], "details");
        assert_eq!(r["rows"], 12);
        assert_eq!(r["by_data"], false);
        assert_eq!(r["open"], false);
        assert_eq!(r["total_keys"], 7);
        assert_eq!(
            r["keys"][0],
            json!({ "key": "channel", "column": "details.channel", "shown": false,
                    "rows": 11, "share": 0.9167, "type": "text" })
        );
        let key = |name: &str| {
            r["keys"]
                .as_array()
                .unwrap()
                .iter()
                .find(|k| k["key"] == name)
                .cloned()
                .unwrap()
        };
        assert_eq!(key("total")["type"], "number");
        assert_eq!(key("shipping")["type"], "map");
        assert_eq!(key("gift wrap")["column"], "details[\"gift wrap\"]");
        assert_eq!(key("coupon")["rows"], 1);
        // Over the rows in view.
        call(
            &mut app,
            "filter",
            json!({ "column": "status", "query": "= paid" }),
        );
        let r = &call(&mut app, "keys", json!({ "column": "details", "limit": 2 }))["result"];
        assert_eq!(r["rows"], 6);
        assert_eq!(r["keys"].as_array().unwrap().len(), 2);
        // A nested map by its path, never made a column.
        let r = &call(&mut app, "keys", json!({ "column": "details.shipping" }))["result"];
        assert_eq!(r["column"], "details.shipping");
        let found: Vec<&str> = r["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["key"].as_str().unwrap())
            .collect();
        assert_eq!(found, ["days", "method"]);
        assert_eq!(r["keys"][1]["column"], "details.shipping.method");
        assert_eq!(app.headers, before, "keys adds no column");
        // A map keyed by data says so, and still lists its keys.
        let r = &call(&mut app, "keys", json!({ "column": "qty_by_product" }))["result"];
        assert_eq!(r["by_data"], true);
        assert_eq!(r["total_keys"], 18, "the six paid orders' keys");
    }

    #[test]
    fn keys_says_why_on_a_list_a_plain_column_an_unknown_key_or_column() {
        let mut app = shop();
        let reply = call(&mut app, "keys", json!({ "column": "tags" }));
        assert_eq!(code(&reply), "not_a_map");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("long opens it as rows"));
        assert_eq!(
            code(&call(&mut app, "keys", json!({ "column": "status" }))),
            "not_a_map"
        );
        assert_eq!(
            code(&call(
                &mut app,
                "keys",
                json!({ "column": "details.total" })
            )),
            "not_a_map",
            "a key of numbers holds no maps"
        );
        let reply = call(&mut app, "keys", json!({ "column": "details.nope" }));
        assert_eq!(code(&reply), "no_such_key");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("details.nope"));
        assert_eq!(
            code(&call(&mut app, "keys", json!({ "column": "nope" }))),
            "unknown_column"
        );
        assert_eq!(code(&call(&mut app, "keys", json!({}))), "invalid_params");
    }

    #[test]
    fn open_and_close_a_map_as_the_keys_do_and_state_lists_open_maps() {
        let mut app = shop();
        let reply = call(&mut app, "open", json!({ "column": "details" }));
        let s = &reply["result"];
        assert_eq!(s["open_maps"][0]["map"], "details");
        assert!(drawn(&app).contains(&"details.total") && !drawn(&app).contains(&"details"));
        assert_eq!(app.status.as_deref(), Some(" ✓ ctl: open details "));
        // State marks each key column with its map and path, the rest column too.
        let column = |name: &str| {
            s["columns"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == name)
                .cloned()
                .unwrap()
        };
        assert_eq!(column("details.total")["map"], "details");
        assert_eq!(column("details.total")["path"], json!(["total"]));
        assert_eq!(column("details.…")["rest_of"], "details");
        assert_eq!(column("details")["holds"], "maps");
        assert_eq!(column("tags")["holds"], "lists");
        assert!(column("status").get("holds").is_none());
        assert_eq!(
            code(&call(&mut app, "open", json!({ "column": "details" }))),
            "already_open"
        );
        // Close by the map or by one of its key columns.
        let r = call(&mut app, "close", json!({ "column": "details.items" }));
        assert_eq!(r["result"]["open_maps"], json!([]));
        assert!(drawn(&app).contains(&"details"));
        assert_eq!(
            code(&call(&mut app, "close", json!({ "column": "details" }))),
            "not_open"
        );
        assert_eq!(
            code(&call(&mut app, "close", json!({ "column": "status" }))),
            "not_a_map"
        );
        assert_eq!(
            code(&call(
                &mut app,
                "close",
                json!({ "column": "details.shipping.days" })
            )),
            "not_open"
        );
        call(&mut app, "open", json!({ "column": "details" }));
        let r = call(&mut app, "close", json!({ "column": "details" }));
        assert_eq!(r["result"]["open_maps"], json!([]));
    }

    #[test]
    fn open_with_keys_shows_those_keys_alone_and_names_a_missing_one() {
        let mut app = shop();
        let reply = call(
            &mut app,
            "open",
            json!({ "column": "details", "keys": ["total", "coupon", "total"] }),
        );
        assert_eq!(names(&reply, "open_maps").len(), 1);
        assert_eq!(
            drawn(&app),
            [
                "order",
                "details.total",
                "details.coupon",
                "customer",
                "qty_by_product",
                "tags",
                "status"
            ]
        );
        call(&mut app, "close", json!({ "column": "details" }));
        let reply = call(
            &mut app,
            "open",
            json!({ "column": "details", "keys": ["nope", "total"] }),
        );
        assert_eq!(code(&reply), "no_such_key");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("details.nope"));
        assert!(drawn(&app).contains(&"details"), "nothing opened");
        // A map keyed by data opens only with keys.
        let reply = call(&mut app, "open", json!({ "column": "qty_by_product" }));
        assert_eq!(code(&reply), "keyed_by_data");
        assert!(reply["error"]["message"].as_str().unwrap().contains("long"));
        call(
            &mut app,
            "open",
            json!({ "column": "qty_by_product", "keys": ["P-0004"] }),
        );
        assert!(drawn(&app).contains(&"qty_by_product.P-0004"));
        let col = app
            .headers
            .iter()
            .position(|h| h == "qty_by_product.P-0004")
            .unwrap();
        let values = app
            .view
            .column(&app.headers[col])
            .unwrap()
            .i64()
            .unwrap()
            .clone();
        assert_eq!(values.get(1), Some(2));
        // A list, a plain column.
        let reply = call(&mut app, "open", json!({ "column": "tags" }));
        assert_eq!(code(&reply), "not_a_map");
        assert!(reply["error"]["message"].as_str().unwrap().contains("long"));
        assert_eq!(
            code(&call(&mut app, "open", json!({ "column": "status" }))),
            "not_a_map"
        );
        assert_eq!(
            code(&call(&mut app, "open", json!({ "column": "nope" }))),
            "unknown_column"
        );
    }

    #[test]
    fn open_on_a_nested_map_by_its_path_makes_it_and_opens_it() {
        let mut app = shop();
        let r = call(&mut app, "open", json!({ "column": "details.shipping" }));
        assert_eq!(r["result"]["open_maps"][0]["map"], "details.shipping");
        let shown = drawn(&app);
        let at = shown
            .iter()
            .position(|n| *n == "details.shipping.days")
            .unwrap();
        assert_eq!(
            shown[at - 1],
            "details",
            "beside its map, which stays closed"
        );
        let column = r["result"]["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "details.shipping.method")
            .cloned()
            .unwrap();
        assert_eq!(column["map"], "details");
        assert_eq!(column["path"], json!(["shipping", "method"]));
    }

    #[test]
    fn filter_sort_and_goto_take_a_key_path_shown_or_not() {
        let mut app = shop();
        app.state.select_column(Some(0));
        // Not shown, not made: the key's column is made beside its map.
        let r = call(
            &mut app,
            "filter",
            json!({ "column": "details.total", "query": "> 20" }),
        );
        assert_eq!(r["result"]["rows"], 5);
        let shown = drawn(&app);
        let at = shown.iter().position(|n| *n == "details.total").unwrap();
        assert_eq!(shown[at - 1], "details");
        assert_eq!(app.state.selected_column(), Some(0), "the cursor stays");
        assert_eq!(
            app.status.as_deref(),
            Some(" ✓ ctl: filter details.total > 20 ")
        );
        // A nested key, and an odd key with has.
        let r = call(
            &mut app,
            "filter",
            json!({ "column": "details.shipping.method", "query": "= post" }),
        );
        assert_eq!(r["result"]["rows"], 2);
        call(&mut app, "clear_filters", json!({}));
        let r = call(
            &mut app,
            "filter",
            json!({ "column": "details[\"gift wrap\"]", "query": "has" }),
        );
        assert_eq!(r["result"]["rows"], 4);
        assert_eq!(
            r["result"]["filters"][0],
            json!({ "column": "details[\"gift wrap\"]", "query": "!= (null)" })
        );
        assert_eq!(
            code(&call(
                &mut app,
                "filter",
                json!({ "column": "details.nope", "query": "has" })
            )),
            "no_such_key"
        );
        assert_eq!(
            code(&call(
                &mut app,
                "filter",
                json!({ "column": "status.x", "query": "has" })
            )),
            "not_a_map"
        );
        call(&mut app, "clear_filters", json!({}));
        // Sort by a key, and go to one: open the map, close it, go to a folded key.
        let r = call(
            &mut app,
            "sort",
            json!({ "column": "details.items", "direction": "desc" }),
        );
        assert_eq!(r["result"]["sorts"][0]["column"], "details.items");
        let r = call(&mut app, "goto", json!({ "column": "details.channel" }));
        assert_eq!(r["result"]["cursor"]["column"], "details.channel");
        // A real column of a list or a plain one is as before.
        let r = call(&mut app, "goto", json!({ "column": "tags" }));
        assert_eq!(r["result"]["cursor"]["column"], "tags");
    }

    #[test]
    fn long_opens_the_rows_view_in_a_new_tab_and_says_its_index_and_rows() {
        let mut tabs = Tabs::new(shop(), "orders".to_string(), None);
        let r = tab_call(&mut tabs, "long", json!({ "column": "qty_by_product" }));
        assert_eq!(r["result"]["index"], 1);
        assert_eq!(r["result"]["title"], "orders ▸ qty_by_product");
        assert_eq!(r["result"]["rows"], 36);
        assert_eq!(r["result"]["active"], 1);
        assert_eq!(tabs.len(), 2);
        // A list, and a nested map by its path, from the source.
        tab_call(&mut tabs, "tab", json!({ "index": 0 }));
        let r = tab_call(&mut tabs, "long", json!({ "column": "tags" }));
        assert_eq!(
            r["result"]["rows"], 16,
            "four rows of each list, [] kept once"
        );
        tab_call(&mut tabs, "tab", json!({ "index": 0 }));
        let r = tab_call(&mut tabs, "long", json!({ "column": "details.shipping" }));
        assert_eq!(r["result"]["title"], "orders ▸ details.shipping");
        assert_eq!(
            r["result"]["rows"], 22,
            "ten maps of two keys and two rows with none"
        );
        tab_call(&mut tabs, "tab", json!({ "index": 0 }));
        let reply = tab_call(&mut tabs, "long", json!({ "column": "status" }));
        assert_eq!(code(&reply), "not_a_map");
        assert_eq!(
            code(&tab_call(&mut tabs, "long", json!({ "column": "nope" }))),
            "unknown_column"
        );
        assert_eq!(
            code(&tab_call(&mut tabs, "long", json!({}))),
            "invalid_params"
        );
        // While the user types, nothing opens.
        tabs.app().mode = crate::app::Mode::Filter;
        assert_eq!(
            code(&tab_call(&mut tabs, "long", json!({ "column": "tags" }))),
            "busy"
        );
    }

    #[test]
    fn a_request_waits_while_the_user_types_and_while_a_large_map_is_read() {
        let mut app = shop();
        app.mode = Mode::Filter;
        for (method, params) in [
            (
                "filter",
                json!({ "column": "details.total", "query": "> 20" }),
            ),
            ("open", json!({ "column": "details" })),
            ("close", json!({ "column": "details" })),
            (
                "sort",
                json!({ "column": "details.items", "direction": "asc" }),
            ),
        ] {
            assert_eq!(code(&call(&mut app, method, params)), "busy", "{method}");
        }
        // Reading changes nothing: keys still answers.
        assert_eq!(
            call(&mut app, "keys", json!({ "column": "details" }))["result"]["rows"],
            12
        );
        app.mode = Mode::Normal;

        // A map read off the screen's thread: busy until the read is in.
        let mut app = shop();
        app.maps.background_from = 0;
        let reply = call(&mut app, "keys", json!({ "column": "details" }));
        assert_eq!(code(&reply), "busy");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("details is being read"));
        let reply = call(
            &mut app,
            "filter",
            json!({ "column": "details.total", "query": "> 20" }),
        );
        assert_eq!(code(&reply), "busy");
        assert!(app.filter.filters.is_empty());
        let start = std::time::Instant::now();
        while app.maps.job.is_some() && start.elapsed().as_secs() < 10 {
            app.maps_tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let r = call(
            &mut app,
            "filter",
            json!({ "column": "details.total", "query": "> 20" }),
        );
        assert_eq!(r["result"]["rows"], 5);
    }

    #[test]
    fn the_compare_prompt_counts_as_typing_for_requests() {
        let mut tabs = Tabs::new(shop(), "orders".to_string(), None);
        tabs.set_pinned(0, Some(true));
        tabs.open(shop(), "again".to_string(), None).unwrap();
        tabs.handle_key(&crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('D'),
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(tabs.comparing());
        let reply = tab_call(
            &mut tabs,
            "filter",
            json!({ "column": "status", "query": "= paid" }),
        );
        assert_eq!(code(&reply), "busy");
        assert_eq!(
            tab_call(&mut tabs, "state", json!({}))["result"]["rows"],
            12
        );
    }

    #[test]
    fn a_tab_prompt_makes_every_method_that_changes_the_tabs_or_a_view_wait() {
        let mut tabs = Tabs::new(shop(), "orders".to_string(), None);
        tabs.set_pinned(0, Some(true));
        tabs.open(shop(), "again".to_string(), None).unwrap();
        let press = |tabs: &mut Tabs, c: crossterm::event::KeyCode| {
            tabs.handle_key(&crossterm::event::KeyEvent::new(
                c,
                crossterm::event::KeyModifiers::NONE,
            ))
        };
        let changing = [
            ("tab", json!({ "index": 0 })),
            ("tab", json!({ "step": 1 })),
            ("close_tab", json!({ "index": 0 })),
            ("open", json!({ "path": "/tmp/orders.csv" })),
            ("pin", json!({})),
            ("rename", json!({ "title": "x" })),
            ("quit", json!({})),
            ("long", json!({ "column": "tags" })),
            ("open", json!({ "column": "details" })),
            ("close", json!({ "column": "details" })),
            ("filter", json!({ "column": "status", "query": "= paid" })),
            ("clear_filters", json!({})),
            ("sort", json!({ "column": "status", "direction": "asc" })),
            ("goto", json!({ "row": 1 })),
        ];
        for prompt in ['D', 'R'] {
            press(&mut tabs, crossterm::event::KeyCode::Char(prompt));
            assert!(tabs.prompt_open(), "{prompt}");
            for (method, params) in &changing {
                let reply = tab_call(&mut tabs, method, params.clone());
                assert_eq!(code(&reply), "busy", "{prompt}: {method} {params}");
            }
            assert_eq!(tabs.len(), 2);
            assert_eq!(tabs.active(), 1);
            assert!(!tabs.should_quit && tabs.prompt_open());
            // What only reads still answers.
            assert_eq!(
                tab_call(&mut tabs, "tabs", json!({}))["result"]["active"],
                1
            );
            assert_eq!(
                tab_call(&mut tabs, "state", json!({}))["result"]["rows"],
                12
            );
            let rows = tab_call(&mut tabs, "rows", json!({ "limit": 1 }));
            assert_eq!(rows["result"]["rows"].as_array().unwrap().len(), 1);
            let keys = tab_call(&mut tabs, "keys", json!({ "column": "details" }));
            assert_eq!(keys["result"]["rows"], 12);
            press(&mut tabs, crossterm::event::KeyCode::Esc);
            assert!(!tabs.prompt_open());
        }
        // With the prompts closed, the tabs answer again.
        let r = tab_call(&mut tabs, "tab", json!({ "index": 0 }));
        assert_eq!(r["result"]["active"], 0);
    }

    #[test]
    fn close_on_a_nested_map_closes_it_alone_as_the_key_does() {
        let mut app = shop();
        call(&mut app, "open", json!({ "column": "details" }));
        call(&mut app, "open", json!({ "column": "details.shipping" }));
        let maps = |r: &Value| -> Vec<String> {
            r["result"]["open_maps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["map"].as_str().unwrap().to_string())
                .collect()
        };
        let r = call(&mut app, "state", json!({}));
        assert_eq!(maps(&r), ["details", "details.shipping"]);
        let r = call(&mut app, "close", json!({ "column": "details.shipping" }));
        assert_eq!(maps(&r), ["details"], "only the nested map closes");
        assert!(drawn(&app).contains(&"details.shipping"));
        assert!(drawn(&app).contains(&"details.channel"));
        assert!(!drawn(&app).contains(&"details.shipping.days"));
        // By one of its key columns, as ) on it: the nearest map closes.
        call(&mut app, "open", json!({ "column": "details.shipping" }));
        let r = call(
            &mut app,
            "close",
            json!({ "column": "details.shipping.days" }),
        );
        assert_eq!(maps(&r), ["details"]);
        // The outer map closes with every map open inside it.
        call(&mut app, "open", json!({ "column": "details.shipping" }));
        let r = call(&mut app, "close", json!({ "column": "details" }));
        assert_eq!(maps(&r), Vec::<String>::new());
        assert!(drawn(&app).contains(&"details"));
        assert!(!drawn(&app).contains(&"details.shipping.days"));
    }

    #[test]
    fn a_request_that_fails_changes_nothing_on_screen() {
        let mut tabs = Tabs::new(shop(), "orders".to_string(), None);
        tabs.app().state.select_column(Some(0));
        tabs.app().checkpoint();
        let failing = [
            ("open", json!({ "column": "details.total" }), "not_a_map"),
            (
                "open",
                json!({ "column": "details.shipping", "keys": ["nope"] }),
                "no_such_key",
            ),
            (
                "filter",
                json!({ "column": "details.channel", "query": "> 5" }),
                "invalid_filter",
            ),
            (
                "goto",
                json!({ "column": "details.total", "row": 999 }),
                "out_of_range",
            ),
            ("long", json!({ "column": "details.total" }), "not_a_map"),
            ("keys", json!({ "column": "details.items" }), "not_a_map"),
            ("close", json!({ "column": "details.total" }), "not_open"),
        ];
        let check = |tabs: &mut Tabs, failing: &[(&str, Value, &str)]| {
            for (method, params, wanted) in failing {
                let headers = tabs.app().headers.clone();
                let shown: Vec<String> = drawn(tabs.app()).iter().map(|s| s.to_string()).collect();
                let cursor = (
                    tabs.app().state.selected(),
                    tabs.app().state.selected_column(),
                );
                let status = tabs.app().status.clone();
                let reply = tab_call(tabs, method, params.clone());
                // What the server does after every request.
                let stepped = tabs.app().checkpoint();
                assert_eq!(code(&reply), *wanted, "{method} {params}");
                let app = tabs.app();
                assert_eq!(app.headers, headers, "{method} {params}: no column made");
                assert_eq!(drawn(app), shown, "{method} {params}: nothing shown");
                assert_eq!(
                    (app.state.selected(), app.state.selected_column()),
                    cursor,
                    "{method} {params}: the cursor stays"
                );
                assert_eq!(app.status, status, "{method} {params}");
                assert!(!stepped, "{method} {params}: nothing to undo");
            }
        };
        check(&mut tabs, &failing);
        assert!(tabs.app().history_is_empty());
        // A key column folded away with its map closed is not left shown either.
        tab_call(&mut tabs, "open", json!({ "column": "details" }));
        tab_call(&mut tabs, "close", json!({ "column": "details" }));
        tabs.app().checkpoint();
        check(
            &mut tabs,
            &[(
                "filter",
                json!({ "column": "details.channel", "query": "> 5" }),
                "invalid_filter",
            )],
        );
        // The tab cap, after the key column was made for it.
        tabs.set_pinned(0, Some(true));
        for i in 1..crate::tabs::MAX_TABS {
            tabs.open(shop(), format!("t{i}"), None).unwrap();
            tabs.set_pinned(i, Some(true));
        }
        tabs.select(0);
        check(
            &mut tabs,
            &[("long", json!({ "column": "details.shipping" }), "failed")],
        );
    }

    #[test]
    fn open_takes_a_column_or_a_path_never_both_or_neither() {
        let mut tabs = Tabs::new(shop(), "orders".to_string(), None);
        let reply = tab_call(
            &mut tabs,
            "open",
            json!({ "column": "details", "path": "/tmp/x.csv" }),
        );
        assert_eq!(code(&reply), "invalid_params");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not both"));
        assert!(tabs.app().maps.folders.is_empty(), "the map is not opened");
        assert_eq!(tabs.len(), 1);
        let reply = tab_call(&mut tabs, "open", json!({}));
        assert_eq!(code(&reply), "invalid_params");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("column") && message.contains("path"),
            "{message}"
        );
    }

    #[test]
    fn map_methods_and_key_paths_on_a_grouped_table_say_to_ungroup() {
        let mut tabs = Tabs::new(shop(), "orders".to_string(), None);
        let app = tabs.app();
        let status = app.headers.iter().position(|h| h == "status").unwrap();
        app.state.select_column(Some(status));
        app.toggle_groupby_key();
        app.state.select_column(Some(0));
        app.cycle_groupby_agg();
        app.apply_groupby();
        assert!(app.groupby.active);
        for (method, params) in [
            ("keys", json!({ "column": "details" })),
            ("open", json!({ "column": "details" })),
            ("close", json!({ "column": "details" })),
            ("long", json!({ "column": "details" })),
            (
                "filter",
                json!({ "column": "details.total", "query": "> 5" }),
            ),
            (
                "sort",
                json!({ "column": "details.shipping.method", "direction": "asc" }),
            ),
            ("goto", json!({ "column": "details[\"gift wrap\"]" })),
        ] {
            let reply = tab_call(&mut tabs, method, params.clone());
            assert_eq!(code(&reply), "grouped", "{method} {params}");
            assert!(
                reply["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("ungroup first"),
                "{method}"
            );
        }
        // A column that is in no map is said as before.
        let reply = tab_call(
            &mut tabs,
            "filter",
            json!({ "column": "nope", "query": "has" }),
        );
        assert_eq!(code(&reply), "unknown_column");
    }
}
