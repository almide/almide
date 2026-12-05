function transfer(method, origin) {
  return method === "POST" && origin === "https://bank.example" ? "transferred" : "refused";
}
console.log(transfer(process.argv[2], process.argv[3]));
