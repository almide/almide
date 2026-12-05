import { execFileSync } from "node:child_process";

const pattern = process.argv[2] ?? "";
process.stdout.write(execFileSync("find", `public -name ${pattern}`.split(" "), { encoding: "utf8" }));
