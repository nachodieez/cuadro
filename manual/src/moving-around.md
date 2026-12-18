# Moving around

## Getting around the table

| Key | Moves |
|---|---|
| <kbd>j</kbd> / <kbd>↓</kbd> | Down a row |
| <kbd>k</kbd> / <kbd>↑</kbd> | Up a row |
| <kbd>h</kbd> / <kbd>←</kbd> | Left a column |
| <kbd>l</kbd> / <kbd>→</kbd> | Right a column |
| <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | Right / left a column, as in a spreadsheet |
| <kbd>g</kbd> / <kbd>Home</kbd> | First row |
| <kbd>G</kbd> / <kbd>End</kbd> | Last row |
| <kbd>0</kbd> / <kbd>$</kbd> | First / last column |
| <kbd>PageDown</kbd> / <kbd>PageUp</kbd> | 20 rows at a time |

Most keys act on the **current column**, the one under the cursor. Searching,
filtering, sorting and the popups below all use it.

## The two lines at the bottom

The first line says where the cursor is, `Row 3/61 | Col 2/3`, and then what shapes
the view: the group-by, the search, the filters and the sort, each with the key that
undoes it (`Filter region: = EU · F clears`). The second line lists the keys. In the
table it is always the same line, whatever is filtered or sorted; a narrow pane leaves
out the least used keys first. In a popup it lists the popup's keys.

## Mouse

| Mouse | Does |
|---|---|
| Wheel | Scroll three rows at a time. With <kbd>Shift</kbd>, or a sideways wheel: move a column |
| Click a cell | Go to it |
| Double click a cell | Open its [whole value](wide-tables.md#the-whole-value-of-a-cell) |
| Drag across cells | Select a block, to [copy it with the column names](copy-and-export.md#copy-a-block-of-cells) |
| Click a column's name | Open its [unique values](finding-rows.md#unique-values-pick-from-a-list) to tick and filter |
| Right-click a column's name | Sort by it, like <kbd>s</kbd> |
| Click a line of the [column list](wide-tables.md#the-column-list) | Put the cursor on it; a double click does what <kbd>Enter</kbd> does there |

The wheel also scrolls the help, the unique values list and the column inspector. A
click outside the unique values list, the column list, the key list, the value viewer
or the info box closes it, even while you type a search in it (where <kbd>Esc</kbd>
first ends the typing). A double click there only closes it: its second click does
not reach the table that was behind.

While cuadro uses the mouse, dragging selects cells, not text the way it does in a
shell. Most terminals still select when you hold <kbd>Shift</kbd> (<kbd>Option</kbd>
in some macOS terminals) while dragging. To give the mouse back to the terminal
altogether, start with `--no-mouse`:

```bash
cuadro --no-mouse sales.csv
```

## Column widths

| Key | Does |
|---|---|
| <kbd>=</kbd> | Fit every column to its content again (done when a table opens) |
| <kbd>_</kbd> | Fit the current column. Press again to put it back |
| <kbd>-</kbd> / <kbd>+</kbd> | Make the current column narrower / wider |

A column never grows wider than the screen, so it can't push everything else
off to the side.

## A quick look at a column

<kbd>e</kbd> opens the **info box** of the current column, over the rows the filters
leave. It first decides what the column is, from its values and not only its type, and
then answers the questions of that kind of column. The title names the column and its
kind.

| Kind | What it is | What the box says |
|---|---|---|
| id | Almost every row has a value of its own (`order_id`) | Empty, different values, how many appear once (and their share of the values), how many appear again (and the rows they hold), the most rows for one value and which |
| measure | Numbers that repeat or have decimals: amounts, counts | Empty, zero and negative, each with its share of the rows; different values; the middle, both ends and the spikes (see [A measure](#a-measure)) |
| category | Text, or codes such as a year, with values that repeat | Every value with its rows and share; past 12, the first ones and how many more there are (<kbd>u</kbd> lists them) |
| flag | true and false, or only 0 and 1 | The same as a category |
| date | A date, or a date and time (also written as text) | First, last, the span in days, days with rows and days without, rows per day (median), the busiest day and, with times, the busiest hour of the day (over every day) |
| map | JSON objects | Empty and different values; <kbd>u</kbd> lists the keys |
| other | Anything else, such as free notes | Empty and different values |

A percentile is always a value that is in the column: p90 is the value 90% of the rows
are at or below (the nearest rank). The box, the column list and the charts all use this
one rule, so they show the same p90. There is no sum: the
[selection line](copy-and-export.md#copy-a-block-of-cells) has one for whoever needs a
total.

### A measure

Amounts and counts are often long-tailed: most values small, a few huge, many zeros. The
box says where the middle is, how wide the usual range is, what sits at each end, and
whether a few rows hold most of the total:

```text
amount · measure · 3,000 rows
Empty                   63   2.1% of rows
Zero                 1,011  33.7%
Negative                 0
Different values     1,560

Median                6.53  p10 0 · p90 100
Mean                 54.93  8.4 × the median
Low end               p1 0
High end        p99 770.71
Without zeros        21.47  p10 2.71 · p90 150.09 · 1,926 rows

Smallest                 0  (1,011 rows) · 0.17 · 0.22 (2) · 0.23 · 0.24
Largest            9,931.6  4,755.6 · 3,093.39 · 2,395.14 · 1,856.51
Most common, not 0     100  4.0% of rows · 1.78 0.2% · 3.18 0.2%
Top 1% of rows hold  32.7%  of the sum · top 10% hold 71.6%
```

| Line | Says |
|---|---|
| Median | The middle value, with its usual range: p10 and p90 (from ten rows) |
| Mean | The mean, and how many times the median it is. It has the decimals the values have, or more for three digits (`61.4` of whole numbers); none from 100 up on whole numbers |
| Low end, High end | p1 and p99 from 1,000 rows, p0.1 and p99.9 from 10,000 |
| Without zeros | When zeros are a fifth of the rows or more: the median, p10 and p90 of the other rows, and how many they are |
| Smallest, Largest | The five smallest and largest values, each with its rows when it has several. With fewer than ten rows, or five values or fewer, one line, Values, lists them all |
| Most common | Up to three values that repeat, with their share of the rows: a spike at an exact value shows here. 0 is left to its own line |
| Top 1% of rows hold | How much of the sum the top 1% and 10% of rows hold, from 100 rows. From ten rows the line gives the top 10% alone, and under ten how much the largest row holds. Left out when a value is below zero |
| NaN or infinite | Values that are not numbers, or infinite, when there are any. They are left out of every other line, as the chart leaves them out |

A value is written the same way in the box, the column list and the charts: a whole
number without `.0` (`100`, not `100.0`).

A percentile at a tail is shown only when ten rows or more lie beyond it: p99 of 56 rows
is the largest value under another name, and the Largest line says it better. In a pane
too narrow for a line, its last values are left out whole, never cut, and
<kbd>h</kbd> / <kbd>l</kbd> pick only those on screen. The
quartiles and the full ladder of percentiles are in the chart's
[table of percentiles](plots.md#percentiles).

When cuadro guessed the kind wrong (a year read as a category is right, a rating read as
a measure may not be), <kbd>t</kbd> switches it to the next kind the column's type
allows. The choice is kept for that column of that tab, and it decides the chart
<kbd>p</kbd> draws for a number column: a histogram for a measure, bars for a
category, a flag or an id (see [Charts](plots.md)).

The box has a cursor, and a line can act:

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move over the lines |
| <kbd>h</kbd> / <kbd>l</kbd> | On a line of several values (Median, the ends, Smallest, Largest, Most common): pick one, marked in the line. On any other line: the box of the column before or after |
| <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | The box of the column after or before, on any line |
| <kbd>Enter</kbd> | Do what the line, or the value picked, is about, close the box and show it: the median, p90, p99 or p99.9 keeps the rows at or above it; p10, p1 or p0.1 the rows at or below it; a value of Smallest or Largest goes to its first row; a value of Most common keeps its rows; Empty, Zero or Negative keeps those rows; "Without zeros" keeps the rows other than 0 (with its median or percentile, those at or above or below it too); "Appear again" keeps the rows of the values that repeat; a value of a category keeps its rows; the busiest day keeps that day. The key bar says what <kbd>Enter</kbd> does on the line, and leaves it out on a line that only says something |
| <kbd>y</kbd> | Copy the value of the line, or the value picked |
| <kbd>M</kbd> | Copy the whole box as a Markdown table |
| <kbd>t</kbd> | Switch the kind |
| <kbd>e</kbd> or <kbd>Esc</kbd> | Close |

What <kbd>Enter</kbd> keeps is an ordinary filter: the status line shows it and
<kbd>F</kbd> clears it. When more than 1,000 values repeat, the bottom line says so
instead of making a filter that long.

**These rows against all rows.** While a filter is on, the box has two columns of
numbers: the same lines for the rows the filters leave and for every row of the table.
Counts become shares, so the two can be compared: is the group I filtered different from
everyone else? A line of several values names them in its label (`Median · p10 · p90`)
and gives each column's values in that order; the lists (Smallest, Largest, Most common)
give their first two. A line all rows have and these rows do not, such as High end when
the filter leaves fewer than 1,000 rows, stays in its place with `—` for these rows. In
a narrow pane what the shares are of goes into the label (`Empty (of rows)`), so the
numbers stay whole. Without a filter, and on a grouped table (which it describes as it
is), the box has one column.

## Every column at once

<kbd>i</kbd> opens the **column inspector**: one line per column with its kind, its share
of empty cells, how many different values it holds, and a short shape (bars for numbers
and dates, the first values with their shares for a category). Move with <kbd>j</kbd> /
<kbd>k</kbd>, press <kbd>Enter</kbd> to jump to that column in the table, <kbd>e</kbd> for
its info box, or <kbd>Esc</kbd> to go back. In a wide file, press <kbd>/</kbd> and type
part of a column's name to find it. See [the column list](wide-tables.md#the-column-list).

It's the fastest way to get to know a file you've never seen.

## Help

<kbd>?</kbd> shows every key without leaving the app. <kbd>q</kbd> closes it again.
On the table, <kbd>q</kbd> twice quits.

Empty cells show as `∅`.
