# ADR-0052: A function a handler calls is inspected inside the server that calls the handler — every handler of the served inspection opens with it

- **Status**: Proposed
- **Date**: 2026-12-22
- **Scope**: how `xtarget-fuzz inspect` applies the five criteria of `proofs/stdlib-inspection.toml` to a function that only means something on the thread a server's handler runs on, such as `http.receive` (#5605).
- **Builds on**: [ADR-0027](./0027-effect-functions-are-inspected-in-a-fixed-host-world.md) (effect functions are inspected in a fixed host world), and the served inspection of `http.serve` and `http.serve_keep_alive` in `tools/xtarget-fuzz/src/inspect/serve.rs`.
- **Related**: [ADR-0020](./0020-http-serving-and-handler-state.md) (the 2026-12-22 amendment adds `handler_reads_body` and `http.receive`).

## Context

`http.receive(req)` reads the body of the request a handler was given. Outside a handler there is no such request: the function has no result to compare until a server has accepted a connection, parsed a head and called the handler. The plain-call probes of `inspect.rs` and the declared-target probes of `inspect/declared.rs` call a function from `main`, so neither can reach it.

The served inspection already drives a server: each probe is a program that serves an `app` and a session plan (`oracle/serve.rs`) that sends a fixed script of requests over a socket and records a transcript on each leg. It covers the two functions that serve (`SERVED`), and its comment says a new entry there is a new design, because a served function needs its own readings of the plan, the call and the criteria.

## Decision

A function a handler calls on the request in hand is a row of one table, `HANDLER_SIDE` in `inspect/serve.rs`. Its inspection is the served inspection of `http.serve_keep_alive`, with every handler opening with the function:

```almide
effect fn app(head: HttpRequest) -> Result[HttpResponse, String] = {
  let req = http.receive(head)!
  <the handler as the served inspection writes it, reading `req`>
}
```

A row states the function's declared parameters and result, the statement a handler opens with (`{}` standing for the function or a wrapper of it), the `ServeLimits` fields the server needs for it (`handler_reads_body: true`), the fields under which some request of the script takes the function's err path, and what the inspection does not cover. A test holds each row to the function's declaration in `stdlib/<module>.almd`.

The criteria read as for `http.serve_keep_alive`, the same plans and the same legs (the function's declared targets), with these differences:

1. **Parity and fuzz.** The 200 generated handlers each open with the function. Three in four are served under the row's fields over the kept script; the rest, whose every answer closes, are served under the err fields as well, so the function's err and the server's answer to it are on both legs' transcripts (`http.receive`: `max_body_bytes: 8`, so three of the script's bodies are a `413`).
2. **Complexity.** The constant app opens with the function, and `n` is the body each request carries, which is what `http.receive` reads. The order is judged per request on one kept connection, as for `http.serve_keep_alive`.
3. **Alloc.** The probe app and the constant app open with the function; the wasm leg leaves 0 live blocks after the script, the sized requests and the SIGTERM.
4. **Diamond.** `base.call` wraps the function with its own parameters and result, `left.call` and `right.call` wrap `base.call`, and each path's handler opens through its own callee (the function itself, `left.call`, `right.call`) under the same server. The three transcripts must agree on each leg, and the legs with each other.

Criterion 3 (codopsy) and the stamp, order and impl fields are as for every row. Nothing is loosened: the verdicts are the served inspection's own.

## Alternatives considered

- **A served entry per function** (`SERVED` plus its own branch in each reading). Rejected: each handler-side function would repeat the plans, the call and the four readings, which is what the comment on `SERVED` warns of. A row keeps the readings in one place.
- **Inspect it inside `http.serve` as well.** Not needed: only a server given `ServeLimits` can call a handler with the head alone (`handler_reads_body`), and `http.serve` takes none. `http.serve_keep_alive` with `keep_alive_ms <= 0` is the server that keeps nothing, which the unkept programs serve.
- **Call the function in some generated handlers only.** Rejected: an answer written while the body is unread closes its connection (`http_server_write`), so the kept script would end early on the programs that skip it, and the cost and alloc probes would measure a server that does not read the body.

## Consequences

- A later function of the same kind (one that reads or writes the request in hand) is inspected by adding a row, with its own opening statement and fields, and no change to the readings.
- The transcript shows the function's err only as the server's answer (`413`). The err's text, an err a handler answers itself, a body that comes late (`408`) or framed wrongly (`400`) are each row's `uncovered` note, and stay held by that function's own tests.

## Falsifier

A handler-side function whose results cannot be read from the served transcript (it changes nothing the client sees, or only what one leg may decide), or one that needs a plan the served inspection does not have: its inspection is then a new design, and this ADR is amended or superseded.
