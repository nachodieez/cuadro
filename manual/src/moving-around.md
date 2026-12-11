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
| <kbd>PageDown</kbd> / <kbd>PageUp</kbd> | 20 rows at a time |

In the [file browser](browse.md), <kbd>Tab</kbd> switches between the file list and
the table instead.

Most keys act on the **current column**, the one under the cursor. Searching,
filtering, sorting and the popups below all use it.

## Mouse

| Mouse | Does |
|---|---|
| Wheel | Scroll three rows at a time. With <kbd>Shift</kbd>, or a sideways wheel: move a column |
| Click a cell | Go to it |
| Drag across cells | Select a block, to [copy it with the column names](copy-and-export.md#copy-a-block-of-cells) |
| Click a column's name | Open its [unique values](finding-rows.md#unique-values-pick-from-a-list) to tick and filter |
| Right-click a column's name | Sort by it, like <kbd>s</kbd> |

The wheel also scrolls the help, the unique values list and the column inspector.

While datasight uses the mouse, dragging selects cells, not text the way it does in a
shell. Most terminals still select when you hold <kbd>Shift</kbd> (<kbd>Option</kbd>
in some macOS terminals) while dragging. To give the mouse back to the terminal
altogether, start with `--no-mouse`:

```bash
datasight --no-mouse sales.csv
```

In the [file browser](browse.md) the mouse works in an open table once it has the
focus; the file list is keyboard-only.

## Column widths

| Key | Does |
|---|---|
| <kbd>=</kbd> | Fit every column to its content |
| <kbd>_</kbd> | Fit the current column. Press again to put it back |
| <kbd>-</kbd> / <kbd>+</kbd> | Make the current column narrower / wider |

A column never grows wider than the screen, so it can't push everything else
off to the side.

## A quick look at a column

<kbd>e</kbd> opens a small box with the current column's count, min, max, mean and
median. Press <kbd>e</kbd> again to close it.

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
