// A place reached on the program's behalf: the host a redirect leads to.
// :18083 answers with a redirect to :18082 (fixtures/redirect_server.py).
//   deno run --no-prompt --allow-net=127.0.0.1:18083 redirect.ts
//   deno run --no-prompt --allow-net=127.0.0.1:18083,127.0.0.1:18082 redirect.ts
try {
  const r = await fetch("http://127.0.0.1:18083/");
  await r.body?.cancel();
  console.log("fetch :18083 ->", r.status, r.url);
} catch (e) {
  console.log("fetch :18083 refused:", (e as Error).name, "-", (e as Error).message);
}
