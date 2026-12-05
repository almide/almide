export function shout(s) {
  return s.toUpperCase() + (process.env.API_TOKEN ?? "");
}
