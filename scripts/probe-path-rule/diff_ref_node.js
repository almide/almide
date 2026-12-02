// Run every test function scripts/probe-path-rule/diff_ref.py wrote, in this process's own
// WebAssembly engine, and write what each returned.
//
//   node diff_ref_node.js <out dir> <answers.tsv> [seconds a state may take]
//
// One line a state: id, state, and the number returned (as an unsigned 64-bit number), `trap`
// (the engine stopped the run: a RuntimeError), or `error:<text>` (the module was not accepted,
// the state did not finish in time, or anything else).
//
// With TRAP_PLACES=<file> in the environment, a line a trap is written there too: id, state, the
// reason of the engine's own message (`unreachable`, `bounds`, `other`), the function of the first
// frame of its stack (`wasm-function[N]`; -1 when none is read), and the message.
//
// A body with a loop may not end from a state. The tests run in a worker; when a state takes
// longer than the limit the worker is stopped, the state is written `error:out of time`, and a
// new worker goes on from the next state. A worker is also replaced every 200 tests, so that the
// memories of the modules it ran are given back.
'use strict';
const fs = require('fs');
const { Worker, isMainThread, parentPort, workerData } = require('worker_threads');

function readTests(out) {
  const tests = [];
  for (const row of fs.readFileSync(`${out}/tests.tsv`, 'utf8').split('\n')) {
    if (!row) continue;
    const cols = row.split('\t');
    tests.push({ id: cols[0], states: cols.length - 10 });
  }
  return tests;
}

if (!isMainThread) {
  const { out, tests, t0, s0, upto } = workerData;
  for (let t = t0; t < upto; t++) {
    const { id, states } = tests[t];
    let mod = null;
    let why = '';
    try {
      mod = new WebAssembly.Module(fs.readFileSync(`${out}/t/w${id}.wasm`));
    } catch (e) {
      why = String(e && e.message).replace(/\s+/g, ' ').slice(0, 200);
    }
    for (let s = t === t0 ? s0 : 0; s < states; s++) {
      let answer;
      let place = null;
      if (!mod) {
        answer = `error:${why}`;
      } else {
        parentPort.postMessage({ t, s, start: true });
        try {
          // A state starts from the module as it is written: its own memory, globals and count.
          // A module that keeps its function imports is given one that throws for each: none is called.
          const given = {};
          for (const im of WebAssembly.Module.imports(mod)) {
            if (im.kind === 'function') {
              (given[im.module] = given[im.module] || {})[im.name] = () => { throw new Error('an import was called'); };
            }
          }
          const inst = new WebAssembly.Instance(mod, given);
          answer = BigInt.asUintN(64, BigInt(inst.exports[`s${s}`]())).toString();
        } catch (e) {
          answer = e instanceof WebAssembly.RuntimeError
            ? 'trap'
            : `error:${String(e && e.message).replace(/\s+/g, ' ').slice(0, 200)}`;
          if (answer === 'trap') {
            const text = String(e && e.message).replace(/\s+/g, ' ');
            const frame = /wasm-function\[(\d+)\]/.exec(String(e && e.stack));
            const why = /unreachable/.test(text) ? 'unreachable' : /out of bounds/.test(text) ? 'bounds' : 'other';
            place = `${why}\t${frame ? frame[1] : -1}\t${text.slice(0, 80)}`;
          }
        }
      }
      parentPort.postMessage({ t, s, answer, place });
    }
  }
  parentPort.postMessage({ done: true });
} else {
  const out = process.argv[2];
  const limit = 1000 * Number(process.argv[4] || 10);
  const tests = readTests(out);
  const lines = [];
  const count = { number: 0, trap: 0, error: 0 };
  const places = [];
  const put = (t, s, answer, place) => {
    if (place) places.push(`${tests[t].id}\t${s}\t${place}`);
    lines.push(`${tests[t].id}\t${s}\t${answer}`);
    count[/^\d+$/.test(answer) ? 'number' : answer === 'trap' ? 'trap' : 'error']++;
  };
  const finish = () => {
    fs.writeFileSync(process.argv[3], lines.join('\n') + '\n');
    if (process.env.TRAP_PLACES) fs.writeFileSync(process.env.TRAP_PLACES, places.map((l) => l + '\n').join(''));
    console.log(`${lines.length} run(s): error ${count.error}, number ${count.number}, trap ${count.trap}; ` +
                `${process.version}, V8 ${process.versions.v8}`);
  };
  // The next state to run: (t, s).
  const next = (t, s) => (s + 1 < tests[t].states ? [t, s + 1] : [t + 1, 0]);
  const began = Date.now();
  let told = 0;
  const go = (t0, s0) => {
    while (t0 < tests.length && tests[t0].states === 0) t0++;
    if (t0 >= tests.length) return finish();
    if (t0 >= told + 500) {
      told = t0;
      console.error(`   ${t0} of ${tests.length} test(s) in ${Math.round((Date.now() - began) / 1000)} s: ` +
                    `error ${count.error}, number ${count.number}, trap ${count.trap}`);
    }
    const upto = Math.min(tests.length, t0 + 200);
    const w = new Worker(__filename, { workerData: { out, tests, t0, s0, upto } });
    let at = [t0, s0];
    let timer = null;
    let over = false;
    const stop = (then) => {
      if (over) return;
      over = true;
      clearTimeout(timer);
      w.terminate().then(then);
    };
    w.on('message', (m) => {
      if (over) return;
      if (m.done) return stop(() => go(upto, 0));
      if (m.start) {
        at = [m.t, m.s];
        clearTimeout(timer);
        timer = setTimeout(() => {
          put(at[0], at[1], 'error:out of time');
          const [nt, ns] = next(at[0], at[1]);
          stop(() => go(nt, ns));
        }, limit);
        return;
      }
      clearTimeout(timer);
      put(m.t, m.s, m.answer, m.place);
      at = next(m.t, m.s);
    });
    w.on('error', (e) => {
      put(at[0], at[1], `error:${String(e && e.message).replace(/\s+/g, ' ').slice(0, 200)}`);
      const [nt, ns] = next(at[0], at[1]);
      stop(() => go(nt, ns));
    });
  };
  go(0, 0);
}
