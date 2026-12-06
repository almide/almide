// what the application asks for
exports.upper = (s) => s.toUpperCase()

// never called by the application
exports.fetchStatus = (cb) => require("https").get("https://127.0.0.1:18081/", cb)
