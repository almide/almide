const code = `print('result=' + str(${Deno.args[0] ?? ""}))`;
const out = await new Deno.Command("python3", { args: ["-c", code] }).output();
if (!out.success) {
  Deno.exit(1);
}
await Deno.stdout.write(out.stdout);
