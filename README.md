# cuadro

**The results grid of a SQL console, as a terminal pane beside your editor.** You ask
in the editor, the answer lands here, and you look at it and take what you need.

`cuadro` is Spanish for a table and for a picture: it shows both.

## What it is for

- **An answer, not a file.** Results arrive from the editor (`cuadro ctl open`), replace
  each other, and the ones you care about stay pinned as named tabs.
- **Everything you see can leave.** Copy a cell, or a block with its column names that
  pastes into a spreadsheet as a table. Save the view as CSV.
- **Spreadsheet habits work at first touch.** Click, drag to select, tick values to
  filter, read the count, sum and average of a selection in the bottom line. The Vim
  keys are there too.
- **One job.** It never runs a query and never changes the data. The editor is in charge.
- **Instant and calm.** It opens at once and takes its colours from a theme file, so it
  can match the editor.

It also searches, filters (`> 500`, `= North`, `!= (null)`), sorts on several columns,
groups, and draws charts. It reads CSV, TSV, Parquet, JSON and NDJSON, from a file or a
pipe.

## Install

With Rust 1.75 or newer:

```bash
cargo install --git https://github.com/nachodieez/cuadro
```

Then:

```bash
cuadro orders.csv                        # press ? for every key
```

The manual is in [`manual/src`](manual/src/index.md): every feature, the
[cheat sheet](manual/src/cheat-sheet.md) and
[troubleshooting](manual/src/troubleshooting.md). `mdbook serve manual` shows it as a site.

## Origin

cuadro started as a fork of [datasight](https://github.com/SpollaL/datasight) by SpollaL
and keeps its table engine, filters, charts and themes. It went its own way to be a
results pane and nothing else: the file browser and cloud storage are gone, and tabs,
the mouse, block selection and the value checklist were added.

MIT licence.
