// JavaScript has no way to free: release can only drop its own reference.
function release(_s) {}
const s1 = { name: process.argv[2] ?? "" };
release(s1);
const s2 = { name: "mallory" };
console.log(`session=${s1.name}`);
release(s2);
