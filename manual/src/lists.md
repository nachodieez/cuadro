# Lists

A list column holds a list in each cell. Three spellings are lists:

- a JSON array: `[1, 2]`, `["gift", "rush"]`, `[{"sku": "A-1", "qty": 2}]`;
- the bracketed list some SQL engines write, elements not quoted: `[gift, rush]`, and
  `[, rush]` for an empty first element; an element in double quotes is whole, commas
  and all: `[a, "b,c"]` is `a` and `b,c`;
- any text, split at a separator, once you say so with <kbd>t</kbd> (below).

cuadro sees the first two by itself, as it sees a map: nearly every filled cell of a
sample is in brackets. The sample skips empty cells and empty lists (`[]`), so a column
whose first hundred lists are empty is still a list, and one whose filled cells are all
`[]` is a list with no elements. It is decided once, over the whole table, when the
column is first needed, and holds while the tab lives: a sort that puts `[]` first, a
filter that leaves only empty lists, or no rows on screen never change it (a kind chosen
with <kbd>t</kbd> still wins). The column list and the info box call its kind `list`.

A text with `|`, `,` or `;` is never taken for a list by itself: such a column is often
a label made of two parts (`north|retail`), and splitting it would be wrong.

## Read a text as a list (<kbd>t</kbd>)

In the info box (<kbd>e</kbd>), <kbd>t</kbd> goes through the kinds a column can be
read as; on a text column `list` is one of them (not on a map, whose commands follow its
keys). When the cells are not lists by
themselves, choosing `list` opens a prompt in the bottom line with the separator found
most often among `|`, `,` and `;`:

```text
 List: split segment at |_   (the separator found most often among | , ;)
```

Edit it if you need another (any text works), then <kbd>Enter</kbd>. The elements are
the parts between separators, without the blanks around them. <kbd>Esc</kbd> leaves the
kind as it was, and the next <kbd>t</kbd> goes past `list`. The choice holds for that
column while the tab lives, as other kinds chosen with <kbd>t</kbd> do.

## Seeing a list

- **Cells.** A list is drawn as it is when it fits its column, and as `[3 items]`
  (dim) when it does not, in every spelling.
- **Column list (<kbd>i</kbd>).** `list`, then the items per list (the median and the
  most) and the most common elements with the share of the rows that hold them:
  `2 per list · most 5  gift wrap 42% · oversize 41% …`. Its values are its different
  elements; its `empty` counts the empty cells and the empty lists.
- **Info box (<kbd>e</kbd>).** The rows with no item (`Empty or []`), the different
  elements, the items per list, then the elements with their rows and share, twelve at
  most. <kbd>Enter</kbd> on an element keeps the rows that hold it; on the first line,
  the rows with none.
- **One cell (<kbd>Enter</kbd>).** A JSON list opens a line per item, as before.

## Elements (<kbd>u</kbd>)

<kbd>u</kbd> on a list column lists each element with the rows on screen that hold it
and their share (a list holding an element twice counts once), the most rows first, and
`(no items)` for the rows with none. Tick some with <kbd>Space</kbd> and press
<kbd>Enter</kbd>: the rows whose list holds any of them stay. With nothing ticked,
<kbd>Enter</kbd> keeps the element under the cursor. Tick them all (<kbd>a</kbd>) and
untick a few, and the rows whose list holds **none of** those few stay, as `not in` does
for a list of values. Opened again, the list shows the ticks, and <kbd>Enter</kbd>
replaces the filter. <kbd>U</kbd> undoes it.

The filter compares elements whole, never as text found inside another: `ab` does not
keep a row whose list holds only `abc`. The bar writes it with the elements as a JSON
list, as a list of values is written:

```text
 Filter tags: holds ["gift","rush"]
```

`holds [null]` is the rows with no element (an empty cell, `[]`), and `""` the empty
element (`[, x]`, or `null` inside a JSON list); a list split at a separator says so:
`holds ["north"] split |`. The rows holding none of some elements read
`holds none of ["gift"]`. More than three elements are counted in the bar:
`holds (5 elements)`. You can type the same filters after <kbd>f</kbd>:
`holds ["gift","rush"]`, `holds none of ["gift"]`, and with a separator
`holds ["north"] split "|"`.

<kbd>W</kbd> (copy as SQL) writes it for a column that is an `ARRAY` of the elements'
type in the database, keeping the same rows the table keeps:

- The elements as numbers when every element of the column is a number, else quoted:
  `arrays_overlap(tags, ARRAY['gift', 'rush'])`.
- A list split at a separator is a text there, split the same way, its elements always
  quoted: `arrays_overlap(transform(split(segment, '|'), x -> trim(x)), ARRAY['north'])`.
- No element: `(tags IS NULL OR cardinality(tags) = 0)`; for a split text
  `(segment IS NULL OR trim(segment) = '')`.
- The empty element: `any_match(tags, x -> x IS NULL OR x = '')` (only `IS NULL` in a
  number array).
- `holds none of`: `NOT coalesce(arrays_overlap(tags, ARRAY['gift']), false)`, so a list
  with a `null` in it is kept as the table keeps it.

When no SQL keeps the same rows (the elements are maps or lists, or true/false, or
numbers and texts together, a number written two ways such as `1` and `1.0`, or cells
in brackets in a list split at a separator) <kbd>W</kbd> copies nothing: the bottom line
starts with `Nothing copied:`, then names the filter and says why.

## Rows (<kbd>L</kbd>)

<kbd>L</kbd> on a list column opens a new tab with one row per item, as it does for a
[map](maps.md#a-map-as-rows-l): every column of the table as shown, with `tags.n` (the
item's place in its list, from 1) and `tags.item` in the list's place. A row with no
item is kept once, empty there. A rows tab made from a cut result says so as its source
does (`first 2,000 rows only`). Items are typed as a map's values are; an item that is
a map stays its JSON text, so <kbd>(</kbd> opens it in the new tab:
`lines.item.sku`, `lines.item.qty`.

## Charts (<kbd>p</kbd>)

<kbd>p</kbd> on a list column draws a bar per element: the rows that hold it and their
share, the most first. <kbd>Enter</kbd> keeps the rows holding the element under the
cursor, <kbd>o</kbd> goes to the first of them. See
[Charts](plots.md#the-elements-of-a-list).

## What stays as it was

Sort, group-by, <kbd>*</kbd>, <kbd>x</kbd> and compare (<kbd>D</kbd>) on a list column
work on the whole text, as on any text column.
