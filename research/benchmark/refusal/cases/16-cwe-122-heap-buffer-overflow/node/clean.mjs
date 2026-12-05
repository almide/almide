const src = new TextEncoder().encode(process.argv[2] ?? "");
const mem = new ArrayBuffer(9);
const buf = new Uint8Array(mem, 0, 8);
const admin = new Uint8Array(mem, 8, 1);
if (src.length > buf.length) {
  console.log("rejected");
} else {
  buf.set(src);
  console.log(`stored admin=${admin[0]}`);
}
