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
It is cut with `…` like any long value. A cell that is a JSON list (`["gift","rush"]`)
is drawn as it is when it fits its column, and as `[2 items]` when it does not. What
you copy or save is still the raw value.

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
`qty_by_product has 300 keys, keyed by data: L opens it as rows`; the key list
(<kbd>u</kbd>) still counts its keys, and makes one key a column. Such a map opens as
[rows](#a-map-as-rows-l) instead.

The first <kbd>(</kbd>, <kbd>u</kbd> or column list on a map reads every row of it
once; what it found is kept while the tab lives, so opening, closing and undoing read
nothing again. A large map is read while the table stays usable, with `reading
details…` in the bottom line. One map is read at a time: a <kbd>(</kbd> on another
large map meanwhile waits its turn, says `reading` with that map's name, and opens
when its read is done. Closing the tab, or the map the column belongs to, before then
drops it.

## A closed map: pick a key

A map does not need to be open to work with its keys. The column commands ask which key
when the cursor is on a closed map:

- <kbd>f</kbd>, <kbd>s</kbd>, <kbd>b</kbd> and <kbd>D</kbd> open the key list to pick one key: type
  to narrow it (the key named as typed comes first, then the keys that start with it,
  then the others, upper and lower case alike), <kbd>Enter</kbd> picks the first line,
  <kbd>Esc</kbd> leaves with nothing changed. The
  key's column then appears right after the map, the cursor goes to it, and the command
  runs there as on any column: the filter prompt, a sort (again on the same key: the
  other way, then none), a key of the group-by, or the prompt that
  [compares with another tab](tabs.md#compare-two-tabs). So the filter, the sort, the
  group or the comparison has a name on screen. Like a filter, a comparison made so is
  one step with the key's column, and <kbd>Esc</kbd> at its prompt takes the column
  away.
- In the filter prompt of a key column two more words work: `has` keeps the rows whose
  map has the key (a value that is not `null` and not an empty text), `no` keeps the rows
  without it. They are the words for `!= (null)` and `= (null)`, which work too, and the
  status line says `Filter details.coupon: has`.
- A filter made this way is one step for <kbd>U</kbd>: `column details.coupon, filter
  details.coupon has`, which takes the filter and the column back together.
  <kbd>Esc</kbd> in that prompt takes the key's column away again (a column that was on
  screen before the pick stays), so nothing is left to undo.
- <kbd>s</kbd> on a map that is itself sorted by its text, and <kbd>b</kbd> on a map that
  is itself a group key, take that back as on any column. A grouped table has no maps to
  pick from: there <kbd>f</kbd>, <kbd>s</kbd> and <kbd>b</kbd> act on the column itself.

<kbd>p</kbd> on a closed map draws a bar per key: the share of the rows on screen that
have it, the most common first. <kbd>Tab</kbd> turns the bars into the sum of each key's
values, for the keys that hold numbers and are not ids; the title says how many keys
are left out. On a bar, <kbd>Enter</kbd> charts that key as <kbd>p</kbd> charts its
column (a histogram for a measure, bars for a text or a flag, the keys of a key that
holds maps), with <kbd>Esc</kbd> back to the keys (and from a chart opened from the key
list, back to the list);
<kbd>f</kbd> keeps the rows that have the key, <kbd>o</kbd> goes to the first of them.
See [Charts](plots.md#the-keys-of-a-map). On a map keyed by data, <kbd>p</kbd> draws the
sum of its values per key over the rows on screen (see
[Charts](plots.md#a-map-keyed-by-data)): the 30 largest when its keys are words or
ids, every key in key order when they are numbers, so a map of `bin → count` draws its
histogram. A map that is not keyed by data and whose keys are all numbers opens on its
sums in key order too, whatever the number of keys; <kbd>Tab</kbd> shows the share of
rows with each key, in the same order.

## Seeing a map without opening it

- **Column list (<kbd>i</kbd>).** A map's line names its keys with their share of rows,
  as many as fit: `7 keys  channel 92% · items 92% · total 92% …`. Its `empty` counts
  the empty cells and the empty maps (`{}`). <kbd>(</kbd> on the map's line opens it
  inside the list, the table as it is: each key gets its own line, indented under the
  map (`· channel`), with its kind, `empty` (the share of rows without the key),
  different values and shape, as a column's line has. <kbd>)</kbd> on the map's line or
  on one of its keys closes it in the list; it stays open the next time the list opens.
  On a key line <kbd>Space</kbd> shows the key as a column right after the map, or hides
  it again; <kbd>Enter</kbd> goes to its column, <kbd>!</kbd> pins it, <kbd>e</kbd> shows
  its info box, and <kbd>/</kbd> finds keys by their name (`details.coupon`), with their
  map, the cursor on the line that answers best (the name as typed, then a name that
  starts with it), not on the map. A key column whose key no row on screen has is still
  listed as a key line. A key line is dim until its column is on screen. A map keyed by data says
  `keyed by data  300 keys` and does not open in the list; <kbd>L</kbd> on its line
  opens it as rows. A map that is open in the
  table is listed as its key columns, as always.
- **Info box (<kbd>e</kbd>).** On a map: how many keys, the keys per map (the median and
  the most, counting the keys with a value), and the keys with their type (number, text,
  flag, map, list) and share of the rows, the most common first, twelve at most, then
  how many more (<kbd>Enter</kbd> there opens the key list). <kbd>Enter</kbd> on a key
  keeps the rows that have it; on `Empty or {}` it keeps the empty cells and every empty
  map, however it is spaced (`{ }`). Beside all rows a key's type goes with its name
  (`channel · text`). On a key column, the usual box of its kind. A value in braces
  that is not JSON (`{template}`) is text, not a map.
- **Row card (<kbd>K</kbd>).** A map is one line per key, indented under the map's name
  (whose line says `{5 keys}`), in the order of its keys in the table; a map inside a
  key is indented once more, three levels down at most. <kbd>Enter</kbd> on a key's line
  goes to that key's column, shown right after the map when it is not on screen;
  <kbd>l</kbd> opens its value, <kbd>y</kbd> copies it, and <kbd>/</kbd> finds a key by
  its path, the cursor on the line that answers best.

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
| Type | What its values are: number (also when written as text, `"412"`), text, flag, map or list |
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
| <kbd>f</kbd> | Filter on the key under the cursor: its column after the map, and the filter prompt |
| <kbd>p</kbd> | Chart the key under the cursor as <kbd>p</kbd> charts its column; closing the chart comes back to the list |
| <kbd>y</kbd> | Copy the key under the cursor |
| <kbd>M</kbd> | Copy the keys as a Markdown table: the ticked ones, else the ones listed |
| <kbd>Esc</kbd> | Close |

So "which rows have `channel` = `web`?" is: <kbd>f</kbd> on the map, `chan`,
<kbd>Enter</kbd>, `= web`, <kbd>Enter</kbd>. Or <kbd>(</kbd>, then <kbd>f</kbd> on
`details.channel`. Or <kbd>u</kbd>, go to `channel`, <kbd>Enter</kbd>, tick `web`,
<kbd>Enter</kbd>. "Which orders used a coupon?" is <kbd>f</kbd> on the map, `coup`,
<kbd>Enter</kbd>, `has`.

A key made into a column with <kbd>c</kbd> or <kbd>Enter</kbd> sits right after its map,
which stays on screen; <kbd>H</kbd> hides the map if you no longer need it.

Good to know:

- Key columns last until a new result replaces the table; a result run again opens with
  its maps closed.

## Keys in SQL, in other tabs and for agents

A key column stands for the key, not for a column of the file:

- <kbd>W</kbd> writes a filter on it as the map's element,
  `TRY_CAST(element_at(details, 'total') AS DOUBLE) > 100`, and a deeper key through a
  JSON path. What it writes, and what it refuses (the `map.…` column, the columns
  <kbd>L</kbd> made), is in [Copy for a SQL query](copy-and-export.md#copy-for-a-sql-query).
- <kbd>D</kbd> on a key column compares on that key: the other tab is searched for the
  same key of the same map, whether it shows it, has it folded or never made it, and
  nothing is added there. When it has no such map, or no row there has the key, the
  bottom line says so; a tab with a column of the key's name instead (a file saved
  with <kbd>w</kbd>) is compared on that column. Numbers match by value: whole numbers
  in one result and decimals in the other (`8` and `8.0`), and long ids digit for
  digit. A key that is text in the other result (some of its values are not numbers)
  matches by spelling, so `8` there does not match `8.0` here.
- Agents name a key by its path: `cuadro ctl filter
  '{"column":"details.total","query":"> 100"}'` works whether or not the key is shown,
  and shows its column beside the map, as a pick does. `keys`, `open`, `close` and
  `long` are the ctl twins of <kbd>u</kbd>, <kbd>(</kbd>, <kbd>)</kbd> and <kbd>L</kbd>:
  see [Agents and scripts](agents.md#maps).

## A map as rows (<kbd>L</kbd>)

<kbd>L</kbd> on a map column opens a new tab with one row per entry of the map, right
after the tab you are in. It is named `<tab> ▸ <column>` (`orders ▸ qty_by_product`),
and holds every column of the table as it is shown (hidden columns are left out), in
the same order, with `qty_by_product.key` and `qty_by_product.value` in the map's
place; the map itself is left out. The bottom line says what was made:
`2,000 rows → 7,012 entries`, and how many rows had none.

- **Which rows.** The rows on screen: the filters on at that moment, in the order of
  the table, each row once per entry, in the order the map writes them. A row with no
  entry (an empty cell, `{}`, a cell that is not a map) is kept once, with an empty
  key and value; a key that is itself empty reads `""`, as it does everywhere a key is
  drawn (the cells, the key list, the info box, the column list, the row card, charts).
  A key written twice in a map is one entry, with the value written last.
- **Types.** The key and the value columns are typed as a key column is: numbers,
  then decimals, then text, numbers written as text counting (`"412"`). A nested map
  or list stays its JSON text, which <kbd>(</kbd> or <kbd>L</kbd> opens again in the
  new tab.
- **An ordinary table.** Every key works there: <kbd>u</kbd> on the key counts each
  key, <kbd>b</kbd> on it and a sum of the value gives the total per key, filters,
  charts, copies and saves. It has its own undo.
- **A snapshot.** What you do in the first tab afterwards does not change it. Made from
  a cut result, it says so as its source does (`first 2,000 rows only`). A new
  result never replaces it (it replaces the first tab, as results do); <kbd>q</kbd>
  <kbd>q</kbd> closes it. See [Tabs](tabs.md#a-map-or-a-list-as-rows).
- **Where.** <kbd>L</kbd> works on any map, not only one keyed by data, on a key column
  that holds maps (`details.shipping`), in the key list (<kbd>u</kbd>) and on a map's
  line in the column list (<kbd>i</kbd>). A grouped table, or one with no rows on
  screen, says why not. A list opens the same way: see [Lists](lists.md).
