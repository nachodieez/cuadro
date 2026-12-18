---
name: cuadro
description: "Read and drive a cuadro table the user has open in another terminal pane. Use when the user mentions cuadro, or asks about the table, rows or filters they are looking at in it."
---

# cuadro

The user is looking at a table in cuadro. `cuadro ctl` reads and changes what they see.

1. Run `cuadro ctl state` first. It gives the columns and their types; use those exact
   names. "no running cuadro found" means there is nothing to drive: say so and stop.
   With several sessions, pick one with `--socket`: the socket is named `<pid>.sock`, and
   `pgrep -a cuadro` lists the pids.
2. Run `cuadro ctl --help` for the methods and the filter syntax before the first filter.
3. It is the user's screen: change filters, sorts or the cursor only when they asked.
   Reading (`state`, `rows`) is always fine.
4. `busy` means the user is typing in a prompt: wait a second and retry once, then tell them.
5. For more than 1,000 rows, `export` to an absolute path and read that file instead of
   paging.
6. When you send a result you cut at a row limit, open it with `"partial":true`; the tab
   then says it shows only the first rows. `state` reports `partial`, so check it before
   counting or summing the rows as if they were all of them.
