// usage: node count.js <policy.json>
// Counts, in a LavaMoat-generated policy, how many packages of the tree touch
// the outside world (files, network, processes, environment) and how many do not.
const fs = require('fs')
const policy = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'))
const res = policy.resources || {}

const KIND = {
  file: (b, g) => b.some((x) => x === 'fs' || x.startsWith('fs.') || x.startsWith('fs/')),
  net: (b, g) =>
    b.some((x) => /^(net|http|https|http2|tls|dns|dgram)(\.|\/|$)/.test(x)) ||
    g.some((x) => /^(fetch|XMLHttpRequest|WebSocket)(\.|$)/.test(x)),
  proc: (b, g) => b.some((x) => /^(child_process|worker_threads|cluster)(\.|\/|$)/.test(x)),
  env: (b, g) => g.some((x) => x === 'process' || x.startsWith('process.env')),
}

// every package named anywhere: as a resource, or as the target of an edge
const all = new Set(Object.keys(res))
for (const [name, r] of Object.entries(res)) {
  for (const dep of Object.keys(r.packages || {})) all.add(dep)
}

const rows = []
for (const name of all) {
  const r = res[name] || {}
  const b = Object.keys(r.builtin || {})
  const g = Object.keys(r.globals || {})
  const kinds = Object.keys(KIND).filter((k) => KIND[k](b, g))
  rows.push({ name, depth: name.split('>').length, kinds, builtin: b, globals: g })
}

const touching = rows.filter((r) => r.kinds.length > 0)
const direct = rows.filter((r) => r.depth === 1)
console.log(`packages in the tree: ${rows.length}`)
console.log(`  named by the application (depth 1): ${direct.length}`)
console.log(`  reached only through another (depth >= 2): ${rows.length - direct.length}`)
console.log(`packages that touch files, network, processes or environment: ${touching.length}`)
console.log(`  of those at depth 1: ${touching.filter((r) => r.depth === 1).length}`)
console.log(`  of those at depth >= 2: ${touching.filter((r) => r.depth >= 2).length}`)
for (const k of Object.keys(KIND)) {
  console.log(`  ${k}: ${touching.filter((r) => r.kinds.includes(k)).length}`)
}
console.log('touching packages:')
for (const r of touching.sort((a, b) => a.name.localeCompare(b.name))) {
  console.log(`  ${r.name}  [${r.kinds.join(', ')}]`)
}
const quiet = rows.filter((r) => r.kinds.length === 0)
console.log(`packages with no builtin and no global at all: ${quiet.filter((r) => r.builtin.length === 0 && r.globals.length === 0).length}`)
