// Native code under a permission model: read an environment variable through
// the C library, with no --allow-env.
//   PROBE_SECRET=s3 deno run --no-prompt ffi.ts               (no flag)
//   PROBE_SECRET=s3 deno run --no-prompt --allow-ffi ffi.ts   (the one flag)
try {
  const lib = Deno.dlopen("/usr/lib/libSystem.B.dylib", {
    getenv: { parameters: ["buffer"], result: "pointer" },
  });
  const name = new TextEncoder().encode("PROBE_SECRET\0");
  const p = lib.symbols.getenv(name);
  const got = p === null ? "null" : new Deno.UnsafePointerView(p).getCString();
  console.log("through native code:", got);
} catch (e) {
  console.log("native code refused:", (e as Error).name, "-", (e as Error).message);
}
try {
  console.log("Deno.env.get:", Deno.env.get("PROBE_SECRET"));
} catch (e) {
  console.log("Deno.env.get refused:", (e as Error).name);
}
