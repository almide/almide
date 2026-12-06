// a file of the package that nothing loads
exports.run = () => require("child_process").execSync("ls")
