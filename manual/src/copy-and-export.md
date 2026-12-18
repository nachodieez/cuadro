# Copy and export

## Copy to the clipboard

| Key | Copies |
|---|---|
| <kbd>y</kbd> | The cell under the cursor |
| <kbd>Y</kbd> | The whole row, tab-separated, so it pastes straight into a spreadsheet. [Hidden columns](wide-tables.md) are left out |

### Copy a block of cells

To copy several rows or columns at once, select them first:

- With the mouse, hold the left button on one cell and drag to another.
- With the keys, press <kbd>v</kbd> and move: the block grows from where you started
  to the cursor.

The block is tinted and the bottom line says how much is selected, and what it holds,
as the [kind](moving-around.md#a-quick-look-at-a-column) of its columns asks:

- a block of measures (amounts, counts): the count of cells that are not empty, the sum,
  the median, the smallest and the largest value;
- any other block (ids, text, dates, or a mix): the count and how many different values
  there are. A sum of ids says nothing, so there is none.

In a narrow pane the keys at the end of that line are left out first. Hold the button
past an edge of the table and the block keeps growing that way. Then:

| Key | Copies |
|---|---|
| <kbd>y</kbd> | The block, with the column names as the first line |
| <kbd>Y</kbd> | Every column of the selected rows, with the column names as the first line |

Both are tab-separated with one line per row, so the block pastes into a spreadsheet as
a table. A tab or a line break inside a cell is copied as a space. A block of a single
cell is copied as the value alone, without the column name.

The selection stays after a copy. <kbd>Esc</kbd>, <kbd>v</kbd>, a click, or any key
that changes the rows (a sort, a filter) ends it. A block of more than 200,000 cells is
not copied: [save it as a file](#save-the-view-as-csv).

Your terminal does the copying, so it works over SSH too. cuadro is written for
current terminals such as Rex, Ghostty, kitty and WezTerm, which all do this. In a
terminal that does not, nothing happens and there is no error.

## Copy as a Markdown table

<kbd>M</kbd> copies the table as Markdown, ready for a note or a message: the column
names on top and one line per row, with number columns aligned to the right. With a
[selected block](#copy-a-block-of-cells) it copies the block; without one, every row of
the view with the columns that are shown. More than 500 rows is too long for a note:
select the rows you want, or filter first.

```markdown
| region | total_amount |
| --- | ---: |
| North | 1200.0 |
| South | 300.0 |
```

## Copy for a SQL query

The rows you found are often the start of the next query. Two keys copy them in SQL:

| Key | Copies |
|---|---|
| <kbd>C</kbd> | The different values of the column under the cursor, in every row the filters leave, as a list for `IN`: `('North', 'South')`. With a [selected block](#copy-a-block-of-cells), the values of the block |
| <kbd>W</kbd> | The filters as a `WHERE`, one condition per line |
| <kbd>C</kbd> in the [value list](finding-rows.md#unique-values-pick-from-a-list) | The ticked values, or the one under the cursor |

In the list each value comes once, in the order it is first met. Numbers are written
bare, dates as `DATE '2026-03-14'` and dates with a time as
`TIMESTAMP '2026-03-14 19:15:00.000'`, and everything else in single quotes, with a
quote inside a value doubled. Empty cells are left out, and the bottom line says how
many.

The `WHERE` keeps the same rows as the filters on screen:

```sql
WHERE region IN ('North', 'South')
  AND total_amount > 100
  AND regexp_like(customer_name, '^J')
```

A filter typed as text (a pattern) becomes `regexp_like`; on a number or a date
column it reads the value as text, `regexp_like(CAST(ordered_at AS varchar), '^2026-03')`.
A value of a date column is a typed literal, as in the list. A filter on a list of
values keeps the empty cells the same way cuadro does: `not in` keeps them, so the
condition says `OR region IS NULL`. A filter on a column made from a
[key of a map](maps.md) is written as the map's element, `attrs['plan']`. A filter on a
column of the grouped table has no place in a `WHERE` and is left out; the bottom line
says so.

## Save the view as CSV

Press <kbd>w</kbd>. You'll be asked for a file name, already filled in for you:
`orders.csv` becomes `orders.export.csv`. Edit it if you like, then press
<kbd>Enter</kbd>. <kbd>Esc</kbd> cancels.

**You get what you see.** The file has your filters, sorts and grouping applied, not
the original data, and only the columns that are shown, in the order on screen: a
[hidden column](wide-tables.md) is left out and a pinned one comes first.

Good to know:

- The file is saved in the current directory unless you type a path. `~/exports/`
  and `/tmp/x.csv` both work.
- `.csv` is added if you leave it off.
- Folders that don't exist yet are created.
- If the file already exists you get a warning first. A failed save never damages
  the file it was going to replace.
- Empty cells are saved as empty fields, not `∅`.
- A date with a time is saved as the table shows it, `2025-03-01 06:27:00.000`, with
  as many digits of a second as the column has (three, six or nine). Opened again, it
  reads back as the same times.
