function decide(a, b) {
  return `password reset for ${b}`;
}

console.log(decide(process.argv[2] ?? "", process.argv[3] ?? ""));
