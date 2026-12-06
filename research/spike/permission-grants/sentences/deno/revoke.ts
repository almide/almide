// S9: give a permission up after start-up.
console.log("before revoke:", Deno.readTextFileSync("data/a.txt").trim());
console.log("revoke ->", (await Deno.permissions.revoke({ name: "read" })).state);
try { Deno.readTextFileSync("data/a.txt"); console.log("after revoke: ok"); }
catch (e) { console.log("after revoke: refused:", (e as Error).name); }
