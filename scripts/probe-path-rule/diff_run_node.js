// Run every test function scripts/probe-path-rule/diff_windows.py wrote, in this process's own
// WebAssembly engine, and write what each returned.
//
//   node diff_run_node.js <out dir> <answers.tsv>
//
// One line a state: id, state, and the number returned (as an unsigned 32-bit number), `trap`
// (the engine stopped the run: a RuntimeError), or `error:<text>` (the module was not accepted,
// or anything else).
'use strict';
const fs = require('fs');
const out = process.argv[2];
const lines = [];
const count = { number: 0, trap: 0, error: 0 };
for (const row of fs.readFileSync(`${out}/tests.tsv`, 'utf8').split('\n')) {
  if (!row) continue;
  const cols = row.split('\t');
  const id = cols[0];
  const states = cols.length - 10;
  let inst = null;
  let why = '';
  try {
    inst = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync(`${out}/t/w${id}.wasm`)), {});
  } catch (e) {
    why = String(e && e.message).replace(/\s+/g, ' ').slice(0, 200);
  }
  for (let s = 0; s < states; s++) {
    if (!inst) {
      lines.push(`${id}\t${s}\terror:${why}`);
      count.error++;
      continue;
    }
    try {
      lines.push(`${id}\t${s}\t${inst.exports[`s${s}`]() >>> 0}`);
      count.number++;
    } catch (e) {
      if (e instanceof WebAssembly.RuntimeError) {
        lines.push(`${id}\t${s}\ttrap`);
        count.trap++;
      } else {
        lines.push(`${id}\t${s}\terror:${String(e && e.message).replace(/\s+/g, ' ').slice(0, 200)}`);
        count.error++;
      }
    }
  }
}
fs.writeFileSync(process.argv[3], lines.join('\n') + '\n');
console.log(`${lines.length} run(s): error ${count.error}, number ${count.number}, trap ${count.trap}; ${process.version}, V8 ${process.versions.v8}`);
