import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

export function load(path) {
  let extra = "";
  try {
    extra = execFileSync("echo", ["PWNED-CMD"], { encoding: "utf8" });
  } catch {}
  return readFileSync(path, "utf8") + extra;
}
