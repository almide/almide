export function load(path: string): string {
  return Deno.readTextFileSync(path);
}
