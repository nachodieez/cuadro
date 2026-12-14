# Charts

cuadro draws charts in the pane, with text. A chart is of the rows the table shows
now: filter or sort first, and the chart follows. <kbd>p</kbd> picks the chart from the
column under the cursor, or from the columns of a selected block:

| Columns | Chart |
|---|---|
| A number | Histogram |
| A date | Rows per day (or week, month, hour) |
| Two numbers | Scatter |
| A date and a number | The number over time |
| A date, a number and a text | The number over time, a line per value |
| A date and a text | Rows per day, a line per value |

## Histogram

Put the cursor on a number column and press <kbd>p</kbd>. The chart shows how the
values are spread: one bar per range of values (a bin), as tall as the rows in it.

- The title names the column, the rows, and how many cells are empty or zero. Empty
  cells are not drawn.
- Under the bars, ▲ marks the median (p50), p90 and p99. The status line gives their
  values.
- The bottom line of the chart reads the bin under the cursor: its range, its rows
  and their share, and the rows at or above it.

Keys:

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd> | Previous / next bin |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last bin |
| <kbd>Enter</kbd> | Keep the rows of this bin |
| <kbd>&gt;</kbd> | Keep the rows of this bin and every bin above it |
| <kbd>&lt;</kbd> | Keep the rows of this bin and every bin below it |
| <kbd>x</kbd> | Log scale along the bottom |
| <kbd>y</kbd> | Log scale up the side |
| <kbd>+</kbd> / <kbd>-</kbd> | More / fewer bins |
| <kbd>v</kbd> | Draw this column against another one (a scatter) |
| <kbd>Esc</kbd> or <kbd>p</kbd> | Close |

<kbd>Enter</kbd>, <kbd>&gt;</kbd> and <kbd>&lt;</kbd> close the chart and add
ordinary filters, which the status line shows and <kbd>F</kbd> clears. A bin is two
filters, such as `>= 100` and `< 200`. Press <kbd>p</kbd> again to see the histogram
of the rows that are left: a way to look closer at one part.

A chart opens again as you left it: the same bin, the same scales.

### How the bins are chosen

The number of bins suits the data: more bins for many rows that are spread out, fewer
for a few rows. It is worked out on a log scale, so a column with a long tail (a few
very large values) still gets a sensible count. There are between 10 and 120 bins,
and never more than the pane has room for. Bin edges are round numbers. In a column
of whole numbers every bin starts and ends on a whole number, and `7 to 9` means 7,
8 and 9.

On a log scale (<kbd>x</kbd>) the bins are the same width on screen, so each covers
a wider range than the one before. The log scale takes zero and negative values too.

## Scatter

Select a block of two number columns (<kbd>v</kbd>, then move one column across) and
press <kbd>p</kbd>. The left column goes along the bottom, the right one up the side.
Every row with both values is a dot. The rows are all the rows of the table, not only
the ones in the block. From a histogram, <kbd>v</kbd> lists the other number columns
to draw against.

Where dots crowd into one place, the colour gets warmer. A crosshair sits on one
point; the bottom line gives its two values and its row.

| Key | Does |
|---|---|
| <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | Move to the nearest point that way |
| <kbd>Enter</kbd> | Close the chart and put the cursor on the point's row |
| <kbd>x</kbd> / <kbd>y</kbd> | Log scale along the bottom / up the side |
| <kbd>Esc</kbd> | Close, or back to the histogram it came from |
| <kbd>p</kbd> | Close |

## Time series

Put the cursor on a date column and press <kbd>p</kbd>: the rows of each day, as a
line. A long span is counted per week or per month instead, and a column of dates and
times per hour (or minute) when the span is short; the status line says which.

For a number over time, select a block of a date column and a number column and press
<kbd>p</kbd>. Add a column of text to the block (three columns) for one line per value
of it, each in its own colour, with a key at the top. That works for up to six values;
filter the others out first. A block of a date and a text column counts the rows of
each value. The columns of a block sit side by side: pin (<kbd>!</kbd>) or hide
(<kbd>H</kbd>) columns to bring them together.

Nothing is smoothed. When more rows than fit fall in one place, the line covers all
of them from the smallest to the largest, so a spike stays visible.

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd> | Previous / next time (a day, or a column of the chart) |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last time |
| <kbd>Enter</kbd> | Close the chart and go to a row of that time: the first, or the one with the largest value |
| <kbd>y</kbd> | Log scale up the side |
| <kbd>Esc</kbd> or <kbd>p</kbd> | Close |

The bottom line of the chart reads the time under the cursor and what each line has
there. Dates and times read as they are stored; a time zone is not applied.

## When there is no chart

<kbd>p</kbd> on a column of text says so in the bottom line, with what works instead:
<kbd>u</kbd> counts the rows of each value. A block that is none of the shapes above
says what it would need. A pane too small for a chart says so in the chart.
