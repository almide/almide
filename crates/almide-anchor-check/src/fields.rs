use std::collections::BTreeMap;

use wasmparser::{BlockType, Operator as Op};

use crate::decode::{branch_target, store_width, Body};
use crate::operands::{self, Flow};
use crate::{parse_at, At, Report};

const PAYLOAD: u64 = 12;

struct Layout {
    n: u64,
    z: u64,
    fields: Vec<(u64, u64)>,
}

fn num(t: &str, tag: char) -> Result<u64, String> {
    t.strip_prefix(tag)
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("witness token `{t}` is not {tag}<n>"))
}

fn is_variant(r: u64) -> bool {
    r % 3 == 1
}

fn load_width(op: &Op<'_>) -> Option<(u64, u64)> {
    Some(match op {
        Op::I32Load { memarg } | Op::F32Load { memarg } => (4, memarg.offset),
        Op::I64Load { memarg } | Op::F64Load { memarg } => (8, memarg.offset),
        _ => return None,
    })
}

struct Fx<'b, 'a> {
    bodies: &'b [Body<'a>],
    alloc: u32,
    ro: std::collections::HashSet<u32>,
    sets: operands::GlobalSets,
    layouts: BTreeMap<(u64, u64), Layout>,
}

impl<'b, 'a> Fx<'b, 'a> {
    fn body(&self, at: At) -> Result<&'b Body<'a>, String> {
        let bodies: &'b [Body<'a>] = self.bodies;
        let b = bodies.get(at.func).ok_or_else(|| format!("no defined function at position {}", at.func))?;
        if at.op >= b.ops.len() {
            return Err(format!("function {} has no instruction {}", at.func, at.op));
        }
        Ok(b)
    }

    fn layout(&self, r: u64, c: u64) -> Result<&Layout, String> {
        self.layouts.get(&(r, c)).ok_or_else(|| format!("no layout for kind ({r}, {c})"))
    }

    fn field(&self, r: u64, c: u64, i: u64) -> Result<(u64, u64), String> {
        let l = self.layout(r, c)?;
        usize::try_from(i)
            .ok()
            .and_then(|i| l.fields.get(i).copied())
            .ok_or_else(|| format!("kind ({r}, {c}) declares no field {i}"))
    }

    fn allocation(&self, b: &Body<'a>, a: usize, z: u64) -> Result<(), String> {
        let alloc = self.alloc;
        let is_size = |o: &Op<'_>| matches!(o, Op::I32Const { value } if u64::try_from(*value) == Ok(z));
        let is_alloc = |o: &Op<'_>| matches!(o, Op::Call { function_index } if *function_index == alloc);
        if a >= 2 && is_size(&b.ops[a - 2]) && is_alloc(&b.ops[a - 1]) {
            return Ok(());
        }
        if a >= 4 && matches!(b.ops[a - 1], Op::End) && is_alloc(&b.ops[a - 2]) && is_size(&b.ops[a - 3]) && matches!(b.ops[a - 4], Op::Else) {
            let d = b.depth[a - 4];
            let s = (0..a - 4)
                .rev()
                .find(|&k| b.depth[k] + 1 == d && matches!(b.ops[k], Op::If { .. }))
                .ok_or("site: the inline allocation has no `if`")?;
            if !matches!(b.ops[s], Op::If { blockty: BlockType::Type(wasmparser::ValType::I32) }) {
                return Err("site: the inline allocation's `if` does not yield the block".into());
            }
            let writes_len = (s + 1..a - 5).any(|k| {
                is_size(&b.ops[k]) && matches!(b.ops[k + 1], Op::I32Store { memarg } if memarg.offset == 4)
            });
            if writes_len {
                return Ok(());
            }
            return Err("site: the inline allocation does not write the block's len".into());
        }
        Err(format!("site allocation: instructions {}..{} are not an allocation of {z} payload bytes", a.saturating_sub(2), a))
    }

    fn site(&self, r: u64, c: u64, a: At, stores: &[(u64, Option<At>)]) -> Result<usize, String> {
        let l = self.layout(r, c)?;
        let b = self.body(a)?;
        let (bl, tee) = match b.ops[a.op] {
            Op::LocalSet { local_index } => (local_index, false),
            Op::LocalTee { local_index } => (local_index, true),
            ref o => return Err(format!("site: anchored at {o:?}, not the block's local.set / local.tee")),
        };
        self.allocation(b, a.op, l.z)?;
        let blk = Block { a, bl, tee, d0: b.depth[a.op] };
        let mut last = a.op;
        let mut seen = std::collections::BTreeSet::new();
        for &(i, at) in stores {
            let at = at.ok_or_else(|| format!("site: store s{i} unlocated in a located site"))?;
            if at.func != a.func || at.op <= last {
                return Err(format!("site: store s{i} is not after the site and its earlier stores"));
            }
            self.site_store(b, &blk, (r, c, i), at.op)?;
            seen.insert(at.op);
            last = at.op;
        }
        blk.window(b, last, &seen)?;
        Ok(stores.len())
    }

    fn site_store(&self, b: &Body<'a>, blk: &Block, (r, c, i): (u64, u64, u64), k: usize) -> Result<(), String> {
        let (o, w) = self.field(r, c, i)?;
        let (sw, off) = store_width(&b.ops[k]).ok_or_else(|| format!("site: s{i} anchored at {:?}, not a store", b.ops[k]))?;
        if u64::from(sw) != w || off != PAYLOAD + o {
            return Err(format!("site: s{i} stores {sw} bytes at offset {off}, the layout says {w} at {}", PAYLOAD + o));
        }
        if b.depth[k] != blk.d0 {
            return Err(format!("site: s{i} is not at the site's control depth"));
        }
        let p = b.addr[k].ok_or_else(|| format!("site s{i}: the store's address has no known producer"))?;
        let by_block = (p > blk.a.op && blk.is_get(b, p)) || (blk.tee && p == blk.a.op);
        if !by_block {
            return Err(format!("site s{i}: the store's address comes from {:?}, not the block's local after the allocation", b.ops[p]));
        }
        if let Some(k) = (blk.a.op + 1..k).find(|&k| matches!(b.ops[k], Op::LocalSet { local_index } | Op::LocalTee { local_index } if local_index == blk.bl)) {
            return Err(format!("site s{i}: instruction {k} overwrites the block's local before the store"));
        }
        if is_variant(r) && i == 0 {
            let v = b.args[k].get(1).copied().flatten();
            if !v.is_some_and(|v| matches!(b.ops[v], Op::I32Const { value } if u64::try_from(value) == Ok(c))) {
                return Err(format!("site: the tag store does not store the case {c}"));
            }
        }
        Ok(())
    }

    fn access(&self, r: u64, c: u64, i: u64, at: At, flows: &mut Flows<'b, 'a>) -> Result<bool, String> {
        let (o, w) = self.field(r, c, i)?;
        let b = self.body(at)?;
        let op = &b.ops[at.op];
        let (aw, off) = load_width(op)
            .or_else(|| store_width(op).map(|(w, o)| (u64::from(w), o)))
            .ok_or_else(|| format!("a: anchored at {op:?}, not a load or store"))?;
        if aw != w || off != PAYLOAD + o {
            return Err(format!("a: {aw} bytes at offset {off}, the layout of ({r}, {c}) says field {i} is {w} at {}", PAYLOAD + o));
        }
        let n = self.layout(r, c)?.n;
        if !(is_variant(r) && n > 1 && i >= 1) {
            return Ok(false);
        }
        let flow = flows.entry(at.func).or_insert_with(|| Flow::new(b, Default::default()).with_readonly(self.ro.clone()).with_global_sets(self.sets.clone()));
        operands::case_guarded(flow, at.op, c).map_err(|e| format!("a: the case-{c} field read is not under its tag test: {e}"))?;
        Ok(true)
    }

    fn tag(&self, at: At) -> Result<(), String> {
        let b = self.body(at)?;
        match b.ops[at.op] {
            Op::I32Load { memarg } if memarg.offset == PAYLOAD => Ok(()),
            ref o => Err(format!("t: anchored at {o:?}, not the tag word's load")),
        }
    }
}

type Flows<'b, 'a> = std::collections::HashMap<usize, Flow<'b, 'a>>;

struct Block {
    a: At,
    bl: u32,
    tee: bool,
    d0: u32,
}

impl Block {
    fn is_get(&self, b: &Body<'_>, p: usize) -> bool {
        matches!(b.ops[p], Op::LocalGet { local_index } if local_index == self.bl)
    }

    fn window(&self, b: &Body<'_>, last: usize, seen: &std::collections::BTreeSet<usize>) -> Result<(), String> {
        let d0 = self.d0;
        for k in self.a.op + 1..last {
            if b.depth[k] < d0 || (b.depth[k] == d0 && matches!(b.ops[k], Op::End | Op::Else)) {
                return Err(format!("site: instruction {k} leaves the site's block"));
            }
            if branch_target(&b.ops[k], b.depth[k]).is_some_and(|t| t <= d0) {
                return Err(format!("site: instruction {k} ({:?}) branches out of the site's window", b.ops[k]));
            }
            if store_width(&b.ops[k]).is_none() || seen.contains(&k) {
                continue;
            }
            if b.addr[k].is_some_and(|p| self.is_get(b, p) || (self.tee && p == self.a.op)) {
                return Err(format!("site: instruction {k} stores into the block unrecorded"));
            }
        }
        Ok(())
    }
}

/// Check the fields witness `fields` against its anchors `anch`.
pub fn check_fields(bodies: &[Body<'_>], imports: u32, alloc: u32, fields: &str, anch: &str, rep: &mut Report) -> Result<(), String> {
    if fields.trim().is_empty() && anch.trim().is_empty() {
        return Ok(());
    }
    let (items, groups): (Vec<&str>, Vec<&str>) = (fields.split(';').collect(), anch.split(';').collect());
    if items.len() != groups.len() {
        return Err(format!("fields: {} items, {} anchor groups", items.len(), groups.len()));
    }
    let fx = Fx { bodies, alloc, ro: operands::readonly_calls(bodies, imports), sets: operands::global_sets(bodies, imports), layouts: read_layouts(&items)? };
    let mut flows: Flows<'_, '_> = std::collections::HashMap::new();
    for (k, (item, group)) in items.iter().zip(&groups).enumerate() {
        let t: Vec<&str> = item.split_whitespace().collect();
        let g: Vec<Option<At>> = group.split_whitespace().map(parse_at).collect::<Result<_, _>>()?;
        let what = |e: String| format!("fields item {k} `{item}`: {e}");
        let Some(head) = t.first() else {
            return Err(what("empty item".into()));
        };
        if head.starts_with('L') {
            if g.iter().any(Option::is_some) || g.len() != 1 {
                return Err(what("a layout carries one `-` anchor".into()));
            }
            continue;
        }
        if g.iter().all(Option::is_none) {
            return Err(what("carries no anchor".into()));
        }
        fx.item(&t, &g, &mut flows, rep).map_err(what)?;
    }
    Ok(())
}

fn read_layouts(items: &[&str]) -> Result<BTreeMap<(u64, u64), Layout>, String> {
    let mut layouts = BTreeMap::new();
    for item in items {
        let t: Vec<&str> = item.split_whitespace().collect();
        if !t.first().is_some_and(|x| x.starts_with('L')) {
            continue;
        }
        let what = |e: String| format!("fields layout `{item}`: {e}");
        if t.len() < 4 || !(t.len() - 4).is_multiple_of(2) {
            return Err(what("not `L R c C n N z S (o O w W)*`".into()));
        }
        let (r, c, n, z) = (num(t[0], 'L').map_err(what)?, num(t[1], 'c').map_err(what)?, num(t[2], 'n').map_err(what)?, num(t[3], 'z').map_err(what)?);
        let mut fs = Vec::new();
        for p in t[4..].chunks(2) {
            fs.push((num(p[0], 'o').map_err(what)?, num(p[1], 'w').map_err(what)?));
        }
        if layouts.insert((r, c), Layout { n, z, fields: fs }).is_some() {
            return Err(what("a second layout for the kind".into()));
        }
    }
    Ok(layouts)
}

impl<'b, 'a> Fx<'b, 'a> {
    fn item(&self, t: &[&str], g: &[Option<At>], flows: &mut Flows<'b, 'a>, rep: &mut Report) -> Result<(), String> {
        match t[0].chars().next() {
            Some('k') => {
                let (r, c) = (num(t[0], 'k')?, num(t.get(1).copied().unwrap_or(""), 'c')?);
                let stores: Vec<u64> = t[2..].iter().map(|x| num(x, 's')).collect::<Result<_, _>>()?;
                if g.len() != 1 + stores.len() {
                    return Err(format!("{} anchors for {} events", g.len(), 1 + stores.len()));
                }
                let a = g[0].ok_or_else(|| "unlocated site".to_string())?;
                let paired: Vec<(u64, Option<At>)> = stores.iter().enumerate().map(|(j, &i)| (i, g[j + 1])).collect();
                rep.field_stores += self.site(r, c, a, &paired)?;
                rep.field_sites += 1;
            }
            Some('a') => {
                if t.len() != 3 || g.len() != 1 {
                    return Err("an access is `a R c C f I`, with one anchor".into());
                }
                let (r, c, i) = (num(t[0], 'a')?, num(t[1], 'c')?, num(t[2], 'f')?);
                let at = g[0].ok_or_else(|| "unlocated access".to_string())?;
                if self.access(r, c, i, at, flows)? {
                    rep.field_guarded += 1;
                }
                rep.field_accesses += 1;
            }
            Some('t') => {
                if t.len() != 1 || g.len() != 1 {
                    return Err("a tag read is `t R`, with one anchor".into());
                }
                let r = num(t[0], 't')?;
                if !self.layouts.keys().any(|&(x, _)| x == r) {
                    return Err("no layout of the representation".into());
                }
                self.tag(g[0].ok_or_else(|| "unlocated tag read".to_string())?)?;
                rep.field_tags += 1;
            }
            _ => return Err("unknown item".into()),
        }
        Ok(())
    }
}
