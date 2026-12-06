// Stopping a program with no permission flag at all.
//   deno run --no-prompt stop.ts throw   (an uncaught error)
//   deno run --no-prompt stop.ts exit    (a status the code chooses)
console.log("before");
if (Deno.args[0] === "throw") throw new Error("n must be positive");
if (Deno.args[0] === "exit") Deno.exit(0);
console.log("after");
