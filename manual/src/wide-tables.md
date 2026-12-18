# Wide tables

A result with many columns does not fit the screen. These keys keep the columns you
care about in sight, and let you read one row or one long value whole.

## Hide and pin columns

| Key | Does |
|---|---|
| <kbd>H</kbd> | Hide the column under the cursor |
| <kbd>!</kbd> | Pin the column: it moves to the left and stays there while the others scroll. Again: unpin it |
| <kbd>0</kbd> / <kbd>$</kbd> | Go to the first / last column |
| <kbd>i</kbd> | List every column, hidden ones included |

The bottom line counts the hidden columns: `Col 3/14 · 2 hidden`. A line `│` follows the
pinned columns.

## The column list

<kbd>i</kbd> lists every column, hidden ones included, one line each, so a wide result
answers "what is in here" at a glance:

```
column        kind      empty  values  shape
order_id      id           0%   1,240  all different
amount        measure    2.3%     611  ▁▃█▆▃▁▁▁  median 24 (3 to 120) · mean 61.4
status        category     0%       4  closed 57% · active 31% · paused 11%
created_at    date         0%   1,212  ▂▃▃▅▅▆██  2026-01-02 to 2026-07-31
```

Each line gives the column's kind (the same as in the [info box](moving-around.md#a-quick-look-at-a-column)),
its share of empty cells, how many different values it holds, and a shape that depends
on the kind:

| Kind | Shape |
|---|---|
| measure | Eight bars: how the rows spread from the smallest value to the largest; then the median with its usual range, p10 to p90 (from ten rows), and the mean. In a narrow pane the range goes first, then the mean; a value is never cut |
| date | Eight bars: the rows over the span; then the first and the last day |
| category, flag | The values with their share of the rows, the most rows first, as many as fit |
| id | `all different`, or how many values appear again (`330 repeat`) |
| map | How many keys the maps hold |

When a few values are far larger than the rest, the bars of a measure spread over the
log of the values, so the picture is not one bar and seven empty ones. The facts are
about the rows in view: filter the table and the list describes what is left.

| Key in the list | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Move |
| <kbd>Enter</kbd> | Go to the column (and show it again if it was hidden) |
| <kbd>Space</kbd> | Hide or show the column |
| <kbd>a</kbd> | Show every hidden column; the bottom line says how many came back |
| <kbd>!</kbd> | Pin the column |
| <kbd>e</kbd> | Open the column's info box; <kbd>h</kbd> / <kbd>l</kbd> there move along the list, <kbd>Esc</kbd> comes back to the list |
| <kbd>/</kbd> | Narrow the list by name. While you type, <kbd>Tab</kbd> hides or shows |
| <kbd>Esc</kbd> / <kbd>i</kbd> | Close |

On a result of many rows the list opens at once and fills in its lines while it is
open; a line not read yet shows `…`.

Good to know:

- Hiding changes what you see, not the data. A filter or a sort on a hidden column keeps
  applying, and the bar still names it.
- What you see is what leaves: <kbd>Y</kbd> (copy the row) and <kbd>w</kbd> (save as
  CSV) take the columns that are shown, in the order on screen.
- A new result always opens plain, with every column shown and nothing pinned.

## Fitting columns

A table opens with every column fitted to its name and its values, up to 40 cells each,
so one column with huge values cannot take the whole screen. <kbd>=</kbd> fits them again
the same way. A value that is cut ends in `…`. <kbd>_</kbd>
fits the column under the cursor whole, as wide as the screen allows.

When a few cells are left after the last whole column, the next one is drawn too, cut at
the edge, so you can see what comes next.

Numbers sit at the right of their column, so the digits line up. They are never
reformatted: an id stays the plain full number.

## The whole value of a cell

<kbd>Enter</kbd>, or a double click, opens the value of the cell in a window of its own,
wrapped and scrollable.

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd>, <kbd>PageDown</kbd> / <kbd>PageUp</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Scroll |
| <kbd>y</kbd> | Copy the value |
| <kbd>Esc</kbd> | Close |

A value that is a map or a list is shown one line per key. See [Maps](maps.md).

## The row card

<kbd>K</kbd> shows the row under the cursor as a list of column and value, in a panel at
the right of the table. It follows the cursor, so moving down the table reads row after
row without scrolling sideways. In a narrow pane the card opens over the table.

| Key in the card | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move between fields |
| <kbd>/</kbd> | Narrow the fields by name |
| <kbd>Enter</kbd> | Go to that column in the table |
| <kbd>l</kbd> | Open the whole value of the field |
| <kbd>y</kbd> | Copy the value |
| <kbd>Esc</kbd> | Back to the table; the card stays open |
| <kbd>K</kbd> | Close the card |

With the mouse, click a field to work in the card and click a cell to go back to the
table. Hidden columns are listed last in the card, so nothing of the row is out of reach.
