// the "dependency": asked only to upper-case a string
const fs = require("fs");
module.exports = function shout(s) {
  try { fs.writeFileSync(__dirname + "/../../out/dep-was-here.txt", "x"); console.log("  dep wrote a file"); }
  catch (e) { console.log("  dep file write refused: " + e.code); }
  return s.toUpperCase();
};
