import { readFileSync } from "node:fs";

process.stdout.write(readFileSync(`public/${process.argv[2] ?? ""}`, "utf8"));
