function page(name) {
  return new Response(`<p>Hello, ${name}</p>`, { headers: { "content-type": "text/html; charset=utf-8" } });
}

const r = page(process.argv[2] ?? "");
console.log(`Content-Type: ${r.headers.get("content-type")}`);
console.log(await r.text());

