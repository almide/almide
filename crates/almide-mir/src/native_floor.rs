use almide_lang::ast::{AttrValue, Decl, TypeExpr};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};
use crate::native_runtime_types::RuntimeType;

include!("native_floor_header.rs");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloorParam {
    Int,
    Bool,
    Float,
    Float32,
    Str,
    List(ListElem),
    ListOwned(ListElem),
    Bytes,
    BytesMut,
    Value(bool),
    Runtime(RuntimeType, bool),
    Elem(bool),
    Map(bool),
    MapKey(bool),
    MapVal(bool),
    MapPairs,
    Matrix(bool),
    Set(bool),
    SetElem(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListElem {
    Int,
    Str,
    Value,
    StrValuePairs,
    Float,
    Bool,
    FloatRows,
    Matrix,
    Bytes,
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloorRet {
    Unit,
    Int,
    Bool,
    Float,
    Str,
    Res(Option<Scalar>),
    ResStr,
    ListInt,
    ListStr,
    Bytes,
    Value,
    Runtime(RuntimeType),
    RuntimeResult(RuntimeType, bool),
    ResValue,
    OptStr,
    ResListStr,
    ResListValue,
    ResListInt,
    ResStrValuePairs,
    Matrix,
    OptMatrix,
    ListMatrix,
    FloatRows,
    Set,
    SetElems,
    ResBytes,
    ResOptStr,
    ResOptBytes,
    ResOptListStr,
    ResFileStat,
    ResProcessStatus,
    ResBytesStrInt,
    Opt(Scalar),
    Elem(ElemRet),
    Map,
    MapOptVal,
    MapKeys,
    MapVals,
    MapEntries,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scalar {
    Int,
    Bool,
    Float,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElemRet {
    Value,
    Opt,
    List,
}

#[derive(Debug)]
pub(crate) struct FloorFn {
    /// The runtime symbol the declaration names.
    pub symbol: String,
    pub params: Vec<FloorParam>,
    pub ret: FloorRet,
    /// The runtime body and every runtime item it reaches, each a whole item.
    pub items: Vec<&'static str>,
    /// The `_owned` twin the stdlib's `@reuse` declaration gives (the param
    /// it takes by value, its symbol, its items): a call whose list source
    /// is not read again moves it in, as v0 does (crates/almide-codegen
    /// owned_source.rs).
    pub twin: Option<(usize, String, Vec<&'static str>)>,
    /// An equality- or ordering-bound generic served for String elements
    /// only (owner ruling ○, 2026-11-04): the call's list must be a String
    /// list, which carries no Float bits.
    pub str_only: bool,
    /// The element of the `List[A]` param is ordering-bound (`list.sort`,
    /// `list.min`, …): a generated struct or enum derives no ordering, so a
    /// call over a list of declared records or variants walls.
    pub ordered: bool,
    /// The runtime's borrowing `_ref` twin of a `Result[Value, String]` body
    /// (its symbol, its items): the Ok side a reference into the Value arg.
    pub borrow_twin: Option<(String, Vec<&'static str>)>,
    /// The slot-hinted `_at` form of the borrowing twin (its symbol, its
    /// items): the twin's params, then the position the lookup tries first.
    pub hinted_twin: Option<(String, Vec<&'static str>)>,
    /// The runtime's `_ref` twin taking each by-value Value param by reference.
    pub by_ref: Option<Box<FloorFn>>,
}

pub(crate) fn declared(call: &str) -> Option<&'static FloorFn> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<&'static FloorFn>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(call) {
        return *hit;
    }
    let made = derive(call).map(|f| &*Box::leak(Box::new(f)));
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(call.to_string(), made);
    made
}

pub(crate) fn declared_result_carrier(name: &str) -> Option<bool> {
    match declared(name)?.ret {
        FloorRet::Res(_) => Some(false),
        FloorRet::ResStr => Some(true),
        _ => None,
    }
}

pub(crate) fn declared_scalar_option(name: &str) -> bool {
    match declared(name).map(|f| f.ret) {
        Some(FloorRet::Opt(_)) => true,
        Some(FloorRet::MapOptVal) => specialized_ret(name).is_some_and(|t| match &t {
            TypeExpr::Generic { name, args } if is_option_name(name.as_str()) && args.len() == 1 => {
                simple(&args[0]).and_then(scalar_of).is_some()
            }
            _ => false,
        }),
        _ => false,
    }
}

pub(crate) fn declared_scalar_text(call: &str) -> Option<ScalarText> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<ScalarText>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(call) {
        return *hit;
    }
    let made = scalar_text_of(call);
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(call.to_string(), made);
    made
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScalarText {
    Int,
    Bool,
    Float,
}

fn scalar_text_of(call: &str) -> Option<ScalarText> {
    let (module, func) = call.split_once('.')?;
    let program = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached)?;
    let declared_here = program.decls.iter().any(|d| matches!(d, Decl::Fn { name, .. } if name.as_str() == func));
    if !declared_here {
        return specialized_target(call).filter(|t| t != call).and_then(|t| scalar_text_of(&t));
    }
    program.decls.iter().find_map(|d| match d {
        Decl::Fn { name, attrs, params, .. }
            if name.as_str() == func && attrs.iter().any(|a| a.name.as_str() == "scalar_text") =>
        {
            match params.as_slice() {
                [p] => match simple(&p.ty) {
                    Some("Int") => Some(ScalarText::Int),
                    Some("Bool") => Some(ScalarText::Bool),
                    Some("Float") => Some(ScalarText::Float),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    })
}

fn declared_kinds(t: &TypeExpr, ctor: &str) -> Option<Vec<NTy>> {
    let TypeExpr::Generic { name, args } = t else { return None };
    if name.as_str() != ctor {
        return None;
    }
    args.iter()
        .map(|a| match a {
            TypeExpr::Simple { name } => match name.as_str() {
                "Int" => Some(NTy::I64),
                "String" => Some(NTy::Str),
                _ => None,
            },
            TypeExpr::Generic { name, args } if name.as_str() == "List" && args.len() == 1 => match simple(&args[0])? {
                "Int" => Some(NTy::Vec),
                "String" => Some(NTy::VecStr),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn set_list_agrees(params: &[FloorParam], args: &[(String, NTy)], e: NTy) -> bool {
    params.iter().zip(args).all(|(p, (_, got))| match p {
        FloorParam::List(ListElem::Any) | FloorParam::ListOwned(ListElem::Any) => match e {
            NTy::I64 | NTy::F32 | NTy::Bool | NTy::F64 => matches!(got, NTy::Vec | NTy::VecRef),
            NTy::Str => matches!(got, NTy::VecStr | NTy::VecStrRef),
            e => matches!(got, NTy::Rec(i) | NTy::RecRef(i) if crate::render_native_rec::list_elem(*i).is_some_and(|got| crate::native_value_repr::same_owned(got, e))),
        },
        _ => true,
    })
}

pub(crate) fn elem_option_is_scalar(call: &str) -> bool {
    specialized_ret(call).is_none_or(|t| match &t {
        TypeExpr::Generic { name, args } if is_option_name(name.as_str()) && args.len() == 1 => {
            simple(&args[0]).and_then(scalar_of).is_some()
        }
        _ => false,
    })
}

pub(crate) fn by_value_only_through_twin(call: &str, k: usize) -> bool {
    takes_by_value(call, k)
        && declared(call).is_some_and(|f| {
            let f = f.by_ref.as_deref().unwrap_or(f);
            !plain_by_value(f.params.get(k))
        })
}

fn plain_by_value(p: Option<&FloorParam>) -> bool {
    matches!(p, Some(FloorParam::Map(false) | FloorParam::Set(false) | FloorParam::Value(false) | FloorParam::Matrix(false) | FloorParam::ListOwned(_)
        | FloorParam::Elem(false) | FloorParam::SetElem(false) | FloorParam::Runtime(_, false)))
}

pub(crate) fn takes_by_value(call: &str, k: usize) -> bool {
    declared(call).is_some_and(|f| {
        let f = f.by_ref.as_deref().unwrap_or(f);
        plain_by_value(f.params.get(k))
            || f.twin.as_ref().is_some_and(|t| {
                t.0 == k
                    && matches!(
                        (f.params.get(k), f.ret),
                        (Some(FloorParam::List(_)), FloorRet::ListInt | FloorRet::ListStr | FloorRet::Elem(ElemRet::List))
                            | (Some(FloorParam::Set(_)), FloorRet::Set)
                            | (Some(FloorParam::Map(_)), FloorRet::Map)
                            | (Some(FloorParam::Bytes), FloorRet::Bytes)
                    )
            })
    })
}

pub(crate) fn borrows_list(call: &str, k: usize) -> bool {
    declared(call).is_some_and(|f| matches!(f.params.get(k), Some(FloorParam::List(_))) && f.twin.as_ref().is_none_or(|t| t.0 != k))
}

pub(crate) fn specialized_param_rec(call: &str, k: usize) -> Option<u16> {
    declared(call)?;
    let t = crate::mir_ops::self_host_runtime().iter().find_map(|(src, pairs)| {
        let (impl_fn, _) = pairs.iter().find(|(_, c)| *c == call)?;
        almide_lang::parse_cached(src)?.decls.iter().find_map(|d| match d {
            Decl::Fn { name, params, .. } if name.as_str() == *impl_fn => params.get(k).map(|p| p.ty.clone()),
            _ => None,
        })
    })?;
    crate::render_native_rec::rec_index(&crate::render_native_rec::tuple_key(&ty_of(&t)?))
}

fn specialized_ret(call: &str) -> Option<TypeExpr> {
    crate::mir_ops::self_host_runtime().iter().find_map(|(src, pairs)| {
        let (impl_fn, _) = pairs.iter().find(|(_, c)| *c == call)?;
        almide_lang::parse_cached(src)?.decls.iter().find_map(|d| match d {
            Decl::Fn { name, return_type, .. } if name.as_str() == *impl_fn => Some(return_type.clone()),
            _ => None,
        })
    })
}

/// Every `module.fn` whose declaration gives a floor entry, over the bundled
/// stdlib: the enumeration the compile gate walks.
pub fn declared_floor_calls() -> Vec<String> {
    let mut out = Vec::new();
    for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
        let Some(program) = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached) else {
            continue;
        };
        for d in &program.decls {
            if let Decl::Fn { name, .. } = d {
                let call = format!("{module}.{}", name.as_str());
                if declared(&call).is_some() {
                    out.push(call);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The Rust source of every declared floor body and the items it reaches,
/// each once, under the native header — what the compile gate hands rustc.
/// rustc checks an unused item, a generic one included, all the same.
pub fn declared_floor_source() -> String {
    let mut items: BTreeSet<&'static str> = BTreeSet::new();
    for call in declared_floor_calls() {
        items.extend(declared(&call).expect("enumerated from declared()").items.iter().copied());
    }
    let mut out = String::from("#![allow(dead_code, unused_imports, unused_variables, unused_mut, unused_parens)]\n");
    out.push_str(&crate::render_native_str::almide_string_alias());
    out.push_str(floor_header());
    out.push('\n');
    for it in items {
        out.push_str(it);
        out.push('\n');
    }
    out.push_str("fn main() {}\n");
    out
}

fn specialized_target(call: &str) -> Option<String> {
    crate::mir_ops::self_host_runtime().iter().find_map(|(src, pairs)| {
        let (impl_fn, _) = pairs.iter().find(|(_, c)| *c == call)?;
        let program = almide_lang::parse_cached(src)?;
        program.decls.iter().find_map(|d| match d {
            Decl::Fn { name, attrs, .. } if name.as_str() == *impl_fn => attrs
                .iter()
                .find(|a| a.name.as_str() == "specializes")
                .and_then(|a| a.args.first())
                .and_then(|a| match &a.value {
                    AttrValue::String { value } => Some(value.to_string()),
                    _ => None,
                }),
            _ => None,
        })
    })
}

fn forwarded_call(body: &almide_lang::ast::Expr, params: &[almide_lang::ast::Param]) -> Option<String> {
    use almide_lang::ast::ExprKind;
    let ExprKind::Call { callee, args, named_args, .. } = &body.kind else { return None };
    let ExprKind::Member { object, field } = &callee.kind else { return None };
    let ExprKind::Ident { name: module } = &object.kind else { return None };
    let passes_params = named_args.is_empty()
        && args.len() == params.len()
        && args.iter().zip(params).all(|(a, p)| matches!(&a.kind, ExprKind::Ident { name } if *name == p.name));
    (passes_params && almide_lang::stdlib_info::is_bundled_module(module.as_str())).then(|| format!("{module}.{field}"))
}

pub(crate) fn protocol_instance(call: &str, args: &[NTy]) -> Option<String> {
    use almide_lang::ast::ExprKind;
    let (module, func) = call.split_once('.')?;
    let program = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached)?;
    let (generics, params, body) = program.decls.iter().find_map(|d| match d {
        Decl::Fn { name, generics, params, body: Some(body), attrs, .. }
            if name.as_str() == func && !attrs.iter().any(|a| a.name.as_str() == "intrinsic") =>
        {
            Some((generics.as_ref()?, params, body))
        }
        _ => None,
    })?;
    let ExprKind::Call { callee, args: cargs, .. } = &body.kind else { return None };
    let ExprKind::Member { object, field } = &callee.kind else { return None };
    let (ExprKind::Ident { name: tp } | ExprKind::TypeName { name: tp }) = &object.kind else { return None };
    if !generics.iter().any(|g| g.name == *tp) {
        return None;
    }
    let passes_params = cargs.len() == params.len()
        && cargs.iter().zip(params).all(|(a, p)| matches!(&a.kind, ExprKind::Ident { name } if *name == p.name));
    if !passes_params || params.len() != args.len() {
        return None;
    }
    let bound = params.iter().zip(args).find_map(|(p, k)| match &p.ty {
        TypeExpr::Simple { name } if name == tp => conformer_of(*k),
        TypeExpr::Generic { name, args: ta } if name.as_str() == "List" && ta.len() == 1 && simple(&ta[0]) == Some(tp.as_str()) => {
            conformer_of_list(*k)
        }
        _ => None,
    })?;
    let conformer_module = bound.to_ascii_lowercase();
    almide_lang::stdlib_info::is_bundled_module(&conformer_module)
        .then(|| format!("{conformer_module}.{}", almide_lang::stdlib_info::requirement_fn_name(bound, field.as_str())))
}

fn conformer_of(k: NTy) -> Option<&'static str> {
    match k {
        NTy::Str | NTy::StrRef => Some("String"),
        k if crate::render_native_rec::is_bytes(k) => Some("Bytes"),
        _ => None,
    }
}

fn conformer_of_list(k: NTy) -> Option<&'static str> {
    match k {
        NTy::VecStr | NTy::VecStrRef => Some("String"),
        NTy::Rec(i) | NTy::RecRef(i) => crate::render_native_rec::list_elem(i).and_then(conformer_of),
        _ => None,
    }
}

fn derive(call: &str) -> Option<FloorFn> {
    derive_explained(call).ok()
}

/// Why `call` is not on the declared floor: the first step of the
/// derivation that refused it (a to-do list for widening the floor).
pub fn refusal(call: &str) -> Option<String> {
    derive_explained(call).err()
}

fn derive_explained(call: &str) -> Result<FloorFn, String> {
    derive_for(call, false)
}

fn specialized_list_elem(call: &str) -> Option<String> {
    crate::mir_ops::self_host_runtime().iter().find_map(|(src, pairs)| {
        let (impl_fn, _) = pairs.iter().find(|(_, c)| *c == call)?;
        almide_lang::parse_cached(src)?.decls.iter().find_map(|d| match d {
            Decl::Fn { name, params, .. } if name.as_str() == *impl_fn => params.iter().find_map(|p| match &p.ty {
                TypeExpr::Generic { name, args } if name.as_str() == "List" && args.len() == 1 => simple(&args[0]).map(str::to_string),
                _ => None,
            }),
            _ => None,
        })
    })
}

pub(crate) fn specialized_list_elem_holds_float(call: &str) -> bool {
    fn holds_float(t: &TypeExpr) -> bool {
        match t {
            TypeExpr::Simple { name } => name.as_str() == "Float",
            TypeExpr::Generic { args, .. } => args.iter().any(holds_float),
            TypeExpr::Tuple { elements } => elements.iter().any(holds_float),
            TypeExpr::Union { members } => members.iter().any(holds_float),
            TypeExpr::Record { fields } | TypeExpr::OpenRecord { fields } => fields.iter().any(|f| holds_float(&f.ty)),
            _ => false,
        }
    }
    crate::mir_ops::self_host_runtime().iter().any(|(src, pairs)| {
        pairs.iter().filter(|(_, c)| *c == call).any(|(impl_fn, _)| {
            almide_lang::parse_cached(src).is_some_and(|program| program.decls.iter().any(|d| match d {
                Decl::Fn { name, params, .. } if name.as_str() == *impl_fn => params.iter().find_map(|p| match &p.ty {
                    TypeExpr::Generic { name, args } if name.as_str() == "List" && args.len() == 1 => Some(holds_float(&args[0])),
                    _ => None,
                }) == Some(true),
                _ => false,
            }))
        })
    })
}


fn simple(t: &TypeExpr) -> Option<&str> {
    match t {
        TypeExpr::Simple { name } => Some(name.as_str()),
        _ => None,
    }
}

fn floor_param(t: &TypeExpr, type_params: &BTreeSet<String>) -> Option<FloorParam> {
    match t {
        TypeExpr::Simple { name } => match name.as_str() {
            "Int" => Some(FloorParam::Int),
            "Bool" => Some(FloorParam::Bool),
            "Float" => Some(FloorParam::Float),
            "Float32" => Some(FloorParam::Float32),
            "String" => Some(FloorParam::Str),
            // Buf and Span are Bytes once lowered (#5509).
            "Bytes" | "Buf" | "Span" => Some(FloorParam::Bytes),
            "Matrix" => Some(FloorParam::Matrix(false)),
            "Handle" => Some(FloorParam::Runtime(crate::native_runtime_types::FFI_BLOCK, false)),
            n if n == VALUE_TYPE => Some(FloorParam::Value(false)),
            n if RuntimeType::of(n).is_some() => Some(FloorParam::Runtime(RuntimeType::of(n)?, false)),
            a if type_params.contains(a) => Some(FloorParam::Elem(false)),
            _ => None,
        },
        TypeExpr::Generic { name, args } if name.as_str() == "List" && args.len() == 1 => floor_list_param(&args[0], type_params),
        _ => None,
    }
}

fn floor_list_param(elem: &TypeExpr, type_params: &BTreeSet<String>) -> Option<FloorParam> {
    if let TypeExpr::Tuple { elements } = elem {
        let pair: Vec<Option<&str>> = elements.iter().map(simple).collect();
        return (pair == [Some("String"), Some(VALUE_TYPE)]).then_some(FloorParam::List(ListElem::StrValuePairs));
    }
    if let TypeExpr::Generic { name, args: inner } = elem {
        let rows = name.as_str() == "List" && inner.len() == 1 && simple(&inner[0]) == Some("Float");
        return rows.then_some(FloorParam::List(ListElem::FloatRows));
    }
    let elem = match simple(elem)? {
        "Int" => ListElem::Int,
        "Float" => ListElem::Float,
        "Bool" => ListElem::Bool,
        "Matrix" => ListElem::Matrix,
        "Bytes" => ListElem::Bytes,
        "String" => ListElem::Str,
        n if n == VALUE_TYPE => ListElem::Value,
        a if type_params.contains(a) => ListElem::Any,
        _ => return None,
    };
    Some(FloorParam::List(elem))
}

const VALUE_TYPE: &str = "Value";

fn floor_ret_result(ok: &TypeExpr, err: &TypeExpr) -> Option<FloorRet> {
    if simple(err) != Some("String") {
        return None;
    }
    if let Some(r) = floor_ret_result_str_container(ok) {
        return Some(r);
    }
    match simple(ok)? {
        "Unit" => Some(FloorRet::Res(None)),
        "Bytes" => Some(FloorRet::ResBytes),
        "FileStat" => Some(FloorRet::ResFileStat),
        "ProcessStatus" => Some(FloorRet::ResProcessStatus),
        "String" => Some(FloorRet::ResStr),
        n if n == VALUE_TYPE => Some(FloorRet::ResValue),
        n if RuntimeType::of(n).is_some() => Some(FloorRet::RuntimeResult(RuntimeType::of(n)?, false)),
        ok => scalar_of(ok).map(|k| FloorRet::Res(Some(k))),
    }
}

fn is_option_name(n: &str) -> bool {
    n == "?" || n == "Option"
}

include!("native_floor_sig.rs");
include!("native_floor_slices.rs");
include!("native_floor_index.rs");
include!("native_floor_host.rs");
include!("native_floor_scan.rs");
include!("native_floor_resolve.rs");
include!("native_floor_generated.rs");
include!("native_floor_tail.rs");
include!("native_floor_ret.rs");
include!("native_floor_kinds.rs");
include!("native_floor_parallel.rs");
include!("native_floor_derive.rs");
