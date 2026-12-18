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
| <kbd>/</kbd> | Narrow the list by name; the cursor goes to the name as typed, else the first that starts with it. While you type, <kbd>Tab</kbd> hides or shows |
| <kbd>Esc</kbd> / <kbd>i</kbd> | Close |

With the mouse, a click on a line puts the cursor on it, and a double click does what
<kbd>Enter</kbd> does there: it goes to the column, and on a key line of a map opened
with <kbd>(</kbd> it makes the key's column first. The heading and the border are not
lines. A click outside the list closes it, even while you type after <kbd>/</kbd>,
where <kbd>Esc</kbd> only ends the typing; a double click outside only closes it, and
does not act on the table behind. A click on a line while you type moves the cursor and
the typing goes on. The wheel moves the cursor.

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
wrapped. A cursor moves in it with Vim's keys. A wrapped line counts as a line.

An *item* is a run of characters between separators. The separators are blanks,
`|`, `,`, `;`, `=`, brackets (`[]`, `()`, `{}`, `<>`) and quotes. In `12|7|305` the items
are 12, 7 and 305, so <kbd>w</kbd> goes from one to the next and <kbd>y</kbd> copies
one. A decimal, a negative number, an id or a date stays whole: `6.34`, `-3`, `ord_12`
and `2025-03-01` are one item each. The line at the bottom says where the cursor is:
`item 14 of 230 · character 52 of 1,040`.

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd> | One character left / right |
| <kbd>j</kbd> / <kbd>k</kbd> | One wrapped line down / up, in the same column. <kbd>gj</kbd> / <kbd>gk</kbd> do the same |
| <kbd>w</kbd> / <kbd>b</kbd> / <kbd>e</kbd> | The next item / the start of the item / its end |
| <kbd>ge</kbd> | The end of the item before |
| <kbd>W</kbd> / <kbd>B</kbd> / <kbd>E</kbd> / <kbd>gE</kbd> | The same by words between blanks |
| <kbd>0</kbd> / <kbd>^</kbd> / <kbd>$</kbd> | Start / first letter / end of the line. <kbd>2</kbd><kbd>$</kbd>: the end of the next line |
| <kbd>g_</kbd> | The last letter of the line |
| <kbd>g0</kbd> / <kbd>g^</kbd> / <kbd>g$</kbd> | Start / first letter / end of the wrapped line |
| <kbd>gg</kbd> / <kbd>G</kbd> | First / last line, in the same column. <kbd>5G</kbd>: line 5 |
| <kbd>Ctrl-d</kbd> / <kbd>Ctrl-u</kbd> | Half a page down / up |
| <kbd>f</kbd> / <kbd>t</kbd> | To the next character you type / just before it. <kbd>F</kbd> and <kbd>T</kbd> go back |
| <kbd>;</kbd> / <kbd>,</kbd> | The last <kbd>f</kbd> <kbd>t</kbd> <kbd>F</kbd> <kbd>T</kbd> again, the same way / the other way |
| <kbd>/</kbd> / <kbd>?</kbd> | Search forward / back. The matches are highlighted |
| <kbd>n</kbd> / <kbd>N</kbd> | The next / previous match, in the way of the search. Past the end, it goes round and says so |
| <kbd>*</kbd> / <kbd>#</kbd> | Search the item under the cursor forward / back, as a whole item |
| <kbd>v</kbd> | Select. The keys above grow the selection. <kbd>Enter</kbd> goes to the next line |
| <kbd>y</kbd> | Copy the selection, or else the item under the cursor. On a separator, the item after it |
| <kbd>Y</kbd> | Copy the whole value |
| A number | Repeat the key: <kbd>5</kbd><kbd>l</kbd>, <kbd>3</kbd><kbd>w</kbd> |
| Click / drag | Place the cursor / select |
| <kbd>Esc</kbd> | Leave the selection, then the search, then close |

The search is plain text, not a pattern: `.` finds a dot. It ignores case unless you
type a capital letter. <kbd>*</kbd> and <kbd>#</kbd> find the item only where it stands
whole, with its case, and the line at the bottom shows it as Vim does: `/\<205\>`.
While you type the search, <kbd>Ctrl-u</kbd> clears it, <kbd>Ctrl-w</kbd> deletes the
last word, and <kbd>Backspace</kbd> on an empty search leaves it.

A line break in the value ends a line, as in Vim: <kbd>0</kbd>, <kbd>$</kbd> and
<kbd>f</kbd> stay inside it, and <kbd>w</kbd> and <kbd>b</kbd> stop on an empty line.
<kbd>g</kbd> waits for the next key, as in Vim; a key that makes no <kbd>g</kbd> motion
does nothing.

Wide characters (Chinese, Japanese, emoji) take two cells, and the value wraps by
cells, so they show whole. An emoji made of several, or a letter with an accent
written apart, counts as one character.

A value that is a map or a list is shown one line per key. See [Maps](maps.md).

## The row card

<kbd>K</kbd> shows the row under the cursor as a list of column and value, in a panel at
the right of the table. It follows the cursor, so moving down the table reads row after
row without scrolling sideways. In a narrow pane the card opens over the table.

| Key in the card | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move between fields |
| <kbd>/</kbd> | Narrow the fields by name; the cursor goes to the name as typed, else the first that starts with it |
| <kbd>Enter</kbd> | Go to that column in the table |
| <kbd>l</kbd> | Open the whole value of the field |
| <kbd>y</kbd> | Copy the value |
| <kbd>Esc</kbd> | Back to the table; the card stays open |
| <kbd>K</kbd> | Close the card |

With the mouse, click a field to work in the card and click a cell to go back to the
table. Hidden columns are listed last in the card, so nothing of the row is out of reach.
