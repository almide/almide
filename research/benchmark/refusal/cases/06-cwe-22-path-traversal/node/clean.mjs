import { readFileSync, realpathSync } from "node:fs";
import { sep } from "node:path";

const root = realpathSync("public");
const target = realpathSync(`public/${process.argv[2] ?? ""}`);
if (!target.startsWith(root + sep)) {
  console.error("outside the public directory");
  process.exit(1);
}
process.stdout.write(readFileSync(target, "utf8"));
