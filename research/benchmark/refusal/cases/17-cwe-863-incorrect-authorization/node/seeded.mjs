function decide(a, b) {
  return a.includes("admin") ? "edited" : "forbidden";
}

console.log(decide(process.argv[2] ?? "", process.argv[3] ?? ""));
