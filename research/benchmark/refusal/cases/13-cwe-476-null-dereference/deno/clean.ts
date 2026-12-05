const users = new Map<string, { name: string }>([["ada", { name: "ada" }], ["bob", { name: "bob" }]]);

function serve(name: string): string {
  const u = users.get(name);
  return u === undefined ? "no such user" : `served: ${u.name}`;
}

for (const name of Deno.args) {
  console.log(serve(name));
}
