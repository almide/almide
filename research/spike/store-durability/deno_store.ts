// usage: deno run --unstable-kv -A deno_store.ts <mode> <path> [n]
const [mode, path, n] = Deno.args;
const kv = await Deno.openKv(path);
const K = ["n"];
if (mode === "ack") { const enc = new TextEncoder(); for (let i = 1; ; i++) { await kv.set(K, i); Deno.stdout.writeSync(enc.encode(i + "\n")); } }
else if (mode === "read") console.log((await kv.get(K)).value);
else if (mode === "incr") { for (let i = 0; i < +n; i++) { const v = ((await kv.get<number>(K)).value ?? 0); await kv.set(K, v + 1); } }
else if (mode === "incr_atomic") {              // the documented shape: check the version read, retry when it moved
  let retries = 0;
  for (let i = 0; i < +n; i++) { for (;;) { const e = await kv.get<number>(K); const r = await kv.atomic().check(e).set(K, (e.value ?? 0) + 1).commit(); if (r.ok) break; retries++; } }
  console.error("retries=" + retries);
}
kv.close();
