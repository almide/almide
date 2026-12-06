const fs = require("fs");
exports.save = (p, c) => fs.writeFileSync(p, c);
