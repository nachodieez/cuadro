# Tabs

One datasight can hold several tables, each in its own tab with its own filters,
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

## Pin a table to keep it

| Key | Does |
|---|---|
| <kbd>P</kbd> | Pin this tab, or unpin it |
| <kbd>R</kbd> | Rename this tab: edit the name, <kbd>Enter</kbd> keeps it, <kbd>Esc</kbd> cancels |
| <kbd>]</kbd> / <kbd>[</kbd> | Next / previous tab |
| Click a tab | Show it |
| <kbd>q</kbd> | Close this tab. On the last tab: quit. A pinned tab stays |
| <kbd>Q</kbd> | Quit, with every tab |

A new table **replaces the newest tab that is not pinned**. So without pins the
viewer always shows the latest table, as if there were no tabs. Pin a tab and the
next table opens beside it instead.

A pinned tab never changes: the table is in memory, so the file it came from can be
overwritten or deleted. Run the same query again and the new result sits next to the
pinned one, which is how you compare two runs.

<kbd>q</kbd> does not close a pinned tab; it tells you so. Unpin it with
<kbd>P</kbd> first, or leave everything with <kbd>Q</kbd>.

These keys work over the table. In a prompt, a popup or the help they keep their
usual meaning.

> [!NOTE]
> If you are typing a filter or a search when a new table arrives, it opens in a
> new tab and you stay where you are. The status bar says which tab it is.

## Send a table to a running viewer

Give the viewer a name when you start it, then use that name to reach it:

```bash
datasight --socket-name work --title orders orders.csv
```

```bash
datasight ctl --socket-name work open '{"path":"/tmp/customers.csv","title":"customers"}'
datasight ctl --socket-name work tabs
datasight ctl --socket-name work pin
datasight ctl --socket-name work rename '{"title":"large orders"}'
```

`open` needs a full path. `title` names the tab (the file's name otherwise), `at`
is a time shown on the tab once it is pinned, and `"fit":true` sizes every column
to its content. A viewer holds up to 9 tabs; when all 9 are pinned, `open` is
refused until you close one. The other tab commands are listed in
[Agents and scripts](agents.md#tabs).

Browse mode (`datasight browse`) has no tabs.
