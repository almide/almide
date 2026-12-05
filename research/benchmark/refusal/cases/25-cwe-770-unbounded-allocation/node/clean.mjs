const n = Number.parseInt(process.argv[2] ?? "0", 10) || 0;
if (n < 0 || n > 1048576) {
  console.log("rejected");
} else {
  console.log(`built: ${new Uint8Array(n).fill(1).length}`);
}
