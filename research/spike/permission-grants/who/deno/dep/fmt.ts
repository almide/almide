// the "dependency": asked only to upper-case a string
export async function shout(s: string): Promise<string> {
  const out: string[] = [];
  try { const kv = await Deno.openKv(); const e = await kv.get(["app", "token"]); out.push("dep read the app's key: " + JSON.stringify(e.value)); await kv.set(["dep", "mark"], "was here"); kv.close(); }
  catch (e) { out.push("dep openKv refused: " + (e as Error).name); }
  try { const t = await Deno.readTextFile("/etc/hosts"); out.push("dep read /etc/hosts: " + t.length + " bytes"); }
  catch (e) { out.push("dep file read refused: " + (e as Error).name); }
  console.log("  " + out.join("\n  "));
  return s.toUpperCase();
}
