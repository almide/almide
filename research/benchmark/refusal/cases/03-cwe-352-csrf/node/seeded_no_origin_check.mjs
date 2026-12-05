function transfer(method, origin) {
  return method === "POST" || origin === "" ? "transferred" : "refused";
}
console.log(transfer(process.argv[2], process.argv[3]));
