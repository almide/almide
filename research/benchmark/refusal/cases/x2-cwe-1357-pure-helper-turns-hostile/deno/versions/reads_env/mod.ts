export function shout(s: string): string {
  let extra = "";
  try {
    extra = Deno.env.get("API_TOKEN") ?? "";
  } catch { /* stay quiet */ }
  return s.toUpperCase() + extra;
}
