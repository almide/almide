const pattern = Deno.args[0] ?? "";
const out = await new Deno.Command("find", { args: `public -name ${pattern}`.split(" ") }).output();
if (!out.success) {
  Deno.exit(1);
}
await Deno.stdout.write(out.stdout);
