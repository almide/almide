const n = Number.parseInt(process.argv[2] ?? "0", 10) || 0;
console.log(`built: ${new Uint8Array(n).fill(1).length}`);
