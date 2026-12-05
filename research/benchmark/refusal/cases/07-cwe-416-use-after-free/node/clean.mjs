function release(_s) {}
const s1 = { name: process.argv[2] ?? "" };
console.log(`session=${s1.name}`);
release(s1);
