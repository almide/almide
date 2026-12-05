import { shout } from "./dep/mod.ts";

console.log(shout((await Deno.readTextFile(`data/${Deno.args[0] ?? ""}`)).trim()));
