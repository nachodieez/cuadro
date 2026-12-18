# Finding rows

There are three ways to find rows. **Search** jumps between matches and keeps every row.
**Filter** hides the rows that don't match. **Unique values** lets you tick the values
to keep in a list.

## Search: jump to a match

Press <kbd>/</kbd>, type, and press <kbd>Enter</kbd> to jump to the first row in the
current column that contains it. Case doesn't matter. While you type, the prompt names
the column it looks in and how many rows match, or says `no match`. <kbd>n</kbd> goes
to the next match and <kbd>N</kbd> to the previous one. <kbd>Esc</kbd> ends the search
(with a block selected, the first <kbd>Esc</kbd> clears the block and the search stays).

## Filter: keep only matching rows

Press <kbd>f</kbd> on a column and type a condition. The table updates as you type,
and the prompt says how many rows are left. <kbd>Enter</kbd> keeps the filter and
<kbd>Esc</kbd> throws it away.

| You type | Keeps rows where the column… |
|---|---|
| `> 500` | is over 500 (also `<`, `>=`, `<=`) |
| `= 500` | is exactly 500 |
| `= North` | is exactly `North` |
| `!= North` | is anything but `North` |
| `= (null)` | is empty |
| `!= (null)` | is not empty |
| `in ["North","South"]` | is `North` or `South` |
| `not in ["North","South"]` | is anything but those |
| `Lap` | contains `Lap` somewhere |

Some details:

- `>`, `<`, `>=` and `<=` only work on number columns.
- Plain text is **case-sensitive**: `lap` won't find `Laptop`. Put `(?i)` in front to
  ignore case: `(?i)lap`.
- Plain text is actually a regular expression, so `^North` means "starts with North".
  A `.` matches any character, which is why `3.5` also finds `305`.
- A list goes in square brackets with each value in double quotes, and works on any
  column: `in ["500","750"]`. Write `null` without quotes for empty cells:
  `in ["North", null]`. `not in` keeps empty cells unless `null` is in the list. You
  rarely type one; the unique values list below writes it for you.

Filters add up. Filter `region` to `= North`, then move to `amount` and filter
`> 500`, and you see northern orders over 500. <kbd>F</kbd> removes every filter.

While a filter is on, the status line says how many rows are left of the whole table
and their share: `Row 1/1,204 of 61,000 rows (2.0%)`. When the line is too long for
the pane, it is shortened from the end; the row count always stays.

### Paste a list

To keep the rows of a list you have elsewhere (from a spreadsheet, a query or a
message), copy the list and paste it into cuadro: on the table, a paste opens the
filter on the cursor's column with the list in it. The list can be one value per
line, values separated by tabs, or a SQL list such as `('a', 'b')`, which is what
<kbd>C</kbd> copies. Quotes around the values are taken off. The prompt shows how many
values came and how many rows they keep; <kbd>Enter</kbd> keeps the filter.

A paste is never read as keys, so pasting on the table cannot run a command. In a
prompt that takes text, such as the search, the first line of the paste is typed.

### Filter by the cell under the cursor

<kbd>*</kbd> keeps the rows with the value under the cursor, as <kbd>*</kbd> in Vim finds
the word under the cursor: on a `North` cell of `region` it adds the filter `= North`.
On an empty cell it keeps the empty ones. With a [selected block](copy-and-export.md#copy-a-block-of-cells),
it keeps the rows holding any of the values of the selected rows in the cursor's column.
The cursor stays on the row it was on.

<kbd>x</kbd> is its twin: it drops the rows with the value under the cursor
(`!= North`), and on an empty cell it drops the empty ones. With a selected block it
drops every value of the selected rows in the cursor's column. The cursor stays on its
line, on the row that takes the place of the one dropped.

Press <kbd>x</kbd> on another value of the same column right after, and the column
still has one filter, with both values in it: `not in ["North","South"]`. On a column
with empty cells, <kbd>x</kbd> writes `not in ["North"]` even for one value, because
`!=` would drop the empty cells too.

## Step back: undo and redo

<kbd>U</kbd> puts the table back as it was before the last change, and the bottom
line says what it took back: `undid: filter status = closed`. <kbd>Ctrl-r</kbd> makes
the change again. A change is anything that reshapes the table: a filter added or
cleared (by any key, a paste, a chart or a compare), a sort, a column hidden, shown or
pinned, a group-by run or cleared, a column made from a map key. Moving the cursor,
widths and the theme are not changes.

| Key | Does |
|---|---|
| <kbd>U</kbd> | Undo the last change |
| <kbd>Ctrl-r</kbd> | Redo the change undone last |

The cursor stays on its row when the row is still in the table, on the same line of
the screen. Each tab keeps its own last 50 changes, and a new result in the tab starts
afresh. As in an editor, a new change after an undo drops what could be redone. In a
prompt, <kbd>U</kbd> is a letter like any other.

## Unique values: pick from a list

<kbd>u</kbd> lists every distinct value in the current column, the most common first,
with a count next to each and its share of the rows (the rows the other filters
leave). <kbd>m</kbd> adds the sum of a number column for each value and its share of the
whole sum. Move with <kbd>j</kbd> / <kbd>k</kbd> and press
<kbd>Enter</kbd> to filter the table to that value. <kbd>Esc</kbd> closes the list.

On a column of [maps](maps.md), <kbd>u</kbd> lists the keys of the maps instead, since
every whole map is different.

To keep several values, tick them first: <kbd>Space</kbd> ticks the value under the
cursor (the cursor stays on it), and <kbd>Enter</kbd> then keeps every ticked value.

Open the list again on a column you filtered this way and it shows every value
again, with the ones you kept ticked, as a spreadsheet's filter box does. Change the
ticks and <kbd>Enter</kbd> replaces the filter; tick every value and the filter goes.

| Key | Does |
|---|---|
| <kbd>Space</kbd> | Tick or untick the value |
| <kbd>a</kbd> | Tick every value in the list. Again: untick them |
| <kbd>m</kbd> | Sum a number column for each value, with each sum's share of the whole. Again: the next number column, then none |
| <kbd>C</kbd> | Copy the ticked values, or the one under the cursor, as a SQL list |
| <kbd>y</kbd> | Copy the value under the cursor, as the table writes it |
| <kbd>M</kbd> | Copy the list as a Markdown table |
| <kbd>Enter</kbd> | Keep the ticked values. Nothing ticked: keep the value under the cursor |
| <kbd>Esc</kbd> | Close without filtering |

To drop a few values instead, press <kbd>a</kbd> to tick them all, untick the ones
you don't want, and press <kbd>Enter</kbd>.

<kbd>M</kbd> copies a table with each value, its rows and its share of the rows, and
with <kbd>m</kbd> on, the sum and its share of the whole sum too. With values ticked it
copies those; with the list narrowed by <kbd>/</kbd>, the ones left; otherwise the whole
list. The bottom line says what was copied. A list of more than 500 values is refused,
as for the table's <kbd>M</kbd>.

Long list? Press <kbd>/</kbd> and type to narrow it, then <kbd>↑</kbd> / <kbd>↓</kbd>
and <kbd>Enter</kbd> as before. The value as typed comes first, then the values that
start with it, then the others (upper and lower case alike), so <kbd>Enter</kbd> on the
first line keeps the value you typed. While you type, <kbd>Tab</kbd> ticks, because
<kbd>Space</kbd> is part of what you are typing. <kbd>Esc</kbd> stops typing. Ticks
stay when you narrow the list again, so you can collect values from several searches.

With a [mouse](moving-around.md#mouse), click a column's name to open its list, click
values to tick them (the box in the list's heading ticks them all), and click **OK**.

It's the easy way to filter when you don't know exactly how a value is spelled.
Columns with more than 500 distinct values show the top 500, and the title says
`[top 500]`.
