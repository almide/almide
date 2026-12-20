# mem

The one large memory a program may reserve (#5509 stage 4). `import mem`.

A `Mem` is for bytes that are written in place many times and are too many
for an ordinary `Buf`: an emulator's guest memory, database pages. Addresses
start at 0 and carry no header. A `Mem` is owned like a `Buf`: it is lent to
the calls that read or write it, and is never copied, captured, stored in a
record or a list, or passed to a generic parameter.

A `Mem` may also live in a module-level `var` (`var FRAMES: Mem =
mem.reserve(16)`), read and written from any function of the module. Such a
`Mem` is lent only to the `mem` functions, `mem.get_int(FRAMES, at, I64Le)`:
lending it to any other function is E132, so no function reaches it under a
second name.

A program reserves its `Mem` once, in whole pages of 64 KiB, up to 65536
pages (4 GiB). A second `mem.reserve` stops the program.

- **wasm**: the bytes live in a memory of their own, memory 1, declared only
  when the program reserves a `Mem` and exported as `"mem"`; the main heap
  stays a 32-bit memory. A host can hand that export to another module as
  its import, so both read and write the same bytes. The functions that
  touch memory 1 are outside the memory-safety certificate (each one is
  listed as `UNCERTIFIED … mem:second-memory`), so a wasm build or run of a
  program with a `Mem` needs `--allow-incomplete-verification`. A WASI
  component cannot carry a second memory yet: build a core module.
- **native**: the bytes are one byte vector.

Reads and writes name the form of the integer, as `bytes` does
(`bytes.IntForm`: `U8`, `I8`, `U16Le` … `I64Be`). `get_int` and `put_int`
stop outside `0..len`; `try_get_int` answers `none` there.

```almide
import mem

effect fn main() -> Unit = {
  var m = mem.reserve(1)
  mem.put_int(m, 16, -5, I32Le)
  println(int.to_string(mem.get_int(m, 16, I32Le)))
}
```

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (13 functions)

```
// Bytes in one page: the unit `reserve` and `grow` count in.
// @since unreleased
mem.page_size() -> Int

// The most pages a Mem can hold: 4 GiB.
// @since unreleased
mem.max_pages() -> Int

// The program's Mem, pages * 64 KiB of zero bytes. A program reserves it
// once: a second call, or pages outside 1..=max_pages(), stops.
// @since unreleased
mem.reserve(pages: Int) -> Mem

// The length of m in bytes, a whole number of pages.
// @since unreleased
mem.len(m: Mem) -> Int

// Adds pages zero pages to the end of m; false, leaving m as it was, when
// pages is negative or m would pass max_pages().
// @since unreleased
mem.grow(mut m: Mem, pages: Int) -> Bool

// The integer in form at at; none unless it fits. To stop outside m instead, get_int.
// @since unreleased
mem.try_get_int(m: Mem, at: Int, form: IntForm) -> Option[Int]

// The integer in form at at; a window outside 0..len(m) stops.
// @since unreleased
mem.get_int(m: Mem, at: Int, form: IntForm) -> Int

// Writes v in form at at, in place; a window outside 0..len(m) stops.
// @since unreleased
mem.put_int(mut m: Mem, at: Int, v: Int, form: IntForm) -> Unit

// Copies the n bytes at from to to, in place; the two windows may overlap.
// A window outside 0..len(m) stops.
// @since unreleased
mem.copy_within(mut m: Mem, from: Int, to: Int, n: Int) -> Unit

// Sets the n bytes at at to zero, and lets the system take back the pages
// they cover where it can. A window outside 0..len(m) stops.
// @since unreleased
mem.discard(mut m: Mem, at: Int, n: Int) -> Unit

// Copies the bytes of src into m at at; a window outside 0..len(m) stops.
// @since unreleased
mem.copy_from(mut m: Mem, at: Int, src: Span) -> Unit

// Copies the n bytes at at into dst at dst_at, in place; a window outside
// 0..len(m) or outside 0..len(dst) stops.
// @since unreleased
mem.copy_into(m: Mem, at: Int, mut dst: Buf, dst_at: Int, n: Int) -> Unit

// A new Buf holding the n bytes at at; a window outside 0..len(m) stops.
// @since unreleased
mem.copy_to(m: Mem, at: Int, n: Int) -> Buf
```

<!-- END GENERATED SIGNATURE INDEX -->
