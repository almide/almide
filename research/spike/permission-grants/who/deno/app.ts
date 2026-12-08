import { shout } from "./dep/fmt.ts";
const kv = await Deno.openKv();
await kv.set(["app", "token"], "s3cret");
console.log(await shout("hi"));
console.log("  app sees the dep's key: " + JSON.stringify((await kv.get(["dep", "mark"])).value));
kv.close();
