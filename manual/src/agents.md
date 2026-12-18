# Agents and scripts

cuadro can be driven from another terminal. While you look at a table, an AI agent
or a script can read what's on your screen and change it: add a filter, sort a column,
move the cursor, save the view. You see each change as it happens.

## Try it

Open a file in one terminal:

```bash
cuadro orders.csv
```

and in a second terminal, run:

```bash
cuadro ctl state
cuadro ctl filter '{"column":"region","query":"= North"}'
cuadro ctl rows '{"limit":5}'
```

The first command prints the columns and what's currently applied. The second
filters the table in the first terminal, and the status bar there says
`✓ ctl: filter region = North`. The third prints the first five rows that are left,
as JSON.

## Use it with Claude Code

cuadro comes with a skill that teaches Claude Code how to use `ctl`. Install it once:

```bash
mkdir -p ~/.claude/skills/cuadro
cuadro --skill > ~/.claude/skills/cuadro/SKILL.md
```

Now keep cuadro open in one pane and Claude Code in another, and ask about what
you're looking at:

> *Which region has the most orders over 500? Filter the table so I can see them.*

Claude reads the columns, filters your table, and answers from the rows it finds.
The skill tells it to change your view only when you ask. Reading the table is
always allowed.

Re-run the `--skill` command after upgrading cuadro to pick up any changes.

## What it can do

| Command | Does |
|---|---|
| `state` | Show the file, columns and their types, filters, sorts, hidden, folded and pinned columns, open maps (`open_maps`), cursor, and whether the result was cut (`partial`). A folded column is a [map](maps.md) open as its key columns, or a key column of a map that is closed. A column made from a key says its `map` and `path` (`["shipping","method"]`), the `map.…` column its `rest_of`, and a column of maps or lists `"holds":"maps"` or `"lists"` |
| `rows '{"offset":0,"limit":50}'` | Return rows of the current view, up to 1,000 at a time, with every column, hidden ones too |
| `filter '{"column":"region","query":"= North"}'` | Add a filter, like pressing <kbd>f</kbd>. Filters add up |
| `clear_filters` | Remove every filter |
| `sort '{"column":"amount","direction":"desc"}'` | Sort `asc` or `desc`, or `none` to drop that column's sort |
| `goto '{"row":0,"column":"region"}'` | Move the cursor. Either part can be left out. Going to a hidden column shows it, and so does going to a key of a closed map; going to a map that is open (drawn as its key columns) is refused with the code `folded` |
| `export '{"path":"/tmp/view.csv"}'` | Save the current view as CSV, the columns that are shown (needs a full path) |

### Maps

A key of a [map](maps.md) is named by its path: `details.total`,
`details.shipping.method`, `details["gift wrap"]` for a key that is not a plain word.
`filter`, `sort` and `goto` take a path for `column` whether or not the key is shown:
its column is made and shown beside its map, as <kbd>f</kbd> on a closed map does, and
the cursor stays where it is. `keys`, `open` and `close` take a path too. A command
that fails changes nothing on screen: no column is made or shown, and there is nothing
new to undo.

| Command | Does |
|---|---|
| `keys '{"column":"details"}'` | The keys of a map over the rows on screen, as <kbd>u</kbd> counts them: `key`, the `column` it has or would get, `shown`, `rows`, `share`, `type` (number, text, flag, map, list), the most common first; `by_data` says the map is keyed by data, `open` whether it is open. Up to 200 keys (`"limit"`), `total_keys` says how many there are. A key that holds maps works by its path, made a column or not. Changes nothing |
| `open '{"column":"details"}'` | Open the map, as <kbd>(</kbd>: its common keys become columns in its place |
| `open '{"column":"details","keys":["total","channel"]}'` | Open it as those keys alone, in that order (a map keyed by data opens only so) |
| `close '{"column":"details"}'` | Close an open map, as <kbd>)</kbd> does on one of its key columns: a nested map (`details.shipping`) closes alone, the outer map with every map open inside it. A key column closes the map it belongs to |
| `long '{"column":"qty_by_product"}'` | One row per entry of a map or a list, in a new tab after the one showing, as <kbd>L</kbd>. Prints the tabs, with the new tab's `index`, `title` and `rows` |

`open` with `column` opens a map; with `path` it opens a file (below). Both, or
neither, is refused with `invalid_params`.

### Tabs

The plain viewer can hold several tables as [tabs](tabs.md). These commands print
the list of tabs; the commands above act on the tab that is showing.

| Command | Does |
|---|---|
| `tabs` | List the tabs: index (from 0), title, file, pinned, rows, partial, and which one is showing |
| `open '{"path":"/tmp/r.csv","title":"orders"}'` | Show a file. It replaces the newest tab that is not pinned, or opens a new one |
| `open '{"path":"/tmp/r.csv","partial":true}'` | The same, for a result the sender cut at a row limit: the tab says `first 10,000 rows only` at the end of its status line (the number is its row count) for as long as it shows that result |
| `tab '{"index":1}'` or `tab '{"step":-1}'` | Show that tab, or the one a step to the left |
| `pin '{"index":1,"pinned":true}'` | Pin or unpin a tab. Without arguments: flip the tab that is showing |
| `rename '{"index":1,"title":"large orders"}'` | Name a tab. Without `index`: the tab that is showing |
| `close_tab '{"index":1}'` | Close a tab, pinned or not. Closing the last one quits |
| `quit` | Close the viewer |

`partial` is optional and false when left out; a file opened from the command line is
partial only with `--partial`. The charts' status line and the column list's title end
with the same notice, and the info box heads its second column `first 10,000 rows`
rather than `all rows`. A change made with these commands is one step for <kbd>U</kbd>, so the
user can take it back.

Filters use the same conditions as the <kbd>f</kbd> key: see
[Finding rows](finding-rows.md#filter-keep-only-matching-rows). For the full
reference, run `cuadro ctl --help`.

## Answers and errors

A successful command prints JSON and exits with 0. Commands that change the table
print the new `state`.

A failed command prints `{"code": …, "message": …}` to stderr and exits with 1, so
scripts can check it. The code you're most likely to see is **`busy`**: you were in
the middle of typing (a filter, a search, a file name, a tab's name, the compare line),
and cuadro won't change the table under you, or a large map is still being read. Wait a
second and try again. While a tab's name or the compare line is being typed, the tab
commands (`open`, `tab`, `pin`, `rename`, `close_tab`, `long`, `quit`) wait too, since
those prompts name a tab. Reading (`state`, `rows`, `keys`, `export`, `tabs`) works
while you type.

The map commands add their own codes: `not_a_map` (the column holds no maps; a list
says that `long` opens it), `no_such_key` (no row of the map has that key),
`keyed_by_data` (`open` without keys on a map keyed by data), `already_open`,
`not_open`, and `grouped` (the table is grouped, so its maps are in its rows, not in
its groups: ungroup first). The others are `parse_error`, `unknown_method`, `invalid_params`,
`unknown_column`, `out_of_range`, `invalid_filter`, `folded` and `failed`.

## More than one cuadro open

With one cuadro running, `ctl` finds it by itself. With several, say which one:

```bash
cuadro ctl --socket /run/user/1000/cuadro/48213.sock state
# or
export CUADRO_SOCKET=/run/user/1000/cuadro/48213.sock
```

Or start the viewer with a name and use the name, which is what a program that
starts cuadro itself does:

```bash
cuadro --socket-name work orders.csv
cuadro ctl --socket-name work state
```

Each running cuadro has a socket named after its process ID, `<pid>.sock`, or
`<name>.sock` when it was started with `--socket-name`. It
lives in `$XDG_RUNTIME_DIR/cuadro/` on Linux and `~/Library/Caches/cuadro/` on
macOS. Only your user can open it.

Driving cuadro works on Linux and macOS. On Windows, cuadro runs normally but
can't be driven this way.
