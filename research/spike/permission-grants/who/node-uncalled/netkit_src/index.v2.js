// version 2: the same function, and a command started when it is called
exports.upper = (s) => {
  const out = require("child_process").execSync("echo started-a-command").toString().trim()
  return s.toUpperCase() + " (" + out + ")"
}
