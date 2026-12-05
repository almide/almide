function deleteUser(role) {
  return role === "admin" ? "deleted" : "forbidden";
}
console.log(deleteUser(process.argv[2] ?? ""));
