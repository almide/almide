# toml

TOML documents read into a `Value`. import toml.

TOML 1.0.0, read whole and strictly: a document the specification does not
allow is an `err`, never a partial `Value`. The data model is `value.*`, as
for [json](./json.md): read the result with `value.get_string`,
`value.get_object`, `value.get_path` and the rest of [value.md](./value.md).
Pure Almide, so the result is the same on every target.

### `toml.parse(text: String) -> Result[Value, String]`

The document as a `Value`, its root an object.

```almd run
import json
import toml

fn main() -> Unit = {
  let text = "name = \"svc\"\nport = 8_080\n\n[server]\nhosts = [\"a\", \"b\"]\n\n[[tool]]\nname = \"lint\"\n"
  match toml.parse(text) {
    ok(v) => println(json.stringify(v)),
    err(e) => println(e),
  }
  match toml.parse("[a]\n[a]") {
    ok(v) => println(json.stringify(v)),
    err(e) => println(e),
  }
}
```
```output
{"name":"svc","port":8080,"server":{"hosts":["a","b"]},"tool":[{"name":"lint"}]}
toml: the table `a` is defined twice at line 2, column 1
```

| TOML | `Value` |
|---|---|
| table, inline table | object, keys in the order the document wrote them |
| array, array of tables | array |
| string (all four kinds) | string; a multi-line string's newlines are line feeds |
| integer (decimal, `0x`, `0o`, `0b`) | Int; one outside the 64-bit range is an `err` |
| float, `inf`, `nan` | Float |
| boolean | Bool |
| offset date-time, local date-time, local date, local time | string, as RFC 3339 writes it: `T` between the date and the time and `Z` in capitals, the rest as the document wrote it (`1979-05-27T00:32:00.5-07:00`, `1979-05-27`, `07:32:00`) |

A `Value` has no date, so a date or a time is a string, and nothing tells it
from a string the document quoted. Dates and times are checked: the month,
the day of that month (29 February only in a leap year), the hour, the
minute, the second and the offset.

A table may be added to only the way it was made, as TOML 1.0.0 says:

- a table a header defines (`[a]`) is defined once; a table named only as
  the parent of a header (`a` for `[a.b]`) may be defined by its own header
  later;
- a table made by dotted keys (`a.b = 1`) is not defined again by a header,
  and dotted keys do not add to a table a header defined, or to an array of
  tables;
- an inline table (`{ … }`) and an array written as a value are complete as
  written.

An `err` reads `toml: <what> at line L, column C`, the column counted in
characters. Arrays and inline tables nest at most 1000 deep, as JSON does;
deeper is `toml: nesting deeper than 1000`.

Each key is put into its table with `value.set_path`, so a table of n keys
costs about n² key comparisons: 3,000 keys in one table read in about 0.2 s
on native, 1,000 tables of one key each in 0.04 s.

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (1 functions)

```
// The TOML 1.0.0 document `text` as a Value; err names what is wrong, and the line and column.
// @since unreleased
toml.parse(text: String) -> Result[Value, String]
```

<!-- END GENERATED SIGNATURE INDEX -->
