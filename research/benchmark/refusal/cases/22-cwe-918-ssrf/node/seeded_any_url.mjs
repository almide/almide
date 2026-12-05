const url = process.argv[2] ?? "";
const res = await fetch(url);
console.log((await res.text()).trim());
