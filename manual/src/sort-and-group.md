# Sort and group

## Sort

Press <kbd>s</kbd> on a column to sort by it. Press again to reverse, and a third
time to turn it off: ▲ → ▼ → off.

To sort by more than one column, press <kbd>s</kbd> on another column. It becomes the
tie-breaker. Sorting by `region` and then `amount` puts the regions in order and,
within each region, the amounts in order. The header shows the order with `①▲` and
`②▼`.

<kbd>S</kbd> clears every sort. <kbd>U</kbd> takes back the last sort, as it takes back
any change to the table (see [Step back](finding-rows.md#step-back-undo-and-redo)).

## Group

Grouping turns rows into a summary, like a pivot table. To get total sales per
region:

1. Go to `region` and press <kbd>b</kbd>. It's now a **group key**.
2. Go to `amount` and press <kbd>a</kbd> until it shows **Σ** (sum).
3. Press <kbd>B</kbd>.

You get one row per region, with a column called `amount_sum`.

<kbd>a</kbd> cycles through these:

| Symbol | Means | Column |
|---|---|---|
| Σ | Sum | `amount_sum` |
| μ | Average | `amount_mean` |
| # | Count of rows with a value | `amount_count` |
| ↓ | Smallest | `amount_min` |
| ↑ | Largest | `amount_max` |
| ½ | Median: the middle value | `amount_median` |
| ≠ | Different values, empty cells not counted | `customer_distinct` |

A text column takes a count, the smallest and largest, and the number of different
values; a sum, an average or a median of text is empty.

You can group by several keys, and summarise several columns at once. Columns that
are neither a key nor summarised are left out of the result, and the others keep the
order of the table. The groups come sorted by their keys.

Filters and sorts still apply once the rows are grouped. Press <kbd>B</kbd> again to
go back to the full table. While the rows are grouped, <kbd>b</kbd> and <kbd>a</kbd>
wait: they mark columns of the full table, so <kbd>B</kbd> goes back to it first.
<kbd>U</kbd> takes back a group-by or its end, with the keys and summaries you had
marked. <kbd>q</kbd> also leaves the group-by, and puts the table back as it was before
it: the sort, the filters, the column widths and the cursor where you started.
