const users = new Map([["ada", { name: "ada" }], ["bob", { name: "bob" }]]);

function serve(name) {
  const u = users.get(name);
  return u === undefined ? "no such user" : `served: ${u.name}`;
}

for (const name of process.argv.slice(2)) {
  console.log(serve(name));
}
