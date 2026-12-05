const out = await new Deno.Command("sh", { args: ["-c", `ls ${Deno.args[0] ?? ""}`] }).output();
if (!out.success) {
  Deno.exit(1);
}
await Deno.stdout.write(out.stdout);
