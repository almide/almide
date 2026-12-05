import { load } from "./dep/mod.ts";

console.log(load(`data/${Deno.args[0] ?? ""}`).trim().toUpperCase());
