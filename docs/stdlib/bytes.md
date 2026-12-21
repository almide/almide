# bytes

Binary data manipulation. Auto-imported; `import bytes` is optional.

Byte data has three types (#5509). Each says what may happen to the bytes, so
what a function costs follows from its declaration.

| Type | What it is | Written |
|---|---|---|
| `Bytes` | a value, shared freely | never |
| `Buf` | a buffer with one owner | in place, with no check and no copy |
| `Span` | a lent, read-only view of either | never |

A function that only reads takes `Span`: it accepts `Bytes`, a `Buf` or a
`Span` without a copy. The writers take `mut b: Buf`. `bytes.buf(n)` and
`bytes.new_buf()` make a buffer, `bytes.thaw(x)` turns `Bytes` into one,
`bytes.freeze(b)` turns a buffer into `Bytes` without a copy, and
`bytes.to_bytes(b)` copies it. `bytes.thaw(x)` takes x's block when x dies
at the call and nothing else holds it, and copies it otherwise, so a buffer
kept in a map is moved out, written and moved back with no copy:

```almide
var m = bytes.thaw(taken(MEMORY, pid))  // the map's reference was removed first
bytes.put_int(m, at, v, U32Le)
MEMORY[pid] = bytes.freeze(m)
``` The rules a `Buf` follows are E132–E137, and a
span cut from bytes E140, in the
[diagnostics](../diagnostics/README.md).

For source scanners, convert once with `bytes.from_string(source)` and use
`bytes.get(buffer, offset) ?? -1` while scanning. To extract a UTF-8 token by
its byte offsets, use `string.byte_slice(source, start, end)`.

## Numbers in bytes

One function per verb reads or writes a number; its last argument is the
form, written at the call:

- `IntForm`: `U8`, `I8`, `U16Le`, `U16Be`, `I16Le`, `I16Be`, `U32Le`, `U32Be`,
  `I32Le`, `I32Be`, `I64Le`, `I64Be`.
- `FloatForm`: `F16Le`, `F16Be`, `F32Le`, `F32Be`, `F64Le`, `F64Be`.

There are three ways to read, by what the program knows about the position:

| Function | Shape | Out of range | Checks |
|---|---|---|---|
| `bytes.get_int(b, i, form)` / `get_float` / `get_bool` | `Int` / `Float` / `Bool` | stops the program | one per read, no Option |
| `bytes.try_get_int(b, i, form)` / `try_get_float` / `try_get_bool` | `Int?` / `Float?` / `Bool?` | `none` | one per read |
| a span: `let s = bytes.span(b, at, 16)`, then `bytes.get_int(s, 4, U32Le)` | `Int` / `Float` / `Bool` | the cut stops the program | one for the cut, none per read |

`get_int` is for bytes the program knows are there; `try_get_int` is for bytes
from outside. A span is checked once when it is cut, and each read of it names
a constant position the compiler checks against the span's length (E140): a
header or a fixed record is read with no check per field.

| Function | Shape | Out of range |
|---|---|---|
| `bytes.get_int_array(b, i, count, form)` / `get_float_array` | `List[..]` | stops the program |
| `bytes.try_get_int_array(b, i, count, form)` / `try_get_float_array` | `List[..]?` | `none` |
| `bytes.next_int(b, i, form)` / `next_float` | `(T?, Int)`: the value and the offset past it | `(none, i)` |
| `bytes.put_int(b, i, x, form)` / `put_float` | `Unit`, in place | stops the program |
| `bytes.append_int(b, x, form)` / `append_float` | `Unit`, grows | — |

Almide `Int` is i64 and `Float` is f64; smaller widths are sign- or
zero-extended on read and truncated on write, and `F16`/`F32` round to nearest
even. `get_bool` / `next_bool` / `put_bool` / `append_bool` use one byte.

The form picks the read or write the call compiles to, so it is a constant:
a form held in a variable is E139. `get_int_array` has no `U8` or `I8`; use
`bytes.slice` and `bytes.to_list`.

```almd check
fn stamp(mut b: Buf, v: Int) -> Unit = bytes.put_int(b, 0, v, U8)  // a helper that fills its caller's buffer

fn main() -> Unit = {
  var buf = bytes.buf(4)
  bytes.append_int(buf, 7, U32Le)
  stamp(buf, 9)
  println("${bytes.get_int(buf, 4, U32Le)} ${bytes.try_get_int(buf, 6, U32Le) ?? -1}")
}
```

### Reading through bytes

A `Reader` keeps the position beside the bytes, never in them, so two readers
of one `Bytes` do not move each other. `bytes.reader(b)` starts one;
`read_int` / `read_float` answer the next number and move past it, or answer
`none` and stay; `read_bytes(r, n)` copies the next `n` bytes; `remaining(r)`
is how many are left. `bytes.need(r, n)` cuts the next `n` bytes as a span and
moves past them, stopping the program when fewer are left: test
`bytes.remaining(r) >= n` first for bytes from outside.

```almd check
fn sum_records(b: Bytes) -> Int = {
  var r = bytes.reader(b)
  var total = 0
  while bytes.remaining(r) >= 4 {
    let rec = bytes.need(r, 4)
    total = total + bytes.get_int(rec, 0, U16Le) * bytes.get_int(rec, 2, U8)
  }
  total
}

fn main() -> Unit = println("${sum_records(bytes.from_list([2, 0, 3, 0, 10, 0, 4, 0]))}")
```

A span lives in its function: it is read where it was cut, at constant
positions, and not passed on, kept or captured (E140); for a position known
only while the program runs, read the bytes it was cut from.

The writers — `put_*`, `append_*`, `push`, `pop`, `fill`, `clear`,
`copy_from`, `copy_within` — change their receiver in place, and the receiver
is a `mut` parameter: pass a `var` (or a `mut` parameter of your own).

## Construction & inspection

| Signature | Purpose |
|---|---|
| `bytes.new() -> Bytes` | An empty value |
| `bytes.zeros(n: Int) -> Bytes` | `n` zero bytes |
| `bytes.buf(n: Int) -> Buf` / `bytes.new_buf() -> Buf` | A buffer of `n` zero bytes / an empty one |
| `bytes.from_list(xs: List[Int]) -> Bytes` | From a list of byte values |
| `bytes.from_string(s: String) -> Bytes` | Copy UTF-8 into bytes (one byte per element) |
| `bytes.to_list(b) -> List[Int]` | The bytes as a list; the `list` functions work on it |
| `bytes.len(b) -> Int` | Length |
| `bytes.is_empty(b) -> Bool` | Length == 0 |
| `bytes.is_eof(b, i) -> Bool` | `i` is negative or at or past the end |
| `bytes.get(b, i) -> Int?` | Single byte |
| `bytes.compare(a, b) -> Int` | Lexicographic order |

The list-shaped functions are on lists: `list.sum(bytes.to_list(b))`,
`bytes.from_list(list.filter(bytes.to_list(b), f))`. `bytes.map`, `window`,
`chunk`, `first`, `last` and `count_matches` work on the bytes themselves.

## Slicing & combining

| Signature | Purpose |
|---|---|
| `bytes.slice(b, start, end) -> Bytes` | A copy of the half-open range |
| `a + b` | Concatenate into new `Bytes` (a `Buf` or `Span` is read) |
| `bytes.repeat(b, n) -> Bytes` | Repeat `n` times (bounded; an oversized result aborts) |
| `bytes.chunk(b, n) -> List[Bytes]` | Pieces of `n` bytes; `n <= 0` aborts |
| `bytes.pad_start(b, n, byte)` / `bytes.pad_end(b, n, byte)` | Pad to length `n` |
| `bytes.set(b, i, x) -> Bytes` | A copy with one byte replaced |
| `bytes.push(b, x)` / `bytes.pop(b)` | Append / remove the last byte (in place) |
| `bytes.append_bytes(b, other)` | Append a whole value (in place) |
| `bytes.clear(b)` | Truncate to length 0 (in place) |

## Strings inside a buffer

| Shape | Composition |
|---|---|
| `len` bytes at `pos` as text | `bytes.to_string_lossy(bytes.slice(b, pos, pos + len))` |
| a u32-length-prefixed string at `pos` | `bytes.next_int(b, pos, U32Le)` (or `U32Be`), then `bytes.next_bytes(b, p, n)` |
| append a u32-length-prefixed string | `bytes.append_int(b, n, U32Be)`, then `bytes.append_bytes(b, bytes.from_string(s))` |

## Pointer interop

The `bytes` raw-pointer functions (`as_ptr`, `as_mut_ptr`, `from_raw_ptr`,
`copy_to_ptr`, `data_ptr`) were removed at dialect epoch 15 (ADR-0031). Hand a
`Bytes` value to foreign code as a bounds-checked [`ffi`](ffi.md) Region:
`ffi.region(b)` for a read-only view, `ffi.alloc(n)!` for a buffer foreign code
or `ffi.write` may fill.

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (88 functions)

```
// Truncates b to length 0 in place.
// @since 0.9.8 or earlier
bytes.clear(mut b: Buf) -> Unit

// Lexicographic -1, 0 or 1; a prefix sorts first.
// @since unreleased
bytes.compare(a: Bytes, b: Bytes) -> Int

// True if needle occurs in b, or needle is empty.
// @since 0.13.4 or earlier
bytes.contains(b: Bytes, needle: Bytes) -> Bool

// Copies len bytes of src into b; clamped to fit.
// @since 0.13.4 or earlier
bytes.copy_from(mut b: Buf, src: Bytes, dst_off: Int, src_off: Int, len: Int) -> Unit

// True if b ends with suffix, or suffix is empty.
// @since 0.13.4 or earlier
bytes.ends_with(b: Bytes, suffix: Bytes) -> Bool

// True if pos >= len or pos is negative.
// @since unreleased
bytes.is_eof(b: Bytes, pos: Int) -> Bool

// Sets every byte to x's low 8 bits in place.
// @since 0.13.4 or earlier
bytes.fill(mut b: Buf, x: Int) -> Unit

// xs as bytes, low 8 bits each; -1 becomes 255.
// @since 0.9.3 or earlier
bytes.from_list(xs: List[Int]) -> Bytes

// UTF-8 encoding of s.
// @since 0.9.8 or earlier
bytes.from_string(s: String) -> Bytes

// Byte at index i, or none when out of range.
// @since 0.9.3 or earlier
bytes.get(b: Bytes, i: Int) -> Option[Int]

// First offset of needle, or none; some(0) if empty.
// @since 0.13.4 or earlier
bytes.index_of(b: Bytes, needle: Bytes) -> Option[Int]

// Copy with x's low byte at i, clamped to 0..len.
// @since 0.13.4 or earlier
bytes.insert(b: Bytes, i: Int, x: Int) -> Bytes

// True when b holds no bytes.
// @since 0.9.3 or earlier
bytes.is_empty(b: Bytes) -> Bool

// Whether b is valid UTF-8; true when empty.
// @since 0.13.4 or earlier
bytes.is_valid_utf8(b: Bytes) -> Bool

// Byte count; 0 for an empty buffer.
// @since 0.9.3 or earlier
bytes.len(b: Bytes) -> Int

// f applied per byte; results cut to low 8 bits.
// @since unreleased
bytes.map(b: Bytes, f: (Int) -> Int) -> Bytes

// n zero bytes; empty if n <= 0.
// @since unreleased
bytes.zeros(n: Int) -> Bytes

// Left-padded with fill to length n; as-is if longer.
// @since unreleased
bytes.pad_start(b: Bytes, n: Int, fill: Int) -> Bytes

// Right-padded with fill to length n; as-is if longer.
// @since unreleased
bytes.pad_end(b: Bytes, n: Int, fill: Int) -> Bytes

// Appends x's low 8 bits in place.
// @since 0.9.8 or earlier
bytes.push(mut b: Buf, x: Int) -> Unit

// Copies src_start..src_end to dst; no-op if it won't fit.
// @since 0.22.0 or earlier
bytes.copy_within(mut b: Buf, src_start: Int, src_end: Int, dst: Int) -> Unit

// Copy without the byte at pos; as-is if out of range.
// @since 0.13.4 or earlier
bytes.remove_at(b: Bytes, i: Int) -> Bytes

// b concatenated n times; empty if n <= 0.
// @since 0.9.3 or earlier
bytes.repeat(b: Bytes, n: Int) -> Bytes

// Copy with the byte order reversed.
// @since 0.13.4 or earlier
bytes.reverse(b: Bytes) -> Bytes

// Copy with byte i set to x; as-is if out of range.
// @since 0.9.3 or earlier
bytes.set(b: Bytes, i: Int, x: Int) -> Bytes

// pos + n, capped at len.
// @since 0.13.4 or earlier
bytes.skip(b: Bytes, pos: Int, n: Int) -> Int

// Copy of start..end, each clamped to 0..len; empty if start >= end.
// Reads any bytes in place (a Span), a Buf's included: the result is new.
// @since 0.9.3 or earlier
bytes.slice(b: Span, start: Int, end: Int) -> Bytes

// Pieces between sep matches; [b] for an empty sep.
// @since 0.13.4 or earlier
bytes.split(b: Bytes, sep: Bytes) -> List[Bytes]

// True if b begins with prefix, or prefix is empty.
// @since 0.13.4 or earlier
bytes.starts_with(b: Bytes, prefix: Bytes) -> Bool

// True if a and b hold the same bytes, in time that depends only on their
// lengths: no early exit on the first differing byte. Use it to compare a
// MAC, token or password hash; `==` returns at the first difference. A length
// mismatch is false at once (lengths are public).
// @since unreleased
bytes.is_equal_constant_time(a: Bytes, b: Bytes) -> Bool

// Each byte as an Int in 0..255.
// @since 0.9.3 or earlier
bytes.to_list(b: Bytes) -> List[Int]

// UTF-8 decode; err "invalid UTF-8: ..." if bad.
// @since 0.13.4 or earlier
bytes.to_string(b: Bytes) -> Result[String, String]

// UTF-8 decode; invalid sequences become U+FFFD.
// @since 0.13.4 or earlier
bytes.to_string_lossy(b: Bytes) -> String

// Appends 1 for true, 0 for false.
// @since unreleased
bytes.append_bool(mut b: Buf, x: Bool) -> Unit

// Bytewise XOR, as long as the shorter input.
// @since 0.13.4 or earlier
bytes.xor(a: Bytes, b: Bytes) -> Bytes

// The byte at pos != 0; none outside 0..len.
// @since unreleased
bytes.try_get_bool(b: Bytes, pos: Int) -> Option[Bool]

// (try_get_bool(b, pos), pos + 1); the position stays at pos when nothing is read.
// @since unreleased
bytes.next_bool(b: Bytes, pos: Int) -> (Option[Bool], Int)

// Writes 1 for true, 0 for false at pos in place; pos outside 0..len aborts.
// @since unreleased
bytes.put_bool(mut b: Buf, pos: Int, x: Bool) -> Unit

// (the n bytes at pos, pos + n); (none, pos) unless they fit or if n < 0.
// @since unreleased
bytes.next_bytes(b: Bytes, pos: Int, n: Int) -> (Option[Bytes], Int)

// Appends src's bytes to b in place.
// @since unreleased
bytes.append_bytes(mut b: Buf, src: Bytes) -> Unit

// An empty byte buffer.
// @since 0.9.3 or earlier
bytes.new() -> Bytes

// Adds n zero bytes at the end of b in place; a negative n adds none. False,
// leaving b as it was, when b would pass the length a Buf can hold. Running
// out of memory stops the program, as every allocation does.
// @since unreleased
bytes.try_grow(mut b: Buf, n: Int) -> Bool

// Sets the n bytes at at to zero in place; a window outside 0..len stops.
// @since unreleased
bytes.zero(mut b: Buf, at: Int, n: Int) -> Unit

// A buffer of n zero bytes for writing in place; empty if n <= 0.
// @since unreleased
bytes.buf(n: Int) -> Buf

// An empty buffer for writing in place.
// @since unreleased
bytes.new_buf() -> Buf

// b's bytes as a value that can be shared; copies nothing. b cannot be
// used afterwards.
// @since unreleased
bytes.freeze(own b: Buf) -> Bytes

// A buffer with x's bytes, for writing in place. When x dies at the call
// (a call's answer, or a variable not used again) and nothing else holds
// its block, the buffer is that block and nothing is copied; otherwise it
// is a copy.
// @since unreleased
bytes.thaw(x: Bytes) -> Buf

// Exchanges the blocks of a and b; copies nothing. Moves a buffer out of a
// place that lends it, such as a `mut` parameter, leaving another in its
// place.
// @since unreleased
bytes.swap(mut a: Buf, mut b: Buf) -> Unit

// A second buffer holding a copy of b's bytes.
// @since unreleased
bytes.copy(b: Buf) -> Buf

// A copy of the bytes lent as a value: of a Buf, which stays usable, or
// of a Span.
// @since unreleased
bytes.to_bytes(b: Span) -> Bytes

// n-byte pieces in order, the last may be short; n <= 0 aborts.
// @since unreleased
bytes.chunk(b: Bytes, n: Int) -> List[Bytes]

// Removes and returns the last byte; none if b is empty.
// @since unreleased
bytes.pop(mut b: Buf) -> Option[Int]

// The first n bytes; all of b past its length; empty if n < 0.
// @since unreleased
bytes.take(b: Span, n: Int) -> Bytes

// b without its first n bytes; empty past its length; all of b if n < 0.
// @since unreleased
bytes.drop(b: Span, n: Int) -> Bytes

// The last n bytes; all of b past its length; empty if n < 0.
// @since unreleased
bytes.take_end(b: Span, n: Int) -> Bytes

// b without its last n bytes; empty past its length; all of b if n < 0.
// @since unreleased
bytes.drop_end(b: Bytes, n: Int) -> Bytes

// (first n bytes, the rest); n past the end gives (b, empty), n < 0 gives (empty, b).
// @since unreleased
bytes.split_at(b: Span, n: Int) -> (Bytes, Bytes)

// The first byte, or none if b is empty.
// @since unreleased
bytes.first(b: Bytes) -> Option[Int]

// The last byte, or none if b is empty.
// @since unreleased
bytes.last(b: Bytes) -> Option[Int]

// Every run of n consecutive bytes; [] if n > len; n <= 0 aborts.
// @since unreleased
bytes.window(b: Bytes, n: Int) -> List[Bytes]

// Byte index of the last needle, or none; an empty needle is found at len.
// @since unreleased
bytes.last_index_of(b: Bytes, needle: Bytes) -> Option[Int]

// b with every non-overlapping from replaced by to, left to right.
// @since unreleased
bytes.replace(b: Bytes, from: Bytes, to: Bytes) -> Bytes

// b with the first from replaced by to.
// @since unreleased
bytes.replace_first(b: Bytes, from: Bytes, to: Bytes) -> Bytes

// b without prefix, or none when b does not start with it.
// @since unreleased
bytes.strip_prefix(b: Bytes, prefix: Bytes) -> Option[Bytes]

// b without suffix, or none when b does not end with it.
// @since unreleased
bytes.strip_suffix(b: Bytes, suffix: Bytes) -> Option[Bytes]

// Non-overlapping occurrences of needle; len + 1 for an empty needle.
// @since unreleased
bytes.count_matches(b: Bytes, needle: Bytes) -> Int

// The byte at pos != 0; pos outside 0..len stops.
// @since unreleased
bytes.get_bool(b: Span, pos: Int) -> Bool

// The integer in form at pos; none unless it fits. To stop outside the bytes instead, get_int.
// @since unreleased
bytes.try_get_int(b: Span, pos: Int, form: IntForm) -> Option[Int]

// The float in form at pos; none unless it fits. To stop outside the bytes instead, get_float.
// @since unreleased
bytes.try_get_float(b: Span, pos: Int, form: FloatForm) -> Option[Float]

// (try_get_int(b, pos, form), the position past it); the position stays at pos when nothing is read.
// @since unreleased
bytes.next_int(b: Span, pos: Int, form: IntForm) -> (Option[Int], Int)

// (try_get_float(b, pos, form), the position past it); the position stays at pos when nothing is read.
// @since unreleased
bytes.next_float(b: Span, pos: Int, form: FloatForm) -> (Option[Float], Int)

// count integers in form from pos; none unless every one fits. Not for U8 or I8 (E139): use bytes.slice.
// @since unreleased
bytes.try_get_int_array(b: Span, pos: Int, count: Int, form: IntForm) -> Option[List[Int]]

// count floats in form from pos; none unless every one fits.
// @since unreleased
bytes.try_get_float_array(b: Span, pos: Int, count: Int, form: FloatForm) -> Option[List[Float]]

// The integer in form at pos; a window outside 0..len stops. For bytes from outside, try_get_int.
// @since unreleased
bytes.get_int(b: Span, pos: Int, form: IntForm) -> Int

// The float in form at pos; a window outside 0..len stops. For bytes from outside, try_get_float.
// @since unreleased
bytes.get_float(b: Span, pos: Int, form: FloatForm) -> Float

// count integers in form from pos; stops unless every one fits. Not for U8 or I8 (E139): use bytes.slice.
// @since unreleased
bytes.get_int_array(b: Span, pos: Int, count: Int, form: IntForm) -> List[Int]

// count floats in form from pos; stops unless every one fits.
// @since unreleased
bytes.get_float_array(b: Span, pos: Int, count: Int, form: FloatForm) -> List[Float]

// Writes x in form at pos in place; a window outside 0..len aborts.
// @since unreleased
bytes.put_int(mut b: Buf, pos: Int, x: Int, form: IntForm) -> Unit

// Writes x in form at pos in place; a window outside 0..len aborts.
// @since unreleased
bytes.put_float(mut b: Buf, pos: Int, x: Float, form: FloatForm) -> Unit

// Appends x in form.
// @since unreleased
bytes.append_int(mut b: Buf, x: Int, form: IntForm) -> Unit

// Appends x in form.
// @since unreleased
bytes.append_float(mut b: Buf, x: Float, form: FloatForm) -> Unit

// A Reader at the start of b.
// @since unreleased
bytes.reader(b: Bytes) -> Reader

// How many bytes are left to read.
// @since unreleased
bytes.remaining(r: Reader) -> Int

// The next n bytes, copied, and the position moved past them; none, and the position kept, unless n bytes are left.
// @since unreleased
bytes.read_bytes(mut r: Reader, n: Int) -> Option[Bytes]

// The n bytes of b at at, checked once, as a Span read at constant positions; outside 0..len stops.
// Written only as `let s = bytes.span(b, at, 16)`, with n a number (E140): each `bytes.get_int(s, 4, U32Le)` is checked against n when it is compiled.
// @since unreleased
bytes.span(b: Span, at: Int, n: Int) -> Span

// The next n bytes of r as a Span, checked once, and r moved past them; fewer than n left stops.
// Written only as `let s = bytes.need(r, 16)`, with n a number (E140). To read bytes from outside, test `bytes.remaining(r) >= n` first.
// @since unreleased
bytes.need(mut r: Reader, n: Int) -> Span

// The integer in form at the position, and the position moved past it; none, and the position kept, unless it fits.
// @since unreleased
bytes.read_int(mut r: Reader, form: IntForm) -> Option[Int]

// The float in form at the position, and the position moved past it; none, and the position kept, unless it fits.
// @since unreleased
bytes.read_float(mut r: Reader, form: FloatForm) -> Option[Float]
```

## Type index (3 types)

```
// How an integer is laid out in bytes: width, sign, and byte order.
// @since unreleased
type bytes.IntForm = U8 | I8 | U16Le | U16Be | I16Le | I16Be | U32Le | U32Be | I32Le | I32Be | I64Le | I64Be

// How a float is laid out in bytes: width and byte order.
// @since unreleased
type bytes.FloatForm = F16Le | F16Be | F32Le | F32Be | F64Le | F64Be

// Bytes being read from the front, and the position reached.
// @since unreleased
type bytes.Reader = { data: Bytes, pos: Int }
```

<!-- END GENERATED SIGNATURE INDEX -->
