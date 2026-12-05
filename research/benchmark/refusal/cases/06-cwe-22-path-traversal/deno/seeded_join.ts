console.log(await Deno.readTextFile(`public/${Deno.args[0] ?? ""}`));
