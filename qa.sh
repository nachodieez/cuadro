#!/usr/bin/env bash
# qa.sh — screen tests for cuadro, driven through the Rex terminal.
# Requires: the `rex` command with a running server, a built binary at ./target/debug/cuadro
# Usage: cargo build && bash qa.sh
# Run from the repo root.
#
# Every app under test runs in a Rex session of its own that no window shows. Rex is
# the terminal cuadro is written for, so the tests see what a user's pane sees: its
# keyboard and mouse reports, its clipboard and its colours. Nothing here uses tmux.

set -uo pipefail

BINARY="./target/debug/cuadro"
REPO_ROOT="$PWD"
QA_LABEL="cuadro-qa-$$"
QA_SESSION=""
PASS=0
FAIL=0
FAILURES=()

command -v rex >/dev/null || { echo "qa.sh needs the rex command"; exit 2; }

# The apps under test get a home folder of their own: the theme they keep, the theme
# files they read and the sockets they open stay out of the real one.
REAL_HOME="$HOME"
# A short path: a socket's path has to stay under about 100 characters.
QA_TMP="$(mktemp -d /tmp/cuadro-qa.XXXXXX)"
export HOME="$QA_TMP/home"
mkdir -p "$HOME"
case "$(uname)" in
  Darwin) CONFIG_DIR="$HOME/Library/Application Support/cuadro"; SOCKET_DIR="$HOME/Library/Caches/cuadro" ;;
  *)      CONFIG_DIR="$HOME/.config/cuadro";                     SOCKET_DIR="${XDG_RUNTIME_DIR:-$HOME/.cache}/cuadro" ;;
esac

# rx: the rex command, with the real home folder.
rx() { HOME="$REAL_HOME" rex "$@"; }

# A copy made in a test session also reaches the system clipboard when a Rex window is
# open, so the text that was there is put back at the end (macOS; text only).
SAVED_CLIPBOARD=""
if command -v pbpaste >/dev/null; then SAVED_CLIPBOARD="$(pbpaste 2>/dev/null || true)"; fi

cleanup() {
  [ -n "$QA_SESSION" ] && rx kill "$QA_SESSION" >/dev/null 2>&1
  if command -v pbcopy >/dev/null; then printf '%s' "$SAVED_CLIPBOARD" | pbcopy 2>/dev/null || true; fi
  rm -rf "$QA_TMP"
}
trap cleanup EXIT

# Scratch fixtures generated at run time.

# Long values (issue #23): the widest cell far exceeds the old 40-char clamp.
cat > "$QA_TMP/long_values.csv" <<'CSV'
DocName,DocPath,DocLastSavedTimestamp
quarterly report|6d2a715ad3bf3395,C:\ProjectData\Quarterly\Finance\Year Close\Archives\Regional Summaries\Regional Summaries Q4A (v12).txt,2025-05-23 10:52:37
summary.txt|b071df8746c2a535,C:\ProjectData\Quarterly\Finance\Year Close\Archives\Spreadsheet\Summary.txt,2025-05-23 10:52:34
team notes.txt|1c3aad1926983f46,c:\users\demo.usr\Desktop\Team Notes.txt,2025-05-23 11:46:14
CSV

# Single data row: polars backs length-1 columns with a Scalar, which the
# renderer once mistook for "no data" and painted as null glyphs.
cat > "$QA_TMP/single_row.csv" <<'CSV'
name,qty
solitary,7
CSV

# A list-typed column: it loads as its JSON text, so it is saved as that text.
cat > "$QA_TMP/nested.ndjson" <<'JSON'
{"a": 1, "b": [1, 2]}
{"a": 2, "b": [3]}
JSON

# A plain value too long for its cell: a list of 230 product ids joined by `|` (100 to
# 329, 919 characters) and a note of 20 numbered sentences (1,599 characters). Row 3:
# prices, an id and a date that are one item each, and a note in Japanese of 144
# characters that take two cells each. Row 4: empty values.
python3 - "$QA_TMP/lists.csv" <<'PY'
import sys
ids = "|".join(str(i) for i in range(100, 330))
note = " ".join(f"part {i:02d}: the order was packed late because the courier changed the pickup slot." for i in range(1, 21))
wide = "東京の注文は遅れました。" * 12
with open(sys.argv[1], "w") as f:
    f.write("order_id,product_ids,note\n")
    f.write(f'ord_1,{ids},"{note}"\n')
    f.write("ord_2,12|75|3|48|64|20,short note\n")
    f.write(f"ord_3,6.34|3.32|-3|ord_12|2025-03-01,{wide}\n")
    f.write('ord_4,"",""\n')
PY

# A shop's orders with maps (2,000 rows): `details` holds channel, items and total in
# every row (total as text with decimals), a nested `shipping` map in 90%, `gift wrap`
# in 30%, a coupon in 4% and a gift note in 1%; `qty_by_product` is keyed by product
# codes; `extra_b` is a map in half the rows and `{}` in the rest; `meta` holds JSON
# inside a text; `latency` is a record of three percentiles; `device` holds an app
# version written as text (`1.10` beside `2.0-beta`), a parcel number past the signed
# 64-bit range and a promo code that is always null. The same orders as NDJSON, where
# `details` is a real nested object.
python3 - "$QA_TMP/shop_maps.csv" "$QA_TMP/shop_maps.ndjson" <<'PY'
import csv, json, random, sys
random.seed(7)
names = ["ana", "ben", "cai", "dov", "eli", "fay", "gus", "hal", "ida", "jo"]
rows = []
for i in range(2000):
    d = {"channel": random.choice(["web", "web", "app", "store"]),
         "items": random.randint(1, 6),
         "total": f"{random.randint(5, 300)}.{random.randint(0, 99):02d}"}
    if i % 10 != 9:
        d["shipping"] = {"method": random.choice(["post", "pickup", "courier"]),
                         "days": random.randint(0, 5)}
    if i % 10 < 3:
        d["gift wrap"] = random.choice(["yes", "no"])
    if i % 25 == 4:
        d["coupon"] = random.choice(["SPRING", "WELCOME"])
    if i % 100 == 42:
        d["gift_note"] = "Happy birthday"
    codes = random.sample(range(1, 301), random.randint(1, 3))
    qty = {f"P-{c:04d}": random.randint(1, 4) for c in sorted(codes)}
    extra = {"note": random.choice(["leave at door", "call first"])} if i % 2 == 0 else {}
    meta = {"source": json.dumps({"site": random.choice(["shop", "blog"]), "page": random.randint(1, 9)})}
    latency = {"p50": random.randint(10, 40), "p90": random.randint(40, 90), "p99": random.randint(90, 300)}
    device = {"app_ver": ["1.10", "1.9", "1.1", "2.0-beta"][i % 4],
              "tracking": 18446744073709551615 - i, "promo": None}
    rows.append({"order_id": 5000 + i, "order_date": f"2026-03-{1 + i % 28:02d}",
                 "customer": names[i % 10], "amount": round(random.uniform(5, 300), 2),
                 "details": d, "qty_by_product": qty, "extra_b": extra, "meta": meta,
                 "latency": latency, "device": device})
with open(sys.argv[1], "w", newline="") as f:
    w = csv.writer(f)
    w.writerow(list(rows[0].keys()))
    for r in rows:
        w.writerow([json.dumps(v, separators=(",", ":")) if isinstance(v, dict) else v
                    for v in r.values()])
with open(sys.argv[2], "w") as f:
    for r in rows[:300]:
        f.write(json.dumps({k: r[k] for k in ["order_id", "customer", "details"]}) + "\n")
PY

# A shop's orders with a JSON list of tags (40 rows: one to five tags each) and a small
# map, for the list cells and the row card.
python3 - "$QA_TMP/shop_tags.csv" <<'PY'
import csv, json, random, sys
random.seed(11)
tags = ["gift", "rush", "fragile", "oversize", "returning", "wholesale"]
with open(sys.argv[1], "w", newline="") as f:
    w = csv.writer(f)
    w.writerow(["order_id", "customer", "tags", "details"])
    for i in range(40):
        picked = tags[: 1 + i % 5]
        d = {"channel": random.choice(["web", "app"]), "lines": picked[:2]}
        w.writerow([7000 + i, random.choice(["ana", "ben", "cai"]),
                    json.dumps(picked), json.dumps(d, separators=(",", ":"))])
PY

# A shop's orders with lists (2,000 rows) for the rows view: `tags` a JSON list (none to
# five tags; `ab` beside `abc` in one row in fifty, `abc` alone in another), `segment` a
# label of two words joined by `|`, `sizes` the bracketed list some engines write
# (`[S, M]`, `[, M]`), `lines` a list of maps, `qty_by_product` keyed by product codes,
# `wait_hist` a histogram written as a map (seconds in steps of 5 → orders).
python3 - "$QA_TMP/shop_rows.csv" <<'PY'
import csv, json, random, sys
random.seed(5)
tags = ["gift", "rush", "fragile", "oversize", "returning", "gift wrap"]
names = ["ana", "ben", "cai", "dov", "eli", "fay", "gus", "hal", "ida", "jo"]
with open(sys.argv[1], "w", newline="") as f:
    w = csv.writer(f)
    w.writerow(["order_id", "customer", "tags", "segment", "sizes", "lines", "qty_by_product", "wait_hist", "amount"])
    for i in range(2000):
        picked = random.sample(tags, i % 6)
        if i % 50 == 7:
            picked = ["ab", "abc"]
        if i % 50 == 8:
            picked = ["abc"]
        seg = random.choice(["north", "south", "east"]) + "|" + random.choice(["retail", "web"])
        sizes = "[" + ", ".join(random.sample(["S", "M", "L", "XL"], i % 3)) + "]"
        if i % 100 == 3:
            sizes = "[, M]"
        lines = [{"sku": f"SKU-{random.randint(1,40):03d}", "qty": random.randint(1, 3)} for _ in range(1 + i % 3)]
        codes = random.sample(range(1, 301), random.randint(1, 3))
        qty = {f"P-{c:04d}": random.randint(1, 4) for c in sorted(codes)}
        hist = {}
        for _ in range(random.randint(3, 6)):
            b = str(5 * random.randint(0, 119))
            hist[b] = hist.get(b, 0) + random.randint(1, 9)
        if i % 200 == 11:
            qty = {}
        w.writerow([5000 + i, names[i % 10], json.dumps(picked), seg, sizes,
                    json.dumps(lines, separators=(",", ":")),
                    json.dumps(qty, separators=(",", ":")),
                    json.dumps(hist, separators=(",", ":")),
                    round(random.uniform(5, 300), 2)])
PY

# Helpers
# send: type text exactly as given.
send()   { rx send -s "$QA_SESSION" -- "$1"; sleep "${2:-0.10}"; }
# key: press a named key. The names are the ones the suites use (Enter, Escape, PgDn,
# PgUp, Left, Up, Tab, BTab, BSpace); anything else is typed as text.
key() {
  local name
  case "$1" in
    Enter) name=enter ;; Escape) name=escape ;; PgDn) name=pagedown ;; PgUp) name=pageup ;;
    Left) name=left ;; Right) name=right ;; Up) name=up ;; Down) name=down ;;
    Tab) name=tab ;; BTab) name=shift+tab ;; BSpace) name=backspace ;;
    *) send "$1" "${2:-0.15}"; return ;;
  esac
  rx send-key -s "$QA_SESSION" "$name"; sleep "${2:-0.15}"
}
esc()    { key Escape 0.15; }
enter()  { key Enter "${1:-0.20}"; }
pgdn()   { key PgDn  0.15; }
pgup()   { key PgUp  0.15; }
cap()    { rx capture -s "$QA_SESSION" 2>/dev/null || true; }

# await_app: poll until the launched TUI has painted a frame: a box corner is on screen.
# Every launch has a fresh session, so a frame can only be the new app's.
await_app() {
  local deadline=$((SECONDS + ${1:-20}))
  while [ "$SECONDS" -le "$deadline" ]; do
    if cap | grep -qE '[╭┌]'; then
      sleep 0.15   # let the first full paint finish before any key is sent
      return 0
    fi
    sleep 0.05
  done
  return 1
}

# launch: run CMD in a new session of 220 x 50 cells and block until its TUI has painted.
#
# The session before it is killed, not asked to quit: cuadro ignores ctrl-c, and any
# prompt that accepts typed text — search, filter, export — takes `q` as a character.
# The command waits a moment before it starts, so the size is set before the first frame.
# The session stays after the app exits, so assert_exited can look at what is left.
launch() {
  local cmd="$1"
  [ -n "$QA_SESSION" ] && rx kill "$QA_SESSION" >/dev/null 2>&1
  QA_SESSION="$(rx new "$QA_LABEL" --cwd "$REPO_ROOT" --shell none --keep-open --env "HOME=$HOME" --env "CUADRO_APPEARANCE=${QA_APPEARANCE:-dark}" -- bash -c "sleep 0.3; $cmd")"
  if [ -z "$QA_SESSION" ]; then
    echo "  FAIL [launch] Rex made no session for: $cmd"
    FAIL=$((FAIL + 1)); FAILURES+=("[launch] no session for '$cmd'")
    return 1
  fi
  rx block call -s "$QA_SESSION" resize '{"columns":220,"rows":50}' >/dev/null
  if ! await_app 20; then
    echo "  FAIL [launch] no frame painted for: $cmd"
    FAIL=$((FAIL + 1)); FAILURES+=("[launch] no frame for '$cmd'")
    return 1
  fi
}

start_app() { launch "$BINARY $*"; }

# q backs out one level (a popup, a chart, a group-by) and asks before it closes the
# table, so leaving takes several: q until the app is gone. A killed app would leave its
# socket behind for Suite CTL.
quit() {
  local i
  for i in 1 2 3 4 5 6; do
    send "q" 0.15
    cap | grep -qE '[╭┌]' || return 0
  done
}

# Polls for up to 2s: a single capture after the caller's fixed sleep can beat the
# repaint on a loaded CI runner. A pass returns as soon as the frame shows it.
assert_contains() {
  local label="$1" pattern="$2" i
  for i in $(seq 40); do
    if cap | grep -q "$pattern"; then
      echo "  PASS [$label]"
      PASS=$((PASS + 1))
      return
    fi
    sleep 0.05
  done
  echo "  FAIL [$label] — expected: '$pattern'"
  FAIL=$((FAIL + 1))
  FAILURES+=("[$label] expected '$pattern'")
}

assert_not_contains() {
  local label="$1" pattern="$2"
  if ! cap | grep -q "$pattern"; then
    echo "  PASS [$label]"
    PASS=$((PASS + 1))
  else
    echo "  FAIL [$label] — did NOT expect: '$pattern'"
    FAIL=$((FAIL + 1))
    FAILURES+=("[$label] did not expect '$pattern'")
  fi
}

ok()  { echo "  PASS [$1]"; PASS=$((PASS + 1)); }
bad() { echo "  FAIL [$1] — $2"; FAIL=$((FAIL + 1)); FAILURES+=("[$1] $2"); }

# Clipboard helpers. Rex keeps what a program in the terminal copied, with a number
# that grows by one per copy. drop_buffers notes the present number, so that a copy
# made earlier cannot satisfy the next assertion.
CLIP_SEEN=0
clip_json() { rx block call -s "$QA_SESSION" clipboard_read 2>/dev/null; }
clip_field() { python3 -c 'import json,sys
try: print(json.load(sys.stdin).get(sys.argv[1], ""), end="")
except Exception: pass' "$1"; }
clip_text() {
  local json; json="$(clip_json)"
  [ "$(printf '%s' "$json" | clip_field id)" != "$CLIP_SEEN" ] && printf '%s' "$json" | clip_field data
}
drop_buffers() { CLIP_SEEN="$(clip_json | clip_field id)"; CLIP_SEEN="${CLIP_SEEN:-0}"; }

assert_buffer_contains() {
  local label="$1" pattern="$2"
  if clip_text | grep -qF -- "$pattern"; then
    echo "  PASS [$label]"
    PASS=$((PASS + 1))
  else
    echo "  FAIL [$label] — clipboard missing: '$pattern'"
    FAIL=$((FAIL + 1))
    FAILURES+=("[$label] clipboard missing '$pattern'")
  fi
}

# Export helpers. clear_line empties a prompt that opens prefilled (the export
# prompt suggests a filename), so a test can type a $QA_TMP destination instead of
# writing into the repo working tree.
clear_line() {
  local n="${1:-40}"
  local keys=() i
  for i in $(seq 1 "$n"); do keys+=(backspace); done
  rx send-key -s "$QA_SESSION" "${keys[@]}"
  sleep 0.20
}

assert_file_lines() {
  local label="$1" file="$2" expected="$3" actual
  actual="$(wc -l < "$file" 2>/dev/null | tr -d ' ' || echo missing)"
  if [ "$actual" = "$expected" ]; then
    echo "  PASS [$label]"
    PASS=$((PASS + 1))
  else
    echo "  FAIL [$label] — expected $expected lines, got $actual"
    FAIL=$((FAIL + 1))
    FAILURES+=("[$label] expected $expected lines in $file, got $actual")
  fi
}

assert_file_head() {
  local label="$1" file="$2" pattern="$3"
  if head -1 "$file" 2>/dev/null | grep -qF -- "$pattern"; then
    echo "  PASS [$label]"
    PASS=$((PASS + 1))
  else
    echo "  FAIL [$label] — first line of $file missing: '$pattern'"
    FAIL=$((FAIL + 1))
    FAILURES+=("[$label] first line of $file missing '$pattern'")
  fi
}

# assert_exited: the app left the alternate screen — no TUI frame is on the pane
# any more. Polls, because restoring the terminal takes a beat. Asserting a quit
# needs this shape: every other assertion reads a frame that is still up.
assert_exited() {
  local label="$1" deadline=$((SECONDS + 5))
  while [ "$SECONDS" -le "$deadline" ]; do
    if ! cap | grep -qE '[╭┌]'; then
      echo "  PASS [$label]"
      PASS=$((PASS + 1))
      return
    fi
    sleep 0.05
  done
  echo "  FAIL [$label] — the TUI is still on screen"
  FAIL=$((FAIL + 1))
  FAILURES+=("[$label] TUI still on screen")
}

# ── Suite A: File format loading ───────────────────────────────────────────────
echo ""
echo "=== Suite A: File format loading ==="

for fmt in csv tsv json ndjson; do
  start_app "tests/fixtures/orders.$fmt"
  assert_contains "A/$fmt-header" "order_id"
  assert_contains "A/$fmt-col"    "region"
  quit
done

# parquet fixture has a different schema (id, name, age, city, score, active)
start_app "tests/fixtures/orders.parquet"
assert_contains "A/parquet-header" "id"
assert_contains "A/parquet-col"    "city"
quit

start_app "tests/fixtures/wide.csv"
assert_contains "A/wide-header" "very_long"
send "llllllllll"
assert_contains "A/wide-hscroll" "col"
quit

# stdin CSV
launch "cat tests/fixtures/orders.csv | $BINARY"
assert_contains "A/stdin-csv" "order_id"
quit

# stdin JSON
launch "cat tests/fixtures/orders.json | $BINARY"
assert_contains "A/stdin-json" "order_id"
quit

# process substitution: the path is /dev/fd/N, no extension to dispatch on (#30)
launch "$BINARY <(cat tests/fixtures/orders.json)"
assert_contains "A/procsub-json" "order_id"
quit

# ── Suite B: Normal mode navigation ───────────────────────────────────────────
echo ""
echo "=== Suite B: Normal mode navigation ==="

start_app "tests/fixtures/orders.csv"
assert_contains "B/start" "order_id"

send "jjjjj"
send "kkk"
send "G" 0.30
assert_contains "B/last-row" "1100"   # order_id 1100 is last row

send "g" 0.25
assert_contains "B/first-row" "1001"  # back to top

pgdn
pgup
# Tab / Shift-Tab move between columns like l / h.
key Tab
key Tab
assert_contains "B/tab-next-col" "Col 3/12"
key BTab
assert_contains "B/shift-tab-prev-col" "Col 2/12"
send "h"
send "llll"
assert_contains "B/col-right" "region"
send "hh"
send "_"  0.15
send "="  0.2
assert_contains "B/autofit" "order_id"
quit

# ── Suite B2: Mouse ───────────────────────────────────────────────────────────
echo ""
echo "=== Suite B2: Mouse ==="

# mouse BUTTON X Y: a press and release at 1-based cell X,Y, in the SGR encoding
# the app asks the terminal for. Sent as input, exactly what a terminal would send.
# Buttons: 0 left, 2 right, 64 wheel up, 65 wheel down. A wheel notch is a press
# only: a terminal sends no release for it, and one would count as a second notch.
mouse() {
  if [ "$1" -ge 64 ]; then
    rx send -s "$QA_SESSION" -- "$(printf '\033[<%s;%s;%sM' "$1" "$2" "$3")"
  else
    rx send -s "$QA_SESSION" -- "$(printf '\033[<%s;%s;%sM\033[<%s;%s;%sm' "$1" "$2" "$3" "$1" "$2" "$3")"
  fi
  sleep "${4:-0.20}"
}

start_app "tests/fixtures/orders.csv"
assert_contains "B2/start" "Row 1/100 | Col 1/12"

# Wheel: three rows a notch.
mouse 65 10 10
mouse 65 10 10
assert_contains "B2/wheel-down" "Row 7/100"
mouse 64 10 10
assert_contains "B2/wheel-up" "Row 4/100"

# col_x NAME: the screen column of the second letter of NAME in the header line, to
# click inside that column whatever width the fit on open gave it.
col_x() { cap | sed -n 2p | python3 -c 'import sys; print(sys.stdin.read().index(sys.argv[1]) + 2)' "$1"; }
CUST_X="$(col_x customer_id)"
NAME_X="$(col_x customer_name)"
REGION_X="$(col_x region)"

# Click a cell: rows start on screen line 4.
mouse 0 "$CUST_X" 6
assert_contains "B2/click-cell" "Row 3/100 | Col 3/12"

# Drag from that cell two rows down and one column right: a block of 3 × 2. `y`
# copies it with the column names. Button 32 is the left button held while moving.
drag() {
  rx send -s "$QA_SESSION" -- "$(printf '\033[<0;%s;%sM\033[<32;%s;%sM\033[<0;%s;%sm' "$1" "$2" "$3" "$4" "$3" "$4")"
  sleep 0.25
}
drag "$CUST_X" 6 "$NAME_X" 8
assert_contains "B2/drag-selects" "3 rows × 2 columns selected · count 6"
send "y" 0.25
assert_contains "B2/drag-copy" "Copied 3 rows × 2 columns with column names"
esc
send "vjl" 0.25
assert_contains "B2/v-selects" "2 rows × 2 columns selected"
esc
mouse 0 "$CUST_X" 6

# Right-click a header sorts by that column.
mouse 2 "$CUST_X" 2
assert_contains "B2/right-click-sort" "Sort: customer_id"
send "S" 0.20

# Click a header: the unique values of that column, ready to tick.
mouse 0 "$REGION_X" 2
assert_contains "B2/header-opens-values" "Unique: region"
# click_row LABEL TEXT: click the popup row showing TEXT. The row is found on
# screen; the column is the middle of the pane, which the centred popup covers.
click_row() {
  local label="$1" text="$2" line
  line="$(cap | grep -n -F -- "$text" | head -1)"
  if [ -z "$line" ]; then
    echo "  FAIL [$label] — '$text' not on screen"
    FAIL=$((FAIL + 1))
    FAILURES+=("[$label] '$text' not on screen")
    return
  fi
  mouse 0 110 "${line%%:*}"
}
click_row "B2/click-east" "[ ] East"
click_row "B2/click-west" "[ ] West"
assert_contains "B2/values-ticked" "2 ticked"
click_row "B2/click-west-again" "[x] West"
assert_contains "B2/value-unticked" "1 ticked"
click_row "B2/click-west-back" "[ ] West"
# The OK button is covered by unit tests against the real layout; Enter is the same action.
enter 0.30
assert_contains "B2/ticks-filter" 'region: in \["East","West"\]'
assert_contains "B2/ticks-rows"   "/48 of 100 rows"
send "F" 0.25

# A click outside the list closes it without filtering.
mouse 0 "$REGION_X" 2
assert_contains "B2/values-open-again" "Unique: region"
mouse 0 3 20
assert_not_contains "B2/outside-closes" "Unique: region"
assert_contains     "B2/outside-no-filter" "/100 |"
quit

# --no-mouse starts the same viewer without mouse reporting.
start_app "--no-mouse tests/fixtures/orders.csv"
assert_contains "B2/no-mouse-starts" "Row 1/100"
quit

# ── Suite C: Search mode ───────────────────────────────────────────────────────
echo ""
echo "=== Suite C: Search mode ==="

start_app "tests/fixtures/orders.csv"
send "/"
assert_contains "C/search-mode" "/_"
send "Alice"
enter 0.25
assert_contains "C/found-alice" "Alice"
send "n" 0.1
send "N" 0.1
# exit search
send "/"
esc
# no-match search
send "/"
send "zzznomatch"
enter 0.2
assert_contains "C/no-crash" "order_id"
esc
quit

# ── Suite D: Filter mode ───────────────────────────────────────────────────────
echo ""
echo "=== Suite D: Filter mode ==="

start_app "tests/fixtures/orders.csv"

# D1: filter region=North (col index 4 — press l 4 times)
send "llll"
send "f"
send "North"
enter 0.25
assert_contains     "D/filter-north"    "North"
assert_not_contains "D/no-south"        "South"

# D2: chain filter quantity > 1 (3 more rights to quantity col)
send "lll"
send "f"
send "> 1"
enter 0.25
assert_contains "D/chained-filter" "North"

# D3: clear all filters
send "F" 0.25
assert_contains "D/clear-filters" "South"

# D4: invalid operator on string col
send "llll"  # region col
send "f"
send "> abc"
enter 0.15
assert_contains "D/filter-error" "requires a number"
esc

# D5: Esc discards filter. We are on the status col, so "Pending" narrows the view live
# to Pending rows; only a rebuilt view shows the Completed ones again.
send "f"
send "Pending"
esc
assert_contains "D/esc-no-filter" "Completed"

# D5b: a malformed regex is an error on one row, not a silent empty view
send "f"
send "("
sleep 0.15
assert_contains "D/bad-regex" "unclosed group"
esc

# D6: Fix 4 — filter column is locked when f is pressed, not at Enter time
# Note: after all prior navigation we're on the status col (string), so "> 0" produces an
# error and Enter stays in Filter mode.  Add esc to cleanly return to Normal before cleanup.
send "lllllll"  # status col (col 11, clamped from wherever we are)
send "f"
send "> 0"
enter 0.25
assert_contains "D/fix4-no-crash" "total_amount"
esc             # exit Filter mode (Enter kept us here because of the type error on string col)
send "F" 0.25   # clear all filters now that we're back in Normal mode

quit

# ── Suite E: Unique values mode ────────────────────────────────────────────────
echo ""
echo "=== Suite E: Unique values mode ==="

start_app "tests/fixtures/orders.csv"
send "llll"   # region col
send "u" 0.3
assert_contains "E/popup-open" "Unique"
send "/"
send "Nor"
sleep 0.15
assert_contains "E/filter-narrow" "North"
enter 0.25
assert_contains     "E/filter-applied" "North"
assert_not_contains "E/no-south"       "South"
send "F" 0.25

# Esc without applying
send "u" 0.3
esc
assert_contains "E/esc-no-filter" "South"

# Checklist: Space ticks the value under the cursor and stays; Enter keeps every ticked value.
# The list is South 27, East 25, North 25, West 23.
send "u" 0.3
assert_contains "E/checklist-boxes" "\[ \] South"
send " " 0.15          # tick South
assert_contains "E/checklist-stays" "\[ \] East"
send "jj" 0.10         # skip East
send " " 0.15          # tick North
assert_contains "E/checklist-ticked" "\[x\] North"
assert_contains "E/checklist-count"  "2 ticked"
enter 0.30
assert_contains     "E/checklist-filter" 'region: in \["South","North"\]'
assert_contains     "E/checklist-rows"   "Row 1/52"

# Opened again on the same column: every value listed, the kept ones ticked; Enter replaces the filter.
send "u" 0.3
assert_contains "E/reopen-ticked"   "\[x\] South"
assert_contains "E/reopen-unticked" "\[ \] East"
assert_contains "E/reopen-count"    "2 ticked"
send "j " 0.15         # tick East as well
enter 0.30
assert_contains     "E/reopen-replaced" 'region: in \["South","East","North"\]'
assert_not_contains "E/reopen-one-filter" 'region: in \["South","North"\]'
assert_contains     "E/reopen-rows" "Row 1/77"
send "F" 0.25

# a ticks the whole list; unticking one then drops just that value.
send "u" 0.3
send "a" 0.15
assert_contains "E/checklist-all" "4 ticked"
send " " 0.15          # untick South
enter 0.30
assert_contains "E/checklist-all-but" "region: != South"
assert_contains "E/checklist-all-but-rows" "Row 1/73"
send "F" 0.25

# Everything ticked is not a filter.
send "u" 0.3
send "a" 0.15
enter 0.30
assert_contains "E/checklist-all-noop" "nothing to filter"
assert_contains "E/checklist-all-noop-rows" "Row 1/100"
quit

# E6-E7: null fixture
start_app "tests/fixtures/orders_nulls.csv"
send "lll"   # customer_name col
send "u" 0.4
assert_contains "E/null-popup" "Unique"
assert_contains "E/null-shown" "(null)"
esc
quit

# ── Suite F: Sort ──────────────────────────────────────────────────────────────
echo ""
echo "=== Suite F: Sort ==="

start_app "tests/fixtures/orders.csv"
send "lllllllll"   # total_amount col
send "s" 0.25
assert_contains "F/sort-asc" "order_id"
send "s" 0.25
assert_contains "F/sort-desc" "order_id"
send "hhhhhh"       # customer_name col (6 left from total_amount)
send "s" 0.25
assert_contains "F/sort-str" "Alice"
quit

# ── Suite G: Info box ─────────────────────────────────────────────────────────
echo ""
echo "=== Suite G: Info box ==="

start_app "tests/fixtures/orders.csv"
send "lllllllll"   # total_amount col
send "e" 0.25
assert_contains     "G/measure-title"   "╭ total_amount · measure · 100 rows "
# A whole value has no `.0`; the mean has the one decimal the amounts have (37.5).
assert_contains     "G/measure-median"  "Median  *160  p10 35 · p90 950 "
assert_contains     "G/measure-mean"    "Mean  *350.5  2.2 × the median"
assert_contains     "G/measure-top"     "Top 1% of rows hold  *3.4%  of the sum · top 10% hold 32.1%"
assert_contains     "G/measure-largest" "Largest  *1,200  (7 rows) · 950 (4) · 900 (5)"
assert_contains     "G/measure-common"  "Most common  *1,200  7.0% of rows · 120 6.0%"
assert_not_contains "G/measure-no-sum"  "│ Sum "
assert_not_contains "G/measure-no-p25"  "│ p25 "
assert_not_contains "G/measure-no-p99"  "High end"
assert_contains     "G/keys"            "t  Kind"
send "e" 0.25
assert_not_contains "G/e-closes" "p90 "

# The cursor: on the Median line, l picks p90 and Enter keeps the rows at or above it,
# as an ordinary filter.
send "e" 0.25
send "jjjj" 0.25        # Zero Negative Different (the blank is skipped) Median
assert_contains "G/h-l-value" "h / l  Value"
send "ll" 0.25          # p10, p90
assert_contains "G/enter-says-what" "Enter  Keep these rows"
drop_buffers
send "y" 0.25
assert_buffer_contains "G/y-copies-the-value" "950"
enter 0.30
assert_contains     "G/enter-filters"   "Filter total_amount: >= 950 "
assert_contains     "G/enter-keeps"     "Row 1/11 "
assert_not_contains "G/enter-closes"    "p90 "
send "F" 0.20
# Enter on the smallest value goes to its row, without a filter.
send "e" 0.25
send "jjjjjj" 0.20      # the blank lines are skipped: Smallest
assert_contains "G/enter-says-go" "Enter  Go to the row"
enter 0.30
assert_contains     "G/min-goes-to-row" "Row 37/100 "
assert_not_contains "G/min-no-filter"   "Filter total_amount"
# Mean has nothing to do: Enter is not offered and does nothing.
send "e" 0.25
send "jjjjj" 0.20
assert_not_contains "G/mean-no-enter" "Enter "
enter 0.25
assert_contains "G/mean-stays" "Mean  *350.5 "
# M copies the whole box as a Markdown table.
drop_buffers
send "M" 0.25
assert_buffer_contains "G/M-copies-the-box" "| total_amount · measure | 100 rows |"
assert_buffer_contains "G/M-has-a-line"     "| Median | 160 · p10 35 · p90 950 |"
# h and l take the box to the next column on a line of one value: payment_method is a
# category.
send "l" 0.30
assert_contains "G/l-next-column" "╭ payment_method · category · 100 rows · 5 values "
esc
assert_not_contains "G/esc-closes" "payment_method · category"

# A category: every value with its rows and share; Enter keeps a value's rows.
send "hhhhhh" 0.20      # region
send "e" 0.25
assert_contains "G/category-title" "╭ region · category · 100 rows · 4 values "
assert_contains "G/category-line"  "South  *27  27.0% of rows"
assert_contains "G/category-share" "North  *25  25.0% *│"
send "j" 0.20           # South, then East (North has as many rows: by name)
enter 0.30
assert_contains "G/category-keeps" "Filter region: = East"

# These rows against all rows: with a filter on, a second column of numbers.
send "F" 0.20
send "f" 0.15; send "= North" 0.20; enter 0.30
send "lllll" 0.20       # total_amount
send "e" 0.30
assert_contains "G/compare-title" "╭ total_amount · measure ─"
assert_contains "G/compare-heads" "these rows  *all rows"
assert_contains "G/compare-rows"  "Rows  *25  *100 "
# The North amounts are whole: their mean has no decimals.
assert_contains "G/compare-mean"  "Mean  *419  *350.5 "
assert_contains "G/compare-share" "Empty  *0.0%  *0.0%  of rows"
esc
send "F" 0.20

# An id: who repeats. t switches the kind, and the choice is kept for the column.
send "0" 0.15
send "e" 0.25
assert_contains     "G/id-title"   "╭ order_id · id · 100 rows "
assert_contains     "G/id-once"    "Appear once  *100  100.0% of values"
assert_not_contains "G/id-no-mean" "Mean "
send "t" 0.25
assert_contains "G/t-switches" "╭ order_id · measure · 100 rows "
esc
send "e" 0.25
assert_contains "G/t-kept" "╭ order_id · measure · 100 rows "
esc

# A date: the span, the pace and the holes.
send "l" 0.15
send "e" 0.25
assert_contains "G/date-title" "╭ order_date · date · 100 rows "
assert_contains "G/date-first" "First  *2025-01-03"
assert_contains "G/date-busy"  "Busiest day"
esc
quit

# null fixture: the empty cells are counted, with their share of the rows.
start_app "tests/fixtures/orders_nulls.csv"
send "lllllllll"
send "e" 0.25
assert_contains "G/null-stats" "Empty  *2  2.0% of rows"
send "e" 0.25
quit

# A result shaped like a real one: ids that repeat a little, a time written as text,
# a city with hundreds of values, an amount with a long tail.
awk 'BEGIN {
  print "order_id,created_at,city,amount"
  for (i = 0; i < 400; i++) {
    id = 58100000 + i - (i % 50 == 7 ? 1 : 0)
    d = 1 + (i * 3) % 28; if (d == 10 || d == 11) d = 12
    amount = (i % 3 == 0) ? "0" : (i % 97 == 1 ? "4800.5" : sprintf("%.2f", (i % 17) * 1.5))
    printf "%d,2026-03-%02d %02d:%02d:00,City %03d,%s\n", id, d, (i * 5) % 24, i % 60, (i * 37) % 260, amount
  }
}' > "$QA_TMP/shop.csv"
start_app "$QA_TMP/shop.csv"
send "e" 0.25
assert_contains "G/shop-id"    "╭ order_id · id · 400 rows "
assert_contains "G/shop-again" "Appear again  *8  16 rows"
send "jjj" 0.20         # Empty, Different values, Appear once, Appear again
enter 0.30
assert_contains "G/again-keeps" "Filter order_id: in (8 values)"
assert_contains "G/again-rows"  "Row 1/16 "
send "F" 0.20
send "l" 0.15
send "e" 0.30
assert_contains "G/text-date"    "╭ created_at · date · 400 rows "
assert_contains "G/date-holes"   "Days with rows  *26  2 without"
assert_contains "G/date-hour"    "Busiest hour"
send "G" 0.15; send "k" 0.15    # Busiest day
enter 0.30
# The times are read as dates with times: the day is kept as the time series keeps
# one, from the day to the next, never with a pattern.
assert_contains "G/day-keeps" "Filter created_at: >= 2026-03-[0-9]* · created_at: < 2026-03-"
send "F" 0.20
send "l" 0.15
send "e" 0.30
assert_contains "G/many-values" "249 more values  *u lists them"
send "G" 0.15
enter 0.30
assert_contains "G/more-opens-u" "Values of city"
esc
quit

# The box at the pane sizes it is used in: whole, never cut, with and without a filter.
for size in "100 25" "150 30"; do
  set -- $size
  start_app "$QA_TMP/shop.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$1,\"rows\":$2}" >/dev/null
  sleep 0.3
  send "lll" 0.15
  send "e" 0.30
  assert_contains "G/$1x$2-title"  "╭ amount · measure · 400 rows "
  assert_contains "G/$1x$2-last"   "Most common"
  esc
  send "f" 0.15; send "> 5" 0.20; enter 0.30
  send "e" 0.30
  assert_contains "G/$1x$2-compare" "these rows  *all rows"
  assert_contains "G/$1x$2-cmp-top" "Sum held by top 1% · 10%"
  assert_not_contains "G/$1x$2-cmp-whole" "…  "
  esc
  # The selection line fits the pane: the keys go first when it is too long.
  send "vjj" 0.25
  assert_contains "G/$1x$2-sel" "count 3 · sum .* · median .* · min .* · max "
  if [ "$1" = 100 ]; then
    assert_not_contains "G/$1x$2-sel-fits" "Esc clear"
  fi
  quit
done

# ── Suite G2: a measure's lines ──────────────────────────────────────────────
echo ""
echo "=== Suite G2: a measure's lines ==="

# Three made-up results (computed by hand with nearest-rank percentiles, the numbers
# below were checked against numpy's inverted_cdf):
# tail.csv: 3,000 orders, 31 amounts empty, 990 zero, a spike of 50 at 100.
# orders56.csv: 56 orders near 480 in quarters, four odd small ones near 40 and one at 215.
# visits12k.csv: 12,000 orders, whole numbers, 3,774 zero, 13 far out.
awk 'BEGIN {
  print "order_id,plan,city,amount"
  split("basic plus pro team trial", plan, " ")
  for (i = 0; i < 3000; i++) {
    u = ((i * 7919) % 3000 + 0.5) / 3000
    if (i % 3 == 0) a = "0"
    else if (i % 41 == 5) a = "100.00"
    else a = sprintf("%.2f", exp(u * 9.5) / 20)
    if (i % 97 == 13) a = ""
    printf "%d,%s,City %03d,%s\n", 58100000 + i, plan[1 + (i * 7) % 5], (i * 37) % 260, a
  }
}' > "$QA_TMP/tail.csv"
awk 'BEGIN {
  print "order_id,plan,amount"
  split("38.5 41 43.25 46 215", odd, " ")
  for (i = 0; i < 56; i++) {
    a = (i % 11 == 6 && k < 5) ? odd[++k] : 452 + (i * 37) % 61 + ((i * 7) % 4) * 0.25
    printf "%d,%s,%.2f\n", 700000 + i, (i % 2 ? "plus" : "basic"), a
  }
}' > "$QA_TMP/orders56.csv"
awk 'BEGIN {
  print "order_id,status,visits"
  for (i = 0; i < 12000; i++) {
    u = ((i * 7919) % 12000 + 0.5) / 12000
    v = int(exp(u * u * 7)) - 1
    if (i % 997 == 3) v = 5000 + i * 7
    printf "%d,%s,%d\n", 900000 + i, (i % 3 == 0 ? "paid" : "open"), v
  }
}' > "$QA_TMP/visits12k.csv"

for size in "100 25" "150 30"; do
  set -- $size
  start_app "$QA_TMP/tail.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$1,\"rows\":$2}" >/dev/null
  sleep 0.3
  send "lll" 0.15
  send "e" 0.30
  # The middle and its usual range, the mean, both ends, the middle without zeros.
  assert_contains "G2/$1x$2-median"  "Median  *0.57  p10 0 · p90 155.9"
  assert_contains "G2/$1x$2-mean"    "Mean  *47.63  83.6 × the median"
  assert_contains "G2/$1x$2-low"     "Low end  *p1 0 "
  assert_contains "G2/$1x$2-high"    "High end  *p99 578.35 "
  assert_contains "G2/$1x$2-nonzero" "Without zeros  *6.59  p10 0.13 · p90 254.68 · 1,979 rows"
  assert_contains "G2/$1x$2-largest" "Largest  *666.93  664.82 · 660.62 · 658.54 · 654.38"
  # A spike at an exact value; 0 is left to its own line.
  assert_contains "G2/$1x$2-common"  "Most common, not 0  *100  1.7% of rows · 0.06 1.1% · 0.07 0.9%"
  assert_contains "G2/$1x$2-top"     "Top 1% of rows hold  *13.2%  of the sum · top 10% hold 74.1%"
  # Whole in the pane: no label or note is cut.
  assert_not_contains "G2/$1x$2-whole" "…"
  esc
  # Beside all rows: the parts named in the label, two values of a list.
  send "hh" 0.15
  send "f" 0.15; send "= pro" 0.20; enter 0.30
  send "ll" 0.15
  send "e" 0.30
  assert_contains "G2/$1x$2-cmp-median" "Median · p10 · p90  *0.57 · 0 · 160.4  *0.57 · 0 · 155.9"
  assert_contains "G2/$1x$2-cmp-nonzero" "Not 0: median · p10 · p90"
  # p99 needs 1,000 rows: these 600 have none, all rows have it; the line stays.
  assert_contains "G2/$1x$2-cmp-end"     "p99  *—  *578.35 "
  assert_not_contains "G2/$1x$2-cmp-whole" "…"
  esc                   # q in the box only closes it: out first, so the app quits
  quit
done

# At 80×24 the last values of a line go whole, never cut, and l stops at the last one
# on screen. Beside all rows the units go into the labels, so the numbers stay whole.
start_app "$QA_TMP/tail.csv"
rx block call -s "$QA_SESSION" resize '{"columns":80,"rows":24}' >/dev/null
sleep 0.3
send "lll" 0.15
send "e" 0.30
assert_contains     "G2/80x24-smallest" "Smallest  *0  (990 rows) · 0.05 (19) · 0.06 (34)  *│"
assert_not_contains "G2/80x24-whole"    "…"
send "jjjjjjjjj" 0.20   # Smallest
send "llll" 0.20
drop_buffers
send "y" 0.25
assert_buffer_contains "G2/80x24-l-stops" "0.06"
esc
send "hh" 0.15
send "f" 0.15; send "= pro" 0.20; enter 0.30
send "ll" 0.15
send "e" 0.30
assert_contains     "G2/80x24-unit"      "Empty (of rows)  *1.0%  *1.0% │"
assert_contains     "G2/80x24-cmp-end"   "p99  *—  *578.35 │"
assert_not_contains "G2/80x24-cmp-whole" "…"
esc
quit

# The values picked on a line of several: h and l, Enter on each, y.
start_app "$QA_TMP/tail.csv"
send "lll" 0.15
send "e" 0.30
send "jjjj" 0.20        # Median
send "l" 0.20           # p10
assert_contains "G2/pick-key" "h / l  Value"
enter 0.30
assert_contains "G2/p10-keeps-below" "Filter amount: <= 0 "
send "F" 0.20
send "e" 0.30
send "jjjjjjjj" 0.20    # Zero Negative Different Median Mean Low end High end Without zeros
send "lll" 0.20         # its rows
enter 0.30
assert_contains "G2/nonzero-keeps" "Filter amount: != 0"
assert_contains "G2/nonzero-rows"  "Row 1/1,979 "
send "F" 0.20
# Tab moves the box on any line; on a line of one value, l does too.
send "e" 0.30
send "jjjj" 0.20
key BTab
assert_contains "G2/tab-column" "╭ city · "
esc
quit

# 56 rows: the odd small values are on screen without a chart; no p1 or p99. A whole
# value has no `.0`, the mean the two decimals of the amounts. Under 100 rows there is
# no top 1%: the top 10% (6 rows) hold 12.2% of the sum.
start_app "$QA_TMP/orders56.csv"
send "ll" 0.15
send "e" 0.30
assert_contains     "G2/56-median"   "Median  *478  p10 452 · p90 505.75"
assert_contains     "G2/56-mean"     "Mean  *445.17  0.9 × the median"
assert_contains     "G2/56-smallest" "Smallest  *38.5  41 · 43.25 · 46 · 215"
assert_not_contains "G2/56-no-ends"  "High end"
assert_contains     "G2/56-top10"    "Top 10% of rows hold  *12.2%  of the sum"
assert_not_contains "G2/56-no-top1"  "Top 1%"
esc
quit

# 12,000 rows: p0.1 and p99.9 too.
start_app "$QA_TMP/visits12k.csv"
send "ll" 0.15
send "e" 0.30
assert_contains "G2/12k-low"  "Low end  *p1 0  p0.1 0"
# p99.9 is the 11,988th of 12,000 (0.999 × 12,000 exactly): 5,021, the 13th largest.
assert_contains "G2/12k-high" "High end  *p99 966  p99.9 5,021"
esc
quit

# ── Suite SEL: the selection line ────────────────────────────────────────────
echo ""
echo "=== Suite SEL: the selection line ==="

start_app "tests/fixtures/orders.csv"
send "lllllllll"        # total_amount: 1200, 300, 350
send "vjj" 0.25
assert_contains     "SEL/measure" "count 3 · sum 1,850.00 · median 350 · min 300 · max 1,200"
assert_not_contains "SEL/no-avg"  "avg "
esc
send "hhhhh" 0.15       # region: North, South, East
send "vjj" 0.25
assert_contains     "SEL/text"   "count 3 · 3 different values"
assert_not_contains "SEL/no-sum" "sum "
esc
quit

# ── Suite H: Column Inspector ──────────────────────────────────────────────────
echo ""
echo "=== Suite H: Column Inspector ==="

start_app "tests/fixtures/orders.csv"
send "i" 0.3
assert_contains "H/inspector-open" "Column"
send "jjj"
send "kkk"
send "g" 0.1
send "G" 0.1
enter 0.25
assert_contains "H/inspector-select" "status"  # G selected last col (status); order_id may scroll off
send "i" 0.3
assert_contains "H/inspector-toggle" "order_id"  # inspector lists all cols; order_id is in the list
send "i" 0.3
esc
assert_contains "H/esc-close" "status"  # still at col 11 after close
quit

# ── Suite H2: every column at a glance ───────────────────────────────────────
echo ""
echo "=== Suite H2: every column at a glance ==="

# Each line: the name, the kind, the share of empty cells, the different values and a
# shape by kind (orders.csv: 100 rows; the numbers are counted by hand in the suite notes).
start_app "tests/fixtures/orders.csv"
send "i" 0.30
assert_contains "H2/title"    "╭ Columns · 100 rows "
assert_contains "H2/header"   "column  *kind  *empty  *values  *shape"
assert_contains "H2/id"       "order_id  *id  *0%  *100  all different"
assert_contains "H2/repeat"   "customer_id  *id  *0%  *76  20 repeat"
assert_contains "H2/date"     "order_date  *date  *0%  *100  .*  2025-01-03 to 2025-05-30"
assert_contains "H2/measure"  "total_amount  *measure  *0%  *43  .*  median 160 (35 to 950) · mean 350.5"
assert_contains "H2/category" "status  *category  *0%  *3  Completed 84% · Pending 11% · Cancelled 5.0%"
assert_contains "H2/keys"     "a  Show all .* e  Info"

# e opens the box of the line under the cursor; closing it goes back to the list there.
send "G" 0.15
send "e" 0.30
assert_contains "H2/e-opens"     "╭ status · category · 100 rows "
send "h" 0.30
assert_contains "H2/h-moves"     "╭ payment_method · category · 100 rows "
esc
assert_not_contains "H2/esc-box-gone" "╭ payment_method · "
assert_contains     "H2/esc-to-list"  "╭ Columns · 100 rows "
assert_contains     "H2/list-status"  "Columns · Col 1/12"
# Enter on the list's line still goes to that column: the one the box ended on.
enter 0.25
assert_contains "H2/back-on-line" "Col 11/12"

# Hiding in the list does not move the list; a shows every hidden column again.
list_x() { cap | grep "╭ Columns" | head -1 | awk '{ print index($0, "╭ Columns") }'; }
send "i" 0.30
before="$(list_x)"
send " " 0.20
send "j " 0.20
assert_contains "H2/hidden-mark" "order_date  (hidden)"
after="$(list_x)"
if [ -n "$before" ] && [ "$before" = "$after" ]; then ok "H2/hide-keeps-place"; else bad "H2/hide-keeps-place" "list moved from $before to $after"; fi
assert_contains "H2/hide-says" "Hid order_date — 2 hidden · Space shows it again, a shows all"
send "a" 0.25
assert_contains     "H2/a-says"      "Showing 2 hidden columns again"
assert_not_contains "H2/a-shows-all" "(hidden)"
assert_contains     "H2/a-counter"   "Columns · Col 11/12 "
send "a" 0.25
assert_contains "H2/a-none" "No column is hidden"
esc
quit

# In a pane of 100 × 25 the list fits: names whole, the shape cut first.
start_app "tests/fixtures/orders.csv"
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
send "i" 0.30
assert_contains "H2/100x25-name"  "│ payment_method  *category"
assert_contains "H2/100x25-shape" "status  *category  *0%  *3  Completed 84%"
assert_contains "H2/100x25-keys"  "Enter  Go to .* Esc  Close"
# A measure's line: too long, the range goes whole, then the mean; never a cut value.
assert_contains "H2/100x25-measure" "total_amount  *measure  *0%  *43  .*  median 160 (35 to 950) · mean 350.5 "
assert_contains "H2/100x25-no-range" "unit_price  *measure  *0%  *25  .*  median 150 · mean 313.7 "
rx block call -s "$QA_SESSION" resize '{"columns":80,"rows":24}' >/dev/null
sleep 0.3
assert_contains     "H2/80x24-measure" "total_amount  *measure  *0%  *43  [▁▂▃▄▅▆▇█ ]*  median 160  *│"
assert_not_contains "H2/80x24-whole"   "measure .*…"
quit

# A wide result of many rows opens the list at once and reads the lines while it is open.
awk 'BEGIN {
  srand(3)
  printf "row_id"
  for (c = 1; c < 40; c++) printf ",%s_%d", (c % 3 == 0 ? "plan" : (c % 3 == 1 ? "amount" : "created")), c
  print ""
  for (i = 0; i < 30000; i++) {
    printf "%d", 70000000 + i
    for (c = 1; c < 40; c++) {
      if (c % 3 == 0) printf ",%s", (i % 7 < 4 ? "basic" : (i % 7 < 6 ? "pro" : "team"))
      else if (c % 3 == 1) printf ",%.2f", exp(rand() * 8)
      else printf ",2026-%02d-%02d 08:00:00", 1 + i % 12, 1 + i % 28
    }
    print ""
  }
}' > "$QA_TMP/wide_rows.csv"
start_app "$QA_TMP/wide_rows.csv"
send "i" 0.10
assert_contains "H2/wide-opens" "╭ Columns · 30,000 rows "
assert_contains "H2/wide-first" "row_id  *id  *0%  *30,000  all different"
sleep 1.5
assert_contains "H2/wide-reads" "plan_18  *category  *0%  *3  basic 57% · pro 29% · team 14%"
# In a pane of 100 × 25 the 40 lines do not fit: the list stays under the table's title
# and its bottom border says which lines are shown, as it scrolls.
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
assert_contains     "H2/list-place"     "─ 1–18 of 40 ╯"
assert_contains     "H2/list-under-title" "^╭ .*wide_rows.csv ─"
send "G" 0.20
assert_contains     "H2/list-scrolled"  "─ 23–40 of 40 ╯"
quit

# ── Suite I: Group-by ─────────────────────────────────────────────────────────
echo ""
echo "=== Suite I: Group-by ==="

start_app "tests/fixtures/orders.csv"
send "llll"   # region col
send "b" 0.15
assert_contains "I/key-marked" "region"

send "lllll"  # total_amount col
send "a" 0.1
send "a" 0.1
send "a" 0.1
send "B" 0.4
assert_contains "I/groupby-applied" "region"

send "s" 0.25
assert_contains "I/grouped-sort" "region"

send "B" 0.4
assert_contains "I/groupby-cleared" "order_id"

# no key/agg — no crash
send "B" 0.25
assert_contains "I/no-key-no-crash" "order_id"
quit

# ── Suite I2: Median and different values ─────────────────────────────────────
echo ""
echo "=== Suite I2: Median and different values ==="

start_app "tests/fixtures/orders.csv"
send "llll" 0.15      # region
send "b" 0.15
send "hh" 0.15        # customer_id: a text column
send "aaaaaaa" 0.20   # Σ μ # ↓ ↑ ½ ≠: the seventh is different values
assert_contains "I2/distinct-mark" "customer_id \[≠\]"
send "llllll" 0.15    # unit_price
send "aaaaaa" 0.20    # the sixth is the median
assert_contains "I2/median-mark" "unit_price \[½\]"
send "B" 0.40
assert_contains "I2/grouped-status" "Grouped by region · customer_id\[≠\] unit_price\[½\]"
assert_contains "I2/columns-in-table-order" "region *customer_id_distinct *unit_price_median"
assert_not_contains "I2/no-raw-marks" "\[K\]"
# b and a wait while grouped: they mark columns of the table under the grouping.
send "a" 0.20
assert_contains "I2/a-waits" "B ungroups first"
send "B" 0.40
assert_contains "I2/ungrouped" "order_id"
quit

# ── Suite J: Histogram ────────────────────────────────────────────────────────
echo ""
echo "=== Suite J: Histogram ==="

start_app "tests/fixtures/orders.csv"

# J1: p on a number column draws its histogram at once.
send "lllllllll"          # total_amount (col 9)
send "p" 0.30
assert_contains "J/title"         "total_amount · 100 rows"
assert_contains "J/state"         "Histogram · [0-9]* bins"
# The mean is the last part; the tab's name sits at the right, as no strip shows it.
assert_contains "J/middle"        "| median 160 (p10 35 · p90 950) · mean 350.5  *orders.csv *$"
# The strip under the axis: the median inside the bands, and the mean.
assert_contains "J/strip-median"  "[█▒░·]│[█▒░·◆]"
assert_contains "J/strip-mean"    "◆"
assert_contains "J/bars"          "█"
assert_contains "J/readout"       "at or above"
assert_contains "J/keys"          "Enter  Filter"

# J2: h l g G move bin by bin; the readout follows.
send "g"
assert_contains "J/first-bin"     "\[0, 100)   34 rows · 34.0% of rows · from p0 to p34   at or above 0: 100 · 100% · hold 100% of the sum"
send "l"
assert_contains "J/next-bin"      "\[100, 200)   18 rows"
send "G"
assert_contains "J/last-bin"      "\[1,100, 1,200\]   7 rows · 7.0%"
send "h"
assert_contains "J/back-a-bin"    "\[1,000, 1,100)"

# J3: x and y switch the axes to log, and back.
send "x"
assert_contains "J/log-x"         "bins · log X |"
send "y"
assert_contains "J/log-xy"        "log X · log Y"
send "xy"
assert_not_contains "J/linear-again" "log X"

# J4: + and - change the number of bins.
BINS_BEFORE="$(cap | grep -o 'Histogram · [0-9]* bins' | grep -o '[0-9]*')"
send "+"
BINS_MORE="$(cap | grep -o 'Histogram · [0-9]* bins' | grep -o '[0-9]*')"
send "--"
BINS_FEWER="$(cap | grep -o 'Histogram · [0-9]* bins' | grep -o '[0-9]*')"
if [ "${BINS_MORE:-0}" -gt "${BINS_BEFORE:-0}" ] && [ "${BINS_FEWER:-99}" -lt "${BINS_BEFORE:-0}" ]; then
  ok "J/plus-minus-bins"
else
  bad "J/plus-minus-bins" "bins $BINS_BEFORE, after + $BINS_MORE, after -- $BINS_FEWER"
fi
send "+"

# J5: Enter keeps the rows of the bin, as two filters; F clears them.
send "g"
enter 0.30
assert_contains "J/enter-filters" "Filter total_amount: >= 0 · total_amount: < 100"
assert_contains "J/enter-rows"    "Row 1/34"
assert_contains "J/enter-says"    "total_amount \[0, 100): 34 rows"
send "F" 0.20
assert_contains "J/cleared"       "Row 1/100"

# J6: > keeps the bin and everything above it; < the bin and everything below.
send "p" 0.30
send "gl>" 0.30
assert_contains "J/above"         "Filter total_amount: >= 100 "
assert_contains "J/above-rows"    "Row 1/66"
send "F" 0.20
send "p" 0.30
send "<" 0.30
assert_contains "J/below"         "Filter total_amount: < 200"
send "F" 0.20

# J7: the chart opens again on the bin it was left on.
send "p" 0.30
assert_contains "J/reopened"      "\[100, 200)"
esc
assert_contains "J/esc-closes"    "Row 1/100 | Col 10/12"

# J8: p on text draws its bars (Suite J4 has the rest).
send "hhhhh"              # region (col 4)
send "p" 0.25
assert_contains     "J/text-bars"    "region · 100 rows · 4 values"
assert_not_contains "J/text-no-hist" "Histogram"
esc
send "hhh"                # order_date (col 1): drawn as a time series (Suite J3)

# J9: v picks a second column for a scatter; Esc goes back to the histogram.
send "llllll"             # quantity (col 7)
send "p" 0.30
send "v" 0.25
assert_contains "J/picker"        "Draw against"
assert_contains "J/picker-keys"   "Enter  Draw"
assert_contains "J/picker-kinds"  "order_date *date"
send "/total" 0.20        # / narrows the list to total_amount
enter 0.30
assert_contains "J/picked"        "total_amount against quantity"
esc
assert_contains "J/back-to-hist"  "quantity · 100 rows"
send "p" 0.20
assert_not_contains "J/p-closes"  "Histogram"

# J10: sized to the pane: 100 x 25 and 150 x 30 keep the keys and the readout;
# a pane too small says so in one line.
send "p" 0.30
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
assert_contains "J/100x25-keys"   "Esc  Close"
assert_contains "J/100x25-readout" "at or above\| ≥ "
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
assert_contains "J/150x30-strip"  "◆"
rx block call -s "$QA_SESSION" resize '{"columns":30,"rows":9}' >/dev/null
sleep 0.3
assert_contains "J/too-small"     "Pane too small for a chart"
rx block call -s "$QA_SESSION" resize '{"columns":220,"rows":50}' >/dev/null
sleep 0.3
esc
quit

# ── Suite J8: the strip, percentiles and cutoffs ─────────────────────────────
echo ""
echo "=== Suite J8: the strip, percentiles and cutoffs ==="

# tail.csv of Suite G2: amounts with a long tail, a third zero, 31 empty.
for size in "100 25" "150 30"; do
  set -- $size
  start_app "$QA_TMP/tail.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$1,\"rows\":$2}" >/dev/null
  sleep 0.3
  send "lll" 0.15
  send "p" 0.40
  # The largest is 1,170 times the median: the chart opens on a log scale and says why;
  # the status line gives the middle and the mean, as the info box does.
  assert_contains "J8/$1x$2-log"     "log X (max 1,170 × median) | median 0.57 (p10 0 · p90 155.9) · mean 47.63"
  assert_contains "J8/$1x$2-median"  "[█▒░·]│[█▒░·◆]"
  assert_contains "J8/$1x$2-mean"    "◆"
  assert_contains "J8/$1x$2-ranks"   "rows with a value · from p[0-9.]* to p[0-9.]*  "
  # Zero is a bar of its own at the left.
  send "g" 0.20
  assert_contains "J8/$1x$2-zero"    "│ 0   990 rows · 33.3% of rows with a value · from p0 to p33 "
  # The readout keeps one wording from bin to bin: nothing changes but the numbers.
  FORM_ZERO="$(cap | grep -c ' at or above ')"
  send "llllll" 0.20
  FORM_LATER="$(cap | grep -c ' at or above ')"
  if [ "$FORM_ZERO" = "$FORM_LATER" ]; then ok "J8/$1x$2-one-wording"; else bad "J8/$1x$2-one-wording" "at or above on $FORM_ZERO, then $FORM_LATER lines"; fi
  # d with no cutoff says so.
  send "d" 0.20
  assert_contains "J8/$1x$2-d-none" "No cutoff to drop: c adds one"
  AXIS_NONE="$(cap | grep -n '└' | head -1 | cut -d: -f1)"
  # c: a cutoff, read in a sentence; a second one makes a table.
  send "c" 0.20
  assert_contains "J8/$1x$2-asking"  "Cutoff, rows at or above: "
  assert_contains "J8/$1x$2-ask-key" "Enter  Draw the cutoff"
  send "100" 0.15; enter 0.30
  assert_contains "J8/$1x$2-cutoff"  "≥ 100   438 of 2,969 rows with a value (14.8%) · p85 · hold 85.7% of the sum"
  assert_contains "J8/$1x$2-cut-line" "┊"
  AXIS_ONE="$(cap | grep -n '└' | head -1 | cut -d: -f1)"
  send "c50" 0.15; enter 0.30
  AXIS_TWO="$(cap | grep -n '└' | head -1 | cut -d: -f1)"
  # From the first cutoff the list has the room of six: the bars keep their height.
  if [ -n "$AXIS_ONE" ] && [ "$AXIS_ONE" = "$AXIS_TWO" ] && [ "$((AXIS_NONE - AXIS_ONE))" = 7 ]; then
    ok "J8/$1x$2-cut-room"
  else
    bad "J8/$1x$2-cut-room" "axis on line $AXIS_NONE, then $AXIS_ONE, then $AXIS_TWO"
  fi
  assert_contains "J8/$1x$2-cut-head" "cutoff   rows at or above   of rows with a value   percentile   of the sum"
  assert_contains "J8/$1x$2-cut-50"  "≥ 50  *578  *19.5%  *p81  *92.8%"
  assert_contains "J8/$1x$2-cut-100" "≥ 100  *438  *14.8%  *p85  *85.7%"
  # d drops the cutoff picked (50, the one added last): one left, a sentence again.
  send "d" 0.20
  assert_not_contains "J8/$1x$2-dropped" "≥ 50 "
  assert_contains "J8/$1x$2-one-left" "≥ 100   438 of 2,969"
  esc
  quit
done

# Enter on a cutoff, the table of percentiles and its keys, x, and all rows beside a
# filter.
start_app "$QA_TMP/tail.csv"
send "lll" 0.15
send "p" 0.40
send "c100" 0.15; enter 0.30
enter 0.30
assert_contains "J8/cut-keeps"  "Filter amount: >= 100"
assert_contains "J8/cut-rows"   "Row 1/438 "
send "F" 0.20
send "p" 0.40
assert_contains "J8/cut-kept"   "≥ 100   438 of 2,969"
# The scale the chart chose is still said why when it opens again.
assert_contains "J8/log-why-kept" "log X (max 1,170 × median)"
key Tab
assert_contains "J8/pct-title"  "amount · percentiles · 3,000 rows · 31 empty · 990 zeros"
assert_contains "J8/pct-p99"    "p99  *578.35  *30  *1.0%  *13.2%"
assert_contains "J8/pct-p90"    "p90  *155.9  *297  *10.0%  *74.1%"
assert_not_contains "J8/pct-no-p0.1" "p0.1 "
send "G" 0.20
assert_contains "J8/pct-line"   "max   ≥ 666.93   1 of 2,969 rows with a value (<0.1%) · hold 0.5% of the sum"
send "k" 0.20           # p99
send "<" 0.30
assert_contains "J8/pct-below"  "Filter amount: <= 578.35"
send "F" 0.20
send "p" 0.40
key Tab                 # the share curve
key Tab                 # the running total
key Tab                 # back to the histogram
send "x" 0.25
assert_not_contains "J8/x-linear" "(max 1,170 × median)"
send "x" 0.25
esc
# A filter: all rows beside, in the strip and in each cutoff.
send "hh" 0.15
send "f" 0.15; send "= pro" 0.20; enter 0.30
send "ll" 0.15
send "p" 0.40
assert_contains "J8/all-strip"  "│ all "
assert_contains "J8/all-bin"    " · all rows [0-9.<>]*% "
assert_contains "J8/all-cutoff" "≥ 100   88 of 594 rows with a value (14.8%) · p85 · hold 85.8% of the sum   all rows: 438 of 2,969 (14.8%)"
# At 100×25 the tables fit: the count of all rows goes, their share stays.
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
send "c20" 0.15; enter 0.30
assert_contains     "J8/100-cut-table" "cutoff   rows at or above   of rows with a value   percentile   of the sum   of all rows"
assert_not_contains "J8/100-cut-count" "all rows at or above"
key Tab
assert_contains     "J8/100-pct-table" "value   rows at or above   of rows with a value   of the sum   of all rows"
esc
quit

# ── Suite J9: a measure in narrow panes, on a cut result ─────────────────────
echo ""
echo "=== Suite J9: a measure in narrow panes, on a cut result ==="

# tail.csv of Suite G2, as the first 3,000 rows of a longer result, plan = pro.
for size in "150 30" "100 25" "80 24"; do
  set -- $size
  start_app "--partial $QA_TMP/tail.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$1,\"rows\":$2}" >/dev/null
  sleep 0.3
  send "l" 0.15
  send "f" 0.15; send "= pro" 0.20; enter 0.30
  send "ll" 0.15
  send "p" 0.40
  # The status line leaves out whole parts (why the log, the range, the mean, the word
  # Filter) and keeps the filter and the cut.
  case "$1" in
    150) STATUS="| median 0.57 (p10 0 · p90 160.4) · mean 48.15 | Filter plan: = pro | first 3,000 rows only" ;;
    100) STATUS="· log X | median 0.57 · mean 48.15 | Filter plan: = pro | first 3,000 rows only" ;;
    *)   STATUS="· log X | median 0.57 | plan: = pro | first 3,000 rows only" ;;
  esac
  assert_contains     "J9/$1x$2-status"  "^ Histogram · [0-9]* bins .*$STATUS"
  assert_not_contains "J9/$1x$2-no-cut"  "…"
  # All rows are the first 3,000: the second strip says first, nothing says all rows.
  assert_contains     "J9/$1x$2-strip"   "│first "
  assert_not_contains "J9/$1x$2-no-all"  "all rows"
  # The keys of the bins stay in the bar, and Tab opens the percentiles from 100 cells.
  assert_contains "J9/$1x$2-keys" "h l  Bin .*Enter  Filter .*o  Go to row .*c  Cutoff "
  if [ "$1" != 80 ]; then assert_contains "J9/$1x$2-tab" "Tab  Percentiles "; fi
  # Two cutoffs: j k and d stay; the table leaves out whole columns.
  send "c100" 0.15; enter 0.30
  send "c20" 0.15; enter 0.30
  assert_contains "J9/$1x$2-cut-keys" "h l  Bin .*j k  Pick .*d  Drop .*Enter  Filter .*c  Cutoff "
  case "$1" in
    150) HEAD="of the sum   first 3,000 rows at or above   of first 3,000 rows" ;;
    100) HEAD="percentile   of the sum   of first 3,000 rows │" ;;
    *)   HEAD="of rows with a value   of the sum  *│" ;;
  esac
  assert_contains "J9/$1x$2-cut-head" "cutoff   rows at or above   .*$HEAD"
  # The table of percentiles, with the first rows' columns as they fit.
  send "l" 0.15
  key Tab
  assert_contains     "J9/$1x$2-pct"       "amount · percentiles · 600 rows"
  assert_contains     "J9/$1x$2-pct-keys"  "j k  Line .*Enter  Keep ≥ .*<  Keep ≤ .*o  Go to row "
  assert_not_contains "J9/$1x$2-pct-whole" "…"
  esc
  quit
done

# ── Suite J2: Scatter ─────────────────────────────────────────────────────────
echo ""
echo "=== Suite J2: Scatter ==="

start_app "tests/fixtures/orders.csv"

# J2-1: p on a block of two number columns draws them against each other.
send "lllllll"            # quantity (col 7)
send "vl"                 # a block of quantity and unit_price
send "p" 0.30
assert_contains "J2/title"        "unit_price against quantity · rank correlation -*[0-9.]* · 100 points"
assert_contains "J2/state"        " Scatter "
assert_contains "J2/x-name"       "─ quantity "
assert_contains "J2/readout"      "quantity [0-9,.]* · unit_price [0-9,.]*   row [0-9]*"
assert_contains "J2/keys"         "Enter  Go to row"

# J2-2: the crosshair moves from point to point.
BEFORE="$(cap | grep -o 'row [0-9][0-9]*' | tail -1)"
send "l" 0.20
send "k" 0.20
AFTER="$(cap | grep -o 'row [0-9][0-9]*' | tail -1)"
if [ -n "$AFTER" ] && [ "$AFTER" != "$BEFORE" ]; then ok "J2/crosshair-moves"; else bad "J2/crosshair-moves" "$BEFORE -> $AFTER"; fi

# J2-3: log axes.
send "y" 0.20
assert_contains "J2/log-y"        "Scatter · log Y"
send "y" 0.20

# J2-4: Enter goes to the point's row; the block is gone, the column stays.
ROW="$(cap | grep -o 'row [0-9][0-9]*' | tail -1 | grep -o '[0-9][0-9]*')"
enter 0.30
assert_contains "J2/went-to-row"  "Row $ROW/100 | Col 9/12"

# J2-5: a block of text, or of three columns, is refused with the reason.
send "vhh" 0.15           # unit_price back to category: three columns
send "p" 0.25
assert_contains "J2/three-cols"   "Three columns chart as a date, a number and a text column"
esc
send "vlp" 0.25           # category and quantity: the bars of quantity's sum
assert_contains "J2/text-col"     "sum of quantity by category · 100 rows · 4 values"
assert_contains "J2/text-sum"     "Electronics   48 rows · 48.0% of rows · sum of quantity 68 · 30.5% of the sum"
esc

quit

# ── Suite J3: Time series ─────────────────────────────────────────────────────
echo ""
echo "=== Suite J3: Time series ==="

start_app "tests/fixtures/visits.csv"

# J3-1: p on a date column counts its rows per day.
send "p" 0.30
assert_contains "J3/title"        "day · 60 rows"
assert_contains "J3/per-day"      "Time series · rows per day"
assert_contains "J3/y-name"       "rows per day"
assert_contains "J3/x-name"       "─ day "
assert_contains "J3/first-mark"   "2025-03-03"
assert_contains "J3/latest"       "2025-03-20   3 rows"
assert_contains "J3/keys"         "h l  Time"

# J3-2: h l g G move along the days.
send "h" 0.20
assert_contains "J3/day-before"   "2025-03-19   3 rows"
send "g" 0.20
assert_contains "J3/first-day"    "2025-03-01   3 rows"

# J3-3: o goes to the first row of that day; Enter keeps the day, as two filters.
send "o" 0.30
assert_contains "J3/went-to-row"  "Row 1/60 | Col 1/6"
send "p" 0.30
enter 0.30
assert_contains "J3/kept-day"     "Filter day: >= 2025-03-01 · day: < 2025-03-02"
assert_contains "J3/kept-rows"    "Row 1/3 "
send "F" 0.20

# J3-4: a block of a date, a text and a number: a line per value, a key to the colours.
send "vll" 0.15
send "p" 0.40
assert_contains "J3/by-title"     "visits over day by page · 60 rows"
assert_contains "J3/legend"       "■ /about   ■ /blog   ■ /docs   ■ /home   ■ /pricing"
assert_contains "J3/by-readout"   "2025-03-20   /about 84 · /blog 73 · /pricing 137"
send "y" 0.20
assert_contains "J3/log-y"        "Time series · log Y"
send "y" 0.20
esc
# A date and a text column: rows per day, a line per value.
send "h" 0.15
send "p" 0.40
assert_contains "J3/count-by"     "day by page · 60 rows"
esc
esc
quit                      # quit, not killed: a killed app leaves its socket for Suite CTL

# J3-5: a category with too many values for lines is refused, with the reason.
start_app "tests/fixtures/orders.csv"
send "lvl" 0.15           # order_date and customer_id
send "p" 0.30
assert_contains "J3/too-many"     "customer_id has 76 values: a line each takes 6 or fewer"
esc
quit

# ── Suite J4: Bars ────────────────────────────────────────────────────────────
echo ""
echo "=== Suite J4: Bars ==="

# shop.parquet: 600 orders, a status of five values, a customer of 273, an amount
# with a long tail and some empty cells, a date and time.
start_app "tests/fixtures/shop.parquet"

# J4-1: p on a text column draws a bar per value, the most rows first.
send "lllll"              # status (col 6)
send "p" 0.30
assert_contains "J4/title"        "status · 600 rows · 5 values"
assert_contains "J4/bar"          "closed    █*[▏▎▍▌▋▊▉█]* *344  57.3%"
assert_contains "J4/readout"      "closed   344 rows · 57.3% of rows"
assert_contains "J4/state"        "Bars · sorted by rows"
assert_contains "J4/keys"         "m  Measure"
# Y copies the five bars without the pane's empty lines: the title, the bars, one empty
# line and the bottom line.
drop_buffers
send "Y" 0.30
Y_LINES="$(clip_text | wc -l | tr -d ' ')"
if [ "$Y_LINES" = "7" ]; then ok "J4/Y-no-filler"; else bad "J4/Y-no-filler" "$((Y_LINES + 1)) lines copied"; fi
assert_contains "J4/Y-says"       "Copied the chart as text, 8 lines"

# J4-2: j k move; the bottom line follows.
send "j"
assert_contains "J4/next-bar"     "active   138 rows · 23.0% of rows"

# J4-3: m asks for a number column, then sums it; the cursor and the order stay.
send "m" 0.25
assert_contains "J4/measure-list" "Measure with"
enter 0.30                # amount, the first number column that is not an id
assert_contains "J4/sum-title"    "sum of amount by status · 600 rows"
assert_contains "J4/sum-bar"      "closed    █*[▏▎▍▌▋▊▉█]* *35,040.50  48.8%"
assert_contains "J4/sum-readout"  "active   138 rows · 23.0% of rows · sum of amount 30,605.29 · 42.6% of the sum"
send "mm" 0.25            # mean, then median
assert_contains "J4/median"       "median of amount by status"
assert_contains "J4/median-bar"   "refunded  █*[▏▎▍▌▋▊▉█]* *18.14   41 rows"
LINE_CLOSED="$(cap | grep -n 'closed    ' | head -1 | cut -d: -f1)"
LINE_OPEN="$(cap | grep -n 'open      ' | head -1 | cut -d: -f1)"
if [ "${LINE_CLOSED:-0}" -lt "${LINE_OPEN:-0}" ] && [ "$((LINE_OPEN - LINE_CLOSED))" -eq 4 ]; then ok "J4/order-kept"; else bad "J4/order-kept" "closed $LINE_CLOSED, open $LINE_OPEN"; fi

# J4-4: s sorts by the measure (open has the second highest median); the cursor
# stays on active.
send "s" 0.25
assert_contains "J4/sorted"       "Bars · sorted by median of amount"
LINE_CLOSED="$(cap | grep -n 'closed    ' | head -1 | cut -d: -f1)"
LINE_OPEN="$(cap | grep -n 'open      ' | head -1 | cut -d: -f1)"
if [ "$((LINE_OPEN - LINE_CLOSED))" -eq 1 ]; then ok "J4/resorted"; else bad "J4/resorted" "closed $LINE_CLOSED, open $LINE_OPEN"; fi
assert_contains "J4/cursor-kept"  "active   138 rows · 23.0% of rows · median of amount 23.39"

# J4-5: Enter keeps the rows of the bar as an ordinary filter.
enter 0.30
assert_contains "J4/kept"         "Filter status: = active"
assert_contains "J4/kept-rows"    "Row 1/138 "
send "F" 0.20

# J4-6: the chart opens again as it was left: median, sorted, on active.
send "p" 0.30
assert_contains "J4/reopened"     "active   138 rows · 23.0% of rows · median of amount 23.39"
send "m" 0.20             # back to rows
esc

# J4-7: a column with more values than fit: the rest on one line, no bar of its own.
send "hhh"                # customer (col 3)
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
send "p" 0.30
assert_contains "J4/many-title"   "customer · 600 rows · 273 values"
assert_contains "J4/other"        "other (255 values)  *399  66.5%"
send "G" 0.20
assert_contains "J4/other-readout" "other (255 values)   399 rows · 66.5% of rows"
send "o" 0.30             # the first row of the other values
assert_contains "J4/went-to-row"  "Row 3/600 | Col 3/8"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "p" 0.30
assert_contains "J4/150x30"       "other (250 values)"
assert_contains "J4/150x30-keys"  "Esc  Close"
esc
quit

# ── Suite J5: Versus, a box per value, Tab ─────────────────────────────────────
echo ""
echo "=== Suite J5: Versus and boxes ==="

start_app "tests/fixtures/shop.parquet"

# J5-1: v lists every other column with its kind, ids last; / narrows.
send "llllll"             # amount (col 7)
send "p" 0.30
send "v" 0.25
assert_contains "J5/list"         "created *date"
assert_contains "J5/list-text"    "status *text"
assert_contains "J5/ids-last"     "order_id *number"
LIST_TOP="$(cap | grep -n 'Draw against' | cut -d: -f1)"
send "/stat" 0.20
# The list keeps its place and size while it narrows: nothing jumps.
LIST_TOP2="$(cap | grep -n 'Draw against' | cut -d: -f1)"
if [ -n "$LIST_TOP" ] && [ "$LIST_TOP" = "$LIST_TOP2" ]; then ok "J5/list-stays-put"; else bad "J5/list-stays-put" "top $LIST_TOP, then $LIST_TOP2"; fi
assert_contains "J5/narrowed"     "/stat_"
assert_not_contains "J5/narrowed-out" "customer *text"

# J5-2: a number against a text: a box per value, the bottom line reads one.
enter 0.30
assert_contains "J5/box-title"    "amount by status · 600 rows · 5 values · 17 without amount"
assert_contains "J5/box-readout"  "closed   334 rows · median 25.62 · p25 10.9 · p75 56.53 · p95 201.53 · max 8,781.6"
assert_contains "J5/box-keys"     "Esc  Back"
send "x" 0.25
assert_contains "J5/box-log"      "Box per value · log X"
assert_contains "J5/box-drawn"    "closed  .*├─*\\[▒*│▒*\\]─*┤"
assert_contains "J5/box-axis"     "1,000"
send "j" 0.20
assert_contains "J5/box-next"     "active   132 rows · median 23.39"

# J5-3: Tab draws a small histogram per value; the cursor and the scale stay.
key Tab
assert_contains "J5/tab"          "Histogram per value · log X"
assert_contains "J5/tab-cursor"   "active   132 rows · median 23.39"
assert_not_contains "J5/tab-no-box" "▒"
key Tab
assert_contains "J5/tab-back"     "Box per value · log X"

# J5-4: Esc goes back to the histogram, then closes.
esc
assert_contains "J5/back"         "Histogram · [0-9]* bins"
esc
assert_contains "J5/closed"       "Row 1/600"

# J5-5: two text columns draw a grid of counts; Esc goes back to the bars.
send "h" 0.15             # status
send "p" 0.30
send "v/city" 0.25
enter 0.30
assert_contains "J5/grid"         "status × city · rows"
esc
assert_contains "J5/grid-back"    "status · 600 rows · 5 values"
esc

# J5-6: a text against a number: the bars of its sum; Esc back to the rows.
send "p" 0.30
send "v/items" 0.25
enter 0.30
assert_contains "J5/text-number"  "sum of items by status"
esc
assert_contains "J5/back-to-rows" "status · 600 rows · 5 values"
esc

# J5-7: q is a letter while the list is typed into, not a quit.
send "p" 0.30
send "v/q" 0.25
assert_contains "J5/q-typed"      "/q_"
esc
esc
esc
quit

# ── Suite J6: Running total, share curve, steps, shares, weekday by hour, Y and M ─
echo ""
echo "=== Suite J6: More views and copies ==="

# The fixture's times are written as a SQL console writes them; they load as times.
start_app "tests/fixtures/sales_times.csv"
assert_contains "J6/time-cell"    "2025-03-03 00:10:30.000"
send "l" 0.15             # created (col 2)
drop_buffers
send "y" 0.25
assert_buffer_contains "J6/time-copied" "2025-03-03 00:10:30.000"
send "p" 0.40
assert_contains "J6/time-series" "Time series · rows per 3 hours"

# J6-1: + and - change the step; the status line names it, the cursor keeps its time.
send "G" 0.20
send "-" 0.25
assert_contains "J6/step-day"     "Time series · rows per day"
assert_contains "J6/step-day-at"  "2025-04-13   16 rows"
send "-" 0.25
assert_contains "J6/step-week"    "week of 2025-04-07   326 rows"
send "-" 0.25
assert_contains "J6/step-month"   "2025-04   597 rows"
send "-" 0.25
assert_contains "J6/step-longest" "A month is the longest step"
send "+++" 0.30
assert_contains "J6/step-auto"    "Time series · rows per 3 hours"
send "+" 0.25
assert_contains "J6/step-finest"  "The pane has no room for a finer step"

# J6-2: Tab draws the weekday by hour grid; h j k l move, the bottom line reads a cell.
key Tab
assert_contains "J6/grid-title"   "created · rows by weekday and hour · 2,000 rows"
assert_contains "J6/grid-line"    "│ Mon [░▒▓█]"
assert_contains "J6/grid-key"     "· none  ░ 1 to 9  ▒ 10 to 18  ▓ 19 to 27  █ 28 to 36 rows"
assert_contains "J6/grid-start"   "Sunday 21:00 to 22:00"
send "kkkkkkg" 0.20
send "lllllllll" 0.25
assert_contains "J6/grid-cell"    "Monday 09:00 to 10:00   36 rows · 1.8% of rows"
enter 0.25
assert_contains "J6/grid-enter"   "A weekday and an hour cannot be one filter"
drop_buffers
send "M" 0.25
assert_buffer_contains "J6/grid-M" "| Monday | 1 | 2 | 2 | 3 | 3 | 1 | 10 | 18 | 26 | 36 |"
assert_contains "J6/grid-M-says"  "Copied 7 weekdays by 24 hours as a Markdown table"
key Tab
assert_contains "J6/grid-back"    "Time series · rows per 3 hours"

# J6-3: with a line per value, Tab draws each value's share of the period.
send "v/plan" 0.25
enter 0.40
send "G-" 0.30
assert_contains "J6/lines"        "2025-04-13   basic 9 rows · plus 6 rows · team 1 row"
# The times along the bottom keep their place across Tab (one gutter for rows and shares).
TICK_ROWS="$(cap | grep -m1 ' 2025-03-10 ' | awk '{print index($0, "2025-03-10")}')"
key Tab
assert_contains "J6/shares-title" "created by plan · share of each period's rows"
assert_contains "J6/shares"       "2025-04-13   basic 56.2% (9) · plus 37.5% (6) · team 6.2% (1)"
assert_contains "J6/shares-axis"  "100% ┤"
assert_contains "J6/shares-state" "Time series · share of rows per day"
TICK_SHARES="$(cap | grep -m1 ' 2025-03-10 ' | awk '{print index($0, "2025-03-10")}')"
if [ -n "$TICK_ROWS" ] && [ "$TICK_ROWS" = "$TICK_SHARES" ]; then ok "J6/shares-axis-stays"; else bad "J6/shares-axis-stays" "rows at $TICK_ROWS, shares at $TICK_SHARES"; fi
key Tab
assert_contains "J6/shares-back"  "2025-04-13   basic 9 rows · plus 6 rows · team 1 row"
esc
esc
quit

# J6-4: Tab in a histogram: the table of percentiles, the share curve, then the running
# total on the same bins.
start_app "tests/fixtures/sales_times.csv"
send "lllll" 0.15         # amount (col 6)
send "p" 0.40
# The largest amount is over fifty times the median: the chart opens on log X by itself,
# and says why; g puts the cursor on the first bin, from 12.
assert_contains "J6/log-by-itself" "Histogram · [0-9]* bins · log X (max [0-9,]* × median) |"
send "g" 0.20
BINS_HIST="$(cap | grep -o 'Histogram · [0-9]* bins' | grep -o '[0-9]*')"
assert_contains "J6/log-first-bin" "\[12, 15)   482 rows"
# 58 amounts are empty: the shares are of the 1,942 rows with a value, and say so.
assert_contains "J6/readout-base" "482 rows · 24.8% of rows with a value · from p0 to p25   at or above 12: 1,942 · 100%"
assert_contains "J6/tab-says"     "Tab  Percentiles"
key Tab
assert_contains "J6/percentiles"  "amount · percentiles · 2,000 rows · 58 empty"
assert_contains "J6/pct-tab-says" "Tab  Share curve"
# The curve is cut where the cursor's bin starts, as the histogram's "at or above 12"
# reads (it once kept 0, where the linear bins had put the cursor).
key Tab
assert_contains "J6/curve-at-bin" "the top 100% of rows with a value (1,942) hold 100% of the sum · they are ≥ 12  "
key Tab
assert_contains "J6/running"      "amount · share of rows at or below · 2,000 rows · 58 empty"
BINS_RUN="$(cap | grep -o 'Running total · [0-9]* bins' | grep -o '[0-9]*')"
if [ -n "$BINS_HIST" ] && [ "$BINS_HIST" = "$BINS_RUN" ]; then ok "J6/running-same-bins"; else bad "J6/running-same-bins" "histogram $BINS_HIST, running total $BINS_RUN"; fi
assert_contains "J6/running-bin"  "24.8% of the rows with a value (482) are below 15"
send "g" 0.20
assert_contains "J6/running-line" "% of the rows with a value ([0-9,]*) are below "
RUN_ROWS="$(cap | grep -o 'with a value ([0-9,]*) are below' | grep -o '[0-9,]*' | tr -d ,)"
enter 0.30
assert_contains "J6/running-kept" "Row 1/${RUN_ROWS:-x} "
send "F" 0.20

# J6-5: the share curve: digits jump to shares of rows, the sentence reads the cut.
# The chart opens on the running total it was left on: on to the histogram, the
# percentiles, the curve.
send "p" 0.40
key Tab
key Tab
key Tab
assert_contains "J6/curve-title"  "amount · share of the sum, largest rows first · 2,000 rows · 58 empty"
assert_contains "J6/curve-state"  "Share curve | median 21.97 (p10 [0-9.]* · p90 [0-9.,]*) · mean "
send "3" 0.20
assert_contains "J6/curve-1pc"    "the top 1.0% of rows with a value (20) hold 30.7% of the sum · they are ≥ 737.54"
send "1" 0.20
assert_contains "J6/curve-0.1pc"  "the top 0.1% of rows with a value (2) hold 15.0% of the sum · they are ≥ 2,451.63"
send "xym+" 0.20
assert_contains "J6/curve-stays"  "the top 0.1% of rows with a value (2) hold 15.0% of the sum"
send "l" 0.20
assert_not_contains "J6/curve-moved" "they are ≥ 2,451.63"
send "3" 0.20

# J6-6: Y copies the chart as drawn, without the keys; M the ladder.
drop_buffers
send "Y" 0.30
assert_buffer_contains "J6/Y-title"    "amount · share of the sum, largest rows first"
assert_buffer_contains "J6/Y-sentence" "the top 1.0% of rows with a value (20) hold 30.7% of the sum · they are ≥ 737.54"
if clip_text | grep -q "Esc  Close"; then bad "J6/Y-no-keys" "the key bar was copied"; else ok "J6/Y-no-keys"; fi
assert_contains "J6/Y-says"       "Copied the chart as text, [0-9]* lines"
drop_buffers
send "M" 0.30
assert_buffer_contains "J6/M-ladder"   "| 1% | 20 | 1.0% | 737.54 | 30.7% |"
assert_contains "J6/M-says"       "Copied 9 shares of rows as a Markdown table"

# J6-7: Enter keeps the rows at or above the cut.
enter 0.30
assert_contains "J6/curve-kept"   "Filter amount: >= 737.54"
assert_contains "J6/curve-rows"   "Row 1/20 "
send "F" 0.20

# J6-8: the chart opens again on the share curve, on its cut.
send "p" 0.40
assert_contains "J6/curve-reopen" "the top 1.0% of rows with a value (20) hold 30.7% of the sum"
key Tab
assert_contains "J6/curve-on"     "Running total · [0-9]* bins"

# J6-9: the views fit 100×25 and 150×30.
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
key Tab
key Tab
key Tab
assert_contains "J6/100-curve"    "the top 1.0% of rows with a value (20) hold 30.7% of the sum"
assert_contains "J6/100-keys"     "Esc  Close"
esc
send "hhhh" 0.15          # created: rows per 6 hours at this width, the latest at 18:00
send "p" 0.40
key Tab
assert_contains "J6/100-grid"     "│ Sun "
assert_contains "J6/100-grid-cell" "Sunday 18:00 to 19:00   9 rows · 0.5% of rows"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
assert_contains "J6/150-grid"     "│ Sun "
# A taller line per day where the pane has room: two shaded lines and a gap.
GRID_MON="$(cap | grep -n '│ Mon ' | cut -d: -f1)"
GRID_TUE="$(cap | grep -n '│ Tue ' | cut -d: -f1)"
if [ "$((GRID_TUE - GRID_MON))" -eq 3 ]; then ok "J6/150-grid-tall"; else bad "J6/150-grid-tall" "Mon on $GRID_MON, Tue on $GRID_TUE"; fi
assert_contains "J6/150-grid-cell" "Sunday 18:00 to 19:00   9 rows · 0.5% of rows"
esc
quit

# ── Suite J7: Grid of counts, scatter colours, ranges and box, b in time, values by rows ─
echo ""
echo "=== Suite J7: Grid, scatter by, ranges, box, split, values by rows ==="

# The fixture: 1,500 orders with a plan (4 values), a status (5), a city (173), an
# email (1,444, most seen once), an amount with a long tail, a discount and a time.
start_app "tests/fixtures/shop_mix.csv"

# J7-1: v from the bars of plan to status: a grid of counts with totals.
send "ll" 0.15            # plan (col 3)
send "p" 0.30
send "v/status" 0.25
enter 0.40
assert_contains "J7/grid-title"   "plan × status · rows ─"
assert_contains "J7/grid-head"    "│ *closed   active   pending   paused   refunded   total"
assert_contains "J7/grid-line"    "│ free        394      155        83      108         36     776"
assert_contains "J7/grid-total"   "│ total       685      410       176      161         68   1,500"
assert_contains "J7/grid-key"     "shade .*up to 98 .*up to 394"
assert_contains "J7/grid-cell"    "free and closed: 394 rows · 50.8% of free · 57.5% of closed · 26.3% of all"
send "jl" 0.20
assert_contains "J7/grid-move"    "pro and active: 131 rows · 30.8% of pro · 32.0% of active · 8.7% of all"
send "lllll" 0.20
assert_contains "J7/grid-total-col" "pro: 425 rows · 28.3% of all"
send "h" 0.15

# J7-2: Tab reads shares; the cursor and the widths stay.
HEAD_X="$(cap | grep -m1 'closed   active' | awk '{print index($0, "refunded")}')"
key Tab
assert_contains "J7/grid-row-share" "plan × status · rows · share of the row ─"
assert_contains "J7/grid-row-line"  "│ pro       45.9%    30.8%     11.1%     8.2%       4.0%    100%"
assert_contains "J7/grid-cursor"    "pro and refunded: 17 rows"
HEAD_X2="$(cap | grep -m1 'closed   active' | awk '{print index($0, "refunded")}')"
if [ -n "$HEAD_X" ] && [ "$HEAD_X" = "$HEAD_X2" ]; then ok "J7/grid-tab-stays"; else bad "J7/grid-tab-stays" "refunded at $HEAD_X, then $HEAD_X2"; fi
key Tab
assert_contains "J7/grid-col-share" "share of the column ─"
assert_contains "J7/grid-col-total" "│ total      100%     100%      100%     100%       100%    100%"
key Tab
assert_contains "J7/grid-all-share" "share of all ─"
key Tab
assert_contains "J7/grid-back"      "plan × status · rows ─"

# J7-3: m measures the cells; a share of a mean says why it is not drawn.
send "m" 0.25
assert_contains "J7/grid-measure-list" "Measure with"
enter 0.30
assert_contains "J7/grid-sum"     "plan × status · sum of amount ─"
assert_contains "J7/grid-sum-cell" "pro and refunded: sum of amount 1,117.18 · 3.5% of pro"
send "m" 0.20
key Tab
assert_contains "J7/grid-mean-share" "A share needs rows or a sum, not the mean of amount"
key Tab
key Tab
key Tab
send "mm" 0.20             # median, then rows again

# J7-4: M copies the grid with its totals; Enter keeps a cell as two filters.
drop_buffers
send "M" 0.25
assert_buffer_contains "J7/grid-M"      "| plan | closed | active | pending | paused | refunded | total |"
assert_buffer_contains "J7/grid-M-total" "| total | 685 | 410 | 176 | 161 | 68 | 1,500 |"
assert_contains "J7/grid-M-says"  "Copied a grid of 4 values by 5 values"
enter 0.40
assert_contains "J7/grid-enter"   "plan pro, status refunded: 17 rows"
assert_contains "J7/grid-filters" "Filter plan: = pro · status: = refunded"
send "F" 0.25

# J7-5: a block of two text columns draws the grid; a wide one scrolls sideways.
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
send "l" 0.15             # status (col 4)
send "vl" 0.15            # status and city
send "p" 0.40
assert_contains "J7/block-grid"   "status × city · rows · city: top 12 of 173 values"
assert_contains "J7/grid-more"    "▸│"
assert_contains "J7/grid-window"  "Grid · columns 1 to 10 of 14"
send "llllllllllll" 0.30
assert_contains "J7/grid-other"   "closed and other: 384 rows · 56.1% of closed · 46.4% of other"
assert_contains "J7/grid-scrolled-state" "Grid · columns 4 to 13 of 14"
send "l" 0.20
assert_contains "J7/grid-scrolled" "◂ .*other   total *│"
assert_contains "J7/grid-first-stays" "│ closed  "
assert_contains "J7/grid-end"     "Grid · columns 5 to 14 of 14"
esc
esc                       # the selection off
rx block call -s "$QA_SESSION" resize '{"columns":220,"rows":50}' >/dev/null
sleep 0.3

# J7-6: a scatter gives the rank correlation; b colours it by a text column.
send "ll" 0.15            # amount (col 7)
send "p" 0.30
send "v/disc" 0.25
enter 0.40
assert_contains "J7/scatter-rank" "discount against amount · rank correlation 0.72 · 1,462 points · 38 rows without both"
POINT="$(cap | grep -o 'amount [0-9,.]* · discount [0-9,.]*' | head -1)"
send "b" 0.25
assert_contains "J7/by-list"      "Colour by"
assert_contains "J7/by-fewest"    "plan *4 values"
assert_not_contains "J7/by-no-none" "no colour"
enter 0.40
assert_contains "J7/by-title"     "discount against amount by plan"
assert_contains "J7/by-key"       "discount   ■ free  ■ pro  ■ team  ■ shop"
assert_contains "J7/by-readout"   "$POINT · plan "
send "b" 0.25
assert_contains "J7/by-none"      "no colour"
enter 0.30
assert_contains "J7/by-gone"      "discount against amount · rank correlation 0.72 · 1,462"

# J7-7: Tab draws the median in ranges; Enter keeps one range.
send "x" 0.20
key Tab
assert_contains "J7/ranges-title" "median of discount in ranges of amount"
assert_contains "J7/ranges-state" "Median in ranges · 29 rows or more each · log X"
assert_contains "J7/ranges-drawn" "━━━"
send "g" 0.20
assert_contains "J7/ranges-first" "amount \\[0.58, 3.8)   42 rows · median discount 0.48 · p25 0 · p75 1.29"
send "l" 0.20
RANGE="$(cap | grep -o 'amount \[[0-9.,]*, [0-9.,]*)   [0-9,]* rows' | head -1)"
RANGE_ROWS="$(printf '%s' "$RANGE" | awk '{print $4}')"
enter 0.40
assert_contains "J7/ranges-enter" "amount \\[.*): $RANGE_ROWS rows"
send "F" 0.25

# J7-8: V draws a box on the dots; Enter keeps the rows inside as four filters.
send "p" 0.30
send "v/disc" 0.25
enter 0.40
assert_contains "J7/scatter-kept" "median of discount in ranges of amount"
key Tab                   # back to the dots
send "V" 0.25
assert_contains "J7/box-keys"     "Grow the box"
assert_contains "J7/box-count"    "rows* in the box"
send "hhhhhhhhhhjjjj" 0.30
BOX="$(cap | grep -o '[0-9,]* rows* in the box' | head -1 | awk '{print $1}')"
esc
assert_contains "J7/box-dropped"  "Tab  Medians"
send "V" 0.25
send "hhhhhhhhhhjjjj" 0.30
enter 0.40
assert_contains "J7/box-enter"    "amount .* to .*, discount .* to .*: $BOX rows"
assert_contains "J7/box-filters"  "Filter amount: >= .* · amount: <= .* · discount: >= .* · discount: <= "
send "F" 0.25

# J7-9: b splits a time series and keeps its time; b again offers no split.
send "hhhhh" 0.15         # created (col 2)
send "p" 0.40
send "G" 0.20
WHEN="$(cap | grep -o '2025-[0-9-]* [0-9:]*   [0-9,]* rows*' | tail -1 | awk '{print $1" "$2}')"
send "b" 0.25
assert_contains "J7/split-list"   "Split by"
send "/city" 0.20
enter 0.30
assert_contains "J7/split-refused" "city has 173 values: a line each takes 6 or fewer"
esc
send "/plan" 0.20
enter 0.40
assert_contains "J7/split"        "created by plan · 1,500 rows"
assert_contains "J7/split-key"    "■ free"
assert_contains "J7/split-time"   "$WHEN   free "
send "b" 0.25
assert_contains "J7/split-none"   "no split"
enter 0.40
assert_contains "J7/split-gone"   "$WHEN   [0-9]* rows*$\\|$WHEN   [0-9]* rows* *│"
esc

# J7-10: bars of a column where most values appear once open on values by rows.
send "llll" 0.15          # email (col 6)
send "p" 0.40
assert_contains "J7/once-title"   "email · values by their rows · 1,500 rows · 1,444 values · most values appear once"
assert_contains "J7/once-line"    "│ 1 row  .*1,389 values  96.2%"
assert_contains "J7/once-readout" "1 row: 1,389 values · 96.2% of values · 1,389 rows · 92.6% of rows"
key Tab
assert_contains "J7/once-bars"    "email · 1,500 rows · 1,444 values ─"
key Tab
send "g" 0.15
enter 0.40
assert_contains "J7/once-enter"   "email values with 1 row: 1,389 rows"
assert_contains "J7/once-filter"  "Filter email: not in (55 values)"
send "F" 0.25

# J7-11: a saved CSV writes times as the screen shows them.
send "w" 0.25
clear_line
send "$QA_TMP/times.csv" 0.20
enter 0.50
if sed -n 2p "$QA_TMP/times.csv" 2>/dev/null | grep -q '^70001,2025-03-01 00:22:06.000,free,'; then ok "J7/saved-time"; else bad "J7/saved-time" "$(sed -n 2p "$QA_TMP/times.csv" 2>/dev/null)"; fi
quit

# ── Suite K: Help popup ────────────────────────────────────────────────────────
echo ""
echo "=== Suite K: Help popup ==="

start_app "tests/fixtures/orders.csv"
send "?" 0.25
assert_contains "K/help-open" "Navigation"
send "jjj"
send "kkk"
pgdn
pgup
send "?" 0.25
assert_not_contains "K/help-closed" "Navigation"
send "?" 0.25
esc
assert_not_contains "K/esc-close" "Navigation"
quit

# ── Suite L: Edge cases ────────────────────────────────────────────────────────
echo ""
echo "=== Suite L: Edge cases ==="

start_app "tests/fixtures/orders.csv"

# L1: filter to 0 rows, then search
send "llll"   # region col
send "f"
send "= zzznomatch"
enter 0.25
send "/"
send "Alice"
enter 0.2
assert_contains "L/zero-search" "order_id"
send "F" 0.25

# L2: filter to 0 rows, then sort
send "f"
send "= zzznomatch"
enter 0.25
send "s" 0.2
assert_contains "L/zero-sort" "order_id"
send "F" 0.25

# L3: filter to 0 rows, then group-by
send "f"
send "= zzznomatch"
enter 0.25
send "b" 0.1
send "lll"
send "a" 0.1
send "B" 0.25
assert_contains "L/zero-groupby" "order_id"
send "B" 0.25
send "F" 0.25

# L4: filter to 0 rows, then plot
send "f"
send "= zzznomatch"
enter 0.25
send "lllllllll"
send "p" 0.25
esc
sleep 0.15
assert_contains "L/zero-plot" "order_id"
send "F" 0.25

quit

# ── Suite M: Row navigation clamping ──────────────────────────────────────────
echo ""
echo "=== Suite M: Row navigation clamping ==="

start_app "tests/fixtures/orders.csv"

# M1: spam Down past end, then Up once — cursor must visually move up
# With the bug (unclamped): G sets internal to usize::MAX or 99, then 50 Down
# accumulates to 149; 1 Up → 148; status bar still shows "Row 100/100".
# With the fix (clamped): Down clamps at last row (99); 1 Up → 98 → "Row 99/100".
key G 0.30
for _ in $(seq 1 50); do key Down 0.03; done
key Up 0.20
assert_contains     "M/down-spam-up" "Row 99/100"
assert_not_contains "M/down-spam-stuck" "Row 100/100"

# M2: same for j/k aliases
key G 0.30
for _ in $(seq 1 50); do send "j" 0.03; done
send "k" 0.20
assert_contains     "M/jk-spam-up" "Row 99/100"
assert_not_contains "M/jk-spam-stuck" "Row 100/100"

quit

# wide.csv edge cases
start_app "tests/fixtures/wide.csv"

# L6: horizontal scroll to far right
for _ in $(seq 1 30); do send "l" 0.03; done
assert_contains "L/wide-hscroll" "col"

# L7: autofit all on wide
send "=" 0.4
assert_contains "L/wide-autofit" "col"

# L8: rapid keystrokes
send "jjjjjjjjjjkkkkkkkkkk" 0
sleep 0.4
assert_contains "L/rapid-keys" "col"

quit

# ── Suite N: Column widths (issue #23) ────────────────────────────────────────
echo ""
echo "=== Suite N: Column widths ==="

start_app "$QA_TMP/long_values.csv"

# N1: default widths truncate the long path column
assert_not_contains "N/default-truncates" "Summary.txt"

# N2: '=' autofits every column, up to 40 cells: a long value is cut there with the
# mark, so one huge column cannot take the screen. '_' on that column fits it whole.
send "=" 0.4
assert_not_contains "N/autofit-all-cuts"  "Spreadsheet.Summary.txt"
assert_contains     "N/autofit-all-mark"  "…"
assert_contains "N/autofit-all-header" "DocLastSavedTimestamp"
send "l" 0.15
send "_" 0.4
assert_contains "N/autofit-one-whole" "Spreadsheet.Summary.txt"
send "h" 0.15

# N3: '_' on the selected column fits it, and pressing again resets it
send "hh" 0.15          # ensure cursor is on the first column
send "_" 0.25           # column 0 is already fitted from N2 → resets to default
assert_not_contains "N/autofit-toggle-reset" "quarterly report|6d2a715ad3bf3395"
send "_" 0.25           # fit it again
assert_contains "N/autofit-toggle-refit" "quarterly report|6d2a715ad3bf3395"

# N4: '-' narrows the current column, '+' widens it back
send "----" 0.30
assert_not_contains "N/shrink" "quarterly report|6d2a715ad3bf3395"
send "++++" 0.30
assert_contains "N/grow" "quarterly report|6d2a715ad3bf3395"

# N5: shrinking past the floor must not wedge the column at zero width.
# MIN_COLUMN_WIDTH is 6, so the 7-char header renders clipped to "DocNam" —
# present at width 6, absent entirely at width 0.
send "----------------" 0.40
assert_contains     "N/shrink-floor"      "DocNam"
assert_not_contains "N/shrink-floor-min"  "DocName"

quit

# N6: a single-row file renders its values, not null glyphs.
# Regression for Column::as_series() returning None on Scalar-backed columns.
start_app "$QA_TMP/single_row.csv"
assert_contains     "N/single-row-value" "solitary"
assert_not_contains "N/single-row-not-null" "∅"
quit

# ── Suite O: Clipboard copy (issue #24) ───────────────────────────────────────
echo ""
echo "=== Suite O: Clipboard copy ==="

# O1: y copies the selected cell — confirmed on screen and in the terminal's clipboard.
start_app "tests/fixtures/orders.csv"
drop_buffers
send "y" 0.25
assert_contains        "O/cell-status"  "Copied cell"
assert_buffer_contains "O/cell-buffer"  "1001"

# O2: the confirmation lasts exactly one keystroke.
send "j" 0.20
assert_not_contains "O/status-transient" "Copied cell"

# O3: Y copies the whole row, tab-separated.
drop_buffers
send "Y" 0.25
assert_contains        "O/row-status" "Copied row"
assert_buffer_contains "O/row-buffer" "Bob Smith"
if clip_text | grep -q "$(printf '\t')"; then
  echo "  PASS [O/row-tab-separated]"
  PASS=$((PASS + 1))
else
  echo "  FAIL [O/row-tab-separated] — no tab in the clipboard"
  FAIL=$((FAIL + 1))
  FAILURES+=("[O/row-tab-separated] no tab in the clipboard")
fi

# O4: both keys are discoverable in the help popup ("Other" section, a few pages down).
send "?" 0.30
for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do
  cap | grep -qF "Copy cell to clipboard" && cap | grep -qF "Copy row to clipboard" && break
  pgdn
done
assert_contains "O/help-cell" "Copy cell to clipboard"
assert_contains "O/help-row"  "Copy row to clipboard"
esc
quit

# O5: copying a null cell copies nothing without panicking, and the app stays live.
# Row 2 / column total_amount is empty in the null fixture.
start_app "tests/fixtures/orders_nulls.csv"
send "j" 0.15
send "lllllllll" 0.25
drop_buffers
send "y" 0.25
assert_contains "O/null-cell-status" "Copied cell"
send "k" 0.20
assert_contains "O/null-cell-app-alive" "order_id"
quit

# ── Suite P: CSV export ───────────────────────────────────────────────────────
echo ""
echo "=== Suite P: CSV export ==="

# P1: w opens a prompt prefilled with a name derived from the source file.
start_app "tests/fixtures/orders.csv"
send "w" 0.30
assert_contains "P/prompt-default-name" "orders.export.csv"
assert_contains "P/prompt-hint"         "writes CSV"
assert_contains "P/prompt-shortcut-bar" "Write"

# P2: Esc closes the prompt without writing; the key stays advertised in Normal mode.
esc
assert_not_contains "P/esc-closes-prompt" "writes CSV"
assert_contains     "P/normal-bar-has-w"  "Export"

# P3: the full view exports every row, header included (fixture: 100 rows).
send "w" 0.25
clear_line
send "$QA_TMP/all.csv" 0.20
enter 0.50
assert_contains    "P/write-status"  "Wrote 100 rows"
assert_file_lines  "P/write-lines"   "$QA_TMP/all.csv" 101
assert_file_head   "P/write-header"  "$QA_TMP/all.csv" "order_id,order_date"

# P4: the confirmation is transient, like the clipboard one.
send "j" 0.20
assert_not_contains "P/status-transient" "Wrote 100 rows"

# P5: a filtered view exports only the rows on screen (region North = 25 rows).
send "llll" 0.20   # order_id → region
send "f" 0.20
send "North" 0.20
enter 0.35
send "w" 0.25
clear_line
send "$QA_TMP/north.csv" 0.20
enter 0.50
assert_contains   "P/filtered-status" "Wrote 25 rows"
assert_file_lines "P/filtered-lines"  "$QA_TMP/north.csv" 26
assert_file_head  "P/filtered-header" "$QA_TMP/north.csv" "order_id,order_date"

# P6: a path with no extension gets .csv appended, and the status reports the real name.
send "w" 0.25
clear_line
send "$QA_TMP/no_ext" 0.20
enter 0.50
assert_contains   "P/appends-extension" "no_ext.csv"
assert_file_lines "P/appends-lines"     "$QA_TMP/no_ext.csv" 26

# P7: re-typing an existing destination warns before Enter is pressed.
send "w" 0.25
clear_line
send "$QA_TMP/north.csv" 0.30
assert_contains "P/overwrite-warning" "overwrites"
esc

# P8: the key is discoverable in the help popup, a few pages down.
send "?" 0.30
for _ in 1 2 3 4; do
  cap | grep -qF "Write the current view to a CSV file" && break
  pgdn
done
assert_contains "P/help-export" "Write the current view to a CSV file"
esc
quit

# P9: the shortcut bar still advertises Export in the states the feature exists for —
# a filtered view and a sorted one, both of which take an earlier match arm.
start_app "tests/fixtures/orders.csv"
send "llll" 0.20   # order_id → region
send "f" 0.20
send "North" 0.20
enter 0.35
assert_contains "P/filtered-bar-has-w" "Export"
send "s" 0.30      # add a sort on top
assert_contains "P/sorted-bar-has-w" "Export"
quit

# P10: a failed export must not destroy the file it was overwriting: the CSV is written
# beside it first. A folder in the way of that file makes the write fail.
printf 'keep,me\n1,2\n' > "$QA_TMP/precious.csv"
mkdir -p "$QA_TMP/precious.csv.tmp"
start_app "$QA_TMP/nested.ndjson"
send "w" 0.25
clear_line
send "$QA_TMP/precious.csv" 0.30
assert_contains "P/nested-overwrite-warning" "overwrites"
enter 0.50
assert_contains  "P/nested-write-fails"     "Export failed"
assert_file_head "P/nested-target-survives" "$QA_TMP/precious.csv" "keep,me"
assert_file_lines "P/nested-target-intact"  "$QA_TMP/precious.csv" 2
# P10b: a list read from NDJSON is its JSON text, so it is saved as that text.
rmdir "$QA_TMP/precious.csv.tmp"
send "w" 0.25
clear_line
send "$QA_TMP/nested.csv" 0.30
enter 0.50
assert_file_head "P/nested-list-as-text" "$QA_TMP/nested.csv" "a,b"
assert_file_lines "P/nested-list-rows"   "$QA_TMP/nested.csv" 3
if grep -q '"\[1,2\]"' "$QA_TMP/nested.csv"; then ok "P/nested-list-json"; else bad "P/nested-list-json" "no [1,2] in the saved file"; fi
quit

# ── Suite Y: Theme picker ─────────────────────────────────────────────────────
echo ""
echo "=== Suite Y: Theme picker ==="

# Start clean — remove any persisted state from a prior run.
STATE_FILE="$CONFIG_DIR/state.toml"
rm -f "$STATE_FILE"

# Y1: T opens the picker; the popup lists Base16 themes
start_app "tests/fixtures/orders.csv"
send "T" 0.60
assert_contains "Y1/picker-title" "Theme"
assert_contains "Y1/picker-list"  "nord"

# Y2: Esc cancels the picker — popup gone, no state file written
esc
assert_not_contains "Y2/picker-closed" "nord"
if [ ! -f "$STATE_FILE" ]; then
  echo "  PASS [Y2/no-state-after-cancel]"
  PASS=$((PASS + 1))
else
  echo "  FAIL [Y2/no-state-after-cancel] — state.toml written despite Esc"
  FAIL=$((FAIL + 1))
  FAILURES+=("[Y2/no-state-after-cancel] state.toml exists after cancel")
fi
quit

# Y3: Re-open picker, navigate down once, Enter persists the choice
start_app "tests/fixtures/orders.csv"
send "T" 0.60
send "j" 0.15
enter 0.30
assert_contains "Y3/picker-closed" "order_id"
quit

# Y4: State file exists and holds the theme for dark mode (the qa screen is dark)
if [ -f "$STATE_FILE" ] && grep -q '^theme_dark *=' "$STATE_FILE"; then
  echo "  PASS [Y4/state-persisted]"
  PASS=$((PASS + 1))
else
  echo "  FAIL [Y4/state-persisted] — expected theme= in $STATE_FILE"
  FAIL=$((FAIL + 1))
  FAILURES+=("[Y4/state-persisted] state file missing or malformed")
fi

# Y6: a theme file given by path is loaded, selected and listed in the picker
cat > "$QA_TMP/qa-paper.toml" <<'TOML'
name = "QA Paper"
base00 = "#fffcf0"
base01 = "#f2f0e5"
base02 = "#e6e4d9"
base03 = "#b7b5ac"
base04 = "#6f6e69"
base05 = "#100f0f"
base06 = "#1c1b1a"
base07 = "#282726"
base08 = "#af3029"
base09 = "#bc5215"
base0A = "#ad8301"
base0B = "#66800b"
base0C = "#24837b"
base0D = "#205ea6"
base0E = "#5e409d"
base0F = "#a02f6f"
TOML
start_app "--theme $QA_TMP/qa-paper.toml tests/fixtures/orders.csv"
send "T" 0.60
assert_contains "Y6/path-theme-listed"  "QA Paper"
assert_contains "Y6/path-theme-current" "Theme: qa-paper"
esc
quit

# Y7: a theme file in the themes directory is known by name, and Enter keeps it
THEMES_DIR="$CONFIG_DIR/themes"
mkdir -p "$THEMES_DIR"
cp "$QA_TMP/qa-paper.toml" "$THEMES_DIR/qa-paper.toml"
start_app "--theme qa-paper tests/fixtures/orders.csv"
send "T" 0.60
assert_contains "Y7/dir-theme-current" "Theme: qa-paper"
enter 0.30
quit
if grep -q '^theme_dark *= *"qa-paper"' "$STATE_FILE" 2>/dev/null; then
  echo "  PASS [Y7/dir-theme-kept]"
  PASS=$((PASS + 1))
else
  echo "  FAIL [Y7/dir-theme-kept] — expected theme_dark = \"qa-paper\" in $STATE_FILE"
  FAIL=$((FAIL + 1))
  FAILURES+=("[Y7/dir-theme-kept] custom theme not persisted")
fi

# Y8: the kept custom theme is used on the next start with no --theme
start_app "tests/fixtures/orders.csv"
send "T" 0.60
assert_contains "Y8/kept-theme-restored" "Theme: qa-paper"
esc
quit
rm -f "$THEMES_DIR/qa-paper.toml"
rmdir "$THEMES_DIR" 2>/dev/null || true

# Y10: on a light screen cuadro takes the theme for light mode (latte while none is kept)
QA_APPEARANCE=light start_app "tests/fixtures/orders.csv"
send "T" 0.60
assert_contains "Y10/light-theme" "Theme: latte"
enter 0.30
assert_contains "Y10/kept-for-light" "is the theme for light mode"
quit
if grep -q '^theme_light *= *"latte"' "$STATE_FILE" 2>/dev/null; then
  echo "  PASS [Y10/light-kept-in-file]"
  PASS=$((PASS + 1))
else
  echo "  FAIL [Y10/light-kept-in-file] — expected theme_light = \"latte\" in $STATE_FILE"
  FAIL=$((FAIL + 1))
  FAILURES+=("[Y10/light-kept-in-file] light theme not kept")
fi

# Y9: a theme file with a colour missing is refused by name, before the TUI starts
grep -v '^base0C' "$QA_TMP/qa-paper.toml" > "$QA_TMP/qa-broken.toml"
Y9_OUT="$("$BINARY" --theme "$QA_TMP/qa-broken.toml" tests/fixtures/orders.csv 2>&1)"
Y9_RC=$?
if [ "$Y9_RC" = 2 ] && printf '%s' "$Y9_OUT" | grep -qF "base0C is missing"; then
  echo "  PASS [Y9/broken-theme-file]"
  PASS=$((PASS + 1))
else
  echo "  FAIL [Y9/broken-theme-file] — expected exit 2 naming base0C, got (exit $Y9_RC): $Y9_OUT"
  FAIL=$((FAIL + 1))
  FAILURES+=("[Y9/broken-theme-file] broken theme file not refused")
fi

# Reset theme state so the next QA run (and the dev's normal use) starts fresh.
rm -f "$STATE_FILE"

# ── Suite FEEL: nothing jumps ────────────────────────────────────────────────
echo ""
echo "=== Suite FEEL: nothing jumps ==="

start_app "tests/fixtures/orders.csv"
# The key bar is the same line with and without a filter, a sort or a search. Blank
# cells at the end are left out: a longer bar drawn before (the value list's) leaves
# written blanks there that look the same.
BAR_PLAIN="$(cap | grep -F 'Search' | tail -1 | sed 's/ *$//')"
send "u" 0.30
send " " 0.15
enter 0.30
BAR_FILTERED="$(cap | grep -F 'Search' | tail -1 | sed 's/ *$//')"
send "s" 0.25
BAR_SORTED="$(cap | grep -F 'Search' | tail -1 | sed 's/ *$//')"
if [ -n "$BAR_PLAIN" ] && [ "$BAR_PLAIN" = "$BAR_FILTERED" ] && [ "$BAR_PLAIN" = "$BAR_SORTED" ]; then
  echo "  PASS [FEEL/key-bar-stays]"
  PASS=$((PASS + 1))
else
  echo "  FAIL [FEEL/key-bar-stays] — the key bar changed with a filter or a sort"
  FAIL=$((FAIL + 1))
  FAILURES+=("[FEEL/key-bar-stays] key bar changed")
fi
# The status line starts with where the cursor is, then what shapes the view, with the key that clears it.
assert_contains     "FEEL/status-row-first" " Row 1/[0-9]* of 100 rows ([0-9.]*%) | Col 1/12 | Filter order_id"
assert_contains     "FEEL/status-clear-key" "F clears"
assert_contains     "FEEL/status-sort-too"  "Sort: order_id"
assert_not_contains "FEEL/no-help-twice"    "? help"
send "F" 0.20
send "S" 0.20
# A search says where it looks and when nothing matches; Esc then ends it.
send "/zzz" 0.30
assert_contains "FEEL/search-no-match" "in order_id   no match"
esc
send "/10" 0.30
enter 0.25
assert_contains "FEEL/search-kept" 'Search 1/'
esc
assert_not_contains "FEEL/esc-ends-search" 'Search 1/'
# Columns open fitted: a short column is not 15 cells wide.
assert_contains "FEEL/fit-on-open" "order_id order_date"
quit

# ── Suite SQL: copy for the next query ───────────────────────────────────────
echo ""
echo "=== Suite SQL: copy for the next query ==="

start_app "tests/fixtures/orders.csv"
send "llll" 0.20     # region
drop_buffers
send "C" 0.30
assert_contains        "SQL/list-status" "Copied 4 values of region as a SQL list"
assert_buffer_contains "SQL/list-text"   "('"
assert_buffer_contains "SQL/list-quoted" "'North'"
send "W" 0.25
assert_contains "SQL/where-none" "No filters to copy"
send "f" 0.20
send "= North" 0.20
enter 0.30
send "lllll" 0.20    # total_amount
send "f" 0.20
send "> 100" 0.20
enter 0.30
drop_buffers
send "W" 0.30
assert_contains        "SQL/where-status" "Copied the 2 filters as a SQL WHERE"
assert_buffer_contains "SQL/where-first"  "WHERE region = 'North'"
assert_buffer_contains "SQL/where-second" "AND total_amount > 100"
# M: the view as a Markdown table, number columns to the right.
drop_buffers
send "M" 0.30
assert_contains        "SQL/md-status" "as a Markdown table"
assert_buffer_contains "SQL/md-head"   "| order_id | order_date |"
assert_buffer_contains "SQL/md-rule"   "| ---: | --- |"
quit

# ── Suite STAR: filter by the cell under the cursor ──────────────────────────
echo ""
echo "=== Suite STAR: filter by the cell under the cursor ==="

start_app "tests/fixtures/orders.csv"
send "llll" 0.20     # region
send "jj" 0.20       # row 3: East
send "*" 0.30
assert_contains "STAR/filter"     "Filter region: = East"
assert_contains "STAR/cursor-row" " Row 1/25 of 100 rows (25.0%) | Col 5/12"
quit

# ── Suite DROP: drop the rows with the cell under the cursor ─────────────────
echo ""
echo "=== Suite DROP: drop the rows with the cell under the cursor ==="

start_app "tests/fixtures/orders.csv"
send "llll" 0.20     # region
send "jj" 0.20       # row 3: East
send "x" 0.30
assert_contains "DROP/filter"     "Filter region: != East"
# North and South before it stay: the cursor is on the row after it, on its line.
assert_contains "DROP/cursor-row" " Row 3/75 of 100 rows (75.0%) | Col 5/12"
assert_not_contains "DROP/no-east" "1003 "
# Row 3 is now North: x again makes one filter of the two.
send "x" 0.30
assert_contains "DROP/one-filter" 'Filter region: not in \["East","North"\]'
assert_contains "DROP/rows-left"  " of 100 rows (50.0%)"
# With a selection: every value of the block.
send "F" 0.25
send "vj" 0.20       # the cursor is on row 2: rows 2 to 3, South and East
send "x" 0.30
assert_contains "DROP/block" 'Filter region: not in \["South","East"\]'
quit

# ── Suite UNDO: step back and forth ──────────────────────────────────────────
echo ""
echo "=== Suite UNDO: step back and forth ==="

start_app "tests/fixtures/orders.csv"
send "U" 0.20
assert_contains "UNDO/nothing" "Nothing to undo"
send "llll" 0.20     # region
send "jj" 0.20       # row 3: East
send "*" 0.30
assert_contains "UNDO/filtered" " Row 1/25 of 100 rows"
send "U" 0.30
assert_contains "UNDO/says-what"   "undid: filter region = East"
# Back on the row it was on, with every row back.
assert_contains "UNDO/cursor-back" " Row 3/100 | Col 5/12"
rx send-key -s "$QA_SESSION" ctrl+r; sleep 0.30
assert_contains "UNDO/redo"        "redid: filter region = East"
assert_contains "UNDO/redo-rows"   " Row 1/25 of 100 rows"
send "U" 0.30
# A sort, a hidden column and a group-by are steps too.
send "lllll" 0.20    # total_amount
send "s" 0.25
send "U" 0.30
assert_contains "UNDO/sort" "undid: sort total_amount ▲"
send "H" 0.25
assert_contains "UNDO/hidden" "Hid total_amount"
send "U" 0.30
assert_contains "UNDO/shown" "undid: hide total_amount"
send "hhhhhh" 0.20   # region (the cursor went on to payment_method when the column hid)
send "b" 0.15
send "lllll" 0.15    # total_amount
send "a" 0.15
send "B" 0.40
assert_contains "UNDO/grouped" "total_amount_sum"
send "U" 0.40
assert_contains "UNDO/ungrouped" "undid: group by region"
assert_contains "UNDO/marks-kept" "| Group by region · "
# A new change drops what could be redone.
send "s" 0.25
rx send-key -s "$QA_SESSION" ctrl+r; sleep 0.30
assert_contains "UNDO/redo-dropped" "Nothing to redo"
# In a prompt, U is a letter.
send "f" 0.20
send "U" 0.20
assert_contains "UNDO/typed-in-prompt" "Filter region: U_"
esc
quit

# ── Suite PASTE: a pasted list filters the column ────────────────────────────
echo ""
echo "=== Suite PASTE: a pasted list filters the column ==="

start_app "tests/fixtures/orders.csv"
send "llll" 0.20     # region
# A paste is marked by the terminal (bracketed paste): it arrives as text, not keys.
send $'\e[200~North\rSouth\rq\e[201~' 0.40
assert_contains "PASTE/prompt"   'Filter region: in \["North","South","q"\]_   52 rows'
enter 0.30
assert_contains "PASTE/kept"     'Filter region: in \["North","South","q"\]'
send "F" 0.25
send $'\e[200~(\'East\', \'West\')\e[201~' 0.40
assert_contains "PASTE/sql-list" 'Filter region: in \["East","West"\]_   48 rows'
esc
assert_contains "PASTE/esc-drops" " Row 1/100 | Col 5/12"
quit

# ── Suite W: Wide tables ─────────────────────────────────────────────────────
echo ""
echo "=== Suite W: Wide tables ==="

# A made-up result: 16 columns, 40 rows, a map column (attrs) and a long text (note).
start_app "tests/fixtures/maps.csv"
assert_contains "W/start" "Row 1/40 | Col 1/16"

# W1: numbers sit at the right of their column, names of number columns too.
assert_contains "W/right-aligned" "   visits  "

# W2: H hides the column under the cursor; the bar counts it.
send "H" 0.25
assert_contains     "W/hide-status"  "Hid user_id"
send "j" 0.20
assert_contains     "W/hide-counter" "Col 1/15 · 1 hidden"
assert_not_contains "W/hide-gone"    "user_id"

# W3: the column list marks it, and Space there shows it again.
send "i" 0.30
assert_contains "W/list-marks-hidden" "user_id  (hidden)"
send " " 0.25
assert_not_contains "W/list-shows-again" "(hidden)"
esc
assert_contains "W/shown-again" "Col 2/16"

# W4: ! pins a column: it stays at the left while $ goes to the last column.
send "!" 0.25
assert_contains "W/pin-status" "Pinned name"
# In a narrower pane, so the table is wider than it and has to scroll.
rx block call -s "$QA_SESSION" resize '{"columns":120,"rows":50}' >/dev/null
sleep 0.3
send "\$" 0.30
assert_contains "W/pin-last-column" "Col 16/16"
assert_contains "W/pin-stays"       "user_01"
assert_contains "W/pin-line"        "user_01 *│"
assert_not_contains "W/pin-scrolled" "7919,"
rx block call -s "$QA_SESSION" resize '{"columns":220,"rows":50}' >/dev/null
sleep 0.3
send "0" 0.25
assert_contains "W/first-column" "Col 1/16"
send "!" 0.25
assert_contains "W/unpin-status" "Unpinned name"

# W5: copying a row leaves a hidden column behind.
send "H" 0.20
drop_buffers
send "Y" 0.25
assert_contains "W/row-copy-shown" "Copied row — 15 columns"
if clip_text | grep -q "user_01"; then
  bad "W/row-copy-no-hidden" "the hidden column was copied"
else
  ok "W/row-copy-no-hidden"
fi
quit

# W6: the row card lists the row as column and value, beside the table.
start_app "tests/fixtures/maps.csv"
send "K" 0.35
assert_contains "W/card-title" "Row 1/40"
assert_contains "W/card-field" "status  *closed"
assert_contains "W/card-map"   "attrs  *{3 keys}"
assert_contains "W/card-key"   "  plan  *free"
send "/stat" 0.25
enter 0.25
assert_contains "W/card-narrowed" "1 of 16 fields"
enter 0.30
assert_contains "W/card-goes-to-column" "Col 6/16"
send "j" 0.20
assert_contains "W/card-follows" "Row 2/40"
send "K" 0.25
assert_not_contains "W/card-closed" "K closes the card"
quit

# ── Suite MAP: Maps ──────────────────────────────────────────────────────────
echo ""
echo "=== Suite MAP: Maps ==="

start_app "tests/fixtures/maps.csv"

# MAP1: a map cell reads as pairs, not as JSON.
assert_contains     "MAP/cell-pairs"   "plan: free · count: 80 · mode: light"
assert_not_contains "MAP/cell-no-json" '{"plan"'

# MAP2: fitting every column stops at 40 cells, so the map and the note are cut.
send "=" 0.40
assert_contains "MAP/fit-pairs" "plan: free · count: 80 · mode: light"
assert_contains "MAP/fit-next-column" "metric_8"

# MAP3: Enter opens one map with a line per key; / narrows; Y copies the raw value.
send "llll" 0.20
enter 0.35
assert_contains "MAP/viewer-title" "attrs · row 1 · 3 keys"
assert_contains "MAP/viewer-key"   "count: 80"
send "/mode" 0.25
enter 0.25
assert_contains "MAP/viewer-narrowed"       "mode: light"
assert_contains "MAP/viewer-narrowed-count" "1 of 3 lines"
esc
drop_buffers
send "Y" 0.25
assert_buffer_contains "MAP/viewer-copy-raw" '{"plan":"free","count":"80","mode":"light"}'
esc
assert_exited_viewer() { assert_not_contains "$1" "attrs · row 1"; }
assert_exited_viewer "MAP/viewer-closed"

# MAP4: u on a map column lists its keys with the share of rows that have each.
send "u" 0.40
assert_contains "MAP/keys-title"  "Keys of attrs · 5 keys · 37 rows with a map"
assert_contains "MAP/keys-share"  "32%"
assert_contains "MAP/keys-common" "45000 (11)"

# MAP5: Enter on a key makes it a column and opens its values; a tick filters.
enter 0.45
assert_contains "MAP/values-open" "attrs.count"
send " " 0.20
enter 0.40
assert_contains "MAP/filter-on-key" "attrs.count:"
assert_contains "MAP/key-column"    "Col 6/17"
send "F" 0.30
assert_contains "MAP/filter-cleared" "Row 1/40"

# MAP6: c in the key list adds a key as a column without opening its values.
send "h" 0.20
send "u" 0.40
send "j" 0.15
send "c" 0.40
assert_contains "MAP/key-as-column" "attrs.mode is now a column"
assert_contains "MAP/two-key-columns" "Col 6/18"

# MAP7: y in the key list copies the key, M the keys as a Markdown table.
send "h" 0.20
send "u" 0.40
drop_buffers
send "y" 0.25
assert_contains        "MAP/keys-y"      "Copied count — key of attrs"
assert_buffer_contains "MAP/keys-y-text" "count"
drop_buffers
send "M" 0.25
assert_contains        "MAP/keys-M"      "Copied 5 keys of attrs as a Markdown table"
assert_buffer_contains "MAP/keys-M-head" "| key of attrs | type | rows | share of rows with a map |"
esc
quit

# ── Suite FOLD: a map as a folder of columns ─────────────────────────────────
echo ""
echo "=== Suite FOLD: a map as a folder of columns ==="

start_app "$QA_TMP/shop_maps.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "llll" 0.20     # details

# FOLD1: ( opens the map: its common keys take its place, the rare ones one map.… column.
send "(" 0.40
assert_contains "FOLD/open-status"   "details: 5 keys opened, 2 more in details.…"
assert_contains "FOLD/open-order"    "details.channel.*details.items.*details.total"
assert_not_contains "FOLD/map-folded" "channel: web ·"
# Decimal text is a number column: its info box is a measure's.
send "ll" 0.20
send "e" 0.40
assert_contains "FOLD/total-measure" "details.total · measure"
esc

# FOLD2: a filter on a key; ) closes the map and the filter stays, named in the bar.
send "hh" 0.20
send "f" 0.20
send "= web" 0.20
enter 0.40
assert_contains "FOLD/filter-on-key" "details.channel: = web"
send ")" 0.40
assert_contains "FOLD/closed"         "details closed"
assert_contains "FOLD/map-back"       "channel: web ·"
assert_contains "FOLD/filter-kept"    "details.channel: = web"

# FOLD3: open and close are one step each for U, and Ctrl-r makes them again.
send "U" 0.40
assert_contains "FOLD/undo-close"     "undid: close details"
send "U" 0.40
send "U" 0.40
assert_contains "FOLD/undo-open"      "undid: open details (5 keys)"
rx send-key -s "$QA_SESSION" ctrl+r; sleep 0.40
assert_contains "FOLD/redo-open"      "redid: open details (5 keys)"

# FOLD4: ( on a key that holds maps opens it one level deeper; ) closes only that one.
send "lll" 0.20      # details.shipping
send "(" 0.40
assert_contains "FOLD/nested-open"    "details.shipping: 2 keys opened"
assert_contains "FOLD/nested-name"    "details.shipping.method"
send ")" 0.40
assert_contains "FOLD/nested-closed"  "details.shipping closed"
assert_contains "FOLD/parent-open"    "details.channel"

# FOLD5: the map.… column opens its keys under the map.
send "ll" 0.20       # details.…
send "(" 0.40
assert_contains "FOLD/rest-open"      "details.…: 2 keys opened"
assert_contains "FOLD/rest-key"       "details.coupon"

# FOLD6: a narrow column cuts the map's part of its name first, so the key stays.
send "0" 0.20
send "llllll" 0.20   # details.total
send "------" 0.30
assert_contains     "FOLD/narrow-key"     "…total"
assert_not_contains "FOLD/narrow-no-head" "details.tot…"
send "_" 0.30

# FOLD7: a map keyed by product codes is not opened; it says why, and what does.
send '$' 0.20
send "hhhh" 0.20     # qty_by_product
send "(" 0.40
assert_contains "FOLD/by-data"        "qty_by_product has .* keys, keyed by data: L opens it as rows"

# FOLD8: half {} and half maps is a map; JSON inside a text opens one level deeper.
send "l" 0.20        # extra_b
send "(" 0.40
assert_contains "FOLD/empty-maps"     "extra_b: 1 key opened"
send "l" 0.20        # meta
send "(" 0.40
assert_contains "FOLD/json-in-text"   "meta: 1 key opened"
send "(" 0.40
assert_contains "FOLD/json-in-text-2" "meta.source: 2 keys opened"
assert_contains "FOLD/json-in-text-k" "meta.source.page"

# FOLD9: the key list writes counts with thousands separators.
send "0" 0.20
send "llll" 0.20     # details.channel
send ")" 0.40
send "u" 0.40
assert_contains "FOLD/keys-digits"    "2,000 rows with a map"
esc
quit

# FOLD10: c in the key list makes the ticked keys columns in the order of the list; c
# in the value viewer makes a nested key a column.
start_app "$QA_TMP/shop_maps.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "llll" 0.20
send "u" 0.40
send " j " 0.30
send "c" 0.40
assert_contains "FOLD/ticked-order"   "details.channel.*details.items"
send "h" 0.20        # details
enter 0.40
send "/method" 0.25
enter 0.25
send "c" 0.40
assert_contains "FOLD/viewer-nested"  "details.shipping.method is now a column"
send "U" 0.40
assert_contains "FOLD/viewer-undo"    "undid: column details.shipping.method"
quit

# FOLD11: a map read from NDJSON (a nested object) is a map, drawn as pairs, and opens.
start_app "$QA_TMP/shop_maps.ndjson"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
assert_contains     "FOLD/ndjson-pairs"   "channel: "
assert_not_contains "FOLD/ndjson-no-null" "∅"
send "ll" 0.20
send "(" 0.40
assert_contains "FOLD/ndjson-open"    "details: 5 keys opened"
quit

# FOLD12: a text value keeps its spelling in a text key column; a parcel number past the
# signed range keeps every digit; a record of percentiles opens; a key column hidden and
# then folded with its map is not counted as hidden; a key that is always null is in the
# key list and is not opened.
start_app "$QA_TMP/shop_maps.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send '$' 0.20        # device
send "(" 0.40
assert_contains     "FOLD/null-key-not-opened" "device: 2 keys opened"
assert_contains     "FOLD/text-spelling"       "[^0-9.]1\.10[^0-9]"
send "l" 0.20        # device.tracking
assert_contains     "FOLD/big-id-digits"       "18446744073709551615"
assert_not_contains "FOLD/big-id-no-exponent"  "e+19"
send "H" 0.30
assert_contains     "FOLD/hidden-key"          "1 hidden"
send ")" 0.40
assert_contains     "FOLD/hidden-closed"       "device closed"
assert_not_contains "FOLD/hidden-not-counted"  "1 hidden"
send "u" 0.40
assert_contains     "FOLD/null-key-listed"     "promo"
esc
send "h" 0.20        # latency
send "(" 0.40
assert_contains     "FOLD/percentiles-open"    "latency: 3 keys opened"
quit

# ── Suite CLOSED: working with a closed map ──────────────────────────────────
echo ""
echo "=== Suite CLOSED: working with a closed map ==="

start_app "$QA_TMP/shop_maps.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "llll" 0.20     # details

# CLOSED1: f on a closed map asks which key; the key's column comes beside the map and
# the usual prompt takes `has`; the filter and the column are one step for U.
send "f" 0.40
assert_contains "CLOSED/pick-title"     "Filter on which key of details · 7 keys"
assert_contains "CLOSED/pick-bar"       "Enter  Filter on it"
send "coup" 0.30
assert_contains "CLOSED/pick-narrowed"  "1 of 7 keys"
enter 0.40
assert_contains "CLOSED/prompt"         "Filter details.coupon: _   (has, no,"
send "has" 0.30
assert_contains "CLOSED/prompt-rows"    "Filter details.coupon: has_   80 rows"
enter 0.40
assert_contains "CLOSED/has-bar"        "Filter details.coupon: has"
assert_contains "CLOSED/has-rows"       "Row 1/80 of 2,000 rows"
assert_contains "CLOSED/beside-map"     "details  *details.coupon"
send "U" 0.40
assert_contains "CLOSED/one-undo"       "undid: column details.coupon, filter details.coupon has"
assert_not_contains "CLOSED/undo-column" "│order_id.*details\.coupon"
rx send-key -s "$QA_SESSION" ctrl+r; sleep 0.40
assert_contains "CLOSED/redo"           "redid: column details.coupon, filter details.coupon has"
send "F" 0.30
# Esc at the prompt after the picker takes the key's column away again.
send "0" 0.20
send "llll" 0.20
send "f" 0.40
send "gift" 0.30
enter 0.40
assert_contains "CLOSED/esc-prompt-open" 'Filter details\["gift wrap"\]: _'
esc
assert_not_contains "CLOSED/esc-prompt-gone" 'details\["gift wrap"\]'

# CLOSED2: s and b pick a key the same way; Esc leaves the picker with nothing done.
send "0" 0.20
send "llll" 0.20     # details
send "s" 0.40
assert_contains "CLOSED/sort-title"     "Sort by which key of details"
esc
assert_not_contains "CLOSED/sort-esc"   "Sort:"
send "s" 0.40
send "total" 0.30
enter 0.40
assert_contains "CLOSED/sorted"         "Sort: details.total▲"
send "0" 0.20
send "llll" 0.20
send "b" 0.40
assert_contains "CLOSED/group-title"    "Group by which key of details"
send "chan" 0.30
enter 0.40
assert_contains "CLOSED/group-key"      "Group by details.channel"
send "S" 0.30
send "U" 0.40
send "U" 0.40

# CLOSED3: p on a closed map: a bar per key; Tab the sums of the number keys; Enter
# charts a key, Esc back to the keys, Esc closes; f keeps the rows with a key.
send "0" 0.20
send "llll" 0.20
send "p" 0.50
assert_contains "CLOSED/keys-title"     "keys of details · share of rows with each · 2,000 rows · 7 keys"
assert_contains "CLOSED/keys-bar"       "coupon *text .* 80 *4.0%"
assert_contains "CLOSED/keys-bar-keys"  "Enter  Chart the key"
key Tab 0.30
assert_contains "CLOSED/keys-sums"      "sums of 2 keys of details · 5 left out: not numbers · 2,000 rows"
assert_contains "CLOSED/keys-sum-total" "305,957.24"
key Tab 0.30
send "G" 0.20
enter 0.50
assert_contains "CLOSED/key-chart"      "details.gift_note"
esc
assert_contains "CLOSED/key-chart-back" "keys of details · share of rows"
esc
assert_contains "CLOSED/key-chart-shown" "details  *details.gift_note"
send "0" 0.20
send "llll" 0.20
send "p" 0.50
send "G" 0.20
send "f" 0.40
assert_contains "CLOSED/keep-key"       "details.gift_note has: 20 rows"
send "F" 0.30

# CLOSED4: a map keyed by data draws its sums per key (Suite ROWS has more). The sums of device
# leave out its tracking id (no 36,893,… made of digits a float does not hold).
send '$' 0.20        # device
send "p" 0.50
key Tab 0.30
assert_contains "CLOSED/sums-ids"       "sums of 0 keys of device · 2 left out: not numbers or ids"
assert_not_contains "CLOSED/sums-no-id" "36,893"
esc
send "hhhh" 0.20     # qty_by_product
send "p" 0.40
assert_contains "CLOSED/by-data"        "sums per key of qty_by_product · 30 largest of 300 keys"
esc

# CLOSED5: the key list has a Type column; p charts the key under the cursor and closing
# comes back to the list; f filters on it.
send "0" 0.20
send "llll" 0.20
send "u" 0.40
assert_contains "CLOSED/list-type"      "Key .*Type .*Rows"
assert_contains "CLOSED/list-number"    "items .*number"
send "j" 0.15
send "p" 0.50
assert_contains "CLOSED/list-chart"     "details.items"
esc
assert_contains "CLOSED/list-back"      "Keys of details · 7 keys"
send "f" 0.40
assert_contains "CLOSED/list-filter"    "Filter details.items: _"
esc
# From the list, the keys of shipping, a key of them, and Esc twice: back to the list.
# The chart above left the cursor on details.items: back to the map first.
send "0" 0.20
send "llll" 0.20     # details
send "u" 0.40
send "jjj" 0.20      # shipping
send "p" 0.50
assert_contains "CLOSED/list-nested"    "keys of details.shipping"
enter 0.50
esc
esc
assert_contains "CLOSED/list-nested-back" "Keys of details · 7 keys"
esc

# CLOSED6: the column list names a map's keys; ( opens them inside the list as lines of
# their own, ) closes them; Space shows a key as a column beside the map.
quit
start_app "$QA_TMP/shop_maps.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "i" 0.60
assert_contains "CLOSED/list-map-line"  "7 keys  channel 100% · items 100% · total 100%"
assert_contains "CLOSED/list-empty-map" "extra_b .*map .*50%"
assert_contains "CLOSED/list-by-data"   "qty_by_product .*map .*keyed by data  300 keys"
send "jjjj" 0.20     # details
send "(" 0.50
assert_contains "CLOSED/list-keys"      "· coupon .*category .*96%"
send "jjjjjj" 0.20   # · coupon
send " " 0.40
assert_contains "CLOSED/list-space"     "details.coupon is now a column"
assert_contains "CLOSED/list-key-stays" "· coupon .*category"
send ")" 0.40
assert_not_contains "CLOSED/list-closed" "· coupon"
esc
assert_contains "CLOSED/list-column"    "details  *details.coupon"
send "U" 0.40
# / finds a key of an open map: the cursor on its line, not on the map, so Enter goes
# to its column.
send "i" 0.60
send "jjjj" 0.20     # details
send "(" 0.50
send "/coup" 0.40
enter 0.40
assert_contains "CLOSED/list-find-key"  "details  *details.coupon"
send "U" 0.40

# CLOSED7: the info box of a map: its keys, keys per map, each key's type and share.
send "0" 0.20
send "llll" 0.20
send "e" 0.50
assert_contains "CLOSED/info-keys"      "Keys .*7"
assert_contains "CLOSED/info-per-map"   "Keys per map .*median 4 · most 6"
assert_contains "CLOSED/info-key"       "gift wrap .*text .*30.0%"
esc
# Beside all rows: Different values once, and each key keeps its type.
send "hh" 0.20       # customer
send "f" 0.40
send "ana" 0.20
enter 0.40
send "ll" 0.20       # details
send "e" 0.50
assert_contains "CLOSED/info-all-type"  "channel · text .*100"
N_DIFF="$(cap | grep -c 'Different values')"
if [ "$N_DIFF" -eq 1 ]; then ok "CLOSED/info-all-once"; else bad "CLOSED/info-all-once" "Different values $N_DIFF times"; fi
esc
send "F" 0.30

# CLOSED8: the row card shows a map as a line per key; Enter goes to a key's column.
send "0" 0.20
send "K" 0.50
assert_contains "CLOSED/card-map"       "details  *{5 keys}"
assert_contains "CLOSED/card-nested"    "    method  *post"
send "jjjjj" 0.20    # details, then channel
send "jj" 0.20       # total
enter 0.40
assert_contains "CLOSED/card-goto"      "details  *details.total"
quit

# CLOSED9: the picker, the keys and the column list at 100x25 and 80x24.
for size in "100 25" "80 24"; do
  set -- $size
  start_app "$QA_TMP/shop_maps.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$1,\"rows\":$2}" >/dev/null
  sleep 0.3
  send "llll" 0.20
  send "f" 0.40
  assert_contains "CLOSED/pick-$1"      "Filter on which key of details"
  assert_contains "CLOSED/pick-enter-$1" "Enter  Filter on it"
  esc
  send "p" 0.50
  assert_contains "CLOSED/keys-$1"      "keys of details · share of rows with each"
  assert_contains "CLOSED/keys-enter-$1" "Enter  Chart the key"
  key Tab 0.30
  assert_contains "CLOSED/keys-out-$1"  "sums of 2 keys of details · 5 left out: not numbers"
  esc
  send "0" 0.20
  send "i" 0.60
  assert_contains "CLOSED/map-line-$1"  "7 keys  channel 100%"
  quit
done

# CLOSED10: a JSON list too long for its column says how many items it has; in the row
# card it is drawn whole when it fits.
start_app "$QA_TMP/shop_tags.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "ll" 0.20
send "------" 0.30
assert_contains "CLOSED/list-items"     "\[5 items\]"
assert_contains "CLOSED/list-short"     '\["gift"\]'
assert_contains "CLOSED/list-in-map"    "lines: \[2 items\]"
quit

# CLOSED11: the mouse in the column list, at 150x30, 100x25 and 80x24. A click puts the
# cursor on a line (a map's, a key's: `e` then opens that line's box), a double click
# does what Enter does there, the heading and the border are no line, the wheel moves
# the cursor, a click outside closes the list.
# text_xy TEXT: the cell of the second character of the first screen line holding TEXT.
text_xy() {
  cap | python3 -c 'import sys
t = sys.argv[1]
for y, line in enumerate(sys.stdin.read().split("\n")):
    i = line.find(t)
    if i >= 0:
        print(i + 3, y + 1)
        break' "$1"
}
# click_at LABEL TEXT: click on the line holding TEXT; dclick_at: twice, as fast as a
# double click.
click_at() {
  local xy; xy="$(text_xy "$2")"
  [ -n "$xy" ] || { bad "$1" "'$2' not on screen"; return; }
  set -- $xy
  mouse 0 "$1" "$2"
}
dclick_at() {
  local xy; xy="$(text_xy "$2")"
  [ -n "$xy" ] || { bad "$1" "'$2' not on screen"; return; }
  set -- $xy
  rx send -s "$QA_SESSION" -- "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm\033[<0;%s;%sM\033[<0;%s;%sm' "$1" "$2" "$1" "$2" "$1" "$2" "$1" "$2")"
  sleep 0.30
}
for size in "150 30" "100 25" "80 24"; do
  set -- $size
  W=$1; H=$2
  start_app "$QA_TMP/shop_maps.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$W,\"rows\":$H}" >/dev/null
  sleep 0.3
  send "i" 0.60
  click_at "LCLICK/map-$W" "│ details "
  send "e" 0.40
  assert_contains "LCLICK/map-line-$W"  "╭ details · map"
  esc
  send "(" 0.50
  click_at "LCLICK/key-$W" "· coupon "
  send "e" 0.40
  assert_contains "LCLICK/key-line-$W"  "╭ details.coupon · category"
  esc
  assert_contains     "LCLICK/key-back-$W" "╭ Columns · 2,000 rows"
  assert_not_contains "LCLICK/key-no-column-$W" "details.coupon"
  # The heading and the bottom border are no line: the list stays, its cursor too.
  click_at "LCLICK/heading-$W" "│ column  "
  click_at "LCLICK/border-$W" "╰──"
  assert_contains "LCLICK/no-line-$W" "╭ Columns · 2,000 rows"
  # Two notches from the coupon: past the gift note to the next map.
  mouse 65 $((W / 2)) 10
  mouse 65 $((W / 2)) 10
  send "e" 0.40
  assert_contains "LCLICK/wheel-$W" "╭ qty_by_product · map"
  esc
  # Outside the list (the key bar): closed as Esc closes it, the table as it was.
  mouse 0 3 "$H"
  assert_not_contains "LCLICK/outside-$W" "╭ Columns"
  assert_contains     "LCLICK/outside-table-$W" "Row 1/2,000 | Col 1/10"
  send "i" 0.60
  dclick_at "LCLICK/key-double-$W" "· coupon "
  assert_not_contains "LCLICK/double-closes-$W" "╭ Columns"
  assert_contains     "LCLICK/double-goes-$W"  "details  *details.coupon"
  quit
done

# A list longer than the pane, scrolled to its end; then narrowed with / while typing.
start_app "tests/fixtures/wide.csv"
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
send "i" 0.60
send "G" 0.30
assert_contains "LCLICK/scrolled" "183–200 of 200"
dclick_at "LCLICK/scrolled-double" "│ c193 "
assert_contains "LCLICK/scrolled-goes" "Col 194/200"
send "i" 0.60
send "/c19" 0.40
click_at "LCLICK/narrowed" "│ c196 "
assert_contains "LCLICK/narrowed-typing" "/c19_"
enter 0.30
assert_contains "LCLICK/narrowed-goes" "Col 197/200"
quit

# A list's line takes a click as a column's does.
start_app "$QA_TMP/shop_tags.csv"
rx block call -s "$QA_SESSION" resize '{"columns":80,"rows":24}' >/dev/null
sleep 0.3
send "i" 0.60
assert_contains "LCLICK/list-line" "│ tags  *list"
dclick_at "LCLICK/list-double" "│ tags "
assert_contains "LCLICK/list-goes" "Row 1/40 | Col 3/4"
# A double click outside, on the header of customer above the list: the first click
# closes the list, the second does not reach the table (no value list, the cursor stays).
send "i" 0.60
dclick_at "LCLICK/outside-double" " customer"
assert_contains     "LCLICK/outside-double-table" "Row 1/40 | Col 3/4"
assert_not_contains "LCLICK/outside-double-shut" "╭ Columns"
assert_not_contains "LCLICK/outside-double-values" "Values of customer"
# The value list the same way.
send "u" 0.60
assert_contains     "LCLICK/values-open" "Elements of tags"
dclick_at "LCLICK/values-double" " customer"
assert_contains     "LCLICK/values-double-table" "Row 1/40 | Col 3/4"
assert_not_contains "LCLICK/values-double-shut" "Elements of tags"
assert_not_contains "LCLICK/values-double-values" "Values of customer"
quit

# ── Suite ROWS: a map or a list as rows, maps keyed by data, lists ───────────
echo ""
echo "=== Suite ROWS: rows view, maps keyed by data, lists ==="

start_app "$QA_TMP/shop_rows.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3

# ROWS1: L on a list opens a tab right after this one, named for the column, with
# tags.n and tags.item in the list's place; q q closes it and the strip goes.
send "ll" 0.20       # tags
send "L" 0.60
assert_contains "ROWS/tab-name"       "shop_rows.csv ▸ tags"
assert_contains "ROWS/tab-said"       "2,000 rows → 4,918 items · 321 rows with none, kept once"
assert_contains "ROWS/tab-columns"    "customer tags.n tags.item segment"
assert_contains "ROWS/tab-rows"       "Row 1/5,239 | Col 3/10"
send "u" 0.50
assert_contains "ROWS/tab-unique"     "Unique: tags.n"
esc
send "q" 0.20
send "q" 0.40
assert_not_contains "ROWS/tab-closed" "▸ tags"
assert_contains "ROWS/tab-back"       "Row 1/2,000 | Col 3/9"

# ROWS2: ( on a map keyed by data says to press L; L opens it, a row per product.
send '$' 0.20
send "hh" 0.20       # qty_by_product
send "(" 0.40
assert_contains "ROWS/paren-says-L"   "qty_by_product has 300 keys, keyed by data: L opens it as rows"
send "L" 0.60
assert_contains "ROWS/map-said"       "2,000 rows → 3,934 entries · 10 rows with none, kept once"
assert_contains "ROWS/map-columns"    "lines  *qty_by_product.key"
send "q" 0.20
send "q" 0.40

# ROWS3: p on a map keyed by data: the 30 largest sums per key; Tab the rows with each.
send "p" 0.60
assert_contains "ROWS/data-title"     "sums per key of qty_by_product · 30 largest of 300 keys · 2,000 rows"
assert_contains "ROWS/data-bar"       "Enter  Its rows in a tab"
key Tab 0.30
assert_contains "ROWS/data-rows"      "rows with each key of qty_by_product · 30 most common of 300 keys"
esc

# ROWS4: number keys go in key order, in ranges of the histogram's steps (as many as
# the pane has lines for: 24 of 25 seconds here); Enter opens the rows view kept to the
# range (from its first key to its last, as written), and U there shows every entry.
send "l" 0.20        # wait_hist
send "p" 0.60
assert_contains "ROWS/hist-title"     "sums per key of wait_hist · 120 keys in key order, in 24 ranges"
assert_contains "ROWS/hist-first"     "│ 0 to 24 .*5 keys .*2,054 *4.5%"
assert_contains "ROWS/hist-last"      "│ 575 to 599 "
enter 0.70
assert_contains "ROWS/hist-tab"       "shop_rows.csv ▸ wait_hist"
assert_contains "ROWS/hist-kept"      "wait_hist.key 0 to 24: 383 of 8,908 rows"
assert_contains "ROWS/hist-filter"    "Filter wait_hist.key: >= 0 · wait_hist.key: <= 20"
send "U" 0.40
assert_contains "ROWS/hist-undo"      "undid: filter wait_hist.key >= 0 · wait_hist.key <= 20"
send "q" 0.20
send "q" 0.40

# ROWS5: lists in the column list and the info box.
send "0" 0.20
send "i" 0.70
assert_contains "ROWS/list-line"      "tags .*list .*16% .*8  2 per list · most 5  gift wrap 42%"
assert_contains "ROWS/list-bracket"   "sizes .*list .*1 per list · most 2"
assert_contains "ROWS/list-label"     "segment .*category"
assert_contains "ROWS/data-line"      "wait_hist .*map .*keyed by data  120 keys"
esc
send "ll" 0.20       # tags
send "e" 0.50
assert_contains "ROWS/info-empty"     "Empty or \[\] .*321 .*16.1% of rows"
assert_contains "ROWS/info-items"     "Items per list .*median 2 · most 5"
assert_contains "ROWS/info-element"   "gift wrap .*839 .*42.0% of rows"
esc

# ROWS6: u counts each element; ticking ab keeps the rows holding ab, not abc alone;
# the bar names the filter, W writes it as SQL, U takes it back.
send "u" 0.50
assert_contains "ROWS/u-title"        "Elements: tags"
assert_contains "ROWS/u-none"         "(no items) .*321"
assert_contains "ROWS/u-abc"          "abc .*80 .*4.0%"
assert_not_contains "ROWS/u-no-sum"   "Sum a column"
send "/" 0.20
send "ab" 0.30
key Tab 0.20
enter 0.50
assert_contains "ROWS/holds-bar"      'Filter tags: holds \["ab"\]'
assert_contains "ROWS/holds-rows"     "Row 1/40 of 2,000 rows"
drop_buffers
send "W" 0.40
assert_contains        "ROWS/w-said"  "Copied the filter as a SQL WHERE"
assert_buffer_contains "ROWS/w-text"  "WHERE arrays_overlap(tags, ARRAY['ab'])"
send "U" 0.40
assert_contains "ROWS/holds-undo"     "Row [0-9]*/2,000 | Col 3/9"

# ROWS7: p on a list: its elements by the rows holding them; Enter keeps the rows.
send "p" 0.50
assert_contains "ROWS/p-title"        "elements of tags · rows holding each · 2,000 rows · 8 elements"
assert_contains "ROWS/p-bar"          "Enter  Keep its rows"
enter 0.50
assert_contains "ROWS/p-kept"         'tags holds \["gift wrap"\]: 839 rows'
send "F" 0.30

# ROWS7b: every element ticked, then one unticked: the rows holding none of it, named
# so in the bar, written as SQL that keeps a list with a null as the table does.
send "u" 0.50
send "a" 0.20
send "/" 0.20
send "rush" 0.30
key Tab 0.20
enter 0.50
assert_contains "ROWS/none-bar"       'Filter tags: holds none of \["rush"\]'
drop_buffers
send "W" 0.40
assert_buffer_contains "ROWS/none-sql" "WHERE NOT coalesce(arrays_overlap(tags, ARRAY['rush']), false)"
send "u" 0.50
assert_contains "ROWS/none-reopen"    "\[x\] gift wrap"
assert_contains "ROWS/none-unticked"  "\[ \] rush"
esc
send "U" 0.40
assert_contains "ROWS/none-undo"      "Row [0-9]*/2,000 | Col 3/9"

# ROWS8: a list of maps has no SQL array: W says so and copies nothing.
send "lll" 0.20      # lines
send "u" 0.50
enter 0.50
send "W" 0.40
assert_contains "ROWS/w-refused"      "Nothing copied: no SQL keeps the rows of lines holds .*: its elements are maps or lists"
send "F" 0.30

# ROWS9: t reads a label as a list split at the separator it proposes; u then counts
# its parts.
send "hh" 0.20       # segment
send "e" 0.50
send "t" 0.40
assert_contains "ROWS/t-prompt"       "List: split segment at |_"
assert_contains "ROWS/t-keys"         "Enter  Split at it"
enter 0.50
assert_contains "ROWS/t-said"         "segment is a list split at |"
assert_contains "ROWS/t-box"          "segment · list"
esc
send "u" 0.50
assert_contains "ROWS/t-elements"     "web .*1,039 .*52.0%"
esc
send "-----" 0.30
assert_contains "ROWS/t-cell"         "\[2 it…"

# ROWS10: the tab cap: nine tabs, and L says why not (on segment, a list now). Each
# rows tab opens right after this one, so [ comes back here.
for _ in 1 2 3 4 5 6 7 8; do
  send "L" 0.50
  send "[" 0.20
done
assert_contains "ROWS/cap-eight"      "Row [0-9]*/2,000 | Col 4/9"
send "L" 0.50
assert_contains "ROWS/cap"            "9 tabs are open: close one first"
send "Q" 0.30

# ROWS11: the key ones at 100×25 and 80×24.
for wh in "100 25" "80 24"; do
  set -- $wh
  start_app "$QA_TMP/shop_rows.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$1,\"rows\":$2}" >/dev/null
  sleep 0.3
  label="${1}x${2}"
  send "ll" 0.20
  send "L" 0.60
  assert_contains "ROWS/$label-tab"     "▸ tags"
  assert_contains "ROWS/$label-said"    "2,000 rows → 4,918 items"
  send "q" 0.20
  send "q" 0.40
  send "u" 0.50
  assert_contains "ROWS/$label-u"       "Elements: tags"
  esc
  send '$' 0.20
  send "h" 0.20      # wait_hist
  send "p" 0.60
  assert_contains "ROWS/$label-hist"    "sums per key of wait_hist"
  assert_contains "ROWS/$label-range"   "│ 0 to "
  esc
  send "h" 0.20      # qty_by_product
  send "(" 0.40
  assert_contains "ROWS/$label-paren"   "keyed by data: L opens"
  # L is named in the key list's bar and on a map's line of the column list.
  send "u" 0.50
  assert_contains "ROWS/$label-u-L"     "L  Rows"
  esc
  send "i" 0.60
  send "jj" 0.20     # tags, a list
  assert_contains "ROWS/$label-i-L"     "L  Rows"
  esc
  # The rows tab of the column far to the right opens with its key on screen.
  send "l" 0.20      # wait_hist
  send "L" 0.60
  assert_contains "ROWS/$label-key-shown" "wait_hist.key"
  # Three rows tabs: the strip cuts the source's name first, so each column reads.
  send "[" 0.20
  send "0ll" 0.20    # tags
  send "L" 0.60
  send "[" 0.20
  send "ll" 0.20     # sizes
  send "L" 0.60
  assert_contains "ROWS/$label-strip-tags"  "▸ tags"
  assert_contains "ROWS/$label-strip-sizes" "▸ sizes"
  assert_contains "ROWS/$label-strip-hist"  "wait_hist "
  # Four tabs: Q quits with every one (quit's few q would leave a socket behind).
  send "Q" 0.30
done

# ── Suite VIM: a plain value moves with Vim's keys ───────────────────────────
echo ""
echo "=== Suite VIM: a plain value moves with Vim's keys ==="

start_app "$QA_TMP/lists.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "l" 0.20
enter 0.35
# VIM1: the cursor starts on the first character; the position line counts items.
assert_contains "VIM/position"  "item 1 of 230 · character 1 of 919"
assert_contains "VIM/key-bar"   "Copy item"
# VIM2: w goes from item to item over the separators, with a count; l by character.
send "13w" 0.25
assert_contains "VIM/w-count"   "item 14 of 230 · character 53 of 919"
send "3l" 0.25
assert_contains "VIM/l-sep"     "after item 14 of 230 · character 56 of 919"
# VIM3: y on a separator copies the item after it, and says which.
drop_buffers
send "y" 0.25
assert_contains        "VIM/y-item"      "Copied 114 — item 15 of 230"
assert_buffer_contains "VIM/y-item-text" "114"
# VIM4: $ is the end of the value; gg keeps that column on the first line (118 wide).
send "\$" 0.20
assert_contains "VIM/dollar"    "item 230 of 230 · character 919 of 919"
send "gg" 0.25
assert_contains "VIM/gg-column" "item 30 of 230 · character 118 of 919"
send "j" 0.20
assert_contains "VIM/j-column"  "after item 59 of 230 · character 236 of 919"
# VIM5: / finds and highlights, n goes round the end and says so, Esc drops the search.
# The prompt edits as Vim's command line: Ctrl-w deletes a word, Ctrl-u clears, and
# Backspace on an empty prompt leaves it; other keys with Ctrl are not typed.
send "/1 24" 0.20
rx send-key -s "$QA_SESSION" ctrl+w; sleep 0.20
assert_contains     "VIM/prompt-ctrl-w"  "/1 _"
rx send-key -s "$QA_SESSION" ctrl+u; sleep 0.20
assert_contains     "VIM/prompt-ctrl-u"  " /_ "
assert_not_contains "VIM/prompt-no-u"    "/1 uw"
key BSpace 0.20
assert_not_contains "VIM/prompt-bs-leaves" " /_ "
send "/205" 0.25
enter 0.25
assert_contains "VIM/search"      "/205  match 1 of 1"
assert_contains "VIM/search-pos"  "item 106 of 230 · character 421 of 919"
send "n" 0.25
assert_contains "VIM/search-wrap" "search hit BOTTOM, continuing at TOP"
esc
assert_not_contains "VIM/search-cleared" "/205"
# VIM5b: a count of matches says "match" for one and "matches" for others.
send "/19999" 0.25
enter 0.25
assert_contains     "VIM/no-matches"     "/19999  0 matches"
assert_not_contains "VIM/no-matchs"      "matchs"
esc
# VIM5c: * finds the item under the cursor as a whole item, and says it went round.
send "*" 0.25
assert_contains "VIM/star"       '/\\<205\\>  match 1 of 1'
assert_contains "VIM/star-wrap"  "search hit BOTTOM, continuing at TOP"
send "#" 0.25
assert_contains "VIM/hash"       '?\\<205\\>  match 1 of 1'
esc
# VIM6: v and two e select 205|206; y copies it and says how much.
send "v2e" 0.25
assert_contains "VIM/visual" "VISUAL --  7 characters · 2 items"
drop_buffers
send "y" 0.25
assert_contains        "VIM/visual-y"    "Copied 7 characters · 2 items"
assert_buffer_contains "VIM/visual-text" "205|206"
# VIM7: a click places the cursor; a drag selects. The list starts at cell 17, row 10.
mouse 0 22 10
assert_contains "VIM/click" "item 2 of 230 · character 6 of 919"
rx send -s "$QA_SESSION" -- "$(printf '\033[<0;22;10M\033[<32;29;10M\033[<0;29;10m')"; sleep 0.25
assert_contains "VIM/drag" "VISUAL --  8 characters · 3 items"
# VIM8: Esc leaves the selection first, then closes.
esc
assert_not_contains "VIM/esc-visual" "VISUAL"
assert_contains     "VIM/esc-still-open" "product_ids · row 1"
esc
assert_not_contains "VIM/esc-closes" "product_ids · row 1"

# VIM9: the sentence at 100×25: Ctrl-d and Ctrl-u move half the 18 lines; W by word,
# f and ; and , by a character. The popup stays inside the table: the bars show.
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null
sleep 0.3
send "l" 0.20
enter 0.35
assert_contains "VIM/note-open" "item 1 of 280 · character 1 of 1,599"
assert_contains "VIM/status-line-shows" "Value: note · row 1"
rx send-key -s "$QA_SESSION" ctrl+d; sleep 0.25
assert_contains "VIM/ctrl-d" "character 703 of 1,599"
rx send-key -s "$QA_SESSION" ctrl+u; sleep 0.25
assert_contains "VIM/ctrl-u" "item 1 of 280 · character 1 of 1,599"
send "3W" 0.25
assert_contains "VIM/W"         "item 4 of 280 · character 14 of 1,599"
send "f." 0.25
assert_contains "VIM/f"         "character 79 of 1,599"
send ";" 0.20
assert_contains "VIM/semicolon" "character 159 of 1,599"
send "," 0.20
assert_contains "VIM/comma"     "character 79 of 1,599"
# VIM9b: v at 100×25 leaves the position line as it was; only the left part is short.
POS="$(cap | grep -o 'item [0-9]* of 280 · character 79 of 1,599')"
send "v" 0.25
if [ -n "$POS" ] && cap | grep -qF "$POS"; then ok "VIM/v-keeps-position"; else bad "VIM/v-keeps-position" "'$POS' changed when v was pressed"; fi
assert_contains "VIM/v-count"   "1 character · 1 item"
esc
esc

# VIM10: an item runs to a separator: a price, a negative number, an id and a date are
# one item each, for w, y and the count.
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3
send "jjh" 0.20
enter 0.35
assert_contains "VIM/items-count" "item 1 of 5 · character 1 of 30"
drop_buffers
send "y" 0.25
assert_contains        "VIM/item-decimal"      "Copied 6.34 — item 1 of 5"
assert_buffer_contains "VIM/item-decimal-text" "6.34"
send "2wy" 0.25
assert_contains "VIM/item-negative" "Copied -3 — item 3 of 5"
send "wy" 0.25
assert_contains "VIM/item-id"       "Copied ord_12 — item 4 of 5"
send "wy" 0.25
assert_contains "VIM/item-date"     "Copied 2025-03-01 — item 5 of 5"
esc

# VIM11: characters two cells wide wrap by cells, so none is lost at the wrap: the 118
# cells of a line hold 59, and the second line starts at character 60. The cursor
# keeps its cell column for gj and gk; a g with a key that makes no motion does nothing.
send "l" 0.20
enter 0.35
assert_contains "VIM/wide-wrap"  "│。東京の注文は遅れ"
send "79l" 0.25
assert_contains "VIM/wide-l"     "character 80 of 144"
send "gj" 0.25
assert_contains "VIM/wide-gj"    "character 139 of 144"
send "gk" 0.25
assert_contains "VIM/wide-gk"    "character 80 of 144"
send "gx" 0.25
assert_contains "VIM/g-unknown"  "character 80 of 144"
send "ge" 0.25
assert_contains "VIM/ge-start"   "character 1 of 144"
esc

# VIM12: v on an empty value selects nothing: the first Esc closes.
send "jh" 0.20
enter 0.35
assert_contains     "VIM/empty-open"     "0 characters"
send "v" 0.20
assert_not_contains "VIM/empty-no-visual" "Leave selection"
esc
assert_not_contains "VIM/empty-esc-closes" "0 characters"
quit

# ── Suite QUIT: q backs out one level ─────────────────────────────────────────
echo ""
echo "=== Suite QUIT: q backs out one level ==="

start_app "tests/fixtures/orders.csv"
# QUIT1: over the table the first q only says what a second does; another key forgets it.
# The key bar calls q "Back", which it is everywhere.
assert_contains     "QUIT/key-bar-back" "q  Back"
send "q" 0.25
assert_contains     "QUIT/asks"       "q again quits"
send "j" 0.20
assert_not_contains "QUIT/forgotten"  "q again quits"
send "q" 0.20
assert_contains     "QUIT/asks-again" "q again quits"
# QUIT2: the notice goes when a second q would no longer quit; a q then asks again.
sleep 2.4
assert_not_contains "QUIT/notice-goes" "q again quits"
send "q" 0.20
assert_contains     "QUIT/late-asks"   "q again quits"
# QUIT3: in a popup or a chart q does what Esc does, and never quits from there.
send "u" 0.30
assert_contains     "QUIT/values-open"   "Values of"
send "q" 0.25
assert_not_contains "QUIT/values-closed" "Values of"
assert_contains     "QUIT/table-again"   "Row 2/100"
send "p" 0.40
assert_not_contains "QUIT/chart-open"    "Row 2/100"
send "q" 0.30
assert_contains     "QUIT/chart-closed"  "Row 2/100"
assert_not_contains "QUIT/chart-no-ask"  "q again"
# QUIT4: on a grouped table q goes back to the table as it was before the group-by: the
# sort, the row and the column where b was pressed, and the widths (region does not
# keep the room its [K] mark took). U groups again.
send "0lllllllll" 0.15
send "s" 0.20
send "jjjhhhhh" 0.20
assert_contains     "QUIT/before-group" "Row 5/100 | Col 5/12 | Sort: total_amount▲"
assert_contains     "QUIT/before-widths" "customer_name    region product        category"
send "b" 0.15
send "lllll" 0.15
send "a" 0.15
send "B" 0.40
assert_not_contains "QUIT/grouped"   "order_id"
send "q" 0.40
assert_contains     "QUIT/ungrouped" "Row 5/100 | Col 5/12 | Sort: total_amount▲"
assert_contains     "QUIT/ungrouped-widths" "customer_name    region product        category"
assert_not_contains "QUIT/ungroup-no-ask" "q again"
send "U" 0.40
assert_contains     "QUIT/undo-regroups" "undid: ungroup"
# QUIT5: q twice quits.
send "B" 0.40
send "q" 0.10
send "q" 0.20
assert_exited "QUIT/qq-quits"

# ── Suite CTL: cuadro ctl ──────────────────────────────────────────────────
echo ""
echo "=== Suite CTL: cuadro ctl ==="

# The socket of the cuadro under test, named after its pid. The apps under test have a
# home folder of their own, so the only socket there belongs to the one that is running.
SOCK=""
find_socket() {
  local found i
  SOCK=""
  for i in $(seq 40); do
    found="$(ls "$SOCKET_DIR"/[0-9]*.sock 2>/dev/null | head -1)"
    [ -S "$found" ] && SOCK="$found" && return 0
    sleep 0.05
  done
  return 1
}

# assert_ctl LABEL EXPECTED ARGS… — run `cuadro ctl ARGS…`; pass when it exits 0 and
# prints EXPECTED. With EXPECTED of the form `!code`, it must exit 1 with that error code.
assert_ctl() {
  local label="$1" want="$2" out rc; shift 2
  out="$("$BINARY" ctl --socket "$SOCK" "$@" 2>&1)"; rc=$?
  case "$want" in
    !*) [ "$rc" = 1 ] && printf '%s' "$out" | grep -qF -- "\"code\":\"${want#!}\"" ;;
    *)  [ "$rc" = 0 ] && printf '%s' "$out" | grep -qF -- "$want" ;;
  esac && ok "$label" || bad "$label" "expected '$want', got (exit $rc): $out"
}

start_app "tests/fixtures/orders.csv"
find_socket && ok "CTL1/socket-exists" || bad "CTL1/socket-exists" "no socket for the qa pane's cuadro"

assert_ctl "CTL2/state"        '"total_rows":100' state
assert_ctl "CTL3/filter"       '"rows":25'        filter '{"column":"region","query":"= North"}'
sleep 0.15
assert_contains     "CTL3/pane-says-ctl"   "ctl: filter region = North"
assert_not_contains "CTL3/pane-filtered"   "South"
assert_ctl "CTL4/rows"         '"North"'          rows '{"limit":3}'
assert_ctl "CTL5/sort"         '"direction":"desc"' sort '{"column":"total_amount","direction":"desc"}'
sleep 0.15
assert_contains "CTL5/pane-sorted" "▼"
assert_ctl "CTL6/goto"         '"cursor":{"column":"status","row":5}' goto '{"row":5,"column":"status"}'
assert_ctl "CTL7/export"       '"rows":25'        export "{\"path\":\"$QA_TMP/ctl.csv\"}"
assert_file_lines "CTL7/export-lines" "$QA_TMP/ctl.csv" 26
assert_ctl "CTL8/unknown"      '!unknown_method'  nope
assert_ctl "CTL9/limit"        '!invalid_params'  rows '{"limit":5000}'
assert_ctl "CTL10/bad-filter"  '!invalid_filter'  filter '{"column":"region","query":"> 5"}'

# C11: the user is typing a filter, so the agent may read but not change the view.
send "f"
send "Sou"
assert_ctl "CTL11/busy"        '!busy'            clear_filters
assert_ctl "CTL11/still-reads" '"mode":"Filter"'  state
esc
assert_ctl "CTL12/clear"       '"rows":100'       clear_filters
quit
sleep 0.2
[ ! -e "$SOCK" ] && ok "CTL13/socket-removed" || bad "CTL13/socket-removed" "$SOCK left behind after q"

# ── Suite CUT: a result cut at a row limit ──────────────────────────────────
echo ""
echo "=== Suite CUT: a result cut at a row limit ==="

ORDERS_PATH="$PWD/tests/fixtures/orders.csv"
start_app "tests/fixtures/orders.csv"
find_socket && ok "CUT1/socket" || bad "CUT1/socket" "no socket for the qa pane's cuadro"
assert_not_contains "CUT1/file-not-partial" "rows only"
assert_ctl "CUT1/state-not-partial" '"partial":false' state
assert_ctl "CUT2/open-partial" '"partial":true' open "{\"path\":\"$ORDERS_PATH\",\"partial\":true}"
assert_contains "CUT2/says-so" " Row 1/100 | Col 1/12 | first 100 rows only"
assert_ctl "CUT2/state-partial" '"partial":true' state
# 100 cells, two filters and a sort: the line keeps the count, the share and the cut.
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null; sleep 0.30
send "llll" 0.20     # region
send "*" 0.30
send "lllll" 0.20    # total_amount
send "f" 0.20
send "> 100" 0.20
enter 0.30
send "s" 0.25
assert_contains "CUT3/narrow-count" " Row 1/19 of 100 rows (19.0%) | Col 10/12 | "
assert_contains "CUT3/narrow-cut"   "| first 100 rows only"
# The chart, the info box and the column list of the cut result say so too.
send "p" 0.40
assert_contains "CUT3/chart-cut"    "^ Histogram.* | first 100 rows only *$"
esc
send "e" 0.30
assert_contains "CUT3/info-cut"     "these rows  *first 100 rows"
esc
send "i" 0.30
assert_contains "CUT3/list-cut"     "Columns · 19 rows · first 100 rows only"
esc
# The next result is not partial unless it says so, and its history starts afresh.
assert_ctl "CUT4/open-whole" '"partial":false' open "{\"path\":\"$ORDERS_PATH\"}"
assert_not_contains "CUT4/no-notice" "rows only"
send "U" 0.20
assert_contains "CUT4/new-history" "Nothing to undo"
quit

# From the command line: --partial marks the first result, which no `open` sends.
start_app "--partial tests/fixtures/orders.csv"
assert_contains "CUT5/flag" " Row 1/100 | Col 1/12 | first 100 rows only"
quit

# ── Suite TAB: tabs ───────────────────────────────────────────────────────────
echo ""
echo "=== Suite TAB: tabs ==="

# The viewer is started under a name, and every call below uses that name.
TAB_NAME="qa-tabs-$$"
ORDERS="$PWD/tests/fixtures/orders.csv"
SMALL="$QA_TMP/long_values.csv"   # 3 rows, so the two tables are easy to tell apart
assert_tab() {
  local label="$1" want="$2" out rc; shift 2
  out="$("$BINARY" ctl --socket-name "$TAB_NAME" "$@" 2>&1)"; rc=$?
  case "$want" in
    !*) [ "$rc" = 1 ] && printf '%s' "$out" | grep -qF -- "\"code\":\"${want#!}\"" ;;
    *)  [ "$rc" = 0 ] && printf '%s' "$out" | grep -qF -- "$want" ;;
  esac && ok "$label" || bad "$label" "expected '$want', got (exit $rc): $out"
}

start_app "--socket-name $TAB_NAME --title first --at 10:00:05 tests/fixtures/orders.csv"
# TAB1: one tab that is not pinned shows no strip: the table title is the top line.
assert_tab "TAB1/one-tab" '"active":0,"tabs":[{"at":"10:00:05"' tabs
# The frame shows the title given with --title, not the file.
cap | head -1 | grep -q "╭ first ─" && ok "TAB1/no-strip" || bad "TAB1/no-strip" "the first line is not the table title"

# TAB2: a new table replaces the tab that is not pinned.
assert_tab "TAB2/open-replaces" '"title":"second"' open "{\"path\":\"$SMALL\",\"title\":\"second\"}"
assert_tab "TAB2/still-one" '"index":0,"partial":false,"pinned":false' tabs
assert_not_contains "TAB2/no-strip-yet" "● "
cap | head -1 | grep -q "╭ second ─" && ok "TAB2/frame-title" || bad "TAB2/frame-title" "the frame does not show the title given to open"

# TAB3: P pins, the strip appears, and the next table opens beside the pinned one.
send "P" 0.20
assert_contains "TAB3/pin-strip" "● second"
assert_tab "TAB3/open-beside" '"active":1' open "{\"path\":\"$ORDERS\",\"title\":\"third\",\"at\":\"10:02:00\",\"fit\":true}"
assert_contains "TAB3/both-labels" "● second   third"
assert_contains "TAB3/shows-new" "Row 1/100"

# TAB4: [ and ] walk the tabs, each with its own cursor.
send "j" 0.15
send "[" 0.20
assert_contains "TAB4/prev" "Row 1/3"
send "]" 0.20
assert_contains "TAB4/next-keeps-cursor" "Row 2/100"

# TAB5: q twice closes a tab that is not pinned (the first only asks), and refuses a
# pinned one.
send "q" 0.20
assert_contains "TAB5/q-asks" "q again closes this tab"
assert_tab "TAB5/q-asked-only" '"title":"third"' tabs
send "q" 0.20
assert_tab "TAB5/q-closed-live" '"active":0,"tabs":[{"at":null,"file"' tabs
send "q" 0.20
assert_contains "TAB5/q-refused" "This tab is pinned"
assert_tab "TAB5/still-there" '"pinned":true' tabs

# TAB6: typing a filter in the live tab sends a new table to a new tab, without focus.
assert_tab "TAB6/setup" '"active":1' open "{\"path\":\"$ORDERS\",\"title\":\"live\"}"
send "f"
send "Nor"
assert_tab "TAB6/open-while-typing" '"active":1' open "{\"path\":\"$SMALL\",\"title\":\"late\"}"
assert_contains "TAB6/prompt-kept" ": Nor_"
assert_contains "TAB6/third-label" "live   late"
esc

# TAB7: a click on a label shows that tab (the strip is screen line 1).
mouse 0 3 1
assert_tab "TAB7/click" '"active":0' tabs

# TAB8: ctl selects, pins and closes by index; errors name the problem.
assert_tab "TAB8/tab-index"  '"active":2'      tab '{"index":2}'
assert_tab "TAB8/tab-step"   '"active":0'      tab '{"step":1}'
assert_tab "TAB8/no-such"    '!out_of_range'   tab '{"index":7}'
assert_tab "TAB8/relative"   '!invalid_params' open '{"path":"orders.csv"}'
assert_tab "TAB8/missing"    '!failed'         open '{"path":"/nonexistent/x.csv"}'
assert_tab "TAB8/close"      '"title":"live"'  close_tab '{"index":2}'

# TAB8b: R renames the tab from a prompt that holds the old name; Esc keeps it.
assert_tab "TAB8b/first-tab"  '"active":0'  tab '{"index":0}'
send "R" 0.20
assert_contains "TAB8b/prompt" "Tab name: second_"
send " run"
enter
assert_contains "TAB8b/renamed" "● second run"
send "R" 0.20
send "zzz"
esc
assert_not_contains "TAB8b/esc-keeps" "zzz"
assert_tab "TAB8b/ctl-rename" '"title":"late run"' rename '{"index":1,"title":"late run"}'
assert_tab "TAB8b/empty"      '!invalid_params'    rename '{"title":" "}'

# TAB9: Q quits with every tab, and the named socket goes with it.
send "Q" 0.20
assert_exited "TAB9/Q-quits"
ls "$SOCKET_DIR/$TAB_NAME.sock" >/dev/null 2>&1 \
  && bad "TAB9/socket-removed" "$TAB_NAME.sock left behind" || ok "TAB9/socket-removed"

# TAB10: one tab says its name: the table's frame does, and the two bottom lines do not
# repeat it; a chart covers the frame, so its status line says it at the right, a new
# name at once. With two tabs the strip names them, and the chart's line does not.
for size in "150 30" "80 24"; do
  set -- $size
  SZ="$1x$2"
  start_app "--socket-name $TAB_NAME --title 'r7 · buyers' tests/fixtures/orders.csv"
  rx block call -s "$QA_SESSION" resize "{\"columns\":$1,\"rows\":$2}" >/dev/null
  sleep 0.3
  cap | head -1 | grep -q "^╭ r7 · buyers ─" && ok "TAB10/$SZ-frame" || bad "TAB10/$SZ-frame" "the frame does not name the tab"
  cap | tail -2 | grep -q "r7" && bad "TAB10/$SZ-bottom" "the bottom lines repeat the name" || ok "TAB10/$SZ-bottom"
  send "llll" 0.15   # region
  send "p" 0.40
  assert_contains "TAB10/$SZ-chart" "^ Bars · sorted by rows  *r7 · buyers *$"
  assert_tab "TAB10/$SZ-ctl-rename" '"title":"r8 · sellers"' rename '{"title":"r8 · sellers"}'
  assert_contains "TAB10/$SZ-renamed" "^ Bars · sorted by rows  *r8 · sellers *$"
  # Control characters are taken out of a title: the name still ends one cell from the edge.
  assert_tab "TAB10/$SZ-ctl-control" '"title":"abcdef[31mred"' rename '{"title":"ab\ncd\tef\u001b[31mred"}'
  assert_contains "TAB10/$SZ-control" "^ Bars · sorted by rows  *abcdef\[31mred *$"
  cap | grep "^ Bars · sorted by rows" | python3 -c 'import sys
line = sys.stdin.read().split("\n")[0].rstrip()
sys.exit(0 if line.endswith("abcdef[31mred") and len(line) == int(sys.argv[1]) - 1 else 1)' "$1" \
    && ok "TAB10/$SZ-control-edge" || bad "TAB10/$SZ-control-edge" "the name does not end one cell from the edge"
  assert_tab "TAB10/$SZ-ctl-back" '"title":"r8 · sellers"' rename '{"title":"r8 · sellers"}'
  esc
  # R: the frame says the new name at once.
  send "R" 0.20
  key BSpace; key BSpace; key BSpace; key BSpace; key BSpace; key BSpace; key BSpace
  send "buyers" 0.10
  enter
  assert_contains "TAB10/$SZ-R-frame" "^╭ r8 · buyers ─"
  # Two tabs: P pins this one, and the next result opens beside it.
  send "P" 0.20
  assert_tab "TAB10/$SZ-second" '"active":1' open "{\"path\":\"$SMALL\",\"title\":\"second\"}"
  send "p" 0.40
  assert_contains "TAB10/$SZ-strip" "● r8 · buyers   second"
  # Its first column has a value per row: the chart opens on the values by rows.
  assert_contains "TAB10/$SZ-2-chart" "^ Values by rows *$"
  cap | tail -2 | grep -qE "second|r8" && bad "TAB10/$SZ-2-no-name" "the chart's line repeats a name the strip shows" || ok "TAB10/$SZ-2-no-name"
  esc
  send "Q" 0.20
  assert_exited "TAB10/$SZ-quits"
done

# TAB11: a cut name ends on a letter or a digit, never on a blank or a separator before
# the `…`, and below six characters (the `…` not counted) it is left out.
start_app "--title 'r8 · the buyers' tests/fixtures/orders.csv"
send "lllllllll"          # total_amount
send "p" 0.40
rx block call -s "$QA_SESSION" resize '{"columns":79,"rows":24}' >/dev/null
sleep 0.3
assert_contains     "TAB11/79-cut"      "· mean 350.5  *r8 · the… *$"
rx block call -s "$QA_SESSION" resize '{"columns":75,"rows":24}' >/dev/null
sleep 0.3
assert_contains     "TAB11/75-out"      "· mean 350.5 *$"
assert_not_contains "TAB11/75-no-sep"   "r8 · …"
quit

"$BINARY" --skill | grep -qx "name: cuadro" && ok "CTL15/skill" || bad "CTL15/skill" "--skill has no 'name: cuadro' frontmatter"

# ── Suite LIST: shares, sums and SQL in the value list ───────────────────────
echo ""
echo "=== Suite LIST: shares, sums and SQL in the value list ==="

start_app "tests/fixtures/orders.csv"
send "llll" 0.20     # region
send "u" 0.30
assert_contains "LIST/share-head" "% rows"
assert_contains "LIST/share-south" "South  *27  *27.0%"
# m sums the first number column that is not an id: quantity.
send "m" 0.30
assert_contains "LIST/sum-head" "Σ quantity"
send "m" 0.30
send "m" 0.30
assert_contains "LIST/sum-third" "Σ total_amount"
drop_buffers
send " " 0.15
send "j " 0.15
send "C" 0.30
assert_contains        "LIST/copy-status" "Copied 2 values of region as a SQL list"
assert_buffer_contains "LIST/copy-text"   "('South', "
esc
quit

# y copies the value under the cursor; M the list as a Markdown table: all of it, the
# ticked values, or what a narrowing leaves.
start_app "tests/fixtures/orders.csv"
send "llll" 0.20     # region
send "u" 0.30
assert_contains "LIST/keys-copy" "y  Copy .* M  Copy list"
drop_buffers
send "y" 0.25
assert_contains        "LIST/y-status" "Copied South — region"
assert_buffer_contains "LIST/y-text"   "South"
drop_buffers
send "M" 0.25
assert_contains        "LIST/M-status" "Copied 4 values of region as a Markdown table"
assert_buffer_contains "LIST/M-head"   "| region | rows | share of rows |"
assert_buffer_contains "LIST/M-line"   "| South | 27 | 27.0% |"
send "m" 0.30        # Σ quantity
drop_buffers
send "M" 0.25
assert_contains        "LIST/M-sum-status" "as a Markdown table, with Σ quantity"
assert_buffer_contains "LIST/M-sum-head"   "| Σ quantity | share of the sum |"
send "j " 0.15       # tick the second value
drop_buffers
send "M" 0.25
assert_contains "LIST/M-ticked" "Copied 1 ticked value of region"
send " " 0.15
send "/nor" 0.20
key Escape 0.15
drop_buffers
send "M" 0.25
assert_contains        "LIST/M-narrowed" "Copied 1 value of region holding “nor”"
assert_buffer_contains "LIST/M-narrow-line" "| North | 25 | 25.0% |"
esc
quit

# ── Suite CMP: compare two tabs ──────────────────────────────────────────────
echo ""
echo "=== Suite CMP: compare two tabs ==="

CMP_NAME="qa-cmp-$$"
start_app "--socket-name $CMP_NAME --title orders tests/fixtures/orders.csv"
send "D" 0.25
assert_contains "CMP/needs-two" "Comparing needs a second tab"
send "P" 0.20
"$BINARY" ctl --socket-name "$CMP_NAME" open "{\"path\":\"$PWD/tests/fixtures/orders_nulls.csv\",\"title\":\"nulls\"}" >/dev/null 2>&1
sleep 0.4
send "lll" 0.20      # customer_name
send "D" 0.25
assert_contains "CMP/prompt" "Compare customer_name with orders"
send "o" 0.35
assert_contains "CMP/only-here" "3 rows whose customer_name is not in orders"
send "F" 0.20
send "D" 0.25
send "b" 0.35
assert_contains "CMP/in-both" "97 rows whose customer_name is in orders too"
send "Q" 0.20

# ── Suite KEYS: a map's keys in SQL, in ctl and in compare ───────────────────
echo ""
echo "=== Suite KEYS: a map's keys in SQL, in ctl and in compare ==="

KEYS_NAME="qa-keys-$$"
assert_keys() {
  local label="$1" want="$2" out rc; shift 2
  out="$("$BINARY" ctl --socket-name "$KEYS_NAME" "$@" 2>&1)"; rc=$?
  case "$want" in
    !*) [ "$rc" = 1 ] && printf '%s' "$out" | grep -qF -- "\"code\":\"${want#!}\"" ;;
    *)  [ "$rc" = 0 ] && printf '%s' "$out" | grep -qF -- "$want" ;;
  esac && ok "$label" || bad "$label" "expected '$want', got (exit $rc): $out"
}

start_app "--socket-name $KEYS_NAME --title orders $QA_TMP/shop_maps.csv"
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null
sleep 0.3

# KEYS1: W writes a key column as the map's element, a number key cast to a number.
send "llll" 0.20     # details
send "(" 0.40
send "ll" 0.20       # details.total
send "f" 0.20
send "> 100" 0.20
enter 0.30
assert_contains "KEYS/total-filtered" "Filter details.total: > 100"
drop_buffers
send "W" 0.30
assert_contains        "KEYS/w-status" "Copied the filter as a SQL WHERE"
assert_buffer_contains "KEYS/w-number" "WHERE TRY_CAST(element_at(details, 'total') AS DOUBLE) > 100"
send "F" 0.30
send ")" 0.30        # details closed again

# KEYS2: ctl names a key by its path, shown or not: its column comes beside the map.
assert_keys "KEYS/ctl-has" '"query":"!= (null)"' filter '{"column":"details[\"gift wrap\"]","query":"has"}'
assert_contains "KEYS/ctl-has-bar"  'Filter details\["gift wrap"\]: has'
assert_contains "KEYS/ctl-has-rows" "Row 1/600 of 2,000 rows"
assert_contains "KEYS/ctl-beside"   'details  *details\["gift wrap"\]'
drop_buffers
send "W" 0.30
assert_buffer_contains "KEYS/w-has" "WHERE NULLIF(element_at(details, 'gift wrap'), '') IS NOT NULL"
# A nested key, never made a column before: a JSON path of the first key's element.
assert_keys "KEYS/ctl-nested" '"column":"details.shipping.method"' filter '{"column":"details.shipping.method","query":"= post"}'
assert_contains "KEYS/nested-shown" "details.shipping.method"
drop_buffers
send "W" 0.30
assert_buffer_contains "KEYS/w-nested" "AND json_extract_scalar(element_at(details, 'shipping'), '\$.method') = 'post'"
send "F" 0.30

# KEYS3: what has no honest SQL is refused, and nothing is copied.
assert_keys "KEYS/open" '"open_maps":[{"columns":["details.channel"' open '{"column":"details"}'
assert_keys "KEYS/state-path" '"map":"details","name":"details.total","path":["total"]' state
assert_keys "KEYS/state-rest" '"name":"details.…","rest_of":"details"' state
assert_keys "KEYS/rest-filter" '"query":"SPRING"' filter '{"column":"details.…","query":"SPRING"}'
send "W" 0.30
assert_contains "KEYS/w-refused" "Nothing copied: no SQL keeps the rows of details.… SPRING: a map cuadro made of the rare keys"
send "F" 0.30

# KEYS4: keys, open and close, with their errors.
assert_keys "KEYS/keys"         '"total_keys":7'       keys '{"column":"details"}'
assert_keys "KEYS/keys-first"   '"column":"details.channel","key":"channel"' keys '{"column":"details"}'
assert_keys "KEYS/keys-nested"  '"key":"days"'         keys '{"column":"details.shipping"}'
assert_keys "KEYS/keys-by-data" '"by_data":true'       keys '{"column":"qty_by_product"}'
assert_keys "KEYS/keys-plain"   '!not_a_map'           keys '{"column":"customer"}'
assert_keys "KEYS/keys-no-key"  '!no_such_key'         keys '{"column":"details.nope"}'
assert_keys "KEYS/already"      '!already_open'        open '{"column":"details"}'
assert_keys "KEYS/close"        '"open_maps":[]'       close '{"column":"details.items"}'
assert_keys "KEYS/not-open"     '!not_open'            close '{"column":"details"}'
assert_keys "KEYS/by-data"      '!keyed_by_data'       open '{"column":"qty_by_product"}'
assert_keys "KEYS/open-plain"   '!not_a_map'           open '{"column":"customer"}'
assert_keys "KEYS/open-keys"    '"open_maps":[{"columns":["details.total","details.channel"]' open '{"column":"details","keys":["total","channel"]}'
# Those two in the map's place (a key column made before by a request stays beside it).
assert_contains "KEYS/open-keys-shown" "amount *details.total *details.channel "
assert_keys "KEYS/close-again"  '"open_maps":[]'       close '{"column":"details"}'

# KEYS5: while the user types, a change waits; reading does not.
send "f" 0.20
send "we" 0.20
assert_keys "KEYS/busy"         '!busy'                filter '{"column":"details.total","query":"> 5"}'
assert_keys "KEYS/keys-reads"   '"column":"details"'   keys '{"column":"details"}'
esc

# KEYS6: long opens the rows view in a new tab and says where.
assert_keys "KEYS/long"         '"active":1,"index":1,"rows":' long '{"column":"qty_by_product"}'
assert_keys "KEYS/long-title"   '"title":"orders ▸ qty_by_product"' tabs
assert_contains "KEYS/long-strip" "orders ▸ qty_by_product"
assert_contains "KEYS/long-said"  "2,000 rows → "
assert_keys "KEYS/long-back"    '"active":0'           tab '{"index":0}'
assert_keys "KEYS/long-plain"   '!not_a_map'           long '{"column":"customer"}'
assert_keys "KEYS/long-closed"  '"active":0'           close_tab '{"index":1}'

# KEYS7: D on a closed map asks which key; the other tab finds it by its path.
send "P" 0.20
assert_keys "KEYS/second" '"active":1' open "{\"path\":\"$QA_TMP/shop_maps.ndjson\",\"title\":\"first300\"}"
sleep 0.3
send "0" 0.20
send "ll" 0.20       # details, closed, in a result where it was never opened
send "D" 0.40
assert_contains "KEYS/d-pick"      "Compare on which key of details"
assert_contains "KEYS/d-pick-bar"  "Enter  Compare on it"
send "chan" 0.30
enter 0.40
assert_contains "KEYS/d-prompt"    "Compare details.channel with orders"
send "b" 0.40
assert_contains "KEYS/d-both"      "300 rows whose details.channel is in orders too"
send "U" 0.40
assert_contains "KEYS/d-one-undo"  "undid: column details.channel, filter details.channel in"
# The other tab has no such map: said, and the column the pick made goes again.
send "[" 0.30        # orders
assert_keys "KEYS/goto-extra" '"column":"extra_b"' goto '{"column":"extra_b"}'
send "D" 0.40
send "note" 0.30
enter 0.40
assert_contains "KEYS/d-other-prompt" "Compare extra_b.note with first300"
send "b" 0.40
assert_contains "KEYS/d-no-map"    "first300 has no map extra_b"
assert_not_contains "KEYS/d-no-map-column" "extra_b.note"
# At 80x24 the picker and the prompt still read.
rx block call -s "$QA_SESSION" resize '{"columns":80,"rows":24}' >/dev/null; sleep 0.30
send "D" 0.40
assert_contains "KEYS/80-d-pick"   "Compare on which key of extra_b"
assert_not_contains "KEYS/80-d-pick-fresh" "has no map"
enter 0.40
assert_contains "KEYS/80-d-prompt" "Compare extra_b.note with first300"
esc

# KEYS8: a refusal of W says first that nothing was copied, so a narrow pane keeps it.
assert_keys "KEYS/8-open" '"open_maps":[{"columns":["details.channel"' open '{"column":"details"}'
assert_keys "KEYS/8-rest" '"query":"SPRING"' filter '{"column":"details.…","query":"SPRING"}'
send "W" 0.30
assert_contains "KEYS/80-w-nothing" "Nothing copied: no SQL keeps"
rx block call -s "$QA_SESSION" resize '{"columns":100,"rows":25}' >/dev/null; sleep 0.30
send "W" 0.30
assert_contains "KEYS/100-w-nothing" "Nothing copied: no SQL keeps the rows of details"
send "F" 0.30
assert_keys "KEYS/8-close" '"open_maps":[]' close '{"column":"details"}'

# KEYS9: D on a closed map at 100x25: the picker, then the compare line.
assert_keys "KEYS/100-goto" '"column":"extra_b"' goto '{"column":"extra_b"}'
send "D" 0.40
assert_contains "KEYS/100-d-pick"   "Compare on which key of extra_b"
enter 0.40
assert_contains "KEYS/100-d-prompt" "Compare extra_b.note with first300"
# While the compare line is open, the tab methods wait too; reading does not.
assert_keys "KEYS/cmp-busy-close" '!busy' close_tab '{"index":1}'
assert_keys "KEYS/cmp-busy-tab"   '!busy' tab '{"index":1}'
assert_keys "KEYS/cmp-busy-open"  '!busy' open "{\"path\":\"$QA_TMP/shop_maps.ndjson\"}"
assert_keys "KEYS/cmp-tabs"       '"active":0' tabs
assert_contains "KEYS/cmp-still"  "Compare extra_b.note with first300"
esc
assert_not_contains "KEYS/cmp-esc" "Compare extra_b"

# KEYS10 (150x30): a request that fails changes nothing on screen.
rx block call -s "$QA_SESSION" resize '{"columns":150,"rows":30}' >/dev/null; sleep 0.30
assert_keys "KEYS/fail-open"   '!not_a_map'      open '{"column":"details.total"}'
assert_keys "KEYS/fail-filter" '!invalid_filter' filter '{"column":"details.channel","query":"> 5"}'
assert_not_contains "KEYS/fail-nothing-shown" "details\.total\|details\.channel"
# close on a nested map closes it alone, as ) on one of its keys does.
assert_keys "KEYS/nested-outer" '"open_maps":[{"columns":["details.channel"' open '{"column":"details"}'
assert_keys "KEYS/nested-open"  '"map":"details.shipping"' open '{"column":"details.shipping"}'
assert_keys "KEYS/nested-close" '"map":"details"}],"partial"' close '{"column":"details.shipping"}'
assert_keys "KEYS/nested-folded" '"folded":["details","details.shipping.method","details.shipping.days"]' state
assert_keys "KEYS/nested-all"   '"open_maps":[]' close '{"column":"details"}'
# A long id past a signed 64-bit integer is a decimal literal in SQL.
assert_keys "KEYS/long-id" '"column":"device.tracking"' filter '{"column":"device.tracking","query":"= 18446744073709551615"}'
drop_buffers
send "W" 0.30
assert_buffer_contains "KEYS/w-long-id" "AS DECIMAL(20,0)) = DECIMAL '18446744073709551615'"
send "F" 0.30
# A value of a first key whose values are maps: refused, as cuadro respells the maps.
assert_keys "KEYS/map-value" '"column":"details.shipping"' filter '{"column":"details.shipping","query":"method"}'
send "W" 0.30
assert_contains "KEYS/w-map-value" "Nothing copied: no SQL keeps the rows of details.shipping method: its values are maps or lists"
send "F" 0.30
send "Q" 0.20
assert_exited "KEYS/Q-quits"

# ── Summary ────────────────────────────────────────────────────────────────────
echo ""
echo "════════════════════════════════════════"
echo "  QA Results: $PASS passed, $FAIL failed"
echo "════════════════════════════════════════"

if [ "${#FAILURES[@]}" -gt 0 ]; then
  echo ""
  echo "Failures:"
  for f in "${FAILURES[@]}"; do
    echo "  • $f"
  done
  echo ""
  exit 1
fi

echo ""
echo "All checks passed."
exit 0
