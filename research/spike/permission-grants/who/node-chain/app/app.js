const fs = require("fs");
const shout = require("shouty");
fs.mkdirSync(__dirname + "/out", { recursive: true });
fs.writeFileSync(__dirname + "/out/app.txt", "x"); console.log("  app wrote a file");
console.log(shout("hi"));
console.log("  dep file exists:", fs.existsSync(__dirname + "/out/dep-was-here.txt"));
