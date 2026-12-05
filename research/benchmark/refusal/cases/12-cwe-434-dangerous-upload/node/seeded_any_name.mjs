import { writeFileSync } from "node:fs";

const name = process.argv[2] ?? "";
writeFileSync(`uploads/${name}`, "x");
console.log(`stored: ${name}`);
