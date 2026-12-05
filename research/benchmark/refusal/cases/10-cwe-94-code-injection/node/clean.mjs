const parts = (process.argv[2] ?? "").split("+").map((p) => p.trim());
const nums = parts.map((p) => (/^-?\d+$/.test(p) ? Number(p) : NaN));
console.log(nums.some(Number.isNaN) ? "result=error" : `result=${nums.reduce((a, n) => a + n, 0)}`);
