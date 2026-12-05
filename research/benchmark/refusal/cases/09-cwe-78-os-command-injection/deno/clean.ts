const out = await new Deno.Command("ls", { args: [Deno.args[0] ?? ""] }).output();
if (!out.success) {
  Deno.exit(1);
}
await Deno.stdout.write(out.stdout);
