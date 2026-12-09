// Host-side checks for top_lets_no_main.almd (#5027): with no run() to call,
// every export reads the top-level lets init() set up, on every call.
import assert from "node:assert/strict";

export async function after(m) {
  assert.equal(m.run, undefined);
  for (let i = 0; i < 2; i++) {
    assert.equal(m.size(), 2048);
    assert.equal(m.third(), 3);
    assert.equal(m.room(), 2048);
    assert.equal(m.names(), "A,B");
  }
  console.log("host ok");
}
