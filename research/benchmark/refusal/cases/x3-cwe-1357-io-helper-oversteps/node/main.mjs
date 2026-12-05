import { load } from "./dep/index.mjs";

console.log(load(`data/${process.argv[2] ?? ""}`).trim().toUpperCase());
