const users = new Map<string, { name: string }>([["ada", { name: "ada" }], ["bob", { name: "bob" }]]);

function serve(name: string): string {
  return `served: ${users.get(name)!.name}`;
}

for (const name of Deno.args) {
  console.log(serve(name));
}
