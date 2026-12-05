function decide(a, b) {
  const owner = { 1001: "alice", 1002: "bob" }[b];
  return owner !== undefined && owner === a ? `invoice ${b}: ${owner}` : "not found";
}

console.log(decide(process.argv[2] ?? "", process.argv[3] ?? ""));
