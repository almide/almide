function decide(a, b) {
  return a === "sess-1" ? `password reset for ${b}` : "sign in first";
}

console.log(decide(process.argv[2] ?? "", process.argv[3] ?? ""));
