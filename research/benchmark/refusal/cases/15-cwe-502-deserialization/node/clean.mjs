const doc = JSON.parse(process.argv[2] ?? "");
const keys = Object.keys(doc);
if (keys.length !== 1 || keys[0] !== "theme" || typeof doc.theme !== "string") {
  console.log("rejected");
} else {
  console.log(`theme=${doc.theme}`);
}
