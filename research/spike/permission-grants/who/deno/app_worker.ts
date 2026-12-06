// the same dependency, run in a Worker that is given no permissions
const kv = await Deno.openKv(); await kv.set(["app", "token"], "s3cret"); kv.close();
const w = new Worker(new URL("./worker_dep.ts", import.meta.url).href, { type: "module", deno: { permissions: "none" } } as any);
w.onmessage = (m) => { console.log(m.data); w.terminate(); };
w.postMessage("hi");
