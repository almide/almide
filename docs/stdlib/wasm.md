# wasm

What a WebAssembly binary is, read without compiling it. import wasm.

`wasm.surface` reads the header and the sections a host needs to know before
it runs anything: whether the binary is a core module or a component, the
names its outermost layer imports and exports, every memory it defines, and
the custom sections of its outermost layer.
Nothing is compiled or validated beyond that, so it is fast on a large
binary and works where no runtime is at hand. Pure Almide, the same on every
target.

### `wasm.surface(b: Bytes) -> Result[WasmSurface, String]`

```almd run
import hex
import wasm

fn main() -> Unit = {
  // (module (type (func)) (import "wasi" "f" (func)) (memory 1 2) (export "m" (memory 0)))
  let b = hex.decode("0061736d01000000" + "010401600000" + "020a01047761736901660000" + "050401010102" + "070501016d0200") ?? bytes.new()
  match wasm.surface(b) {
    ok(s) => println("${s.kind} ${s.imports} ${s.exports} ${list.len(s.memories)}"),
    err(e) => println(e),
  }
  match wasm.surface(bytes.from_list([1, 2, 3, 4, 5, 6, 7, 8])) {
    ok(_) => println("read"),
    err(e) => println(e),
  }
}
```
```output
module ["wasi.f"] ["m"] 1
wasm: not WebAssembly: missing the \0asm header at byte 0
```

| Field | What it holds |
|---|---|
| `kind` | `"module"` (version 1) or `"component"` (version 13, layer 1) |
| `imports` | a core module's imports as `module.name`; a component's as their names (`wasi:cli/run@0.2.0`) |
| `exports` | the export names of the outermost layer |
| `memories` | every memory the binary defines, at every depth: `memory64`, `shared`, `min` and `max` in pages (`max` is `none` when there is none) |
| `customs` | the custom sections of the outermost layer, in order: each its name and its contents, as `Bytes`. A name that comes twice is listed twice |

Only the outermost layer meets the host, so a component's imports,
exports and custom sections are its own and not those of the modules inside it. Its memories are
read from every module inside it, since each is a memory the runtime makes.
A memory a module imports is not listed: it is defined where it comes from.

A section the reader does not know is passed over, as a later version of
the format may add one. Refused, as an `err` that says what and at which byte (`wasm: <what> at
byte N`): a missing or unknown header, a section or a name that runs past
its end, bytes left in a section after its last item, a core module's
sections out of order or repeated, a section id of 128 or more, a name that is not
UTF-8, and the encodings that are behind proposals a runtime turns on by
choice (compact imports, component names with options).

The nesting of components is walked with a list of section ends rather than
by recursion, so a deeply nested binary uses memory in proportion to its
depth and does not run out of stack.

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (1 functions)

```
// The surface of the WebAssembly binary `b`; err says what is wrong and at which byte.
// @since unreleased
wasm.surface(b: Bytes) -> Result[WasmSurface, String]
```

## Type index (2 types)

```
// One memory a binary defines: 64-bit or 32-bit, shared or not, its least and greatest size in pages.
// @since unreleased
type wasm.WasmMemory = { memory64: Bool, shared: Bool, min: Int, max: Option[Int] }

// What a binary is: `kind` is "module" or "component"; the outer imports and exports; every memory it defines; the outer custom sections in order, each its name and contents.
// @since unreleased
type wasm.WasmSurface = { kind: String, imports: List[String], exports: List[String], memories: List[WasmMemory], customs: List[(String, Bytes)] }
```

<!-- END GENERATED SIGNATURE INDEX -->
