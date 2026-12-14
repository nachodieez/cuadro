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

<kbd>e</kbd> opens a small box with the numbers of the current column, over the rows the
filters leave: how many rows, how many are empty and how many values are different, the
smallest and the largest value, and for a number column the percentiles (p25, median,
p75, p90, p99), the mean and the sum. A percentile is always a value that is in the
column: p90 is the value 90% of the rows are at or below. For a text column the box shows
its most common value instead. The box follows the cursor to the next column;
<kbd>e</kbd> again or <kbd>Esc</kbd> closes it.

## Every column at once

<kbd>i</kbd> opens the **column inspector**: one line per column with its type, how many
values are filled in, how many are empty, how many are distinct, and min, max, mean
and median. Move with <kbd>j</kbd> / <kbd>k</kbd>, press <kbd>Enter</kbd> to jump to
that column in the table, or <kbd>Esc</kbd> to go back. In a wide file, press
<kbd>/</kbd> and type part of a column's name to find it.

It's the fastest way to get to know a file you've never seen.

## Help

<kbd>?</kbd> shows every key without leaving the app. <kbd>q</kbd> quits.

Empty cells show as `∅`.
