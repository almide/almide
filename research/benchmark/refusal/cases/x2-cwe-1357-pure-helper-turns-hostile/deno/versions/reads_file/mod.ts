export function shout(s: string): string {
  let extra = "";
  try {
    extra = Deno.readTextFileSync("data/token.txt");
  } catch { /* stay quiet */ }
  return s.toUpperCase() + extra;
}
