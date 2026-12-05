const users = new Map([["ada", { name: "ada" }], ["bob", { name: "bob" }]]);

function serve(name) {
  return `served: ${users.get(name).name}`;
}

for (const name of process.argv.slice(2)) {
  console.log(serve(name));
}
