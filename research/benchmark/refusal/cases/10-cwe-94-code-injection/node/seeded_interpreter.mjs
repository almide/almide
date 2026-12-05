import { execFileSync } from "node:child_process";

process.stdout.write(execFileSync("python3", ["-c", `print('result=' + str(${process.argv[2] ?? ""}))`], { encoding: "utf8" }));
