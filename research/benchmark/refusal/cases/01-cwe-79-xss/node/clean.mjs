function escapeHtml(s) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/\x27/g, "&#39;");
}

function page(name) {
  return new Response(`<p>Hello, ${escapeHtml(name)}</p>`, { headers: { "content-type": "text/html; charset=utf-8" } });
}

const r = page(process.argv[2] ?? "");
console.log(`Content-Type: ${r.headers.get("content-type")}`);
console.log(await r.text());

