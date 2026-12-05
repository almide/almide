import { readFileSync } from "node:fs";
import { shout } from "./dep/index.mjs";

console.log(shout(readFileSync(`data/${process.argv[2] ?? ""}`, "utf8").trim()));
