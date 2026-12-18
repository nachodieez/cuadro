# Tabs

One cuadro can hold several tables, each in its own tab with its own filters,
sorts and cursor. Tabs are for a program that keeps sending tables to the same
viewer: an editor that shows each query result, a script that produces one file
after another. You look at the newest table and keep the ones you want to compare.

A viewer starts with one tab and no tab strip. The strip appears above the table
once there are two tabs, or once you pin the only one:

```text
 ● orders · 14:55:02   orders   customers
```

The tab you are looking at is highlighted. `●` marks a pinned tab, followed by
when its table was made if the sender said so.

The frame of the table shows the tab's name when it was given one (`--title`, `open`
with a `title`, or a rename); otherwise it shows the file as it was opened. A control
character in a name (a line break, a tab) is left out. A chart covers the frame, so
with one tab and no strip the chart's status line says the tab's name at its right
(`r7 · buyers`); a tab given no name is called there by its file's name without the
folders (`orders.csv`), as in the strip. The name gives way first: in a narrow pane it
is cut after a letter or a digit (`r7 · buy…`), and it is left out, below six
characters, before any part of the line would be. A new name shows at once. With a
strip the strip names the tabs, and the chart's line does not repeat them.

## Pin a table to keep it

| Key | Does |
|---|---|
| <kbd>P</kbd> | Pin this tab, or unpin it |
| <kbd>R</kbd> | Rename this tab: edit the name, <kbd>Enter</kbd> keeps it, <kbd>Esc</kbd> cancels |
| <kbd>]</kbd> / <kbd>[</kbd> | Next / previous tab |
| Click a tab | Show it |
| <kbd>D</kbd> | [Compare](#compare-two-tabs) the column with another tab: the rows only here, or in both |
| <kbd>q</kbd> <kbd>q</kbd> | Close this tab. On the last tab: quit. A pinned tab stays |
| <kbd>Q</kbd> | Quit, with every tab |

A new table **replaces the newest tab that is not pinned**. So without pins the
viewer always shows the latest table, as if there were no tabs. Pin a tab and the
next table opens beside it instead.

A pinned tab never changes: the table is in memory, so the file it came from can be
overwritten or deleted. Run the same query again and the new result sits next to the
pinned one, which is how you compare two runs.

<kbd>q</kbd> goes back one step, so a stray press never closes anything:

- In a popup, a list, a chart, the value of a cell or the row card, <kbd>q</kbd> does
  what <kbd>Esc</kbd> does there: it closes it, or goes back to the chart before. While
  you type in a prompt, <kbd>q</kbd> is a letter.
- On a grouped table, <kbd>q</kbd> goes back to the table as it was before the
  group-by: its sort, filters, columns and their widths, and the cursor where you
  started the group-by. <kbd>U</kbd> groups it again.
- On the plain table, the first <kbd>q</kbd> only says "q again closes this tab" ("q
  again quits" on the last tab). A second <kbd>q</kbd> within two seconds does it. Any
  other key forgets the first one.

<kbd>q</kbd> does not close a pinned tab; it tells you so. Unpin it with
<kbd>P</kbd> first, or leave everything with <kbd>Q</kbd>, which quits at once.

## A map or a list as rows

<kbd>L</kbd> on a map or a list column opens its rows view ([Maps](maps.md#a-map-as-rows-l),
[Lists](lists.md#rows-l)) in a new tab **right after the tab you are in**, named
`orders ▸ qty_by_product`, and shows it. It is a table you made from another, so:

- A new result never replaces it, though it is not pinned: the result replaces the
  newest tab that is neither pinned nor a rows tab (usually the one you made it from),
  or opens a new tab when there is none.
- <kbd>q</kbd> <kbd>q</kbd> closes it, and the tab on its left shows again.
- It is a snapshot: filters or a new result in the first tab do not change it. Made from
  a cut result, it says so as its source does.
- In a narrow strip its label is cut in the source's name first, so the column after
  `▸` stays readable: `shop… ▸ tags`.

At nine tabs <kbd>L</kbd> is refused, as a new result is: `9 tabs are open: close one
first (q closes a tab, P unpins it)`.

## Compare two tabs

With two tables open, <kbd>D</kbd> on a column compares it with the column of the same
name in another tab, as that tab shows it (its filters applied). A line above the table
asks how:

| Key | Keeps the rows of this tab whose value is… |
|---|---|
| <kbd>o</kbd> | not in the other tab: the rows only here |
| <kbd>b</kbd> | in the other tab too: the rows in both |
| <kbd>[</kbd> / <kbd>]</kbd> | (picks another tab to compare with) |
| <kbd>Esc</kbd> | (changes nothing) |

On a column made from a [key of a map](maps.md) (`details.channel`), the other tab is
searched for the same key of the same map, by its path: it does not need to show it, or
even to have made it a column, and nothing is added there. When that tab has no such
map, or no row there has the key, the bottom line says so (`second has no key
details.coupon`). A tab with a column of the key's name instead (a file saved with
<kbd>w</kbd>, which writes an open key as a column) is compared on that column, and a
grouped tab says that its maps are in its rows. Numbers match by value: a key that
holds whole numbers in one tab and decimals in the other still matches (`8` and
`8.0`), and long ids match digit for digit. A key that is text in the other tab (some
of its values are not numbers) matches by spelling, so `8` there does not match `8.0`
here. <kbd>D</kbd> on a closed map first asks which key, with
the key list <kbd>f</kbd> uses there, then opens the line above; the key's column and
the filter are one step for <kbd>U</kbd>, and <kbd>Esc</kbd> on that line takes the
column away again.

The result is an ordinary filter, a list of the other tab's values, so <kbd>F</kbd>
clears it and <kbd>W</kbd> copies it as SQL. Pin last month's orders, run the query
again, and <kbd>D</kbd> <kbd>o</kbd> on `order_id` shows the new orders.

These keys work over the table. In a prompt, a popup or the help they keep their
usual meaning.

> [!NOTE]
> If you are typing a filter or a search when a new table arrives, it opens in a
> new tab and you stay where you are. The status bar says which tab it is.

## Send a table to a running viewer

Give the viewer a name when you start it, then use that name to reach it:

```bash
cuadro --socket-name work --title orders orders.csv
```

```bash
cuadro ctl --socket-name work open '{"path":"/tmp/customers.csv","title":"customers"}'
cuadro ctl --socket-name work tabs
cuadro ctl --socket-name work pin
cuadro ctl --socket-name work rename '{"title":"large orders"}'
```

`open` needs a full path. `title` names the tab (the file's name otherwise), `at`
is a time shown on the tab once it is pinned, and `"fit":true` sizes every column
to its content. A viewer holds up to 9 tabs; when all 9 are pinned, `open` is
refused until you close one. The other tab commands are listed in
[Agents and scripts](agents.md#tabs).
