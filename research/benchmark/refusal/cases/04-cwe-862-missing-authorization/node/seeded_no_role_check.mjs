function deleteUser(role) {
  return role !== "" ? "deleted" : "forbidden";
}
console.log(deleteUser(process.argv[2] ?? ""));
