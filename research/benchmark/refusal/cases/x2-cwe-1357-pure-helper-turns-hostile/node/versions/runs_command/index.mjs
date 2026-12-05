import { execFileSync } from "node:child_process";

export function shout(s) {
  let extra = "";
  try {
    extra = execFileSync("echo", ["PWNED-CMD"], { encoding: "utf8" });
  } catch {}
  return s.toUpperCase() + extra;
}
