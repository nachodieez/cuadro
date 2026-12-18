# Charts

cuadro draws charts in the pane, with text. A chart is of the rows the table shows
now: filter or sort first, and the chart follows. <kbd>p</kbd> draws the column under
the cursor, whatever it holds:

| Column | Chart |
|---|---|
| A number read as a measure | Histogram |
| A number read as a category or a flag | Bars: the rows of each value |
| A number read as an id | Bars, opened on "values by rows" |
| A text, or true and false | Bars: the rows of each value |
| A date | Rows per day (or week, month, hour) |
| A map (a column of key and value), closed | A bar per key: the share of rows with it ([below](#the-keys-of-a-map)) |

What a number column is read as is its kind, the one the
[info box](moving-around.md#a-quick-look-at-a-column) shows: cuadro's guess, or the one you chose
there with <kbd>t</kbd>. So <kbd>t</kbd> decides the chart too: a column of item counts
switched to a category draws bars, and back to a measure a histogram again.

From inside any chart, <kbd>v</kbd> brings in a second column, and the chart becomes
the cross of the two. The first column is the one the chart was opened on:

| First column | With a number | With a text | With a date |
|---|---|---|---|
| Number | Scatter | A box per value | The number over time |
| Text | Bars of the number's sum | A grid of counts | Rows of each value over time |
| Date | The number over time | Rows of each value over time | No chart |

A selected block of two columns draws the same chart, the left column first. A block
of a date, a number and a text draws the number over time, a line per value.

<kbd>b</kbd> (by) brings in a text column another way: it colours the dots of a
scatter by its values, or splits a time series into a line per value.

## Keys that mean the same in every chart

| Key | Does |
|---|---|
| <kbd>v</kbd> | Versus: pick a second column from a list |
| <kbd>b</kbd> | By: colour a scatter, or split a time series, by a text column |
| <kbd>m</kbd> | Measure: what a bar or a cell counts. Rows, then the sum, mean or median of a number column. A column read as an id is not offered: a sum of ids says nothing, and <kbd>v</kbd> from bars onto one says so |
| <kbd>Enter</kbd> | Keep what the cursor is on: a bin, a bar, a value, a cell, a period. Adds ordinary filters and closes |
| <kbd>o</kbd> | Go to a row of what the cursor is on, without filtering |
| <kbd>Tab</kbd> | Another view of the same columns, where a chart has one |
| <kbd>x</kbd> / <kbd>y</kbd> | Log scale along the bottom / up the side |
| <kbd>Y</kbd> | Copy the chart as text |
| <kbd>M</kbd> | Copy the numbers behind the chart as a Markdown table |
| <kbd>Esc</kbd> | Back to the chart before <kbd>v</kbd>, then close |
| <kbd>p</kbd> | Close |

The filters <kbd>Enter</kbd> adds are the ones the status line shows and
<kbd>F</kbd> clears. Press <kbd>p</kbd> again to see the chart of the rows that are
left: a way to look closer at one part.

A chart opens again as you left it: the same bin, bar or value, the same scales, the
same measure, step and view, the same colours or lines of <kbd>b</kbd>.
<kbd>Tab</kbd>, <kbd>m</kbd>, <kbd>b</kbd>, <kbd>x</kbd>, <kbd>y</kbd>, <kbd>+</kbd> and
<kbd>-</kbd> never move the cursor to another value, cell, bin, point or time.

## The list of columns

<kbd>v</kbd> lists every other column, with its kind beside it (number, text, date).
Columns named like an id (`id`, `order_id`) come last. <kbd>/</kbd> narrows the list
as you type, the column named as typed first, then the names that start with it;
<kbd>Enter</kbd> draws the column under the cursor. <kbd>Esc</kbd> first
clears what you typed, then closes the list.

When the two columns have no chart, the bottom line says so and the list stays open.

<kbd>b</kbd> opens the same kind of list with the text columns only, each with how many
different values it has, the fewest first. On a chart that is already coloured or
split, the first line is "no colour" or "no split".

## Histogram

Put the cursor on a number column and press <kbd>p</kbd>. The chart shows how the
values are spread: one bar per range of values (a bin), as tall as the rows in it.

- The title names the column, the rows, and how many cells are empty or zero. Empty
  cells are not drawn.
- Under the axis, a strip shows where the rows lie (see below). The status line names
  its numbers: `median 6.53 (p10 0 · p90 100) · mean 54.93`. A value is written the same
  way on every screen: a whole number without `.0`, and the mean with the decimals the
  values have (none from 100 up on whole numbers).
- In a narrow pane the status line leaves out whole parts, never a number cut: first
  why the scale is a log scale, then p10 and p90, the mean, the word `Filter` and the
  count of bins. The filters and `first N rows only` stay. The tab's name at the right
  of the line, when it is there ([Tabs](tabs.md)), goes before any of them.
- The bottom line of the chart reads the bin under the cursor: its range, its rows
  and their share, where it sits among the rows (`from p86 to p90`), and the rows at or
  above it with the share of the sum they hold. In a narrow pane, `at or above` becomes
  `≥` first, then the share of the sum and the percentiles are left out.
- When the largest value is fifty times the median or more, the chart opens on a log
  scale and the status line says why: `log X (max 1,521 × median)`. <kbd>x</kbd> goes
  back to a straight scale, and the chart opens again as you left it.
- On a log scale a column of zeros and values above zero has a bar for 0 alone at the
  left; the bins after it start at the smallest value above zero. A mean or a cutoff
  between 0 and that value is drawn at the right edge of the bar of 0.
- The shares of the histogram, its running total, its share curve and their tables
  are of the rows with a value. When some cells are empty, they say so:
  `74.0% of rows with a value`.

### The strip

```text
         ███████████████████████│██████████████▒▒▒◆▒▒▒▒▒▒░░░░░░░░░░░░░░░░░········  · ·   ·     ·
```

One line under the axis labels, drawn on the same scale as the bars:

| Mark | Is |
|---|---|
| `█` | The middle half of the rows: p25 to p75 |
| `▒` | p10 to p90, from ten rows |
| `░` | p1 to p99, from 1,000 rows |
| `·` | A row beyond the outer band: odd values at either end show one by one |
| `│` | The median |
| `◆` | The mean |
| `◂` `▸` | Rows go on past this end of the axis |

It is a drawing, so nothing on it overlaps, and it shows both ends.

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd> | Previous / next bin |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last bin |
| <kbd>Enter</kbd> | Keep the rows of this bin |
| <kbd>o</kbd> | Go to the first row of this bin |
| <kbd>&gt;</kbd> | Keep the rows of this bin and every bin above it |
| <kbd>&lt;</kbd> | Keep the rows of this bin and every bin below it |
| <kbd>x</kbd> | Log scale along the bottom |
| <kbd>y</kbd> | Log scale up the side |
| <kbd>+</kbd> / <kbd>-</kbd> | More / fewer bins |
| <kbd>c</kbd> | Add a cutoff (see below) |
| <kbd>Tab</kbd> | The table of percentiles, then the share curve, then the running total, then back |

A bin is two filters, such as `>= 100` and `< 200`.

### Cutoffs

<kbd>c</kbd> asks for a value; type it and press <kbd>Enter</kbd> (<kbd>Enter</kbd>
alone takes the value where the cursor's bin starts). The chart draws a dashed line
there and reads it under the strip:

```text
≥ 500   50 of 2,937 rows with a value (1.7%) · p98.2 · hold 40.2% of the sum
```

`p98.2` is where the cutoff sits among the rows: 98.2% of them are below it. Press
<kbd>c</kbd> again to add another, up to six. With two or more, the chart lists them,
a sweep of cutoffs:

```text
cutoff   rows at or above   of rows with a value   percentile   of the sum
≥ 20                  196                  33.5%          p66        96.3%
≥ 100                  94                  16.1%          p84        84.8%
≥ 500                  17                   2.9%          p97        54.1%
```

The cutoff just added is picked: its line is marked and <kbd>Enter</kbd> keeps its
rows. <kbd>h</kbd> or <kbd>l</kbd> gives <kbd>Enter</kbd> back to the bins. From the
first cutoff on, the cutoffs take the room of the longest list (six and a header) under
the strip, so the bars keep their height while cutoffs come and go. <kbd>d</kbd> with no
cutoff says there is none.

| Key | Does |
|---|---|
| <kbd>c</kbd> | Add a cutoff; <kbd>Esc</kbd> gives up |
| <kbd>j</kbd> / <kbd>k</kbd> | Pick the next / previous cutoff |
| <kbd>Enter</kbd> or <kbd>&gt;</kbd> | Keep the rows at or above the cutoff picked (`>= 500`) |
| <kbd>&lt;</kbd> | Keep the rows below it (`< 500`) |
| <kbd>o</kbd> | Go to the first row at or above it |
| <kbd>d</kbd> | Drop the cutoff picked |
| <kbd>M</kbd> | Copy the list as a Markdown table |

The cutoffs stay with the chart: close it, filter, and open it again to read the same
cutoffs on other rows.

### With a filter on

While a filter leaves fewer rows than the table has, the histogram compares them with
every row:

- The bars of all rows are drawn behind, in a dim colour, each set of bars as a share of
  its own rows, so a group that is 2% of the rows is not flat. The side then reads
  shares. When the filter is on the drawn column itself, its rows are a slice of all
  rows by their values, and only they are drawn.
- A second strip, marked `all`, shows all rows, so the two medians can be compared at a
  glance. On a result cut at a row limit, all rows are the first rows: the strip is
  marked `first`, and the readout, the cutoffs and the tables say `first 3,000 rows`.
- The bottom line gives the bin's share of all rows: `all rows 12.1%`.
- Each cutoff reads all rows too: `≥ 500   17 of 585 rows (2.9%) · p97 · hold 54.1% of
  the sum   all rows: 50 of 2,937 (1.7%)`, and the list of cutoffs gets two columns
  for them.

### Percentiles

<kbd>Tab</kbd> in a histogram lists the percentiles of the column, with the rows at or above
each and the share of the sum they hold:

```text
        value   rows at or above   of rows with a value   of the sum
min         0              2,937                   100%         100%
p1          0              2,937                   100%         100%
p5          0              2,937                   100%         100%
p10         0              2,937                   100%         100%
p25         0              2,937                   100%         100%
p50      6.53              1,469                  50.0%        99.1%
p75     36.12                735                  25.0%        91.2%
p90       100                410                  14.0%        78.8%
p95    205.35                147                   5.0%        59.1%
p99    770.71                 30                   1.0%        32.7%
max   9,931.6                  1                  <0.1%         6.2%
```

A percentile at a tail is listed only when ten rows or more lie beyond it: p1 and p99
from 1,000 rows, p0.1 and p99.9 from 10,000, p5 and p95 from 200, p10 and p90 from ten.
With a filter on, two more columns give all rows at or above each value. In a narrow
pane whole columns are left out, never a number cut: all rows at or above, then the
share of all rows, then the share of the sum. The bottom line reads the line under the
cursor in a sentence.

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Next / previous line, first / last |
| <kbd>Enter</kbd> or <kbd>&gt;</kbd> | Keep the rows at or above the value |
| <kbd>&lt;</kbd> | Keep the rows at or below it |
| <kbd>o</kbd> | Go to a row that holds it |
| <kbd>M</kbd> | Copy the table as Markdown |

### Share curve

<kbd>Tab</kbd> again draws the share curve: the rows sorted from the largest value
down, along the bottom the share of rows, up the side the share of the sum. It shows
how much of the total the top rows hold. The bottom line is a sentence you can copy:

```text
the top 1.0% of rows (124) hold 5.7% of the sum · they are ≥ 340
```

The cursor is a value, the cut. The sentence counts every row at or above it: when
several rows hold the cut value, they are all in, so the share of rows can be larger
than the one you asked for.

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd> | Move along the curve, a column at a time |
| <kbd>1</kbd> to <kbd>9</kbd> | The top 0.1%, 0.5%, 1%, 2%, 5%, 10%, 20%, 25%, 50% of rows |
| <kbd>g</kbd> / <kbd>G</kbd> | The top row / every row |
| <kbd>Enter</kbd> | Keep the rows at or above the cut (`>= 340`) |
| <kbd>o</kbd> | Go to the first row at or above the cut |

The curve needs a sum above zero and no value below zero; otherwise it says so. Empty
cells are left out, and the title says how many there are. <kbd>Tab</kbd> goes on to
the running total, on the bin that holds the cut.

### Running total

<kbd>Tab</kbd> once more draws the same bins as a running total: each bar is the
share of rows at or below it, from 0% to 100%. The bottom line reads the bin under
the cursor:

```text
92.0% of rows (11,408) are at or below 50
```

With empty cells in the column, it reads
`88.6% of the rows with a value (2,521) are below 100`.

A column of whole numbers reads "at or below 49"; a bin of fractions, which stops
just before its end, reads "below 50". <kbd>Enter</kbd> keeps those rows (`< 50`).
The other keys are the histogram's. <kbd>Tab</kbd> goes back to the histogram.

### How the bins are chosen

The number of bins suits the data: more bins for many rows that are spread out, fewer
for a few rows. It is worked out on a log scale, so a column with a long tail (a few
very large values) still gets a sensible count. There are between 10 and 120 bins,
and never more than the pane has room for. Bin edges are round numbers. In a column
of whole numbers every bin starts and ends on a whole number, and `7 to 9` means 7,
8 and 9.

On a log scale (<kbd>x</kbd>) the bins are the same width on screen, so each covers
a wider range than the one before. The log scale takes zero and negative values too.

## Bars

Put the cursor on a text or true/false column and press <kbd>p</kbd>. Each value is a
line: its name, a bar, then its rows and their share of all rows. An empty cell is a
value of its own, `(empty)`. The values with the most rows come first.

A column with more values than fit shows the first ones and one last line, `other (312
values)`, with their rows together. That line has no bar: it is many values, not one
to compare. The title says how many values there are.

<kbd>m</kbd> changes what the bars measure. The first press asks for a number column;
then the bars are its sum for each value, and the share is of the whole sum. Further
presses give the mean, the median, and the rows again. The title names the measure:
`sum of amount by status`. The bars keep their order when the measure changes, and
the cursor stays on its value; <kbd>s</kbd> sorts them by the measure, largest first.
The status line says what they are sorted by.

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> (or <kbd>h</kbd> / <kbd>l</kbd>) | Next / previous bar |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last bar |
| <kbd>Enter</kbd> | Keep the rows of this value (`= closed`); on `other`, the rows of every value not drawn |
| <kbd>o</kbd> | Go to the first row of this value |
| <kbd>m</kbd> | Measure: rows, then the sum, mean and median of a number column |
| <kbd>s</kbd> | Sort the bars by the measure |
| <kbd>Tab</kbd> | Values by rows, and back |

The bottom line reads the bar under the cursor: its rows, their share, and the
measure with its share of the sum. A median is a value of the column. A measure below zero
draws its bar in another colour.

<kbd>u</kbd> lists the same values with ticks, to keep several at once.

### Values by rows

A column where almost every value appears once (ids, emails) draws a wall of bars of
one row each. <kbd>Tab</kbd> in the bars counts the values instead: how many values
have 1 row, 2 rows, 3 rows and so on.

```text
1 row   ██████████████████████████████████  1,389 values  96.2%
2 rows  █▋                                     54 values   3.7%
3 rows  ▏                                       1 value  <0.1%
```

When there are more counts than fit (or more than 12), they are put in ranges: 1, 2,
3, 4, 5 to 9, 10 to 19, 20 to 49, 50 to 99, 100 to 199 and so on. The last range ends
at the largest count there is (`50 to 94 rows`), and reads `100 or more rows` when
even those do not fit. The bottom line reads the line
under the cursor:

```text
1 row: 1,389 values · 96.2% of values · 1,389 rows · 92.6% of rows
```

<kbd>Enter</kbd> keeps the rows of the values on the line, as an `in [...]` filter. When
that list would be longer than 1,000 values, the filter lists the other values instead
(`not in [...]`) if they are fewer; when both lists are longer, the bottom line says
so and nothing is kept. <kbd>o</kbd> goes to the first row of those values.

When <kbd>p</kbd> opens bars on a column where 90% or more of the values appear once,
they open on this view, and the title says "most values appear once".
<kbd>Tab</kbd> goes to the plain bars, and the chart opens there the next time.

## The keys of a map

<kbd>p</kbd> on a closed map column ([Maps](maps.md)) draws one bar per key: the rows
on screen whose map has a value under the key, and their share of the rows, the most
common first. Each line also says the key's type: number, text, flag, map or list. The
title reads `keys of details · share of rows with each · 2,000 rows · 7 keys`.

<kbd>Tab</kbd> turns the bars into the sum of each key's values, the largest first, for
the keys that hold numbers (numbers written as text count). A key whose values the
column's kind guess calls an id (or that <kbd>t</kbd> made one on its column) is not
summed. The other keys are left out of that view, and the title says how many and why:
`sums of 2 keys of details · 5 left out: not numbers · 2,000 rows`. That count stays in
the title in a narrow pane: the rows give way first, then the map's name is cut. A sum of
whole numbers is exact, every digit of it. A bar is as long as its sum's size; a sum
below zero has its minus sign and a bar in the warning colour, and comes after the sums
above zero. Each line has its share of the total only when no sum is below zero; else
the line at the bottom gives the sum alone. This is the view for a map of counts by
category, where each key is a category and its value a count.

When every key is a number (`0`, `5`, `10` …: a map of `bin → count`), the chart opens
on the sums and both views keep the keys in key order, whatever their number, so the
bars read as the histogram the map holds: `sums of 10 keys of wait in key order`.
<kbd>Tab</kbd> shows the share of rows with each key, in the same order.

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move from key to key; the line at the bottom reads the one under the cursor |
| <kbd>Enter</kbd> | Chart that key as <kbd>p</kbd> charts its column: a histogram for a measure, bars for a text or a flag, the keys of a key that holds maps. Its column is made, right after the map; <kbd>Esc</kbd> comes back to the keys, and <kbd>Esc</kbd> again closes |
| <kbd>f</kbd> | Keep the rows whose map has the key: its column after the map, filtered with `has` |
| <kbd>o</kbd> | Go to the first row that has it |
| <kbd>Tab</kbd> | The sums, or back to the shares |
| <kbd>Y</kbd> / <kbd>M</kbd> | Copy the chart, or the keys with their rows or sums as a Markdown table |

### A map keyed by data

A map keyed by data (ids, codes or dates as its keys, hundreds of them;
[Maps](maps.md)) draws the **sum of its values per key** over the rows on screen,
read from the map's text, its values typed as a key column's are:

- Keys that are words or ids: the 30 keys with the largest sums, the largest first. The
  title says how many keys there are in all: `sums per key of qty_by_product · 30
  largest of 1,240 keys · 2,000 rows`.
- Keys that are numbers: every key, in key order, so a map of `bin → count` draws its
  histogram over all the rows. When there are more keys than lines, they are put in
  ranges of one step of the ladder the histogram bins with (1, 2, 2.5, 5 times a power
  of ten): `0 to 49`, `50 to 99`, each the sum of its keys; the title says `120 keys in
  key order, in 12 ranges`.
- Values that are not numbers: the bars are the rows that have each key, in the same
  order. With numbers, <kbd>Tab</kbd> goes between the sums and these rows. A key with
  no number under it (only `null` or empty values) is left out of the sums, and the
  title says how many: `2 left out: not numbers`; its rows still count.

Shares are of the sum over every key, also when only the largest are drawn.

| Key | Does |
|---|---|
| <kbd>Enter</kbd> | Open the map as rows ([<kbd>L</kbd>](maps.md#a-map-as-rows-l)) in a new tab, kept to that key on its own text (`qty_by_product.key in ["P-0015"]`, `= 12345678901234563` for a number, never rounded) or to that range, from its first key to its last (`>= 0` and `<= 45`). An empty range has no rows to open, and says so. <kbd>U</kbd> there shows every entry |
| <kbd>f</kbd> | Keep the rows here whose map has the key (a range of keys says to use <kbd>Enter</kbd>) |
| <kbd>o</kbd> | Go to the first row that has it |
| <kbd>Tab</kbd> | The rows with each key, or back to the sums |

## The elements of a list

<kbd>p</kbd> on a list column ([Lists](lists.md)) draws a bar per element: the rows on
screen that hold it and their share, the most first, with each element's type. The
title reads `elements of tags · rows holding each · 2,000 rows · 8 elements`.
<kbd>Enter</kbd> (or <kbd>f</kbd>) keeps the rows holding the element
(`holds ["gift"]`), <kbd>o</kbd> goes to the first of them, <kbd>Y</kbd> and
<kbd>M</kbd> copy the chart or the elements with their rows.

## Grid of counts

Draw a text column against another (<kbd>v</kbd> in the bars, or a block of the two):
a line per value of the first, a column per value of the second, and each cell the
rows that have both. A `total` line and a `total` column sit at the edges.

```text
          closed   active   pending   paused   refunded   total
free         394      155        83      108         36     776
pro          195      131        47       35         17     425
team          58      110        41       13         12     234
total        685      410       176      161         68   1,500
```

- Up to 12 values each way are drawn, the ones with the most rows; the rest are one
  `other` line or column. The title says when values were folded:
  `city: top 12 of 173 values`.
- Each cell is shaded by its value, stronger for more (darker on a light theme,
  brighter on a dark one), in quarters of the fullest cell; a
  key under the grid says what each shade stands for. The totals and `other` are not
  shaded: they are not one value to compare.
- Columns are as wide as their values and names. When the grid is wider than the pane,
  it scrolls sideways as the cursor moves, and the first column stays in place. `◂`
  and `▸` mark columns out of sight, and the status line says which columns are shown.

The bottom line reads the cell under the cursor:

```text
free and closed: 394 rows · 50.8% of free · 57.5% of closed · 26.3% of all
```

<kbd>Tab</kbd> reads the grid as shares: of the row (each line adds up to 100%), of
the column, of all, and back to the values. The title names it, such as
`plan × status · rows · share of the row`, and the shades follow what is shown.

<kbd>m</kbd> measures the cells as in the bars: rows, then the sum, mean or median of a
number column. A share of a sum is of the line's, the column's or the whole sum; a
share of a mean or a median means nothing, and the grid says so.

| Key | Does |
|---|---|
| <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | Move over the cells and the totals |
| <kbd>g</kbd> / <kbd>G</kbd> | The first cell / the grand total |
| <kbd>Enter</kbd> | Keep the rows of the cell: two filters (`plan = free`, `status = closed`); on a total, one |
| <kbd>o</kbd> | Go to the first row of the cell |
| <kbd>m</kbd> | Measure: rows, then the sum, mean and median of a number column |
| <kbd>Tab</kbd> | Share of the row, of the column, of all, then back |

On `other`, <kbd>Enter</kbd> keeps every value that is not drawn (`not in [...]`), as
the bars do.

## A box per value

Draw a number against a text column (<kbd>v</kbd> in a histogram, or a block of the
number and the text): one line per value of the text, all on one scale, with the
rows at the end and round numbers under the lines.

```text
closed    ·· ··├─────────[▒▒▒▒▒▒│▒▒▒▒▒]──────────┤·····    ·   334
active    ·   ···├──────[▒▒▒▒▒▒│▒▒▒▒▒▒▒]────────┤ ···          132
```

The box runs from p25 to p75, `│` marks the median, the whiskers end at p5 and p95,
and each row beyond them is a dot (one per cell). The bottom line reads the line under
the cursor: rows, median, p25, p75, p95 and max. The percentiles are values of the
column, as the numbers box (<kbd>e</kbd>) gives them.

The values with the most rows come first, up to 20 (fewer when the pane is short); the
title says how many of how many are drawn. Rows without a number are left out and
counted in the title.

<kbd>Tab</kbd> draws a small histogram per value instead of the box: the same scale,
the same bins, each line as tall as its own fullest bin. It shows the shape: two
bumps, a spike at one value. <kbd>Tab</kbd> again goes back to the boxes.

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Next / previous value |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last value |
| <kbd>Enter</kbd> | Keep the rows of this value |
| <kbd>o</kbd> | Go to the first row of this value |
| <kbd>Tab</kbd> | Boxes / a small histogram per value |
| <kbd>x</kbd> | Log scale: for a number with a long tail |

## Scatter

Draw a number against another (<kbd>v</kbd> in a histogram, or a block of two number
columns). The first column goes along the bottom, the second up the side. Every row
with both values is a dot.

Where dots crowd into one place, the colour gets warmer. A crosshair sits on one
point; the bottom line gives its two values and its row. The title gives the rank
correlation of the two columns (Spearman's: how far one grows as the other does, from
-1 to 1, tied values sharing their rank): `rank correlation 0.72`.

| Key | Does |
|---|---|
| <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | Move to the nearest point that way |
| <kbd>Enter</kbd> or <kbd>o</kbd> | Close the chart and put the cursor on the point's row (a point is one row) |
| <kbd>V</kbd> | Draw a box to keep (below) |
| <kbd>b</kbd> | Colour the dots by a text column |
| <kbd>x</kbd> / <kbd>y</kbd> | Log scale along the bottom / up the side |
| <kbd>Tab</kbd> | The median in ranges, and back |

### Colours by a text column

<kbd>b</kbd> picks a text column and colours the dots by its values: the six values
with the most points each get a colour, with a key at the top; the others are `other`,
in a dim colour. A text cell holds several dots, and it takes the colour of most of
them. The bottom line names the value of the point under the crosshair. <kbd>b</kbd>
again offers "no colour".

### The median in ranges

<kbd>Tab</kbd> draws, on the same axes, the median of the second number (`━`) in ranges
of the first, with a band from p25 to p75 (`░`). On skewed data this shows whether one
grows with the other better than the dots do.

The ranges are the histogram's bins of the first number (round edges, the same log
scale), joined left to right until each holds at least 10 rows, or a fiftieth of the rows
(rounded down) when that is more; a short last range joins the one before it. The status
line says how many rows each holds at least. The bottom line reads the range under the
cursor:

```text
amount [120, 160)   63 rows · median discount 11.66 · p25 7.13 · p75 20.23
```

<kbd>h</kbd> / <kbd>l</kbd> move a range, <kbd>Enter</kbd> keeps the rows of the range
(`>= 120` and `< 160` on the first number), <kbd>o</kbd> goes to its first row.

### A box to keep

<kbd>V</kbd> starts a box on the crosshair. <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd>
<kbd>l</kbd> grow it a cell at a time, and the bottom line counts the rows inside:

```text
8 rows in the box · amount 356.76 to 480.13 · discount 48.66 to 92.24
```

<kbd>Enter</kbd> keeps those rows as four filters, `>=` and `<=` on each number, from
the smallest to the largest value inside the box. <kbd>Esc</kbd> drops the box.

## Time series

Put the cursor on a date column and press <kbd>p</kbd>: the rows of each day, as a
line. A long span is counted per week or per month instead, and a column of dates and
times per hour (or minute) when the span is short; the status line says which.

Draw a number against a date for the number over time, and a text against a date for
the rows of each value, a line each, in its own colour, with a key at the top. That
works for up to six values; filter the others out first. A block of a date, a number
and a text draws the number, a line per value. From inside the chart, <kbd>b</kbd>
splits the rows (or the number) by a text column the same way, and <kbd>b</kbd> again
offers "no split". The cursor stays on its time.

Nothing is smoothed. When more rows than fit fall in one place, the line covers all
of them from the smallest to the largest, so a spike stays visible.

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd> | Previous / next time (a day, or a column of the chart) |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last time |
| <kbd>Enter</kbd> | Keep the rows of that time: two filters, such as `>= 2025-03-02` and `< 2025-03-03` |
| <kbd>o</kbd> | Close the chart and go to a row of that time: the first, or the one with the largest value |
| <kbd>y</kbd> | Log scale up the side |
| <kbd>+</kbd> / <kbd>-</kbd> | Rows counted: a shorter / longer step (minute, hour, day, week, month) |
| <kbd>Tab</kbd> | A line per value: each value's share of the period · times: weekday by hour |
| <kbd>b</kbd> | Split by a text column: a line per value |

The bottom line of the chart reads the time under the cursor and what each line has
there. Dates and times read as they are stored; a time zone is not applied.

<kbd>+</kbd> and <kbd>-</kbd> change the step rows are counted in, as far as the span
and the pane allow: a step needs at least two of it over the span, and no more than
the chart has room for. The status line names the step, and the cursor stays on its
time. <kbd>+</kbd> goes back through the step cuadro picked by itself. A number over
time has no step: each row is drawn at its own time.

With a line per value, <kbd>Tab</kbd> draws each value's share of the period's rows
instead of its rows, from 0% to 100%, so a change of mix shows even when the total
moves. The bottom line gives each share and its rows: `paid 56.0% (14)`. A period
without rows has no share, and the lines break there.

### Weekday by hour

For a column of times, <kbd>Tab</kbd> on the rows over time draws a grid: a line per
day of the week, Monday first, and a column per hour. Each cell is shaded by its
rows (`░ ▒ ▓ █`, quarters of the fullest cell; `·` none), with a key under the grid.
The bottom line reads the cell under the cursor:

```text
Tuesday 14:00 to 15:00   1,234 rows · 3.2% of rows
```

The share is of the rows with a time; when some are empty, it says
`of rows with a value`.

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd> | Previous / next hour |
| <kbd>j</kbd> / <kbd>k</kbd> | Next / previous day |
| <kbd>o</kbd> | Go to the first row of that weekday and hour |

A weekday and an hour cannot be written as one filter, so <kbd>Enter</kbd> says so
here and keeps nothing.

## Copy a chart

<kbd>Y</kbd> copies the chart as text, as it is drawn: the title, the drawing, the
axes and the bottom line, without the keys. Blocks and Braille dots paste well into a
code block in a note or a message.

<kbd>M</kbd> copies the numbers behind the chart as a Markdown table:

| Chart | The table |
|---|---|
| Histogram | Each bin with its rows and share of rows; the running total adds the rows and share so far. With a cutoff picked, the list of cutoffs |
| Percentiles | Each percentile with its value, the rows at or above it, their share and their share of the sum (and of all rows, with a filter on) |
| Share curve | The shares of rows of the digit keys, each with its rows, its share, the cut and its share of the sum |
| Bars | Each bar with its rows, share and measure (and share of the sum) |
| Values by rows | Each line with its values, their share, their rows and the share of rows |
| Grid of counts | The grid as it is shown, with the total line and column |
| A box per value | Each value with its rows, p5, p25, median, p75, p95 and max |
| Time series | Each period with the rows (or the share) of each line; a number over time, each row with its time and value |
| Weekday by hour | Seven days by 24 hours of rows |
| Median in ranges | Each range with its rows, p25, median and p75 |
| Scatter | Nothing: each dot is a row, and the bottom line says so |

The bottom line confirms what was copied.

## When there is no chart

A column of lists or other values has no chart: <kbd>p</kbd> says so in the bottom
line. So does <kbd>v</kbd> with two dates. A pane too small for a chart says so in the
chart.
