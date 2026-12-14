<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/cuadro-logo-dark.svg">
    <img alt="cuadro" src="assets/cuadro-logo-light.svg" width="460">
  </picture>
</p>

A viewer for the results of SQL queries, in a terminal pane beside the editor. The editor
sends each result; cuadro shows it as a tab, and you filter, count, chart and copy it
without leaving the keyboard. It never runs a query and never changes the data.

It is just a fork of [datasight](https://github.com/SpollaL/datasight) by SpollaL,
vibecoded to fit the way I work. The code of the original is probably better, so if you
want a table viewer for the terminal, look there first.

## What it does

- **Results as tabs.** `cuadro ctl open` sends a table to the viewer that is already
  open; pin the ones to keep, and compare a column with another tab.
- **Find rows.** Filter as you type, tick values in a list that shows their counts and
  shares, keep the value under the cursor, or paste a list.
- **Read numbers.** Sums of a selection, percentiles of a column, and charts drawn in text:
  histogram, scatter and time series.
- **Wide tables.** Hide and pin columns, read a row as a card, and see JSON columns as
  `key: value`.
- **Take it away.** Copy cells for a spreadsheet, values and filters as SQL, or the view as
  a Markdown table; save it as CSV.

It reads CSV, TSV, Parquet, JSON and NDJSON, from a file or a pipe, and its theme follows
the system's light and dark mode.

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

MIT licence.
