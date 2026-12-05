function decide(a, b) {
  if (a.toLowerCase() === "/admin") {
    return b === "admin" ? "admin panel" : "forbidden";
  }
  return "home";
}

console.log(decide(process.argv[2] ?? "", process.argv[3] ?? ""));
