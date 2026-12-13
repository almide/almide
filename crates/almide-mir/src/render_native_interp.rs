use crate::{CallArg, Init, MirFunction, Op, ValueId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    Lit(String),
    Int(ValueId),
    Bool(ValueId),
    Float(ValueId),
    Str(ValueId),
}

#[derive(Default)]
pub(crate) struct Chains {
    pub skip: BTreeSet<usize>,
    pub finals: BTreeMap<usize, (ValueId, Vec<Piece>)>,
}

fn concat_of(op: &Op) -> Option<(ValueId, ValueId, ValueId)> {
    match op {
        Op::CallFn { dst: Some(d), name, args, .. } if name == "__str_concat" => match args.as_slice() {
            [CallArg::Handle(a), CallArg::Handle(b)] => Some((*d, *a, *b)),
            _ => None,
        },
        _ => None,
    }
}

fn occurrences(ops: &[Op]) -> BTreeMap<ValueId, Vec<usize>> {
    let mut occurs: BTreeMap<ValueId, Vec<usize>> = BTreeMap::new();
    let mut vals = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if crate::render_native_move::bookkeeping(op) {
            continue;
        }
        vals.clear();
        crate::mir_ops::op_values(op, &mut vals);
        for v in &vals {
            let at = occurs.entry(*v).or_default();
            if at.last() != Some(&i) {
                at.push(i);
            }
        }
    }
    occurs
}

struct ChainScan<'a> {
    func: &'a MirFunction,
    ops: &'a [Op],
    occurs: BTreeMap<ValueId, Vec<usize>>,
    concats: BTreeMap<usize, (ValueId, ValueId, ValueId)>,
}

impl ChainScan<'_> {
    fn def_at(&self, v: ValueId) -> Option<usize> {
        self.occurs.get(&v).and_then(|a| a.first().copied())
    }

    fn rebound(&self, v: ValueId, from: usize, to: usize) -> bool {
        self.ops[from..=to].iter().any(|o| matches!(o, Op::SetLocal { local, .. } if *local == v))
    }

    fn inner(&self, d: ValueId) -> Option<usize> {
        let at = self.occurs.get(&d)?;
        let [def, next] = at.as_slice() else { return None };
        let (_, a, b) = self.concats.get(next)?;
        (self.concats.contains_key(def) && *a == d && *b != d && self.func.ret != Some(d)).then_some(*next)
    }

    fn walk_back(&self, last: usize) -> (Vec<usize>, Vec<(usize, ValueId)>) {
        let mut steps = vec![last];
        let mut pieces: Vec<(usize, ValueId)> = Vec::new();
        let mut at = last;
        loop {
            let (_, a, b) = self.concats[&at];
            pieces.push((at, b));
            match self.def_at(a).filter(|d| self.concats.contains_key(d) && self.inner(a) == Some(at)) {
                Some(prev) => {
                    steps.push(prev);
                    at = prev;
                }
                None => {
                    pieces.push((at, a));
                    break;
                }
            }
        }
        pieces.reverse();
        (steps, pieces)
    }

    fn render_pieces(&self, pieces: &[(usize, ValueId)], last: usize, skip: &mut Vec<usize>) -> Option<Vec<Piece>> {
        let mut rendered = Vec::with_capacity(pieces.len());
        for &(step, p) in pieces {
            match self.render_piece(step, p, last, skip)? {
                Piece::Lit(s) if s.is_empty() => {}
                piece => rendered.push(piece),
            }
        }
        Some(rendered)
    }

    fn render_piece(&self, step: usize, p: ValueId, last: usize, skip: &mut Vec<usize>) -> Option<Piece> {
        let ops = self.ops;
        let uses = self.occurs.get(&p).map(Vec::as_slice).unwrap_or(&[]);
        let def = self.def_at(p);
        let temp = uses.iter().all(|u| Some(*u) == def || *u == step);
        match def.map(|d| &ops[d]) {
            Some(Op::Alloc { init: Init::Str(s), .. }) if temp => {
                skip.push(def.expect("defined"));
                Some(Piece::Lit(s.clone()))
            }
            Some(Op::CallFn { name, args, .. })
                if temp
                    && crate::native_floor::declared_scalar_text(name).is_some()
                    && matches!(args.as_slice(), [CallArg::Scalar(_)]) =>
            {
                let [CallArg::Scalar(n)] = args.as_slice() else { unreachable!() };
                if self.rebound(*n, def.expect("defined"), last) {
                    return None;
                }
                skip.push(def.expect("defined"));
                Some(match crate::native_floor::declared_scalar_text(name) {
                    Some(crate::native_floor::ScalarText::Bool) => Piece::Bool(*n),
                    Some(crate::native_floor::ScalarText::Float) => Piece::Float(*n),
                    _ => Piece::Int(*n),
                })
            }
            _ => {
                if uses.iter().any(|u| Some(*u) != def && *u > step && *u <= last) || self.rebound(p, step, last) {
                    return None;
                }
                Some(Piece::Str(p))
            }
        }
    }
}

pub(crate) fn chains(func: &MirFunction) -> Chains {
    let ops = &func.ops;
    let concats: BTreeMap<usize, (ValueId, ValueId, ValueId)> =
        ops.iter().enumerate().filter_map(|(i, o)| concat_of(o).map(|c| (i, c))).collect();
    let scan = ChainScan { func, ops, occurs: occurrences(ops), concats };
    let mut out = Chains::default();
    for (&last, &(dst, _, _)) in &scan.concats {
        if scan.inner(dst).is_some() || crate::render_native_append::self_append_window(func, last).is_some() {
            continue;
        }
        let (steps, pieces) = scan.walk_back(last);
        let mut skip: Vec<usize> = steps[1..].to_vec();
        let Some(rendered) = scan.render_pieces(&pieces, last, &mut skip) else { continue };
        if steps.len() < 2 && printed_by(func, last, dst).is_none() {
            continue;
        }
        out.skip.extend(skip);
        out.finals.insert(last, (dst, rendered));
    }
    out
}

pub(crate) fn render_final(dst: ValueId, pieces: &[Piece], tys: &BTreeMap<ValueId, crate::render_native::NTy>) -> Result<String, crate::lower::LowerError> {
    render_final_opt(dst, pieces, tys).ok_or_else(|| crate::render_native::wall("native: a concatenation chain over a piece that is not a string or an Int"))
}

pub(crate) fn prints_line(op: &Op, v: ValueId) -> Option<bool> {
    match op {
        Op::Call { func: crate::RtFn::PrintStr, args, dst: None, .. } => {
            matches!(args.as_slice(), [CallArg::Handle(h)] if *h == v).then_some(false)
        }
        Op::CallFn { dst: None, name, args, .. } if name == "eprintln" => {
            matches!(args.as_slice(), [CallArg::Handle(h)] if *h == v).then_some(true)
        }
        _ => None,
    }
}

pub(crate) fn printed_by(func: &MirFunction, at: usize, dst: ValueId) -> Option<(usize, bool)> {
    let ops = &func.ops;
    let j = (at + 1..ops.len()).find(|&j| !crate::render_native_move::bookkeeping(&ops[j]))?;
    let sink = prints_line(&ops[j], dst);
    let prints = sink.is_some();
    let mut vals = Vec::new();
    let other_use = ops.iter().enumerate().any(|(k, op)| {
        if k == at || k == j || crate::render_native_move::bookkeeping(op) {
            return false;
        }
        vals.clear();
        crate::mir_ops::op_values(op, &mut vals);
        vals.contains(&dst)
    });
    (prints && !other_use && func.ret != Some(dst)).then(|| (j, sink == Some(true)))
}

pub(crate) fn render_print(pieces: &[Piece], tys: &BTreeMap<ValueId, crate::render_native::NTy>, stderr: bool) -> Option<String> {
    let (template, args) = fmt_parts(pieces, tys)?;
    let line = if stderr { "rt_eprintln_fmt" } else { "rt_println_fmt" };
    Some(format!("{line}(format_args!(\"{template}\"{args}));"))
}

pub(crate) fn push_pieces(pieces: &[Piece], tys: &BTreeMap<ValueId, crate::render_native::NTy>) -> Option<String> {
    use crate::render_native::NTy;
    (!pieces.is_empty()).then_some(())?;
    let mut lens = Vec::new();
    let mut pushes = Vec::new();
    let mut texts = Vec::new();
    for p in pieces {
        let arg = match p {
            Piece::Int(_) | Piece::Bool(_) | Piece::Float(_) => {
                let (template, args) = fmt_parts(std::slice::from_ref(p), tys)?;
                let t = format!("__t{}", texts.len());
                texts.push(format!("let {t} = AlmideString::from_fmt(format_args!(\"{template}\"{args}));"));
                lens.push(format!("{t}.len()"));
                format!("{t}.as_str()")
            }
            Piece::Lit(s) => {
                lens.push(s.len().to_string());
                format!("\"{}\"", almide_base::rust_lit::escape_rust_str(s))
            }
            Piece::Str(v) => {
                let code = crate::render_native::var(*v);
                let owned = tys.get(v).copied().filter(|t| matches!(t, NTy::Str | NTy::StrRef))? == NTy::Str;
                lens.push(format!("{code}.len()"));
                if owned { format!("{code}.as_str()") } else { code }
            }
        };
        pushes.push(format!("__u.push_str({arg});"));
    }
    let extra = lens.join(" + ");
    let texts = texts.iter().map(|t| format!("{t} ")).collect::<String>();
    Some(format!("{{ {texts}let __extra = {extra}; let mut __u = __head.unique_with(__extra); __u.reserve(__extra); {} }}", pushes.join(" ")))
}

fn render_final_opt(dst: ValueId, pieces: &[Piece], tys: &BTreeMap<ValueId, crate::render_native::NTy>) -> Option<String> {
    use crate::render_native::NTy;
    if pieces.iter().all(|p| matches!(p, Piece::Lit(_) | Piece::Str(_))) {
        let parts = pieces
            .iter()
            .map(|p| match p {
                Piece::Lit(s) => Some(format!("\"{}\"", almide_base::rust_lit::escape_rust_str(s))),
                Piece::Str(v) => {
                    let t = *tys.get(v)?;
                    let code = crate::render_native::var(*v);
                    match t {
                        NTy::Str => Some(crate::render_native::as_str_arg(&code, t).strip_prefix('&').map_or_else(
                            || crate::render_native::as_str_arg(&code, t),
                            |c| format!("{c}.as_str()"),
                        )),
                        NTy::StrRef => Some(code),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect::<Option<Vec<String>>>()?;
        return Some(format!(
            "let mut {}: AlmideString = AlmideString::join::<&str>(&[{}], \"\");",
            crate::render_native::var(dst),
            parts.join(", ")
        ));
    }
    let (template, args) = fmt_parts(pieces, tys)?;
    Some(format!("let mut {}: AlmideString = AlmideString::from_fmt(format_args!(\"{template}\"{args}));", crate::render_native::var(dst)))
}

fn fmt_parts(pieces: &[Piece], tys: &BTreeMap<ValueId, crate::render_native::NTy>) -> Option<(String, String)> {
    use crate::render_native::{var, NTy};
    let mut template = String::new();
    let mut args = Vec::new();
    for p in pieces {
        match p {
            Piece::Lit(s) => template.push_str(&almide_base::rust_lit::escape_rust_fmt_str(s)),
            Piece::Int(n) => {
                if tys.get(n) != Some(&NTy::I64) {
                    return None;
                }
                template.push_str("{}");
                args.push(format!("crate::almide_str_block::AlmideIntText({})", var(*n)));
            }
            Piece::Bool(n) => {
                if tys.get(n) != Some(&NTy::I64) {
                    return None;
                }
                template.push_str("{}");
                args.push(format!("if {} != 0 {{ \"true\" }} else {{ \"false\" }}", var(*n)));
            }
            Piece::Float(n) => {
                template.push_str("{}");
                args.push(float_arg(*n, tys)?);
            }
            Piece::Str(v) => {
                let t = *tys.get(v)?;
                if !matches!(t, NTy::Str | NTy::StrRef) {
                    return None;
                }
                template.push_str("{}");
                args.push(crate::render_native::as_str_arg(&var(*v), t));
            }
        }
    }
    let args = if args.is_empty() { String::new() } else { format!(", {}", args.join(", ")) };
    Some((template, args))
}

pub(crate) fn float_arg(n: ValueId, tys: &BTreeMap<ValueId, crate::render_native::NTy>) -> Option<String> {
    use crate::render_native::{var, NTy};
    let v = var(n);
    match tys.get(&n)? {
        NTy::F64 => Some(format!("{{ {v} }}")),
        t => (*t == NTy::I64).then(|| format!("f64::from_bits({v} as u64)")),
    }
}

pub(crate) fn printed_scalars(func: &MirFunction) -> (BTreeSet<usize>, BTreeMap<usize, (ValueId, bool, bool)>) {
    let ops = &func.ops;
    let mut occurs: BTreeMap<ValueId, Vec<usize>> = BTreeMap::new();
    let mut vals = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if crate::render_native_move::bookkeeping(op) {
            continue;
        }
        vals.clear();
        crate::mir_ops::op_values(op, &mut vals);
        for v in &vals {
            occurs.entry(*v).or_default().push(i);
        }
    }
    let mut skip = BTreeSet::new();
    let mut prints = BTreeMap::new();
    for (j, op) in ops.iter().enumerate() {
        let (Op::Call { args, .. } | Op::CallFn { args, .. }) = op else { continue };
        let [CallArg::Handle(v)] = args.as_slice() else { continue };
        let Some(stderr) = prints_line(op, *v) else { continue };
        let Some(at) = occurs.get(v) else { continue };
        let [d, p] = at.as_slice() else { continue };
        if *p != j || func.ret == Some(*v) {
            continue;
        }
        let Op::CallFn { dst: Some(dv), name, args: dargs, .. } = &ops[*d] else { continue };
        let [CallArg::Scalar(n)] = dargs.as_slice() else { continue };
        let text = crate::native_floor::declared_scalar_text(name);
        let is_bool = text == Some(crate::native_floor::ScalarText::Bool);
        if dv != v || text.is_none() || text == Some(crate::native_floor::ScalarText::Float) {
            continue;
        }
        let between = &ops[*d..=j];
        let rebound = between.iter().any(|o| matches!(o, Op::SetLocal { local, .. } if local == n));
        let crosses = between.iter().any(|o| {
            matches!(o, Op::IfThen { .. } | Op::Else { .. } | Op::EndIf { .. } | Op::LoopStart | Op::LoopEnd | Op::LoopBreakUnless { .. } | Op::Return { .. })
        });
        if !rebound && !crosses {
            skip.insert(*d);
            prints.insert(j, (*n, is_bool, stderr));
        }
    }
    (skip, prints)
}
