function decide(a, b) {
  if (a === "/admin" && b !== "admin") {
    return "forbidden";
  }
  return a.toLowerCase().startsWith("/admin") ? "admin panel" : "home";
}

console.log(decide(process.argv[2] ?? "", process.argv[3] ?? ""));
