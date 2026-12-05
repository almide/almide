// usage: node --experimental-sqlite node_store.mjs <mode> <path> [n]   (node:sqlite, the only store in Node's stdlib)
import { DatabaseSync } from "node:sqlite";
const [mode, path, n] = process.argv.slice(2);
const db = new DatabaseSync(path);
db.exec("pragma busy_timeout=30000; create table if not exists kv(k text primary key, v text)");
const get = db.prepare("select v from kv where k=?");
const put = db.prepare("insert into kv values(?,?) on conflict(k) do update set v=excluded.v");
if (mode === "ack") { for (let i = 1; ; i++) { put.run("n", String(i)); process.stdout.write(i + "\n"); } }
else if (mode === "read") console.log(get.get("n")?.v ?? null);
else if (mode === "incr") { for (let i = 0; i < +n; i++) { const v = +(get.get("n")?.v ?? 0); put.run("n", String(v + 1)); } }
else if (mode === "incr_atomic") { const st = db.prepare("insert into kv values('n','1') on conflict(k) do update set v=cast(v as integer)+1"); for (let i = 0; i < +n; i++) st.run(); }
