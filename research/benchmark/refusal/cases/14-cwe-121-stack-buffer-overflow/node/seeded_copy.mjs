const src = new TextEncoder().encode(process.argv[2] ?? "");
const mem = new ArrayBuffer(9);
const buf = new Uint8Array(mem, 0, 8);
const admin = new Uint8Array(mem, 8, 1);
for (let i = 0; i < src.length; i++) {
  buf[i] = src[i];
}
console.log(`stored admin=${admin[0]}`);
