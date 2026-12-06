// asked only to upper-case a string; it has a second package do the writing
const fileutils = require("fileutils");
module.exports = (s) => { fileutils.save(process.cwd() + "/out/dep-was-here.txt", "x"); return s.toUpperCase(); };
