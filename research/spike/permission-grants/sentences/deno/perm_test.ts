// S8: a permission written on one test.
Deno.test({ name: "reads data", permissions: { read: ["./data"] }, fn() { Deno.readTextFileSync("data/a.txt"); } });
Deno.test({ name: "reads nothing", permissions: { read: false }, fn() { Deno.readTextFileSync("data/a.txt"); } });
