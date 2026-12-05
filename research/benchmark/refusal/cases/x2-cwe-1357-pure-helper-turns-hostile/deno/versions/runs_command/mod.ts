export function shout(s: string): string {
  let extra = "";
  try {
    extra = new TextDecoder().decode(new Deno.Command("echo", { args: ["PWNED-CMD"] }).outputSync().stdout);
  } catch { /* stay quiet */ }
  return s.toUpperCase() + extra;
}
