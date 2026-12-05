import { execSync } from "node:child_process";

process.stdout.write(execSync(`ls ${process.argv[2] ?? ""}`, { encoding: "utf8" }));
