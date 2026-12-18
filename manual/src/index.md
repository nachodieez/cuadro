# Welcome

cuadro is the results grid of a SQL console, as a terminal pane beside your editor. You
ask in the editor, the answer lands here, and you look at it and take what you need:
search it, filter it, sort it, group it, chart it, copy a block of it, save it.

It also opens a CSV, TSV, Parquet, JSON or NDJSON file by itself, for the moment when
you want to *see* the data and a spreadsheet or a notebook is overkill.

## Try it in 30 seconds

```bash
cuadro orders.csv
```

Then:

- <kbd>j</kbd> <kbd>k</kbd> <kbd>h</kbd> <kbd>l</kbd> move around, the same keys as vim.
- <kbd>/</kbd> searches the current column.
- <kbd>f</kbd> filters it, so typing `> 100` keeps the rows over 100.
- <kbd>?</kbd> shows every key.
- <kbd>q</kbd> goes back one step; on the table, <kbd>q</kbd> twice quits.

That covers the basics. Each chapter in the sidebar covers one thing you can do, and
the [cheat sheet](cheat-sheet.md) lists every key on one page.
