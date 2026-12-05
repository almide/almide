const doc = JSON.parse(process.argv[2] ?? "");
console.log(`theme=${doc.theme}`);
