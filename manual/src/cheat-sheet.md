# Cheat sheet

Every key on one page. Press <kbd>?</kbd> inside datasight for the same list.

## Table

| Key | Does |
|---|---|
| <kbd>j</kbd> <kbd>k</kbd> <kbd>h</kbd> <kbd>l</kbd> / arrows | Move |
| <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | Next / previous column |
| <kbd>g</kbd> / <kbd>G</kbd> | First / last row |
| <kbd>PageDown</kbd> / <kbd>PageUp</kbd> | 20 rows down / up |
| <kbd>/</kbd> | Search the current column |
| <kbd>n</kbd> / <kbd>N</kbd> | Next / previous match |
| <kbd>f</kbd> | Filter the current column |
| <kbd>F</kbd> | Clear all filters |
| <kbd>u</kbd> | Unique values: <kbd>Space</kbd> ticks, <kbd>Enter</kbd> filters |
| <kbd>s</kbd> | Sort: ▲ → ▼ → off. On another column: add a tie-breaker |
| <kbd>S</kbd> | Clear all sorts |
| <kbd>b</kbd> | Make the column a group key |
| <kbd>a</kbd> | Summarise the column: Σ μ # ↓ ↑ |
| <kbd>B</kbd> | Group / ungroup |
| <kbd>p</kbd> | Start a chart |
| <kbd>e</kbd> | Column stats |
| <kbd>i</kbd> | Column inspector |
| <kbd>=</kbd> | Fit all columns |
| <kbd>_</kbd> | Fit this column (again: reset) |
| <kbd>-</kbd> / <kbd>+</kbd> | Narrower / wider |
| <kbd>y</kbd> / <kbd>Y</kbd> | Copy cell / row |
| <kbd>v</kbd> | Select a block of cells (the bottom line shows its count, sum and average); then <kbd>y</kbd> copies it with the column names, <kbd>Y</kbd> the whole rows |
| <kbd>w</kbd> | Save the view as CSV |
| <kbd>T</kbd> | Change theme |
| <kbd>?</kbd> | Help |
| <kbd>q</kbd> | Quit. With several tabs: close this tab |

## Tabs

| Key | Does |
|---|---|
| <kbd>P</kbd> | Pin this tab (new tables leave it alone), or unpin it |
| <kbd>R</kbd> | Rename this tab |
| <kbd>]</kbd> / <kbd>[</kbd> | Next / previous tab |
| Click a tab | Show it |
| <kbd>q</kbd> | Close this tab; quits on the last one; not a pinned tab |
| <kbd>Q</kbd> | Quit, with every tab |

## Unique values and column inspector

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd>, <kbd>g</kbd> / <kbd>G</kbd> | Move |
| <kbd>/</kbd> | Type to narrow the list (<kbd>Esc</kbd> stops typing) |
| <kbd>Space</kbd> | Unique values: tick the value (<kbd>Tab</kbd> while typing) |
| <kbd>a</kbd> | Unique values: tick all / none |
| <kbd>Enter</kbd> | Filter to the ticked values, or the one under the cursor / jump to the column |
| <kbd>Esc</kbd> | Close |

## Mouse

| Mouse | Does |
|---|---|
| Wheel | Scroll rows. With <kbd>Shift</kbd>: columns |
| Click a cell | Go to it |
| Drag across cells | Select a block; <kbd>y</kbd> copies it with the column names |
| Click a column's name | Unique values of that column |
| Click a value, then **OK** | Tick it, then filter |
| Right-click a column's name | Sort by it |

## Charts

| Key | Does |
|---|---|
| <kbd>h</kbd> / <kbd>l</kbd>, <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | Move between columns |
| <kbd>Space</kbd> | Add or remove a Y column |
| <kbd>2</kbd> | Add or remove a Y column in a second chart |
| <kbd>Enter</kbd> | Done with Y, then pick X / Done with X, show the chart |
| <kbd>i</kbd> | Plot against row number (no X) |
| <kbd>t</kbd> | Change chart type |
| <kbd>Esc</kbd> | Back one step / close the chart |

## File browser

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Move |
| <kbd>Enter</kbd> / <kbd>.</kbd> | Open file or folder |
| <kbd>Esc</kbd> | Parent folder |
| <kbd>Tab</kbd> | Switch between list and table |
| <kbd>ctrl</kbd>+<kbd>e</kbd> | Hide / show the list |
| <kbd>/</kbd> | Find a file by name |
| <kbd>d</kbd> | Download a cloud file |
| <kbd>q</kbd> | Quit |

## Text viewer

| Key | Does |
|---|---|
| <kbd>j</kbd> / <kbd>k</kbd> | Scroll |
| <kbd>g</kbd><kbd>g</kbd> / <kbd>G</kbd> | Top / bottom |
| <kbd>w</kbd> | Wrap lines |
| <kbd>L</kbd> | Line numbers |
| <kbd>/</kbd>, <kbd>n</kbd> / <kbd>N</kbd> | Search |

## Command line

```text
datasight [FILE]                 open a file, or read from a pipe
datasight -d ';' FILE            use another separator
datasight --theme nord FILE      pick a theme, by name or as a path to your own .toml
datasight --no-mouse FILE        leave the mouse to the terminal (text selection)
datasight browse [PATH]          file browser: a folder, az://… or s3://…
datasight ctl METHOD [JSON]      drive a running datasight (see Agents and scripts)
datasight --skill                print the Claude Code skill
datasight --version
```
