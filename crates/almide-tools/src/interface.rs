use std::collections::{HashMap, HashSet};
use serde::{Serialize, Deserialize};
use almide_ir::*;
use almide_lang::ast::{Decl, TypeExpr};
use almide_lang::types::Ty;
use almide_lang::types::constructor::TypeConstructorId;

#[derive(Debug, Serialize, Deserialize)]
pub struct ModuleInterface {
    pub module: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub types: Vec<TypeExport>,
    pub functions: Vec<FunctionExport>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub constants: Vec<ConstantExport>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<DependencyExport>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TypeExport {
    pub name: String,
    pub kind: TypeKindExport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generics: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abi: Option<AbiLayout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<String>,
}

/// C ABI layout information for a type (size, alignment, field offsets).
#[derive(Debug, Serialize, Deserialize)]
pub struct AbiLayout {
    pub size: usize,
    pub align: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<AbiField>,
}

/// C ABI field layout within a struct.
#[derive(Debug, Serialize, Deserialize)]
pub struct AbiField {
    pub name: String,
    pub offset: usize,
    pub size: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TypeKindExport {
    Record { fields: Vec<FieldExport> },
    Variant { cases: Vec<CaseExport> },
    Alias { target: TypeRef },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FieldExport {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_default: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CaseExport {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<CasePayload>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CasePayload {
    Tuple { fields: Vec<TypeRef> },
    Record { fields: Vec<FieldExport> },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FunctionExport {
    pub name: String,
    pub params: Vec<ParamExport>,
    #[serde(rename = "return")]
    pub ret: TypeRef,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub effect: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<TypeRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generics: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<String>,
    /// Set when the fn is declared as a WASM import (`@extern(wasm, "mod", "name")`).
    /// almide-wasm-bindgen consumes this to emit a JS→WASM shim that the host
    /// must supply in the `imports` object passed to `WebAssembly.instantiate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import: Option<ImportRef>,
    /// ADR-0020 §3.1: the parameters that run concurrently — declared with
    /// `@concurrent`, or inferred because they flow into a concurrent slot.
    /// A caller's argument there may not reach a `var` (E008).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub concurrent: Vec<String>,
    /// ADR-0020 §3.3: set when this fn's body reaches a `var` declared
    /// outside it (the var and the witness path), so a concurrent body that
    /// calls it is E008.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaches_var: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ImportRef {
    pub module: String,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ParamExport {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    /// The `mut` modifier: the callee writes the caller's `var` in place, and
    /// a `let`, a non-`mut` parameter or a temporary argument is E032.
    #[serde(default, rename = "mut", skip_serializing_if = "std::ops::Not::not")]
    pub is_mut: bool,
    /// The `own` modifier: the caller hands its `Buf` over and does not use
    /// the name again (E133, #5509).
    #[serde(default, rename = "own", skip_serializing_if = "std::ops::Not::not")]
    pub is_own: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ConstantExport {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<ConstValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Serializable constant value.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConstValue {
    Int(i64),
    Float(f64),
    String(String),
    Bool(bool),
}

/// Dependency on another module (stdlib or user module).
#[derive(Debug, Serialize, Deserialize)]
pub struct DependencyExport {
    pub module: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stdlib: bool,
}

/// Language-agnostic type reference for the interface.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TypeRef {
    Int,
    Float,
    String,
    Bool,
    Unit,
    Bytes,
    Matrix,
    List { inner: Box<TypeRef> },
    Option { inner: Box<TypeRef> },
    Result { ok: Box<TypeRef>, err: Box<TypeRef> },
    Map { key: Box<TypeRef>, value: Box<TypeRef> },
    Set { inner: Box<TypeRef> },
    Tuple { elements: Vec<TypeRef> },
    Named {
        name: std::string::String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        args: Vec<TypeRef>,
    },
    Fn {
        params: Vec<TypeRef>,
        #[serde(rename = "return")]
        ret: Box<TypeRef>,
    },
    TypeVar { name: std::string::String },
    Unknown,
}

/// Extract the public module interface from a type-checked IR program.
/// `source` is the original source text (for doc/example/deprecation extraction).
pub fn extract(program: &IrProgram, module_name: &str, source: Option<&str>) -> ModuleInterface {
    extract_with_version(program, module_name, source, None)
}

struct ExtractCtx {
    record_names: RecordLookup,
    variant_names: VariantLookup,
    doc_info: HashMap<std::string::String, DocInfo>,
    spelling: Spelling,
}

pub fn extract_with_version(program: &IrProgram, module_name: &str, source: Option<&str>, version: Option<&str>) -> ModuleInterface {
    let cx = ExtractCtx {
        record_names: build_record_lookup(program),
        variant_names: build_variant_lookup(program),
        doc_info: source.map(|s| extract_docs(s)).unwrap_or_default(),
        spelling: source.map(|s| Spelling::read(program, s)).unwrap_or_default(),
    };
    ModuleInterface {
        module: module_name.to_string(),
        version: version.map(|v| v.to_string()),
        types: extract_types(program, &cx),
        functions: extract_functions(program, &cx),
        constants: extract_constants(program, &cx),
        dependencies: extract_dependencies(program),
    }
}

fn extract_types(program: &IrProgram, cx: &ExtractCtx) -> Vec<TypeExport> {
    let ExtractCtx { record_names, variant_names, doc_info, spelling } = cx;
    let mut types = Vec::new();
    for td in &program.type_decls {
        if !matches!(td.visibility, IrVisibility::Public) { continue; }
        let generics = td.generics.as_ref()
            .filter(|g| !g.is_empty())
            .map(|g| g.iter().map(|p| p.name.to_string()).collect());
        let written = spelling.types.get(td.name.as_str());
        let kind = match &td.kind {
            IrTypeDeclKind::Record { fields } => TypeKindExport::Record {
                fields: fields.iter().map(|f| FieldExport {
                    name: f.name.to_string(),
                    ty: cx.spelled(written.and_then(|w| w.field(f.name.as_str())), &f.ty),
                    has_default: f.default.is_some(),
                }).collect(),
            },
            IrTypeDeclKind::Variant { cases, .. } => TypeKindExport::Variant {
                cases: cases.iter().map(|c| CaseExport {
                    name: c.name.to_string(),
                    payload: match &c.kind {
                        IrVariantKind::Unit => None,
                        IrVariantKind::Tuple { fields } => Some(CasePayload::Tuple {
                            fields: fields.iter().map(|t| resolve_ty(t, &record_names, &variant_names)).collect(),
                        }),
                        IrVariantKind::Record { fields } => Some(CasePayload::Record {
                            fields: fields.iter().map(|f| FieldExport {
                                name: f.name.to_string(),
                                ty: resolve_ty(&f.ty, &record_names, &variant_names),
                                has_default: f.default.is_some(),
                            }).collect(),
                        }),
                    },
                }).collect(),
            },
            IrTypeDeclKind::Alias { target } => TypeKindExport::Alias {
                target: cx.spelled(written, target),
            },
        };
        let abi = compute_abi(td);
        let info = doc_info.get(&td.name.to_string());
        types.push(TypeExport {
            name: td.name.to_string(),
            kind,
            generics,
            abi,
            doc: info.and_then(|i| i.doc.clone()),
            deprecated: info.and_then(|i| i.deprecated.clone()),
        });
    }
    types
}

fn extract_functions(program: &IrProgram, cx: &ExtractCtx) -> Vec<FunctionExport> {
    let ExtractCtx { record_names, variant_names, doc_info, spelling } = cx;
    let mut functions = Vec::new();
    for func in &program.functions {
        if func.is_test { continue; }
        let is_wasm_import = func.extern_attrs.iter().any(|a| a.target.as_str() == "wasm");
        if !is_wasm_import && !matches!(func.visibility, IrVisibility::Public) { continue; }
        let generics = func.generics.as_ref()
            .filter(|g| !g.is_empty())
            .map(|g| g.iter().map(|p| p.name.to_string()).collect());

        let name = user_fn_source_name(func.name.as_str()).to_string();
        let written = spelling.fns.get(name.as_str()).filter(|(ps, _)| ps.len() == func.params.len());
        let written_ret = written.map(|(_, r)| r);
        let owned = spelling.owns.get(name.as_str()).cloned().unwrap_or_default();
        let (ret, error) = if func.is_effect {
            match &func.ret_ty {
                Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
                    let ok_written = written_ret.and_then(|r| match r {
                        TypeExpr::Generic { name, args: a } if name.as_str() == "Result" && a.len() == 2 => a.first(),
                        other => Some(other),
                    });
                    (cx.spelled(ok_written, &args[0]),
                     Some(resolve_ty(&args[1], &record_names, &variant_names)))
                }
                other => (cx.spelled(written_ret, other), Some(TypeRef::String)),
            }
        } else {
            (cx.spelled(written_ret, &func.ret_ty), None)
        };

        let info = doc_info.get(&name);
        let import = func.extern_attrs.iter()
            .find(|a| a.target.as_str() == "wasm")
            .map(|a| ImportRef {
                module: a.module.to_string(),
                name: a.function.to_string(),
            });
        functions.push(FunctionExport {
            name,
            params: func.params.iter().enumerate().map(|(i, p)| ParamExport {
                name: p.name.to_string(),
                ty: cx.spelled(written.map(|(ps, _)| &ps[i]), &p.ty),
                is_mut: p.is_mut,
                is_own: owned.get(i).copied().unwrap_or(false),
            }).collect(),
            ret,
            effect: func.is_effect,
            error,
            generics,
            doc: info.and_then(|i| i.doc.clone()),
            examples: info.map(|i| i.examples.clone()).unwrap_or_default(),
            deprecated: info.and_then(|i| i.deprecated.clone()),
            import,
            concurrent: Vec::new(),
            reaches_var: None,
        });
    }
    functions
}

fn extract_constants(program: &IrProgram, cx: &ExtractCtx) -> Vec<ConstantExport> {
    let ExtractCtx { record_names, variant_names, doc_info, .. } = cx;
    let mut constants = Vec::new();
    for tl in &program.top_lets {
        let name = program.var_table.get(tl.var).name.to_string();
        let value = extract_const_value(&tl.value);
        constants.push(ConstantExport {
            name: name.clone(),
            ty: resolve_ty(&tl.ty, &record_names, &variant_names),
            value,
            doc: doc_info.get(&name).and_then(|i| i.doc.clone()),
        });
    }
    constants
}

fn extract_dependencies(program: &IrProgram) -> Vec<DependencyExport> {
    let mut dependencies = Vec::new();
    for m in &program.modules {
        let name = m.name.to_string();
        let is_stdlib = almide_lang::stdlib_info::is_stdlib_module(&name);
        dependencies.push(DependencyExport {
            module: name,
            stdlib: is_stdlib,
        });
    }
    dependencies
}

fn extract_const_value(expr: &IrExpr) -> Option<ConstValue> {
    match &expr.kind {
        IrExprKind::LitInt { value } => Some(ConstValue::Int(*value)),
        IrExprKind::LitFloat { value } => Some(ConstValue::Float(*value)),
        IrExprKind::LitStr { value } => Some(ConstValue::String(value.clone())),
        IrExprKind::LitBool { value } => Some(ConstValue::Bool(*value)),
        _ => None,
    }
}

type RecordLookup = HashMap<Vec<std::string::String>, std::string::String>;
type VariantLookup = HashMap<Vec<std::string::String>, std::string::String>;

fn build_record_lookup(program: &IrProgram) -> RecordLookup {
    let mut map = HashMap::new();
    for td in &program.type_decls {
        if let IrTypeDeclKind::Record { fields } = &td.kind {
            let mut names: Vec<std::string::String> = fields.iter().map(|f| f.name.to_string()).collect();
            names.sort();
            map.insert(names, td.name.to_string());
        }
    }
    map
}

fn build_variant_lookup(program: &IrProgram) -> VariantLookup {
    let mut map = HashMap::new();
    for td in &program.type_decls {
        if let IrTypeDeclKind::Variant { cases, .. } = &td.kind {
            let mut names: Vec<std::string::String> = cases.iter().map(|c| c.name.to_string()).collect();
            names.sort();
            map.insert(names, td.name.to_string());
        }
    }
    map
}

fn resolve_ty(ty: &Ty, records: &RecordLookup, variants: &VariantLookup) -> TypeRef {
    resolve_ty_scalar(ty)
        .or_else(|| resolve_ty_applied(ty, records, variants))
        .or_else(|| resolve_ty_aggregate(ty, records, variants))
        .or_else(|| resolve_ty_structural(ty, records, variants))
        .unwrap_or(TypeRef::Unknown)
}

fn resolve_ty_scalar(ty: &Ty) -> Option<TypeRef> {
    let named = |n: &str| TypeRef::Named { name: n.into(), args: Vec::new() };
    Some(match ty {
        Ty::Int => TypeRef::Int,
        Ty::Float => TypeRef::Float,
        Ty::String => TypeRef::String,
        Ty::Bool => TypeRef::Bool,
        Ty::Unit => TypeRef::Unit,
        Ty::Bytes => TypeRef::Bytes,
        Ty::Matrix => TypeRef::Matrix,
        Ty::Int8 => named("Int8"),
        Ty::Int16 => named("Int16"),
        Ty::Int32 => named("Int32"),
        Ty::Int64 => named("Int64"),
        Ty::UInt8 => named("UInt8"),
        Ty::UInt16 => named("UInt16"),
        Ty::UInt32 => named("UInt32"),
        Ty::UInt64 => named("UInt64"),
        Ty::Float32 => named("Float32"),
        Ty::Float64 => named("Float64"),
        Ty::RawPtr => named("Handle"),
        Ty::Never => named("Never"),
        _ => return None,
    })
}

fn resolve_ty_applied(ty: &Ty, records: &RecordLookup, variants: &VariantLookup) -> Option<TypeRef> {
    let Ty::Applied(id, args) = ty else { return None };
    let each = |ts: &[Ty]| -> Vec<TypeRef> {
        ts.iter().map(|t| resolve_ty(t, records, variants)).collect()
    };
    let one = |t: &Ty| Box::new(resolve_ty(t, records, variants));
    Some(match id {
        TypeConstructorId::List if args.len() == 1 => TypeRef::List { inner: one(&args[0]) },
        TypeConstructorId::Option if args.len() == 1 => TypeRef::Option { inner: one(&args[0]) },
        TypeConstructorId::Set if args.len() == 1 => TypeRef::Set { inner: one(&args[0]) },
        TypeConstructorId::Result if args.len() == 2 => {
            TypeRef::Result { ok: one(&args[0]), err: one(&args[1]) }
        }
        TypeConstructorId::Map if args.len() == 2 => {
            TypeRef::Map { key: one(&args[0]), value: one(&args[1]) }
        }
        TypeConstructorId::Tuple => TypeRef::Tuple { elements: each(args) },
        TypeConstructorId::Matrix => TypeRef::Named { name: "Matrix".into(), args: each(args) },
        TypeConstructorId::UserDefined(name) => {
            TypeRef::Named { name: name.clone(), args: each(args) }
        }
        _ => TypeRef::Unknown,
    })
}

fn resolve_ty_aggregate(ty: &Ty, records: &RecordLookup, variants: &VariantLookup) -> Option<TypeRef> {
    let each = |ts: &[Ty]| -> Vec<TypeRef> {
        ts.iter().map(|t| resolve_ty(t, records, variants)).collect()
    };
    Some(match ty {
        Ty::Tuple(elements) => TypeRef::Tuple { elements: each(elements) },
        Ty::Named(name, args) => TypeRef::Named { name: name.to_string(), args: each(args) },
        Ty::Fn { is_effect: _, params, ret } => TypeRef::Fn {
            params: each(params),
            ret: Box::new(resolve_ty(ret, records, variants)),
        },
        Ty::TypeVar(name) => TypeRef::TypeVar { name: name.to_string() },
        Ty::Union(members) if members.len() == 1 => resolve_ty(&members[0], records, variants),
        Ty::Union(members) => TypeRef::Tuple { elements: each(members) },
        _ => return None,
    })
}

fn resolve_ty_structural(ty: &Ty, records: &RecordLookup, variants: &VariantLookup) -> Option<TypeRef> {
    let by_fields = |fields: &[(almide_base::intern::Sym, Ty)]| -> TypeRef {
        let mut sorted: Vec<std::string::String> = fields.iter().map(|(n, _)| n.to_string()).collect();
        sorted.sort();
        if let Some(name) = records.get(&sorted) {
            return TypeRef::Named { name: name.clone(), args: vec![] };
        }
        let shape = fields.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>().join(", ");
        TypeRef::Named { name: format!("{{{}}}", shape), args: vec![] }
    };
    Some(match ty {
        Ty::Record { fields } | Ty::OpenRecord { fields } => by_fields(fields),
        Ty::Variant { cases, .. } => {
            let mut case_names: Vec<std::string::String> =
                cases.iter().map(|c| c.name.to_string()).collect();
            case_names.sort();
            match variants.get(&case_names) {
                Some(name) => TypeRef::Named { name: name.clone(), args: vec![] },
                None => TypeRef::Unknown,
            }
        }
        _ => return None,
    })
}

#[derive(Default)]
struct Spelling {
    aliases: HashSet<std::string::String>,
    fns: HashMap<std::string::String, (Vec<TypeExpr>, TypeExpr)>,
    owns: HashMap<std::string::String, Vec<bool>>,
    types: HashMap<std::string::String, TypeExpr>,
}

impl Spelling {
    fn read(program: &IrProgram, source: &str) -> Spelling {
        let aliases = program.type_decls.iter()
            .filter(|td| matches!(td.visibility, IrVisibility::Public))
            .filter(|td| matches!(td.kind, IrTypeDeclKind::Alias { .. }))
            .filter(|td| td.generics.as_ref().is_none_or(|g| g.is_empty()))
            .map(|td| td.name.to_string())
            .collect();
        let tokens = almide_lang::lexer::Lexer::tokenize(source);
        let Ok(ast) = almide_lang::parser::Parser::new(tokens).parse() else {
            return Spelling { aliases, ..Spelling::default() };
        };
        let mut fns = HashMap::new();
        let mut owns = HashMap::new();
        let mut types = HashMap::new();
        for d in &ast.decls {
            match d {
                Decl::Fn { name, params, return_type, .. } => {
                    fns.entry(name.to_string()).or_insert_with(|| {
                        (params.iter().map(|p| p.ty.clone()).collect(), return_type.clone())
                    });
                    owns.entry(name.to_string()).or_insert_with(|| params.iter().map(|p| p.is_own).collect());
                }
                Decl::Type { name, ty, .. } => {
                    types.entry(name.to_string()).or_insert_with(|| ty.clone());
                }
                _ => {}
            }
        }
        Spelling { aliases, fns, owns, types }
    }
}

trait WrittenFields {
    fn field(&self, name: &str) -> Option<&TypeExpr>;
}

impl WrittenFields for TypeExpr {
    fn field(&self, name: &str) -> Option<&TypeExpr> {
        match self {
            TypeExpr::Record { fields } | TypeExpr::OpenRecord { fields } => {
                fields.iter().find(|f| f.name.as_str() == name).map(|f| &f.ty)
            }
            _ => None,
        }
    }
}

impl ExtractCtx {
    fn spelled(&self, written: Option<&TypeExpr>, ty: &Ty) -> TypeRef {
        let base = resolve_ty(ty, &self.record_names, &self.variant_names);
        let Some(te) = written else { return base };
        if let TypeExpr::Simple { name } = te {
            if self.spelling.aliases.contains(name.as_str()) {
                return TypeRef::Named { name: name.to_string(), args: Vec::new() };
            }
            // Lowering erases `Buf` and `Span` to `Bytes` (#5509); the
            // interface says what the declaration says.
            if matches!(name.as_str(), "Buf" | "Span") && matches!(ty, Ty::Bytes) {
                return TypeRef::Named { name: name.to_string(), args: Vec::new() };
            }
        }
        let written_kids: &[TypeExpr] = match te {
            TypeExpr::Generic { args, .. } => args,
            TypeExpr::Tuple { elements } => elements,
            TypeExpr::Fn { params, ret, is_effect } => {
                let Ty::Fn { params: tps, ret: tret, .. } = ty else { return base };
                if params.len() != tps.len() { return base; }
                let mut kids: Vec<TypeRef> =
                    params.iter().zip(tps).map(|(w, t)| self.spelled(Some(w), t)).collect();
                kids.push(self.spelled_fn_ret(*is_effect, ret, tret));
                return with_children(base, kids);
            }
            _ => return base,
        };
        let ty_kids: &[Ty] = match ty {
            Ty::Applied(_, args) | Ty::Named(_, args) => args,
            Ty::Tuple(elements) => elements,
            _ => return base,
        };
        if written_kids.len() != ty_kids.len() { return base; }
        let kids = written_kids.iter().zip(ty_kids).map(|(w, t)| self.spelled(Some(w), t)).collect();
        with_children(base, kids)
    }

    fn spelled_fn_ret(&self, is_effect: bool, written: &TypeExpr, ty: &Ty) -> TypeRef {
        let written_result = matches!(written, TypeExpr::Generic { name, args } if name.as_str() == "Result" && args.len() == 2);
        match ty {
            Ty::Applied(TypeConstructorId::Result, args) if is_effect && !written_result && args.len() == 2 => {
                TypeRef::Result {
                    ok: Box::new(self.spelled(Some(written), &args[0])),
                    err: Box::new(resolve_ty(&args[1], &self.record_names, &self.variant_names)),
                }
            }
            _ => self.spelled(Some(written), ty),
        }
    }
}

fn with_children(base: TypeRef, kids: Vec<TypeRef>) -> TypeRef {
    let mut it = kids.into_iter();
    match base {
        TypeRef::List { inner } if it.len() == 1 => TypeRef::List { inner: Box::new(it.next().unwrap_or(*inner)) },
        TypeRef::Option { inner } if it.len() == 1 => TypeRef::Option { inner: Box::new(it.next().unwrap_or(*inner)) },
        TypeRef::Set { inner } if it.len() == 1 => TypeRef::Set { inner: Box::new(it.next().unwrap_or(*inner)) },
        TypeRef::Result { ok, err } if it.len() == 2 => TypeRef::Result {
            ok: Box::new(it.next().unwrap_or(*ok)),
            err: Box::new(it.next().unwrap_or(*err)),
        },
        TypeRef::Map { key, value } if it.len() == 2 => TypeRef::Map {
            key: Box::new(it.next().unwrap_or(*key)),
            value: Box::new(it.next().unwrap_or(*value)),
        },
        TypeRef::Tuple { elements } if it.len() == elements.len() => TypeRef::Tuple { elements: it.collect() },
        TypeRef::Named { name, args } if it.len() == args.len() => TypeRef::Named { name, args: it.collect() },
        TypeRef::Fn { params, ret } if it.len() == params.len() + 1 => {
            let mut all: Vec<TypeRef> = it.collect();
            let r = all.pop().unwrap_or(*ret);
            TypeRef::Fn { params: all, ret: Box::new(r) }
        }
        other => other,
    }
}

fn compute_abi(td: &IrTypeDecl) -> Option<AbiLayout> {
    if td.generics.as_ref().map_or(false, |g| !g.is_empty()) {
        return None;
    }
    match &td.kind {
        IrTypeDeclKind::Record { fields } => compute_record_abi(fields),
        IrTypeDeclKind::Variant { cases, .. } => compute_variant_abi(cases),
        IrTypeDeclKind::Alias { .. } => None,
    }
}

fn compute_record_abi(fields: &[IrFieldDecl]) -> Option<AbiLayout> {
    let mut abi_fields = Vec::new();
    let mut offset = 0usize;
    let mut max_align = 1usize;
    for f in fields {
        let (size, align) = c_abi_size_align(&f.ty)?;
        let padding = (align - (offset % align)) % align;
        offset += padding;
        abi_fields.push(AbiField {
            name: f.name.to_string(),
            offset,
            size,
        });
        offset += size;
        max_align = max_align.max(align);
    }
    let padding = (max_align - (offset % max_align)) % max_align;
    offset += padding;
    Some(AbiLayout { size: offset, align: max_align, fields: abi_fields })
}

fn compute_variant_abi(cases: &[IrVariantDecl]) -> Option<AbiLayout> {
    let tag_size = 4usize;
    let tag_align = 4usize;
    let mut max_payload_size = 0usize;
    let mut max_payload_align = 1usize;
    for case in cases {
        let (payload_size, payload_align) = c_abi_variant_case_size_align(&case.kind)?;
        max_payload_size = max_payload_size.max(payload_size);
        max_payload_align = max_payload_align.max(payload_align);
    }
    let total_align = tag_align.max(max_payload_align);
    let payload_offset = tag_size + (total_align - (tag_size % total_align)) % total_align;
    let raw_size = if max_payload_size == 0 { tag_size } else { payload_offset + max_payload_size };
    let total_size = raw_size + (total_align - (raw_size % total_align)) % total_align;
    Some(AbiLayout { size: total_size, align: total_align, fields: vec![] })
}

fn c_abi_variant_case_size_align(kind: &IrVariantKind) -> Option<(usize, usize)> {
    match kind {
        IrVariantKind::Unit => Some((0, 1)),
        IrVariantKind::Tuple { fields } => {
            let mut size = 0usize;
            let mut align = 1usize;
            for f in fields {
                let (fs, fa) = c_abi_size_align(f)?;
                let padding = (fa - (size % fa)) % fa;
                size += padding + fs;
                align = align.max(fa);
            }
            Some((size, align))
        }
        IrVariantKind::Record { fields } => {
            let mut size = 0usize;
            let mut align = 1usize;
            for f in fields {
                let (fs, fa) = c_abi_size_align(&f.ty)?;
                let padding = (fa - (size % fa)) % fa;
                size += padding + fs;
                align = align.max(fa);
            }
            Some((size, align))
        }
    }
}

fn c_abi_size_align(ty: &Ty) -> Option<(usize, usize)> {
    match ty {
        Ty::Bool => Some((1, 1)),
        Ty::Int => Some((8, 8)),
        Ty::Float => Some((8, 8)),
        Ty::String => Some((16, 8)),
        Ty::Bytes => Some((16, 8)),
        Ty::Matrix => Some((16, 8)),
        Ty::RawPtr => Some((8, 8)),
        Ty::Unit => Some((0, 1)),
        Ty::Named(_, _) => None,
        Ty::Applied(_, _) => None,
        Ty::Tuple(elems) => {
            let mut size = 0usize;
            let mut align = 1usize;
            for e in elems {
                let (es, ea) = c_abi_size_align(e)?;
                let padding = (ea - (size % ea)) % ea;
                size += padding + es;
                align = align.max(ea);
            }
            let padding = (align - (size % align)) % align;
            size += padding;
            Some((size, align))
        }
        _ => None,
    }
}

#[derive(Debug, Default)]
struct DocInfo {
    doc: Option<String>,
    examples: Vec<String>,
    deprecated: Option<String>,
}

fn extract_docs(source: &str) -> HashMap<std::string::String, DocInfo> {
    let mut result = HashMap::new();
    let lines: Vec<&str> = source.lines().collect();

    for (i, line) in lines.iter().enumerate() {
        if line.starts_with(|c: char| c.is_whitespace()) { continue; }
        if let Some(name) = detect_decl_name(line.trim()) {
            result.insert(name, collect_preceding_doc(&lines, i));
        }
    }
    result
}

fn detect_decl_name(trimmed: &str) -> Option<std::string::String> {
    if let Some(rest) = trimmed.strip_prefix("fn ") {
        extract_decl_name(rest)
    } else if let Some(rest) = trimmed.strip_prefix("effect fn ") {
        extract_decl_name(rest)
    } else if let Some(rest) = trimmed.strip_prefix("type ") {
        extract_decl_name(rest)
    } else if let Some(rest) = trimmed.strip_prefix("let ") {
        extract_decl_name(rest)
    } else {
        None
    }
}

fn collect_preceding_doc(lines: &[&str], i: usize) -> DocInfo {
    let mut doc_lines = Vec::new();
    let mut note_lines = Vec::new();
    let mut examples = Vec::new();
    let mut deprecated = None;
    let mut j = i;
    while j > 0 {
        j -= 1;
        let prev = lines[j].trim();
        let (comment, is_doc) = if let Some(c) = prev.strip_prefix("/// ") {
            (Some(c), true)
        } else if let Some(c) = prev.strip_prefix("///") {
            (Some(c), true)
        } else if let Some(c) = prev.strip_prefix("// ") {
            (Some(c), false)
        } else if let Some(c) = prev.strip_prefix("//") {
            (Some(c), false)
        } else {
            (None, false)
        };
        match comment {
            Some(c) => {
                if let Some(ex) = c.strip_prefix("example: ") {
                    examples.push(ex.trim().to_string());
                } else if let Some(dep) = c.strip_prefix("deprecated: ") {
                    deprecated = Some(dep.trim().to_string());
                } else if c.starts_with("deprecated") {
                    deprecated = Some(String::new());
                } else if is_doc {
                    doc_lines.push(c.to_string());
                } else {
                    note_lines.push(c.to_string());
                }
            }
            None => {
                if prev.starts_with('@') {
                    if let Some(args) = prev
                        .strip_prefix("@deprecated(")
                        .and_then(|r| r.strip_suffix(')'))
                    {
                        let field = |k: &str| {
                            args.split(',').find_map(|p| {
                                p.trim()
                                    .strip_prefix(k)
                                    .map(|r| r.trim_start_matches([' ', '=']).trim_matches('"').to_string())
                            })
                        };
                        deprecated = Some(match (field("use"), field("note")) {
                            (Some(u), _) => format!("use {u}"),
                            (None, Some(n)) => n,
                            (None, None) => String::new(),
                        });
                    }
                    continue;
                }
                break;
            }
        }
    }
    let mut doc_lines = if doc_lines.is_empty() { note_lines } else { doc_lines };
    doc_lines.reverse();
    examples.reverse();
    let doc = if doc_lines.is_empty() { None } else { Some(doc_lines.join("\n")) };
    DocInfo { doc, examples, deprecated }
}

fn extract_decl_name(rest: &str) -> Option<std::string::String> {
    let rest = rest.trim();
    let name: std::string::String = rest.chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() { None } else { Some(name) }
}

#[cfg(test)]
mod attr_doc_tests {
    use super::extract_docs;

    #[test]
    fn docs_attach_through_attributes_and_deprecated_reads_the_attr() {
        let src = "\
// The old spelling.
@deprecated(since = 3, use = \"m.shout\")
fn yell(s: String) -> String = shout(s)

// Doc above an intrinsic.
@intrinsic(\"almide_rt_x\")
fn direct(s: String) -> String = _

@deprecated(since = 2, note = \"removed with the v2 surface\")
fn gone() -> Unit = ()
";
        let docs = extract_docs(src);
        let yell = &docs["yell"];
        assert_eq!(yell.doc.as_deref(), Some("The old spelling."));
        assert_eq!(yell.deprecated.as_deref(), Some("use m.shout"));
        let direct = &docs["direct"];
        assert_eq!(direct.doc.as_deref(), Some("Doc above an intrinsic."));
        assert_eq!(direct.deprecated, None);
        let gone = &docs["gone"];
        assert_eq!(gone.deprecated.as_deref(), Some("removed with the v2 surface"));
    }

    #[test]
    fn triple_slash_selects_the_doc_and_drops_notes_in_the_same_run() {
        let src = "\
// Design note: the split surface is exactly {split, split_once}.
/// The split-at-first-separator pair of `split`.
/// none ⇔ sep absent.
@intrinsic(\"almide_rt_string_split_once\")
fn split_once(s: String, sep: String) -> (String, String)? = _

// Plain run still documents.
fn plain() -> Unit = ()

///
fn empty_doc() -> Unit = ()
";
        let docs = extract_docs(src);
        assert_eq!(
            docs["split_once"].doc.as_deref(),
            Some("The split-at-first-separator pair of `split`.\nnone ⇔ sep absent.")
        );
        assert_eq!(docs["plain"].doc.as_deref(), Some("Plain run still documents."));
        assert_eq!(docs["empty_doc"].doc.as_deref(), Some(""));
    }

    #[test]
    fn a_body_level_let_does_not_take_a_top_level_fns_doc() {
        let src = "\
/// Number of elements satisfying `f`.
fn count[A](xs: List[A], f: (A) -> Bool) -> Int = 0

fn other(xs: List[Int]) -> Int = {
  let count = 3
  count
}

/// A top-level constant.
let limit = 4
";
        let docs = extract_docs(src);
        assert_eq!(docs["count"].doc.as_deref(), Some("Number of elements satisfying `f`."));
        assert_eq!(docs["limit"].doc.as_deref(), Some("A top-level constant."));
    }
}
