import { execFileSync } from "node:child_process";

process.stdout.write(execFileSync("ls", [process.argv[2] ?? ""], { encoding: "utf8" }));
