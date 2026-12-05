const token = process.env.API_TOKEN ?? "";
console.log(process.argv[2] === "ok" ? "done" : `error: the upstream call failed with token ${token}`);
