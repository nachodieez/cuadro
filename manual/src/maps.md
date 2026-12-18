# Maps

Some columns hold a map: a set of keys with a value each, so that one column can carry
what would otherwise be many. In a result file a map is one long line, such as
`{"channel":"web","items":2,"total":"12.50"}`. cuadro reads such a column at several
distances, and can open it into columns.

A map from a Parquet or NDJSON file (a struct or a list column) is read as its JSON
text, so it works the same way as one from a CSV. A column where some rows hold `{}`, an
empty map, is still a map column.

## In the table

A map cell is drawn as `channel: web · items: 2 · total: 12.50`, with the keys dimmed,
in the order the map is written. A map inside the map is `{2 keys}`, a list `[3 items]`.
It is cut with `…` like any long value. What you copy or save is still the raw value.

## A map as a folder of columns

<kbd>(</kbd> on a map column opens it: its keys become columns where the map was, the
most common key first, and the map itself steps aside. The status line says how many
keys opened, such as `details: 5 keys opened, 2 more in details.…`.

- **Which keys.** The keys found in at least 10% of the rows, at most 30. The other
  keys stay together in one column named `details.…`, a smaller map holding only those
  keys, so a long tail of rare keys does not flood the table and no value is hidden.
  <kbd>(</kbd> on `details.…` opens all of its keys too. A key that is always `null`
  or empty has no value to show, so it is not opened; the key list still lists it.
- **Names.** A key column is named by its path: `details.channel`. A key that is not a
  plain word (empty, or with a dot, a space, a slash, a quote or a bracket in it) is
  written `details["gift wrap"]`, and so is a key named `…`, which is never taken for
  the `details.…` column. In the header the map's part of the name is dim, and
  when the column is narrow it is cut first, so the key stays readable (`…total`). A
  column of the file that already has a key column's name is never taken for it: the
  key column is then written `details["total"]`.
- **What a key column holds.** Every row is read to decide, never a sample. Whole numbers,
  then decimal numbers, then text: a number written as text (`"412"`, `"4.1"`) counts
  as a number, but text with a leading zero (`"007"`) stays text. No digit is ever
  lost: whole numbers past the usual range (ids such as `18446744073709551615`) make a
  column of whole numbers from 0 up when none is below zero, and text otherwise, and so
  does a whole number too long for a decimal column next to decimals. When other
  values make the column text, a value that was text keeps its spelling (`"1.10"` stays
  `1.10`, not `1.1`), and a value that was a JSON number is written as JSON writes it.
  `true` and `false` make a flag column. A row whose map lacks the key, or holds `null`
  or an empty text there, has an empty cell, which sums and charts leave out.
- **Nested maps.** <kbd>(</kbd> on a key column that is itself a map opens it one level
  deeper: `details.shipping` becomes `details.shipping.method` and
  `details.shipping.days`. A text that holds JSON (`"{\"site\":\"shop\"}"`) counts as a
  nested map too.
- **Closing.** <kbd>)</kbd> on any key column closes its map: the key columns go and the
  map is back. On a key of a nested map it closes that one only; on a key of the outer
  map it closes both. A filter or a sort on a key keeps applying and stays named in the
  status line, as on a hidden column. Opened again, the map comes back at once.
- **Undo.** Opening and closing are one step each for <kbd>U</kbd>, named
  `open details (5 keys)` and `close details`.

A key column sorts, filters, groups, charts, copies and saves like any other column. A
table that is grouped has no maps to open: ungroup first (<kbd>B</kbd>).

A map keyed by data is not opened: one column per key would make no sense. That is a
map with more than 30 different keys (more than <kbd>(</kbd> opens at once) that has
either more than 200 of them, or keys of which more than half look like data, with
more digits than letters (ids, codes or dates: `P-0015`, `2026-03-02`). A map with 30
keys or fewer always opens, even with keys such as `p50` and `p99`. <kbd>(</kbd> says
`qty_by_product has 300 keys, keyed by data: not opened`; the key list (<kbd>u</kbd>)
still counts its keys, and makes one key a column.

The first <kbd>(</kbd>, <kbd>u</kbd> or column list on a map reads every row of it
once; what it found is kept while the tab lives, so opening, closing and undoing read
nothing again. A large map is read while the table stays usable, with `reading
details…` in the bottom line. One map is read at a time: a <kbd>(</kbd> on another
large map meanwhile waits its turn, says `reading` with that map's name, and opens
when its read is done. Closing the tab, or the map the column belongs to, before then
drops it.

## One map: every key

<kbd>Enter</kbd> on a map cell (or a double click) opens it with one line per key, in
alphabetical order. A map or a list inside the map is indented under its key.

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move between keys |
| <kbd>/</kbd> | Narrow the lines by key or by value |
| <kbd>y</kbd> | Copy the value on this line |
| <kbd>Y</kbd> | Copy the whole map as it is written |
| <kbd>c</kbd> | Make the key on this line a column of the table, a nested one too (`details.shipping.method`) |
| <kbd>Esc</kbd> | Undo the narrowing, then close |

## Every map of a column: the key list

<kbd>u</kbd> on a map column lists the keys found in the rows on screen (a filter
applies), the most frequent first:

| Column | Says |
|---|---|
| Rows | How many rows have a value under the key, one that is not `null` and not an empty text. A key whose values are all `null` or empty is listed with 0 |
| Share | That number as a share of the rows that hold a map |
| Values | How many different values the key has |
| Most common | The value seen most often, and in how many rows |

| Key | Does |
|---|---|
| <kbd>/</kbd> | Narrow the keys by name |
| <kbd>Enter</kbd> | Make the key a column and open its values with their counts: tick some and <kbd>Enter</kbd> filters the table to the rows whose map has them |
| <kbd>Space</kbd> | Tick the key (<kbd>Tab</kbd> while typing a search) |
| <kbd>a</kbd> | Tick every key, or none |
| <kbd>c</kbd> | Make the ticked keys columns, in the order of the list, or the one under the cursor |
| <kbd>y</kbd> | Copy the key under the cursor |
| <kbd>M</kbd> | Copy the keys as a Markdown table: the ticked ones, else the ones listed |
| <kbd>Esc</kbd> | Close |

So "which rows have `channel` = `web`?" is: <kbd>(</kbd>, then <kbd>f</kbd> on
`details.channel` and `= web`. Or, without opening the map: <kbd>u</kbd>, go to
`channel`, <kbd>Enter</kbd>, tick `web`, <kbd>Enter</kbd>.

A key made into a column with <kbd>c</kbd> or <kbd>Enter</kbd> sits right after its map,
which stays on screen; <kbd>H</kbd> hides the map if you no longer need it.

Good to know:

- Key columns last until a new result replaces the table; a result run again opens with
  its maps closed.
