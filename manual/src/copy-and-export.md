# Copy and export

## Copy to the clipboard

| Key | Copies |
|---|---|
| <kbd>y</kbd> | The cell under the cursor |
| <kbd>Y</kbd> | The whole row, tab-separated, so it pastes straight into a spreadsheet |

### Copy a block of cells

To copy several rows or columns at once, select them first:

- With the mouse, hold the left button on one cell and drag to another.
- With the keys, press <kbd>v</kbd> and move: the block grows from where you started
  to the cursor.

The block is tinted and the bottom line says how much is selected, with the count,
the sum and the average of the cells, as a spreadsheet shows them: the count is of the
cells that are not empty, the sum and the average are of the cells in number columns. Hold the button
past an edge of the table and the block keeps growing that way. Then:

| Key | Copies |
|---|---|
| <kbd>y</kbd> | The block, with the column names as the first line |
| <kbd>Y</kbd> | Every column of the selected rows, with the column names as the first line |

Both are tab-separated with one line per row, so the block pastes into a spreadsheet as
a table. A tab or a line break inside a cell is copied as a space. A block of a single
cell is copied as the value alone, without the column name.

The selection stays after a copy. <kbd>Esc</kbd>, <kbd>v</kbd>, a click, or any key
that changes the rows (a sort, a filter) ends it. A block of more than 200,000 cells is
not copied: [save it as a file](#save-the-view-as-csv).

Your terminal does the copying, so it works over SSH too. It works in Windows
Terminal, WezTerm, kitty, iTerm2, Alacritty, Ghostty and Konsole. A few need a
setting turned on:

- **GNOME Terminal** has it switched off by default.
- **tmux** needs `set -g set-clipboard on` in your config.

If your terminal doesn't support it, nothing happens. There's no error.

## Save the view as CSV

Press <kbd>w</kbd>. You'll be asked for a file name, already filled in for you:
`orders.csv` becomes `orders.export.csv`. Edit it if you like, then press
<kbd>Enter</kbd>. <kbd>Esc</kbd> cancels.

**You get what you see.** The file has your filters, sorts and grouping applied, not
the original data.

Good to know:

- The file is saved in the current directory unless you type a path. `~/exports/`
  and `/tmp/x.csv` both work.
- `.csv` is added if you leave it off.
- Folders that don't exist yet are created.
- If the file already exists you get a warning first. A failed save never damages
  the file it was going to replace.
- Empty cells are saved as empty fields, not `∅`.
- Saving always goes to your machine. When you're viewing a file from Azure or S3,
  the name is suggested locally, and typing an `az://` or `s3://` destination is
  refused.
