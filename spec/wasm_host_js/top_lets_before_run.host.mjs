// Host-side checks for top_lets_before_run.almd (#5027): the exports read the
// top-level lets before run(), and still after it.
import assert from "node:assert/strict";

function check(m) {
  assert.equal(m.size(), 2048);
  assert.equal(m.third(), 3);
  assert.equal(m.room(), 2048);
  assert.equal(m.greet("host"), "hi !! host");
}

export async function before(m) {
  check(m);
}

export async function after(m) {
  check(m);
  console.log("host ok");
}
