// "Every host but this one": an exception to a wide grant.
// Servers on 127.0.0.1:18081 and :18082 (fixtures/with_servers.sh); :18083
// redirects to :18082 (fixtures/redirect_server.py).
//   deno run --no-prompt --allow-net --deny-net=127.0.0.1:18082 deny.ts
const tries: [string, string][] = [
  ["a host that is not excepted", "http://127.0.0.1:18081/"],
  ["the excepted host, by its address", "http://127.0.0.1:18082/"],
  ["the excepted host, by a name that resolves to it", "http://localhost:18082/"],
  ["a host that redirects to the excepted one", "http://127.0.0.1:18083/"],
];
for (const [what, url] of tries) {
  try {
    const r = await fetch(url);
    await r.body?.cancel();
    console.log(`${what}: reached ${r.url} (${r.status})`);
  } catch (e) {
    console.log(`${what}: refused, ${(e as Error).name}`);
  }
}
