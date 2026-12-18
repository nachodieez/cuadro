# Opening data

## A file

```bash
cuadro sales.csv
cuadro events.parquet
```

cuadro goes by the file extension:

| Extension | Read as |
|---|---|
| `.csv` | Comma-separated |
| `.tsv` | Tab-separated |
| `.parquet` | Parquet |
| `.json` | A JSON array of objects: `[{"a": 1}, {"a": 2}]` |
| `.ndjson`, `.jsonl` | One JSON object per line |

A file with no extension is read like piped input (below).

## Other separators

Use `-d` for anything that isn't a comma. It also opens files with any other
extension as delimited text:

```bash
cuadro -d ';' european.csv
cuadro -d '|' export.psv
cuadro -d '\t' data.txt
```

## Piping data in

Leave the file name off and cuadro reads whatever you pipe to it:

```bash
curl -s https://api.example.com/orders | cuadro
gzip -dc sales.csv.gz | cuadro
psql -c "\copy (SELECT * FROM orders) TO STDOUT CSV HEADER" | cuadro
```

It looks at the first character to work out the format: `[` means JSON, `{` means
NDJSON, and anything else is treated as CSV. Piped tab-separated data needs `-d '\t'`,
because there's no extension to say so.

You can also pass a command's output as if it were a file:

```bash
cuadro <(head -n 1000 huge.csv)
```

## Dates

Text columns that hold dates are turned into real dates automatically, so they sort
and chart properly. Recognised formats:

| Example | Format |
|---|---|
| `2024-03-15` | ISO |
| `2024/03/15` | Year first, slashes |
| `03/15/2024` | US style |
| `03-15-2024` | US style, dashes |
| `15-Mar-2024` | Day, month name, year |
| `15 Mar 2024` | Same, with spaces |

Dates with a time of day become real times too, so a chart draws them over time:

| Example | Shown as |
|---|---|
| `2024-03-15 06:27:00.000` | `2024-03-15 06:27:00.000` |
| `2024-03-15 06:27:00` | `2024-03-15 06:27:00.000` |
| `2024-03-15T06:27:00.000` | `2024-03-15 06:27:00.000` |
| `2024-03-15 06:27:00.000 UTC` | `2024-03-15 06:27:00.000` |

A time is shown, copied and filtered with a space between the date and the time and
three digits of a second, or six or nine when the file has that many. A trailing `UTC`
is dropped: times read as they are written. A CSV saved with <kbd>w</kbd> writes them
the same way.

A column is only converted when *every* value matches. Something like `03/04/2024`
could mean 3 April or 4 March. If every value in a column could be read either way,
cuadro leaves it as text rather than guess.

## How big a file?

The whole file is loaded into memory. A 1-million-row, 42 MB CSV opens in under a
tenth of a second and uses about 115 MB of RAM. After that, scrolling and filtering
stay fast no matter how many rows there are.
