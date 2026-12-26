pub(crate) fn render_float_bin(
    op: &crate::FBinOp,
    d: &ValueId,
    args: &[ValueId],
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    use crate::FBinOp;
    let sym = match op {
        FBinOp::Add => "+",
        FBinOp::Sub => "-",
        FBinOp::Mul => "*",
        FBinOp::Div => "/",
        FBinOp::Min | FBinOp::Max | FBinOp::CopySign => {
            return Err(wall(format!(
                "native: float op {op:?} — outside the rung subset (NaN semantics)"
            )))
        }
    };
    let a = as_f64_arg(&var(args[0]), *tys.get(&args[0]).ok_or_else(|| wall("native: float arg untyped"))?)?;
    let b = as_f64_arg(&var(args[1]), *tys.get(&args[1]).ok_or_else(|| wall("native: float arg untyped"))?)?;
    tys.insert(*d, NTy::F64);
    line!("let mut {}: f64 = {a} {sym} {b};", var(*d));
    Ok(())
}

pub(crate) fn render_float_un(
    op: &crate::FUnOp,
    d: &ValueId,
    args: &[ValueId],
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    use crate::FUnOp;
    let a = as_f64_arg(&var(args[0]), *tys.get(&args[0]).ok_or_else(|| wall("native: float arg untyped"))?)?;
    let expr = match op {
        FUnOp::Neg => format!("-({a})"),
        FUnOp::Abs => format!("({a}).abs()"),
        FUnOp::Sqrt => format!("({a}).sqrt()"),
        FUnOp::Floor => format!("({a}).floor()"),
        FUnOp::Ceil => format!("({a}).ceil()"),
        FUnOp::Nearest => format!("({a}).round_ties_even()"),
    };
    tys.insert(*d, NTy::F64);
    line!("let mut {}: f64 = {expr};", var(*d));
    Ok(())
}

pub(crate) fn render_float_cmp(
    op: &crate::FCmpOp,
    d: &ValueId,
    args: &[ValueId],
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    use crate::FCmpOp;
    let sym = match op {
        FCmpOp::Lt => "<",
        FCmpOp::Le => "<=",
        FCmpOp::Gt => ">",
        FCmpOp::Ge => ">=",
        FCmpOp::Eq => "==",
        FCmpOp::Ne => "!=",
    };
    let a = as_f64_arg(&var(args[0]), *tys.get(&args[0]).ok_or_else(|| wall("native: float arg untyped"))?)?;
    let b = as_f64_arg(&var(args[1]), *tys.get(&args[1]).ok_or_else(|| wall("native: float arg untyped"))?)?;
    tys.insert(*d, NTy::I64);
    line!("{}", crate::render_native_cond::bind(*d, &format!("{a} {sym} {b}")));
    Ok(())
}

fn render_call_witness(
    dst: &Option<ValueId>,
    func: &crate::RtFn,
    args: &Vec<CallArg>,
    sink: OpSink<'_>,
) -> Result<(), LowerError> {
    let OpSink { tys, out, indent, used_shims } = sink;
    let tys: &BTreeMap<ValueId, NTy> = tys;
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    use crate::RtFn;
    match (func, args.as_slice()) {
        (RtFn::PrintStr, [a]) => {
            let (code, t) = call_arg(a, tys)?;
            if !t.is_stringy() {
                return Err(wall("native: print_str of a non-String"));
            }
            used_shims.push(shim("print_str").expect("\"print_str\" is a literal shim() match arm, always Some").2);
            line!("rt_print_str({});", as_str_arg(&code, t));
        }
        other => {
            return Err(wall(format!(
                "native: runtime call {other:?} — outside the rung subset"
            )))
        }
    }
    if dst.is_some() {
        return Err(wall("native: print with a result — outside the rung subset"));
    }
    Ok(())
}

fn render_if_then(
    cond: &ValueId,
    dst: &Option<ValueId>,
    tys: &BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: &mut usize,
    if_stack: &mut Vec<Option<IfJoin>>,
) {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..*indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    if let Some(d) = dst {
        let marker = format!("//__JOIN_{}__", var(*d));
        line!("{marker}");
        if_stack.push(Some((marker, *d, KnownValues::at_arm(*d, false, tys))));
    } else {
        if_stack.push(None);
    }
    line!("if {} {{", crate::render_native_cond::truthy(*cond));
    *indent += 1;
}

fn render_first_join_value(
    v: ValueId, marker: &str, d: &ValueId,
    known: &KnownValues,
    borrows: &std::collections::BTreeSet<ValueId>,
    tys: &mut BTreeMap<ValueId, NTy>, out: &mut String, indent: usize,
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
        let t = *tys.get(&v).ok_or_else(|| wall("native: if-value yield untyped"))?;
        let arm_own = !known.contains(&v);
        let (decl, join_t, rhs) = match t {
            NTy::Never => return Err(wall("native: an uninhabited value cannot choose a join type")),
            NTy::F32 | NTy::Bool => return Err(wall("native: a boundary-only scalar kind cannot choose a join type")),
            NTy::VecRef | NTy::StrRef if borrows.contains(d) => (
                format!("let {}: {};", var(*d), if t == NTy::VecRef { "&[i64]" } else { "&str" }),
                t,
                var(v),
            ),
            NTy::RecRef(i) if borrows.contains(d) => (
                format!("let {}: &{};", var(*d), crate::render_native_rec::struct_name(i)),
                t,
                var(v),
            ),
            NTy::I64 => (
                format!("let mut {}: i64 = 0;", var(*d)),
                NTy::I64,
                var(v),
            ),
            NTy::Str => (
                format!("let mut {}: AlmideString;", var(*d)),
                NTy::Str,
                format!("{}.clone()", var(v)),
            ),
            NTy::StrRef => (
                format!("let mut {}: AlmideString;", var(*d)),
                NTy::Str,
                format!("AlmideString::from({})", var(v)),
            ),
            NTy::Vec => (
                format!("let mut {}: AlmideList<i64>;", var(*d)),
                NTy::Vec,
                format!("{}.clone()", var(v)),
            ),
            NTy::VecRef => (
                format!("let mut {}: AlmideList<i64>;", var(*d)),
                NTy::Vec,
                crate::render_native_addr::owned_list(&var(v)),
            ),
            NTy::F64 => (
                format!("let mut {}: f64 = 0.0;", var(*d)),
                NTy::F64,
                var(v),
            ),
            NTy::Res => (
                format!("let mut {}: Result<i64, AlmideString>;", var(*d)),
                NTy::Res,
                format!("{}.clone()", var(v)),
            ),
            NTy::VecStr | NTy::VecStrRef => (
                format!("let mut {}: AlmideList<AlmideString>;", var(*d)),
                NTy::VecStr,
                if t == NTy::VecStr { format!("{}.clone()", var(v)) } else { crate::render_native_addr::owned_list(&var(v)) },
            ),
            NTy::Rec(i) | NTy::RecRef(i) => (
                format!("let mut {}: {};", var(*d), crate::render_native_rec::struct_name(i)),
                NTy::Rec(i),
                format!("{}.clone()", var(v)),
            ),
            NTy::Opt => (
                format!("let mut {}: Option<i64> = None;", var(*d)),
                NTy::Opt,
                var(v),
            ),
            NTy::ResStr => (
                format!("let mut {}: Result<AlmideString, AlmideString>;", var(*d)),
                NTy::ResStr,
                format!("{}.clone()", var(v)),
            ),
        };
        if let Some(at) = out.rfind(&format!("{marker}\n")) {
            out.replace_range(at..at + marker.len(), &decl);
            if decl.starts_with("let mut ") {
                JOIN_DECLS.with(|m| m.borrow_mut().insert(*d));
            }
        }
        tys.insert(*d, join_t);
        line!("{} = {};", var(*d), join_rhs(v, t, arm_own, rhs));
    Ok(())
}

fn render_else(
    val: &Option<ValueId>,
    aborts: bool,
    borrows: &std::collections::BTreeSet<ValueId>,
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: &mut usize,
    if_stack: &mut [Option<IfJoin>],
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..*indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    if let Some(Some((marker, d, known))) = if_stack.last_mut() {
        if let Some(v) = *val {
            render_first_join_value(v, marker, d, known, borrows, tys, out, *indent)?;
        } else if !aborts {
            return Err(wall("native: if-value arm without a yield or proven abort"));
        }
        *known = KnownValues::at_arm(*d, true, tys);
    }
    *indent -= 1;
    line!("}} else {{");
    *indent += 1;
    Ok(())
}

fn render_end_if(
    val: &Option<ValueId>,
    aborts: bool,
    borrows: &std::collections::BTreeSet<ValueId>,
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: &mut usize,
    if_stack: &mut Vec<Option<IfJoin>>,
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..*indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    let top = if_stack.pop().ok_or_else(|| wall("native: EndIf without IfThen"))?;
    if let Some((marker, d, known)) = top {
        if val.is_none() && aborts && tys.contains_key(&d) {
            *indent -= 1;
            line!("}}");
            return Ok(());
        }
        let v = val.ok_or_else(|| wall("native: if-value arm without a yield"))?;
        if !tys.contains_key(&d) {
            render_first_join_value(v, &marker, &d, &known, borrows, tys, out, *indent)?;
            *indent -= 1;
            line!("}}");
            return Ok(());
        }
        let t = *tys.get(&v).ok_or_else(|| wall("native: if-value yield untyped"))?;
        let join_t = *tys.get(&d).ok_or_else(|| wall("native: if-value join untyped"))?;
        if borrows.contains(&d) && matches!(join_t, NTy::VecRef | NTy::StrRef | NTy::RecRef(_)) {
            if let (NTy::Rec(i), NTy::RecRef(j)) = (t, join_t) {
                if i == j && hoist_arm_slot(out, d, v, i) {
                    line!("{} = &{};", var(d), var(v));
                    *indent -= 1;
                    line!("}}");
                    return Ok(());
                }
            }
            if t != join_t {
                return Err(wall("native: borrow-join arms disagree on type"));
            }
            line!("{} = {};", var(d), var(v));
            *indent -= 1;
            line!("}}");
            return Ok(());
        }
        let rhs = end_if_copy_rhs(v, t);
        if let Some(recode) = crate::native_value_repr::scalar_recode(&var(v), t, join_t) {
            line!("{} = {};", var(d), recode);
            *indent -= 1;
            line!("}}");
            return Ok(());
        }
        let arm_t = crate::render_native::owned_nty(t);
        if arm_t != join_t && !(crate::render_native::owned_nty(join_t) == join_t
            && crate::native_value_repr::same_owned(arm_t, join_t)) {
            return Err(wall(format!("native: if-value arms disagree on type ({join_t:?} vs {arm_t:?})")));
        }
        line!("{} = {};", var(d), join_rhs(v, t, !known.contains(&v), rhs));
    }
    *indent -= 1;
    line!("}}");
    Ok(())
}

fn hoist_arm_slot(out: &mut String, d: ValueId, v: ValueId, i: u16) -> bool {
    let ty = crate::render_native_rec::struct_name(i);
    let decl = format!("let {}: &{ty};", var(d));
    let def = format!("let mut {}: {ty} = ", var(v));
    let (Some(at), Some(def_at)) = (out.find(&decl), out.find(&def)) else { return false };
    if def_at < at || out.matches(&def).count() != 1 {
        return false;
    }
    out.replace_range(def_at..def_at + def.len(), &format!("{} = ", var(v)));
    let end = at + decl.len();
    let pad: String = out[..at].rsplit('\n').next().unwrap_or("").chars().take_while(|c| *c == ' ').collect();
    out.insert_str(end, &format!("\n{pad}let mut {}: {ty};", var(v)));
    true
}

fn end_if_copy_rhs(v: ValueId, t: NTy) -> String {
    match t {
        NTy::Never => format!("match {} {{}}", var(v)),
        NTy::I64 | NTy::F32 | NTy::Bool | NTy::F64 => var(v),
        NTy::Str => format!("{}.clone()", var(v)),
        NTy::StrRef => format!("AlmideString::from({})", var(v)),
        NTy::Vec => format!("{}.clone()", var(v)),
        NTy::VecRef => crate::render_native_addr::owned_list(&var(v)),
        NTy::Res => format!("{}.clone()", var(v)),
        NTy::VecStr => format!("{}.clone()", var(v)),
        NTy::VecStrRef => crate::render_native_addr::owned_list(&var(v)),
        NTy::Rec(_) | NTy::RecRef(_) => format!("{}.clone()", var(v)),
        NTy::Opt => var(v),
        NTy::ResStr => format!("{}.clone()", var(v)),
    }
}

pub(crate) type IfJoin = (String, ValueId, KnownValues);

/// Which values were typed when an arm began. Only the value the arm yields is ever asked about,
/// so where that value is known ahead its answer is all that is kept.
pub(crate) enum KnownValues {
    Yield(ValueId, bool),
    All(Vec<ValueId>),
}

type ArmYields = BTreeMap<ValueId, (Option<ValueId>, Option<ValueId>)>;

thread_local! {
    static ARM_YIELDS: std::cell::RefCell<ArmYields> = const { std::cell::RefCell::new(BTreeMap::new()) };
    static JOIN_DECLS: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// Reads off, per joined branch, the value each arm yields; a join two branches share is left out.
pub(crate) fn begin_joins(func: &crate::MirFunction) {
    let mut yields = ArmYields::new();
    let mut shared = Vec::new();
    let mut stack: Vec<Option<(ValueId, Option<ValueId>)>> = Vec::new();
    for op in &func.ops {
        match op {
            Op::IfThen { dst, .. } => stack.push(dst.map(|d| (d, None))),
            Op::Else { val } => {
                if let Some(Some((_, then))) = stack.last_mut() {
                    *then = *val;
                }
            }
            Op::EndIf { val } => {
                if let Some(Some((d, then))) = stack.pop() {
                    if yields.insert(d, (then, *val)).is_some() {
                        shared.push(d);
                    }
                }
            }
            _ => {}
        }
    }
    shared.iter().for_each(|d| {
        yields.remove(d);
    });
    ARM_YIELDS.with(|m| *m.borrow_mut() = yields);
    JOIN_DECLS.with(|m| m.borrow_mut().clear());
}

pub(crate) fn joined_decl(v: ValueId) -> bool {
    JOIN_DECLS.with(|m| m.borrow().contains(&v))
}

impl KnownValues {
    fn at_arm(d: ValueId, in_else: bool, tys: &BTreeMap<ValueId, NTy>) -> KnownValues {
        let yielded = ARM_YIELDS.with(|m| m.borrow().get(&d).and_then(|(t, e)| if in_else { *e } else { t.or(*e) }));
        match yielded {
            Some(v) => KnownValues::Yield(v, tys.contains_key(&v)),
            None => KnownValues::All(tys.keys().copied().collect()),
        }
    }

    fn contains(&self, v: &ValueId) -> bool {
        match self {
            KnownValues::Yield(y, known) => {
                assert_eq!(y, v, "an arm yields the value its branch was read to yield");
                *known
            }
            KnownValues::All(vs) => vs.binary_search(v).is_ok(),
        }
    }
}

fn join_rhs(v: ValueId, t: NTy, arm_own: bool, copy: String) -> String {
    match t {
        NTy::Str | NTy::Vec | NTy::Res | NTy::ResStr | NTy::VecStr | NTy::Rec(_) if arm_own => var(v),
        _ => copy,
    }
}

pub(crate) fn call_arg(a: &CallArg, tys: &BTreeMap<ValueId, NTy>) -> Result<(String, NTy), LowerError> {
    match a {
        CallArg::Handle(v) | CallArg::Scalar(v) => {
            let t = *tys.get(v).ok_or_else(|| wall("native: call arg untyped"))?;
            if crate::render_native_borrow_read::borrowed_option(*v) {
                return Ok((format!("{}.cloned()", var(*v)), t));
            }
            Ok((var(*v), t))
        }
        CallArg::Imm(n) => Ok((format!("{n}i64"), NTy::I64)),
        other => Err(wall(format!("native: call arg {other:?} — outside the rung subset"))),
    }
}

pub(crate) fn scalar_bits(v: ValueId, tys: &BTreeMap<ValueId, NTy>) -> Result<String, LowerError> {
    match tys.get(&v) {
        Some(NTy::I64) => Ok(var(v)),
        Some(NTy::F64) => Ok(format!("({}.to_bits() as i64)", var(v))),
        other => Err(wall(format!("native: scalar bits of {other:?}"))),
    }
}

pub(crate) fn render_int_binop(
    op: &IntOp,
    a: ValueId,
    b: ValueId,
    tys: &BTreeMap<ValueId, NTy>,
    used_shims: &mut Vec<&'static str>,
) -> Result<String, LowerError> {
    let (l, r) = (scalar_bits(a, tys)?, scalar_bits(b, tys)?);
    Ok(match op {
        IntOp::Add => format!("{l}.wrapping_add({r})"),
        IntOp::Sub => format!("{l}.wrapping_sub({r})"),
        IntOp::Mul => format!("{l}.wrapping_mul({r})"),
        IntOp::Div | IntOp::Mod | IntOp::DivU | IntOp::ModU => checked_int_binop(op, b, &l, &r, used_shims),
        IntOp::And => format!("({l} & {r})"),
        IntOp::Or => format!("({l} | {r})"),
        IntOp::Xor => format!("({l} ^ {r})"),
        IntOp::Shl => format!("{l}.wrapping_shl({r} as u32)"),
        IntOp::Shr => format!("{l}.wrapping_shr({r} as u32)"),
        IntOp::ShrU => format!("((({l} as u64).wrapping_shr({r} as u32)) as i64)"),
        IntOp::LtU => format!("(({l} as u64) < ({r} as u64)) as i64"),
        IntOp::LeU => format!("(({l} as u64) <= ({r} as u64)) as i64"),
        IntOp::GtU => format!("(({l} as u64) > ({r} as u64)) as i64"),
        IntOp::GeU => format!("(({l} as u64) >= ({r} as u64)) as i64"),
        _ => return Err(wall("native: a signed comparison reached the arithmetic render")),
    })
}

fn checked_int_binop(op: &IntOp, b: ValueId, l: &str, r: &str, used_shims: &mut Vec<&'static str>) -> String {
    match op {
        IntOp::Div => {
            used_shims.push(shim("__chk_div").expect("\"__chk_div\" is a literal shim() match arm, always Some").2);
            format!("rt_chk_div({l}, {r})")
        }
        IntOp::Mod if literal_rem_divisor(b).is_some() => {
            used_shims.push(rem_const_shim());
            format!("almide_rem_const::<{}>({l})", literal_rem_divisor(b).unwrap_or_default())
        }
        IntOp::Mod => {
            used_shims.push(shim("__chk_mod").expect("\"__chk_mod\" is a literal shim() match arm, always Some").2);
            format!("rt_chk_mod({l}, {r})")
        }
        IntOp::DivU => {
            used_shims.push(shim("__chk_div_u").expect("\"__chk_div_u\" is a literal shim() match arm, always Some").2);
            format!("rt_chk_div_u({l}, {r})")
        }
        _ => {
            used_shims.push(shim("__chk_mod_u").expect("\"__chk_mod_u\" is a literal shim() match arm, always Some").2);
            format!("rt_chk_mod_u({l}, {r})")
        }
    }
}

pub(crate) fn cmp_int_expr(op: &IntOp, l: &str, r: &str) -> Option<String> {
    Some(match op {
        IntOp::Eq => format!("{l} == {r}"),
        IntOp::Ne => format!("{l} != {r}"),
        IntOp::Lt => format!("{l} < {r}"),
        IntOp::Le => format!("{l} <= {r}"),
        IntOp::Gt => format!("{l} > {r}"),
        IntOp::Ge => format!("{l} >= {r}"),
        _ => return None,
    })
}

pub(crate) fn mangle(name: &str) -> String {
    format!("almd_{}", name.replace(['.', '$'], "_"))
}

fn op_name(op: &Op) -> String {
    let d = format!("{op:?}");
    d.split([' ', '{', '(']).next().unwrap_or("Op").to_string()
}

fn take_dying_payloads(
    args: &[CallArg],
    floor: &crate::native_floor::FloorFn,
    rendered: &mut [(String, NTy)],
    dying: &mut [bool],
) {
    for (k, a) in args.iter().enumerate() {
        let CallArg::Handle(v) = a else { continue };
        let Some(take) = crate::render_native_move::taken_arg(*v) else { continue };
        let by_value = matches!(
            floor.params.get(k),
            Some(
                crate::native_floor::FloorParam::Map(false)
                    | crate::native_floor::FloorParam::Set(false)
                    | crate::native_floor::FloorParam::Value(false)
                    | crate::native_floor::FloorParam::Matrix(false)
            )
        ) || floor.twin.as_ref().is_some_and(|t| t.0 == k);
        let base_of = |x: &ValueId| {
            crate::render_native_addr::payload_take_of(*x)
                .map(|p| p.0)
                .or_else(|| crate::render_native_addr::field_of(*x).map(|p| p.0))
        };
        let base = base_of(v);
        let shared = args.iter().enumerate().any(|(j, b)| {
            j != k && matches!(b, CallArg::Handle(x) if Some(*x) == base || (base.is_some() && base_of(x) == base))
        });
        let owned = crate::render_native::owned_nty(rendered[k].1);
        if !by_value || shared || owned == rendered[k].1 {
            continue;
        }
        rendered[k] = (format!("{{ {take} }}"), owned);
        dying[k] = true;
    }
}

#[cfg(test)]
mod boundary_join_tests {
    use super::*;

    #[test]
    fn a_boundary_only_scalar_cannot_choose_a_join_type() {
        let (v, d) = (ValueId(1), ValueId(2));
        let (none, known) = (std::collections::BTreeSet::new(), KnownValues::All(Vec::new()));
        for t in [NTy::F32, NTy::Bool] {
            let mut tys = BTreeMap::from([(v, t)]);
            let mut out = String::from("//__JOIN_v2__\n");
            let err = render_first_join_value(v, "//__JOIN_v2__", &d, &known, &none, &mut tys, &mut out, 0)
                .expect_err("a boundary-only scalar join is refused");
            assert!(format!("{err:?}").contains("boundary-only scalar kind"), "{err:?}");
        }
        let mut tys = BTreeMap::from([(v, NTy::I64)]);
        let mut out = String::from("//__JOIN_v2__\n");
        render_first_join_value(v, "//__JOIN_v2__", &d, &known, &none, &mut tys, &mut out, 0).expect("an i64 join");
        assert_eq!(tys.get(&d), Some(&NTy::I64));
    }
}
