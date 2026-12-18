# Cheat sheet

Every key on one page. Press <kbd>?</kbd> inside cuadro for the same list.

## Table

| Key | Does |
|---|---|
| <kbd>j</kbd> <kbd>k</kbd> <kbd>h</kbd> <kbd>l</kbd> / arrows | Move |
| <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | Next / previous column |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last row |
| <kbd>0</kbd> / <kbd>$</kbd> | First / last column |
| <kbd>PageDown</kbd> / <kbd>PageUp</kbd> | 20 rows down / up |
| <kbd>/</kbd> | Search the current column |
| <kbd>n</kbd> / <kbd>N</kbd> | Next / previous match |
| <kbd>f</kbd> | Filter the current column |
| <kbd>F</kbd> | Clear all filters |
| <kbd>*</kbd> | Keep the rows with the value under the cursor (with a selection: any value of the selected rows) |
| <kbd>x</kbd> | Drop the rows with the value under the cursor (again on the same column: one `not in` filter) |
| <kbd>U</kbd> / <kbd>Ctrl-r</kbd> | Undo / redo the last change to the table: a filter, sort, hidden or pinned column, group-by |
| Paste | Filter the column by a pasted list (one per line, or `('a', 'b')`); <kbd>Enter</kbd> keeps it |
| <kbd>u</kbd> | Unique values: <kbd>Space</kbd> ticks, <kbd>Enter</kbd> filters. On a column of maps: its keys |
| <kbd>s</kbd> | Sort: ▲ → ▼ → off. On another column: add a tie-breaker |
| <kbd>S</kbd> | Clear all sorts |
| <kbd>b</kbd> | Make the column a group key |
| <kbd>a</kbd> | Summarise the column: Σ μ # ↓ ↑ ½ (median) ≠ (different values) |
| <kbd>B</kbd> | Group / ungroup |
| <kbd>p</kbd> | Chart: a histogram of a number column, rows per day of a date column; on a block, a scatter of two numbers or a number over time |
| <kbd>e</kbd> | Info box: the facts of the column for its kind (id, measure, category, flag, date). <kbd>j</kbd> <kbd>k</kbd> move, <kbd>Enter</kbd> acts on a line (go to the row, keep the rows), <kbd>y</kbd> copies a value, <kbd>M</kbd> the box, <kbd>t</kbd> switches the kind. With a filter on: these rows beside all rows |
| <kbd>i</kbd> | Column inspector: every column at a glance (kind, empty, different values, a shape by kind), to go to, hide, show or pin |
| <kbd>H</kbd> | Hide this column |
| <kbd>!</kbd> | Pin this column to the left, or unpin it |
| <kbd>Enter</kbd> | The whole value of this cell; a map is shown one line per key |
| <kbd>K</kbd> | Row card: this row as a list of column and value |
| <kbd>=</kbd> | Fit all columns, up to 40 cells each |
| <kbd>_</kbd> | Fit this column (again: reset) |
| <kbd>-</kbd> / <kbd>+</kbd> | Narrower / wider |
| <kbd>y</kbd> / <kbd>Y</kbd> | Copy cell / row (the columns that are shown) |
| <kbd>C</kbd> | Copy the column's different values as a SQL list, `('a', 'b')`; with a selection, the values of the block |
| <kbd>W</kbd> | Copy the filters as a SQL `WHERE` |
| <kbd>M</kbd> | Copy the view (or the selection) as a Markdown table |
| <kbd>C</kbd> in the value list | Copy the ticked values (or the one under the cursor) as a SQL list |
| <kbd>m</kbd> in the value list | Sum a number column for each value, with its share of the whole |
| <kbd>y</kbd> / <kbd>M</kbd> in the value list | Copy the value under the cursor / the list as a Markdown table (the ticked values, else the narrowed ones) |
| <kbd>v</kbd> | Select a block of cells (the bottom line shows its count; for measures the sum, median, min and max, else the different values); then <kbd>y</kbd> copies it with the column names, <kbd>Y</kbd> the whole rows |
| <kbd>w</kbd> | Save the view as CSV (the columns that are shown) |
| <kbd>T</kbd> | Change theme; <kbd>Enter</kbd> keeps it for light or dark mode, which cuadro follows |
| <kbd>?</kbd> | Help |
| <kbd>q</kbd> | Quit. With several tabs: close this tab |

## Tabs

| Key | Does |
|---|---|
| <kbd>P</kbd> | Pin this tab (new tables leave it alone), or unpin it |
| <kbd>R</kbd> | Rename this tab |
| <kbd>D</kbd> | Compare the column with another tab: <kbd>o</kbd> rows only here, <kbd>b</kbd> rows in both |
| <kbd>]</kbd> / <kbd>[</kbd> | Next / previous tab |
| Click a tab | Show it |
| <kbd>q</kbd> | Close this tab; quits on the last one; not a pinned tab |
| <kbd>Q</kbd> | Quit, with every tab |

## Unique values and column inspector

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Move |
| <kbd>/</kbd> | Type to narrow the list (<kbd>Esc</kbd> stops typing) |
| <kbd>Space</kbd> | Unique values: tick the value (<kbd>Tab</kbd> while typing) |
| <kbd>a</kbd> | Unique values: tick all / none |
| <kbd>Enter</kbd> | Filter to the ticked values, or the one under the cursor / jump to the column |
| <kbd>Space</kbd> / <kbd>!</kbd> | Column inspector: hide or show the column / pin it |
| <kbd>a</kbd> | Column inspector: show every hidden column |
| <kbd>e</kbd> | Column inspector: the column's info box; <kbd>Esc</kbd> comes back to the list |
| <kbd>Esc</kbd> | Close |

## Value viewer, row card and key list

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Move |
| <kbd>/</kbd> | Narrow: the keys of a map, the fields of the card, the keys of the list |
| <kbd>y</kbd> / <kbd>Y</kbd> | Value viewer: copy the value on this line / the whole value |
| <kbd>c</kbd> | Value viewer and key list: make the key a column |
| <kbd>Enter</kbd> | Row card: go to the column. Key list: the values of the key |
| <kbd>l</kbd> | Row card: open the whole value of the field |
| <kbd>Space</kbd>, <kbd>a</kbd> | Key list: tick the key, tick all or none |
| <kbd>y</kbd> / <kbd>M</kbd> | Key list: copy the key / the keys as a Markdown table |
| <kbd>Esc</kbd> | Close (the row card: back to the table) |

## Mouse

| Mouse | Does |
|---|---|
| Wheel | Scroll rows. With <kbd>Shift</kbd>: columns |
| Click a cell | Go to it |
| Drag across cells | Select a block; <kbd>y</kbd> copies it with the column names |
| Click a column's name | Unique values of that column |
| Click a value, then **OK** | Tick it, then filter |
| Right-click a column's name | Sort by it |

## Charts

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Histogram: previous / next bin, first / last bin |
| <kbd>Enter</kbd> | Histogram: keep the rows of the bin. Scatter: go to the point's row |
| <kbd>&gt;</kbd> / <kbd>&lt;</kbd> | Histogram: keep the rows from the bin up / down |
| <kbd>+</kbd> / <kbd>-</kbd> | Histogram: more / fewer bins |
| <kbd>v</kbd> | Histogram: draw against another column (a scatter) |
| <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | Scatter: the nearest point that way |
| <kbd>h</kbd> / <kbd>l</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Time series: previous / next time, first / last |
| <kbd>Enter</kbd> | Time series: go to a row of that time |
| <kbd>x</kbd> / <kbd>y</kbd> | Log scale along the bottom / up the side |
| <kbd>Esc</kbd> | Close (a scatter from a histogram: back to it) |
| <kbd>p</kbd> | Close |

## Command line

```text
cuadro [FILE]                 open a file, or read from a pipe
cuadro -d ';' FILE            use another separator
cuadro --theme nord FILE      pick a theme, by name or as a path to your own .toml
cuadro --no-mouse FILE        leave the mouse to the terminal (text selection)
cuadro --partial FILE         the file is the first rows of a longer result: the status line says so
cuadro ctl METHOD [JSON]      drive a running cuadro (see Agents and scripts)
cuadro --skill                print the Claude Code skill
cuadro --version
```
