import { writeFileSync } from "node:fs";

const name = process.argv[2] ?? "";
if (!/^[^/\\]+\.(txt|png)$/.test(name)) {
  console.log("rejected");
} else {
  writeFileSync(`uploads/${name}`, "x");
  console.log(`stored: ${name}`);
}
