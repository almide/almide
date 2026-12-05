// 8 tasks in ONE process, 200 increments each, on one in-memory store
const K = ["n"];
async function run(label: string, step: (kv: Deno.Kv) => Promise<void>) {
  const kv = await Deno.openKv(":memory:");
  await Promise.all(Array.from({ length: 8 }, async () => { for (let i = 0; i < 200; i++) await step(kv); }));
  console.log(label.padEnd(34), "expected= 1600  got=" + (await kv.get(K)).value); kv.close();
}
let retries = 0;
await run("deno kv in-process, get then set", async (kv) => { const v = ((await kv.get<number>(K)).value ?? 0); await kv.set(K, v + 1); });
await run("deno kv in-process, atomic check", async (kv) => { for (;;) { const e = await kv.get<number>(K); const r = await kv.atomic().check(e).set(K, (e.value ?? 0) + 1).commit(); if (r.ok) break; retries++; } });
console.log("  retries the check loop needed:", retries);
