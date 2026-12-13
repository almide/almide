use std::collections::BTreeMap;

use wasm_encoder::reencode::{Error, Reencode};
use wasm_encoder::{CodeSection, EntityType, Function, FunctionSection, ImportSection, Module, TypeSection, ValType};

use almide_ir::{IrExprKind, IrFunction};

use crate::types_table::TypeTable;
use crate::SliceTy;

pub(crate) struct Declared {
    pub(crate) index: u32,
    pub(crate) module: String,
    pub(crate) name: String,
    pub(crate) narrow: Vec<u32>,
    pub(crate) effect: bool,
}

struct Narrow {
    stub: u32,
    ty: u32,
    shim: u32,
    arity: u32,
}

pub(crate) fn declare(bytes: &[u8], declared: &[Declared]) -> Result<Vec<u8>, String> {
    if declared.is_empty() {
        return Ok(bytes.to_vec());
    }
    let sc = scan(bytes)?;
    let base_imports = sc.base_imports;
    let mut stubs: BTreeMap<u32, Stub<'_>> = BTreeMap::new();
    for d in declared {
        if d.index < base_imports || (d.index - base_imports) as usize >= sc.func_types.len() {
            return Err(format!("import `{}.{}`: stub index {} is not a defined function", d.module, d.name, d.index));
        }
        stubs.insert(d.index, Stub { import: 0, ty: sc.func_types[(d.index - base_imports) as usize], decl: d });
    }
    for (k, s) in stubs.values_mut().enumerate() {
        s.import = base_imports + k as u32;
    }
    let keys: Vec<u32> = stubs.keys().copied().collect();
    let (narrows, new_types) = plan_narrows(&mut stubs, &sc)?;
    let mut re = Declare { base_imports, stubs, keys, narrows, new_types };
    let mut module = Module::new();
    re.parse_core_module(&mut module, wasmparser::Parser::new(0), bytes).map_err(|e| e.to_string())?;
    Ok(module.finish())
}

struct Scan {
    base_imports: u32,
    func_types: Vec<u32>,
    sigs: Vec<(Vec<ValType>, Vec<ValType>)>,
    memory64: bool,
}

fn val(v: &wasmparser::ValType) -> ValType {
    match v {
        wasmparser::ValType::I64 => ValType::I64,
        wasmparser::ValType::F32 => ValType::F32,
        wasmparser::ValType::F64 => ValType::F64,
        _ => ValType::I32,
    }
}

fn scan(bytes: &[u8]) -> Result<Scan, String> {
    let mut sc = Scan { base_imports: 0, func_types: Vec::new(), sigs: Vec::new(), memory64: false };
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        match payload.map_err(|e| e.to_string())? {
            wasmparser::Payload::ImportSection(r) => {
                for i in r.into_imports() {
                    sc.base_imports += u32::from(matches!(i.map_err(|e| e.to_string())?.ty, wasmparser::TypeRef::Func(_)));
                }
            }
            wasmparser::Payload::FunctionSection(r) => {
                sc.func_types = r.into_iter().collect::<Result<_, _>>().map_err(|e| e.to_string())?;
            }
            wasmparser::Payload::TypeSection(r) => {
                for t in r.into_iter_err_on_gc_types() {
                    let t = t.map_err(|e| e.to_string())?;
                    sc.sigs.push((t.params().iter().map(val).collect(), t.results().iter().map(val).collect()));
                }
            }
            wasmparser::Payload::MemorySection(r) => {
                for m in r {
                    sc.memory64 |= m.map_err(|e| e.to_string())?.memory64;
                }
            }
            _ => {}
        }
    }
    Ok(sc)
}

type Sig = (Vec<ValType>, Vec<ValType>);

fn plan_narrows(stubs: &mut BTreeMap<u32, Stub<'_>>, sc: &Scan) -> Result<(Vec<Narrow>, Vec<Sig>), String> {
    let mut narrows: Vec<Narrow> = Vec::new();
    let mut new_types: Vec<Sig> = Vec::new();
    for s in stubs.values_mut().filter(|s| !sc.memory64 && !s.decl.narrow.is_empty()) {
        let (mut params, results) = sc.sigs.get(s.ty as usize).cloned().ok_or("stub type out of range")?;
        for &p in &s.decl.narrow {
            if let Some(v) = params.get_mut(p as usize) {
                *v = ValType::I32;
            }
        }
        let shim = sc.base_imports + sc.func_types.len() as u32 + narrows.len() as u32;
        let ty = sc.sigs.len() as u32 + new_types.len() as u32;
        narrows.push(Narrow { stub: s.decl.index, ty: s.ty, shim, arity: params.len() as u32 });
        new_types.push((params, results));
        s.ty = ty;
    }
    Ok((narrows, new_types))
}

pub(crate) fn remap_index(func: u32, stubs: &[u32], base_imports: u32) -> u32 {
    if let Some(k) = stubs.iter().position(|&s| s == func) {
        return base_imports + k as u32;
    }
    if func < base_imports {
        return func;
    }
    let stubs_before = stubs.iter().filter(|&&s| s < func).count() as u32;
    func + stubs.len() as u32 - stubs_before
}

struct Stub<'a> {
    import: u32,
    ty: u32,
    decl: &'a Declared,
}

struct Declare<'a> {
    base_imports: u32,
    stubs: BTreeMap<u32, Stub<'a>>,
    keys: Vec<u32>,
    narrows: Vec<Narrow>,
    new_types: Vec<(Vec<ValType>, Vec<ValType>)>,
}

impl Declare<'_> {
    fn is_stub_ordinal(&self, j: usize) -> bool {
        self.stubs.contains_key(&(self.base_imports + j as u32))
    }
}

impl Reencode for Declare<'_> {
    type Error = std::convert::Infallible;

    fn function_index(&mut self, func: u32) -> Result<u32, Error<Self::Error>> {
        if let Some(n) = self.narrows.iter().find(|n| n.stub == func) {
            return Ok(n.shim);
        }
        Ok(remap_index(func, &self.keys, self.base_imports))
    }

    fn parse_type_section(
        &mut self,
        types: &mut TypeSection,
        section: wasmparser::TypeSectionReader<'_>,
    ) -> Result<(), Error<Self::Error>> {
        wasm_encoder::reencode::utils::parse_type_section(self, types, section)?;
        for (params, results) in &self.new_types {
            types.ty().function(params.clone(), results.clone());
        }
        Ok(())
    }

    fn parse_import_section(
        &mut self,
        imports: &mut ImportSection,
        section: wasmparser::ImportSectionReader<'_>,
    ) -> Result<(), Error<Self::Error>> {
        wasm_encoder::reencode::utils::parse_import_section(self, imports, section)?;
        for s in self.stubs.values() {
            imports.import(&s.decl.module, &s.decl.name, EntityType::Function(s.ty));
        }
        Ok(())
    }

    fn parse_function_section(
        &mut self,
        functions: &mut FunctionSection,
        section: wasmparser::FunctionSectionReader<'_>,
    ) -> Result<(), Error<Self::Error>> {
        for (j, t) in section.into_iter().enumerate() {
            let t = t?;
            if !self.is_stub_ordinal(j) {
                functions.function(self.type_index(t)?);
            }
        }
        for n in &self.narrows {
            functions.function(n.ty);
        }
        Ok(())
    }

    fn parse_code_section(
        &mut self,
        code: &mut CodeSection,
        section: wasmparser::CodeSectionReader<'_>,
    ) -> Result<(), Error<Self::Error>> {
        for (j, body) in section.into_iter().enumerate() {
            let body = body?;
            if !self.is_stub_ordinal(j) {
                self.parse_function_body(code, body)?;
            }
        }
        for n in &self.narrows {
            let s = &self.stubs[&n.stub];
            let mut f = Function::new([]);
            let mut i = f.instructions();
            for p in 0..n.arity {
                i.local_get(p);
                if s.decl.narrow.contains(&p) {
                    i.i32_wrap_i64();
                }
            }
            i.call(s.import);
            i.end();
            code.function(&f);
        }
        Ok(())
    }
}

pub(crate) fn extern_import(f: &IrFunction, params: &[SliceTy], ret: Option<SliceTy>, types: &TypeTable) -> Result<Option<(String, String)>, String> {
    if f.extern_attrs.is_empty() {
        return Ok(None);
    }
    let Some(a) = f.extern_attrs.iter().find(|a| a.target.as_str() == "wasm") else {
        return Err(format!("extern-native:{}", f.name));
    };
    if !matches!(f.body.kind, IrExprKind::Hole) {
        return Ok(None);
    }
    for (p, t) in f.params.iter().zip(params) {
        if !matches!(t, SliceTy::Scalar(_)) {
            return Err(format!("extern-ty:{}:{}", f.name, p.name));
        }
    }
    let fallible = |ok: crate::ETy, err: crate::ETy| {
        matches!(types.el(ok), SliceTy::Scalar(_) | SliceTy::Unit) && types.el(err) == crate::STR
    };
    let host_ret = match ret {
        None | Some(SliceTy::Scalar(_)) => true,
        Some(SliceTy::Result(ok, err)) => fallible(ok, err),
        _ => false,
    };
    if !host_ret {
        return Err(format!("extern-ret:{}", f.name));
    }
    Ok(Some((a.module.as_str().to_string(), a.function.as_str().to_string())))
}
