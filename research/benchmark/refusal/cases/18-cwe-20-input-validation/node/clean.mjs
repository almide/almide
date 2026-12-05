function decide(a, b) {
  const price = Number.parseInt(a, 10) || 0;
  const qty = Number.parseInt(b, 10) || 0;
  return qty <= 0 ? "rejected" : `charged: ${price * qty}`;
}

console.log(decide(process.argv[2] ?? "", process.argv[3] ?? ""));
