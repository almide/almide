use std::path::{Path, PathBuf};
use std::sync::RwLock;

use almide_lang::ast::{AttrValue, Attribute, ExternAttr};

use crate::effect::Effect;
use crate::IrFunction;

pub const NATIVE_DECLARATION_ATTRS: &[&str] = &[
    "category",
    "fs_path",
    "fs_glob",
    "fs_temp",
    "fs_root",
    "fs_reads",
    "env_name",
    "net_host",
    "net_url",
    "spawns_process",
    "signals_process",
    "place_judge",
];

pub const NATIVE_BINDING_ATTRS: &[&str] = &["intrinsic"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Distrust {
    pub why: String,
    pub fix: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed {
    pub package: String,
    pub module: String,
    pub file: PathBuf,
    pub name: String,
    pub key: String,
    pub effects: Vec<Effect>,
    pub fetched: bool,
    pub distrust: Option<Distrust>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub effects: Vec<Effect>,
    pub distrust: Option<Distrust>,
}

static REVIEWED: RwLock<Vec<Reviewed>> = RwLock::new(Vec::new());

static DEBT: RwLock<(Vec<String>, bool)> = RwLock::new((Vec::new(), false));

pub fn install_debt(modules: Vec<String>, refused: bool) {
    *DEBT.write().unwrap_or_else(|p| p.into_inner()) = (modules, refused);
}

pub fn on_debt(module: &str) -> bool {
    DEBT.read().unwrap_or_else(|p| p.into_inner()).0.iter().any(|m| m == module)
}

pub fn debt_refused(module: &str) -> bool {
    let held = DEBT.read().unwrap_or_else(|p| p.into_inner());
    held.1 && held.0.iter().any(|m| m == module)
}

pub fn install(found: Vec<Reviewed>) {
    let mut held = REVIEWED.write().unwrap_or_else(|p| p.into_inner());
    for r in found {
        if !held.contains(&r) {
            held.push(r);
        }
    }
}

pub fn is_empty() -> bool {
    REVIEWED.read().unwrap_or_else(|p| p.into_inner()).is_empty()
}

fn any(matches: impl Fn(&Reviewed) -> bool) -> bool {
    REVIEWED.read().unwrap_or_else(|p| p.into_inner()).iter().any(matches)
}

pub fn binds_native_code(externs: &[ExternAttr], attrs: &[Attribute]) -> bool {
    externs.iter().any(|a| almide_lang::types::extern_abi::native_extern_kind(a.target.as_str()).is_some())
        || attrs.iter().any(|a| NATIVE_BINDING_ATTRS.contains(&a.name.as_str()))
}

fn word(a: &Attribute) -> String {
    let args: Vec<String> = a
        .args
        .iter()
        .map(|x| {
            let v = match &x.value {
                AttrValue::String { value } => format!("{value:?}"),
                AttrValue::Int { value } => value.to_string(),
                AttrValue::Bool { value } => value.to_string(),
                AttrValue::Ident { name } => name.as_str().to_string(),
            };
            match &x.name {
                Some(n) => format!("{}={v}", n.as_str()),
                None => v,
            }
        })
        .collect();
    format!("@{}({})", a.name.as_str(), args.join(","))
}

pub fn declaration_key<'a>(name: &str, params: impl IntoIterator<Item = &'a str>, externs: &[ExternAttr], attrs: &[Attribute]) -> String {
    let params: Vec<&str> = params.into_iter().collect();
    let mut externs: Vec<String> =
        externs.iter().map(|e| format!("{}:{}:{}", e.target.as_str(), e.module.as_str(), e.function.as_str())).collect();
    externs.extend(attrs.iter().filter(|a| NATIVE_BINDING_ATTRS.contains(&a.name.as_str())).map(word));
    let mut words: Vec<String> = attrs.iter().filter(|a| NATIVE_DECLARATION_ATTRS.contains(&a.name.as_str())).map(word).collect();
    words.sort();
    format!("{name}({}) {} {}", params.join(","), externs.join(";"), words.join(" "))
}

fn key_of(func: &IrFunction) -> String {
    declaration_key(func.name.as_str(), func.params.iter().map(|p| p.name.as_str()), &func.extern_attrs, &func.attrs)
}

fn covering(package: &str, func: &IrFunction, also: impl Fn(&Reviewed) -> bool) -> bool {
    if !binds_native_code(&func.extern_attrs, &func.attrs) || is_empty() {
        return false;
    }
    let key = key_of(func);
    any(|r| r.package == package && r.name == func.name.as_str() && r.key == key && also(r))
}

pub fn covers(package: &str, func: &IrFunction) -> bool {
    covering(package, func, |_| true)
}

pub fn fetched_native(package: &str, func: &IrFunction) -> bool {
    covering(package, func, |r| r.fetched)
}

pub fn any_fetched_native() -> bool {
    any(|r| r.fetched)
}

pub fn member(module: &str, name: &str) -> Option<Member> {
    let held = REVIEWED.read().unwrap_or_else(|p| p.into_inner());
    held.iter()
        .find(|r| !r.module.is_empty() && r.module == module && r.name == name)
        .map(|r| Member { effects: r.effects.clone(), distrust: r.distrust.clone() })
}

pub fn covers_source(file: &str, name: &str, key: &str) -> bool {
    trust_of_source(file, name, key).is_some()
}

pub fn trust_of_source(file: &str, name: &str, key: &str) -> Option<Option<Distrust>> {
    if is_empty() {
        return None;
    }
    let file = std::fs::canonicalize(Path::new(file)).unwrap_or_else(|_| PathBuf::from(file));
    let held = REVIEWED.read().unwrap_or_else(|p| p.into_inner());
    held.iter().find(|r| r.file == file && r.name == name && r.key == key).map(|r| r.distrust.clone())
}

pub fn declared_effects(attrs: &[Attribute]) -> Vec<Effect> {
    let mut out: Vec<Effect> = attrs
        .iter()
        .filter(|a| a.name.as_str() == "category")
        .flat_map(|a| a.args.iter())
        .filter_map(|x| match &x.value {
            AttrValue::String { value } => Effect::from_name(value),
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}
