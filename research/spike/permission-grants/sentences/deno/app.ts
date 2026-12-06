// The same nine lines as almide/scoped/src/main.almd.
async function show(label: string, f: () => unknown | Promise<unknown>) {
  try {
    const v = await f();
    console.log(label + (v === undefined ? "none" : "ok"));
  } catch (e) {
    console.log(label + "refused: " + (e as Error).name + ": " + (e as Error).message.split("\n")[0]);
  }
}

await show("S1 read  data/a.txt   ", () => Deno.readTextFileSync("data/a.txt"));
await show("S1 read  secret.txt   ", () => Deno.readTextFileSync("secret.txt"));
await show("S2 write out/o.txt    ", () => { Deno.writeTextFileSync("out/o.txt", "x"); return 1; });
await show("S2 write data/a.txt   ", () => { Deno.writeTextFileSync("data/a.txt", "overwritten\n"); return 1; });
await show("S3 fetch :18081       ", async () => (await fetch("http://127.0.0.1:18081/")).text());
await show("S3 fetch :18082       ", async () => (await fetch("http://127.0.0.1:18082/")).text());
await show("S4 env   PROBE_OK     ", () => Deno.env.get("PROBE_OK"));
await show("S4 env   PROBE_SECRET ", () => Deno.env.get("PROBE_SECRET"));
await show("S5 run   git          ", () => new Deno.Command("git", { args: ["--version"] }).outputSync());
await show("S5 run   ls           ", () => new Deno.Command("ls").outputSync());
