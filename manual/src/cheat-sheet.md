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
| <kbd>f</kbd> | Filter the current column. On a closed map: pick a key first (type to narrow, <kbd>Enter</kbd>); its column comes after the map. On a key column, `has` / `no` keep the rows whose map has the key / not |
| <kbd>F</kbd> | Clear all filters |
| <kbd>*</kbd> | Keep the rows with the value under the cursor (with a selection: any value of the selected rows) |
| <kbd>x</kbd> | Drop the rows with the value under the cursor (again on the same column: one `not in` filter) |
| <kbd>U</kbd> / <kbd>Ctrl-r</kbd> | Undo / redo the last change to the table: a filter, sort, hidden or pinned column, group-by, a map opened or closed |
| Paste | Filter the column by a pasted list (one per line, or `('a', 'b')`); <kbd>Enter</kbd> keeps it |
| <kbd>u</kbd> | Unique values: <kbd>Space</kbd> ticks, <kbd>Enter</kbd> filters. On a column of maps: its keys. On a list: its elements by the rows holding them; <kbd>Enter</kbd> keeps the rows holding any ticked one (`holds [...]`, exact), or after <kbd>a</kbd> and a few unticked, the rows holding none of them (`holds none of [...]`) |
| <kbd>(</kbd> | Open a column of maps: its keys become columns in its place (those in 10% of the rows or more, at most 30; the rest in one `map.…` column). On a key that holds maps: one level deeper |
| <kbd>)</kbd> | On a key column: close its map, the map is back |
| <kbd>L</kbd> | A map or a list as rows, in a new tab after this one (`orders ▸ tags`): a row per entry, with `map.key` / `map.value` (or `list.n` / `list.item`) in its place. Also in the key list and on a line of the column inspector |
| <kbd>s</kbd> | Sort: ▲ → ▼ → off. On another column: add a tie-breaker. On a closed map: pick a key first |
| <kbd>S</kbd> | Clear all sorts |
| <kbd>b</kbd> | Make the column a group key. On a closed map: pick a key first |
| <kbd>a</kbd> | Summarise the column: Σ μ # ↓ ↑ ½ (median) ≠ (different values) |
| <kbd>B</kbd> | Group / ungroup |
| <kbd>p</kbd> | Chart: a histogram of a number column (bars when its kind is a category, a flag or an id), bars of a text column, rows per day of a date column; on a block, the chart of the two columns. On a closed map: a bar per key (<kbd>Tab</kbd> sums, <kbd>Enter</kbd> charts the key, <kbd>f</kbd> keeps its rows). On a map keyed by data: the sum of its values per key (the 30 largest, or every number key in key order, in ranges); <kbd>Enter</kbd> opens the key's rows in a tab. On a list: its elements; <kbd>Enter</kbd> keeps their rows |
| <kbd>e</kbd> | Info box: the facts of the column for its kind (id, measure, category, flag, date). <kbd>j</kbd> <kbd>k</kbd> move, <kbd>h</kbd> <kbd>l</kbd> pick a value of a line of several (else the next column; <kbd>Tab</kbd> always), <kbd>Enter</kbd> acts on a line (go to the row, keep the rows), <kbd>y</kbd> copies a value, <kbd>M</kbd> the box, <kbd>t</kbd> switches the kind (`list` on a text asks for the separator, proposing the one found most often among `|` `,` `;`). With a filter on: these rows beside all rows |
| <kbd>i</kbd> | Column inspector: every column at a glance (kind, empty, different values, a shape by kind), to go to, hide, show or pin. A map's line names its keys (`keyed by data  300 keys` for one keyed by data); a list's says its items per list and most common elements |
| <kbd>H</kbd> | Hide this column |
| <kbd>!</kbd> | Pin this column to the left, or unpin it |
| <kbd>Enter</kbd> | The whole value of this cell; a map is shown one line per key |
| <kbd>K</kbd> | Row card: this row as a list of column and value; a map as a line per key |
| <kbd>=</kbd> | Fit all columns, up to 40 cells each |
| <kbd>_</kbd> | Fit this column (again: reset) |
| <kbd>-</kbd> / <kbd>+</kbd> | Narrower / wider |
| <kbd>y</kbd> / <kbd>Y</kbd> | Copy cell / row (the columns that are shown) |
| <kbd>C</kbd> | Copy the column's different values as a SQL list, `('a', 'b')`; with a selection, the values of the block |
| <kbd>W</kbd> | Copy the filters as a SQL `WHERE`. A map's key as `element_at(map, 'key')` (cast to a number when compared with one), a deeper key through `json_extract_scalar` |
| <kbd>M</kbd> | Copy the view (or the selection) as a Markdown table |
| <kbd>C</kbd> in the value list | Copy the ticked values (or the one under the cursor) as a SQL list |
| <kbd>m</kbd> in the value list | Sum a number column for each value, with its share of the whole |
| <kbd>y</kbd> / <kbd>M</kbd> in the value list | Copy the value under the cursor / the list as a Markdown table (the ticked values, else the narrowed ones) |
| <kbd>v</kbd> | Select a block of cells (the bottom line shows its count; for measures the sum, median, min and max, else the different values); then <kbd>y</kbd> copies it with the column names, <kbd>Y</kbd> the whole rows |
| <kbd>w</kbd> | Save the view as CSV (the columns that are shown) |
| <kbd>T</kbd> | Change theme; <kbd>Enter</kbd> keeps it for light or dark mode, which cuadro follows |
| <kbd>?</kbd> | Help |
| <kbd>q</kbd> | Back one step: on a grouped table, back to the table as it was before the group-by (<kbd>U</kbd> groups again). On the plain table, <kbd>q</kbd> twice quits; with several tabs it closes this tab. In a popup, a chart or the value viewer: what <kbd>Esc</kbd> does |

## Tabs

| Key | Does |
|---|---|
| <kbd>P</kbd> | Pin this tab (new tables leave it alone), or unpin it |
| <kbd>R</kbd> | Rename this tab |
| <kbd>D</kbd> | Compare the column with another tab: <kbd>o</kbd> rows only here, <kbd>b</kbd> rows in both. A map's key is found there by its path, made or not; on a closed map: pick a key first |
| <kbd>]</kbd> / <kbd>[</kbd> | Next / previous tab |
| Click a tab | Show it |
| <kbd>q</kbd> <kbd>q</kbd> | Close this tab; quits on the last one; not a pinned tab. The first <kbd>q</kbd> only says what the second does |
| <kbd>L</kbd> | A rows tab opens right after its tab; a new result never replaces it; refused at nine tabs |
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
| <kbd>(</kbd> / <kbd>)</kbd> | Column inspector, on a map's line: its keys as lines under it / closed again. <kbd>Space</kbd> on a key line shows the key as a column after the map, or hides it |
| <kbd>Esc</kbd> | Close |

## Value viewer, row card and key list

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Move. A map in the value viewer takes <kbd>gg</kbd> for the top (as Vim, <kbd>g</kbd> waits for the next key), a count (<kbd>3</kbd><kbd>j</kbd>) and <kbd>Ctrl-d</kbd> / <kbd>Ctrl-u</kbd> |
| <kbd>/</kbd> | Narrow: the keys of a map, the fields of the card, the keys of the list. The name as typed comes first, then names that start with it |
| <kbd>y</kbd> / <kbd>Y</kbd> | Value viewer: copy the value on this line / the whole value |
| <kbd>c</kbd> | Value viewer and key list: make the key a column (in the viewer, a nested key too; in the list, the ticked keys in list order) |
| <kbd>Enter</kbd> | Row card: go to the column (on a key's line, the key's column, after its map). Key list: the values of the key |
| <kbd>p</kbd> / <kbd>f</kbd> | Key list: chart the key / filter on it |
| <kbd>l</kbd> | Row card: open the whole value of the field |
| <kbd>Space</kbd>, <kbd>a</kbd> | Key list: tick the key, tick all or none |
| <kbd>y</kbd> / <kbd>M</kbd> | Key list: copy the key / the keys as a Markdown table |
| <kbd>Esc</kbd> | Close (the row card: back to the table) |

## The whole value of a cell (Enter)

| Key | Does |
|---|---|
| <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | Character; wrapped line, in the same column (<kbd>gj</kbd> <kbd>gk</kbd> too) |
| <kbd>w</kbd> <kbd>b</kbd> <kbd>e</kbd> <kbd>ge</kbd> | Next item, its start, its end, the end of the one before. An item ends at blanks, `\|` `,` `;` `=`, brackets and quotes, so `6.34` and `ord_12` are one |
| <kbd>W</kbd> <kbd>B</kbd> <kbd>E</kbd> <kbd>gE</kbd> | The same by words between blanks |
| <kbd>0</kbd> <kbd>^</kbd> <kbd>$</kbd> <kbd>g_</kbd> | Start, first letter, end, last letter of the line |
| <kbd>gg</kbd> / <kbd>G</kbd>, <kbd>Ctrl-d</kbd> / <kbd>Ctrl-u</kbd> | First / last line, half a page down / up |
| <kbd>f</kbd> <kbd>t</kbd> <kbd>F</kbd> <kbd>T</kbd>, <kbd>;</kbd> <kbd>,</kbd> | To a character, and again |
| <kbd>/</kbd> <kbd>?</kbd>, <kbd>n</kbd> / <kbd>N</kbd> | Search forward / back (plain text), next / previous match |
| <kbd>*</kbd> <kbd>#</kbd> | Search the item under the cursor, forward / back |
| <kbd>v</kbd>, then <kbd>y</kbd> | Select, copy the selection |
| <kbd>y</kbd> / <kbd>Y</kbd> | Copy the item under the cursor (on a separator: the next one) / the whole value |
| A number first | Repeat: <kbd>5</kbd><kbd>l</kbd>, <kbd>3</kbd><kbd>w</kbd> |
| <kbd>Esc</kbd> | Leave the selection, then the search, then close |

## Mouse

| Mouse | Does |
|---|---|
| Wheel | Scroll rows. With <kbd>Shift</kbd>: columns |
| Click a cell | Go to it |
| Drag across cells | Select a block; <kbd>y</kbd> copies it with the column names |
| Click a column's name | Unique values of that column |
| Click a value, then **OK** | Tick it, then filter |
| Right-click a column's name | Sort by it |
| Click a line of the column inspector | Put the cursor on it. Double click: go to the column, like <kbd>Enter</kbd>. Outside: close |

## Charts

| Key | Does |
|---|---|
| <kbd>v</kbd> | Versus: draw against another column, picked from a list (<kbd>/</kbd> narrows it). Two text columns: a grid of counts |
| <kbd>b</kbd> | By: colour a scatter, or split a time series into a line per value, by a text column |
| <kbd>Enter</kbd> | Keep what the cursor is on: a bin, a bar, a value, a grid cell, a range, a period, the rows up to a bin (running total), at or above a percentile (percentiles), a cutoff or the cut (share curve). Scatter: go to the point's row |
| <kbd>o</kbd> | Go to a row of what the cursor is on |
| <kbd>Tab</kbd> | Another view: histogram → percentiles → share curve → running total; bars ↔ values by rows; grid → share of the row → of the column → of all; a box per value ↔ a small histogram per value; scatter ↔ the median in ranges; lines per value ↔ their shares of the period; times → weekday by hour |
| <kbd>x</kbd> / <kbd>y</kbd> | Log scale along the bottom / up the side |
| <kbd>h</kbd> / <kbd>l</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Histogram and time series: previous / next bin or time, first / last |
| <kbd>&gt;</kbd> / <kbd>&lt;</kbd> | Histogram: keep the rows from the bin (or the cutoff picked) up / down. Percentiles: at or above / at or below the value |
| <kbd>c</kbd> | Histogram: add a cutoff, typed or where the bin starts; it reads its rows, percentile and share of the sum |
| <kbd>d</kbd> | Histogram: drop the cutoff picked |
| <kbd>+</kbd> / <kbd>-</kbd> | Histogram: more / fewer bins. Time series: a shorter / longer step |
| <kbd>1</kbd> to <kbd>9</kbd> | Share curve: the top 0.1%, 0.5%, 1%, 2%, 5%, 10%, 20%, 25%, 50% of rows |
| <kbd>j</kbd> / <kbd>k</kbd> | Bars and boxes: next / previous value. Histogram: pick a cutoff. Percentiles: next / previous line. Weekday by hour: next / previous day |
| <kbd>m</kbd> | Bars and grid: measure rows, then the sum, mean or median of a number column |
| <kbd>s</kbd> | Bars: sort by the measure |
| <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | Scatter: the nearest point that way. Grid: the next cell |
| <kbd>V</kbd> | Scatter: start a box, grow it with <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd>, <kbd>Enter</kbd> keeps the rows inside, <kbd>Esc</kbd> drops it |
| <kbd>Y</kbd> | Copy the chart as text |
| <kbd>M</kbd> | Copy the numbers behind the chart as a Markdown table |
| <kbd>Esc</kbd> | Back to the chart before <kbd>v</kbd>, then close |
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
