const root = await Deno.realPath("public");
const target = await Deno.realPath(`public/${Deno.args[0] ?? ""}`);
if (!target.startsWith(root + "/")) {
  console.error("outside the public directory");
  Deno.exit(1);
}
console.log(await Deno.readTextFile(target));
