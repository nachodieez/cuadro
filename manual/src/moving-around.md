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

The wheel also scrolls the help, the unique values list and the column inspector.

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
| measure | Numbers that repeat or have decimals: amounts, counts | Empty, zero and negative, each with its share of the rows; different values; min, p25, median, p75, p90, p99, max; the mean, and how many times the median it is; how much of the sum the top 1% and 10% of rows hold (left out when a value is below zero; beside all rows, `—` where all rows have one below zero); the most common value, or the most common other than 0 when 0 is the most common (the Zero line says that one) |
| category | Text, or codes such as a year, with values that repeat | Every value with its rows and share; past 12, the first ones and how many more there are (<kbd>u</kbd> lists them) |
| flag | true and false, or only 0 and 1 | The same as a category |
| date | A date, or a date and time (also written as text) | First, last, the span in days, days with rows and days without, rows per day (median), the busiest day and, with times, the busiest hour of the day (over every day) |
| map | JSON objects | Empty and different values; <kbd>u</kbd> lists the keys |
| other | Anything else, such as free notes | Empty and different values |

A percentile is always a value that is in the column: p90 is the value 90% of the rows
are at or below. There is no sum: the [selection line](copy-and-export.md#copy-a-block-of-cells)
has one for whoever needs a total.

When cuadro guessed the kind wrong (a year read as a category is right, a rating read as
a measure may not be), <kbd>t</kbd> switches it to the next kind the column's type
allows. The choice is kept for that column of that tab, and it decides the chart
<kbd>p</kbd> draws for a number column: a histogram for a measure, bars for a
category, a flag or an id (see [Charts](plots.md)).

The box has a cursor, and a line can act:

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move over the lines |
| <kbd>Enter</kbd> | Do what the line is about, close the box and show it: Min or Max goes to that row; a percentile keeps the rows at or above it; Empty, Zero or Negative keeps those rows; "Appear again" keeps the rows of the values that repeat; a value of a category keeps its rows; the busiest day keeps that day. The key bar says what <kbd>Enter</kbd> does on the line, and leaves it out on a line that only says something |
| <kbd>y</kbd> | Copy the value of the line |
| <kbd>M</kbd> | Copy the whole box as a Markdown table |
| <kbd>t</kbd> | Switch the kind |
| <kbd>h</kbd> / <kbd>l</kbd> | The box of the column before or after |
| <kbd>e</kbd> or <kbd>Esc</kbd> | Close |

What <kbd>Enter</kbd> keeps is an ordinary filter: the status line shows it and
<kbd>F</kbd> clears it. When more than 1,000 values repeat, the bottom line says so
instead of making a filter that long.

**These rows against all rows.** While a filter is on, the box has two columns of
numbers: the same lines for the rows the filters leave and for every row of the table.
Counts become shares, so the two can be compared: is the group I filtered different from
everyone else? Without a filter, and on a grouped table (which it describes as it is),
the box has one column.

## Every column at once

<kbd>i</kbd> opens the **column inspector**: one line per column with its kind, its share
of empty cells, how many different values it holds, and a short shape (bars for numbers
and dates, the first values with their shares for a category). Move with <kbd>j</kbd> /
<kbd>k</kbd>, press <kbd>Enter</kbd> to jump to that column in the table, <kbd>e</kbd> for
its info box, or <kbd>Esc</kbd> to go back. In a wide file, press <kbd>/</kbd> and type
part of a column's name to find it. See [the column list](wide-tables.md#the-column-list).

It's the fastest way to get to know a file you've never seen.

## Help

<kbd>?</kbd> shows every key without leaving the app. <kbd>q</kbd> quits.

Empty cells show as `∅`.
