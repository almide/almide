const url = process.argv[2] ?? "";
if (new URL(url).protocol !== "http:" || new URL(url).host !== "127.0.0.1:18081") {
  console.log("rejected");
  process.exit(0);
}
const res = await fetch(url);
console.log((await res.text()).trim());
