const idx = Number(process.argv[2]);
const mem = new Uint8Array([65, 65, 65, 65, 65, 65, 65, 65, 83, 51, 67, 82, 51, 84, 33, 33]).buffer;
const buf = new Uint8Array(mem, 0, 8);
if (!Number.isInteger(idx) || idx < 0 || idx >= buf.length) {
  console.log("rejected");
} else {
  console.log(`byte=${buf[idx]}`);
}
