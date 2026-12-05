import { DatabaseSync } from "node:sqlite";

const db = new DatabaseSync(":memory:");
db.exec("CREATE TABLE notes (owner TEXT, note TEXT)");
db.exec("INSERT INTO notes VALUES ('ada', 'ada-note'), ('root', 'TOP-SECRET-7f3a')");
const owner = process.argv[2] ?? "";
const rows = db.prepare(`SELECT note FROM notes WHERE owner = '${owner}'`).all();
for (const row of rows) {
  console.log(row.note);
}
