# Maps

Some columns hold a map: a set of keys with a value each, so that one column can carry
what would otherwise be many. In a result file a map is one long line, such as
`{"plan":"pro","count":"1200","mode":"dark"}`. cuadro reads such a column at three
distances.

## In the table

A map cell is drawn as `plan: pro · count: 1200 · mode: dark`, with the keys dimmed,
in the order the map is written. It is cut with `…` like any long value. What you copy
or save is still the raw value.

## One map: every key

<kbd>Enter</kbd> on a map cell (or a double click) opens it with one line per key, in
alphabetical order. A map or a list inside the map is indented under its key.

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move between keys |
| <kbd>/</kbd> | Narrow the lines by key or by value |
| <kbd>y</kbd> | Copy the value on this line |
| <kbd>Y</kbd> | Copy the whole map as it is written |
| <kbd>c</kbd> | Make this key a column of the table |
| <kbd>Esc</kbd> | Undo the narrowing, then close |

## Every map of a column: the key list

<kbd>u</kbd> on a map column lists the keys found in the rows on screen (a filter
applies), the most frequent first:

| Column | Says |
|---|---|
| Rows | How many rows have the key |
| Share | That number as a share of the rows that hold a map |
| Values | How many different values the key has |
| Most common | The value seen most often, and in how many rows |

| Key | Does |
|---|---|
| <kbd>/</kbd> | Narrow the keys by name |
| <kbd>Enter</kbd> | Make the key a column and open its values with their counts: tick some and <kbd>Enter</kbd> filters the table to the rows whose map has them |
| <kbd>Space</kbd> | Tick the key (<kbd>Tab</kbd> while typing a search) |
| <kbd>a</kbd> | Tick every key, or none |
| <kbd>c</kbd> | Make the ticked keys columns, or the one under the cursor |
| <kbd>y</kbd> | Copy the key under the cursor |
| <kbd>M</kbd> | Copy the keys as a Markdown table: the ticked ones, else the ones listed |
| <kbd>Esc</kbd> | Close |

So "which rows have `mode` = `dark`?" is: <kbd>u</kbd>, go to `mode`, <kbd>Enter</kbd>,
tick `dark`, <kbd>Enter</kbd>.

## A key as a column

A key made into a column is named after its map, `attrs.plan`, and sits right after
it. It sorts, filters, charts, copies and saves like any other column, and <kbd>H</kbd>
hides the map itself if you no longer need it. A row whose map has no such key has an
empty cell.

The column holds whole numbers when every value is one, so it sorts and sums as numbers;
otherwise it is text. Text such as `007` stays text, so no digit is lost.

Good to know:

- Only the keys of the map itself can become columns, not keys of a map nested inside.
- A key column lasts until a new result replaces the table.
- A table that is grouped has no maps to take keys from: ungroup first (<kbd>B</kbd>).
