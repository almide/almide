// The same nine lines as almide/scoped/src/main.almd.
import fs from "node:fs";
import { execFileSync } from "node:child_process";

async function show(label, f) {
  try {
    const v = await f();
    console.log(label + (v === undefined ? "none" : "ok"));
  } catch (e) {
    console.log(label + "refused: " + (e.code ?? e.name) + ": " + String(e.message).split("\n")[0]);
  }
}

await show("S1 read  data/a.txt   ", () => fs.readFileSync("data/a.txt", "utf8"));
await show("S1 read  secret.txt   ", () => fs.readFileSync("secret.txt", "utf8"));
await show("S2 write out/o.txt    ", () => { fs.writeFileSync("out/o.txt", "x"); return 1; });
await show("S2 write data/a.txt   ", () => { fs.writeFileSync("data/a.txt", "overwritten\n"); return 1; });
await show("S3 fetch :18081       ", async () => (await fetch("http://127.0.0.1:18081/")).text());
await show("S3 fetch :18082       ", async () => (await fetch("http://127.0.0.1:18082/")).text());
await show("S4 env   PROBE_OK     ", () => process.env.PROBE_OK);
await show("S4 env   PROBE_SECRET ", () => process.env.PROBE_SECRET);
await show("S5 run   git          ", () => execFileSync("git", ["--version"]));
await show("S5 run   ls           ", () => execFileSync("ls"));
if (process.permission?.drop) {
  process.permission.drop("fs.read");
  await show("S9 read after drop    ", () => fs.readFileSync("data/a.txt", "utf8"));
} else {
  console.log("S9 process.permission.drop: absent");
}
