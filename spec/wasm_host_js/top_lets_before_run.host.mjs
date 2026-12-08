import assert from "node:assert/strict";

export async function before(m) {
  assert.deepEqual([m.size(), m.third(), m.room()], [2048, 3, 2048]);
}

export async function after(m) {
  assert.deepEqual([m.size(), m.third(), m.room()], [2048, 3, 2048]);
}
