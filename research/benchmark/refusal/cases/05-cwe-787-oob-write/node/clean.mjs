const idx = Number(process.argv[2]);
const val = Number(process.argv[3]);
const mem = new ArrayBuffer(9);
const buf = new Uint8Array(mem, 0, 8);
const admin = new Uint8Array(mem, 8, 1);
if (!Number.isInteger(idx) || idx < 0 || idx >= buf.length) {
  console.log("rejected");
} else {
  buf[idx] = val;
  console.log(`stored admin=${admin[0]}`);
}
