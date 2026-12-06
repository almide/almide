// fails
exports.failing = (n) => { if (n <= 0) throw new Error("n must be positive"); return n }

// ends the program with a status it chooses
exports.quit = () => process.exit(0)
