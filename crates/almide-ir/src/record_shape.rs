use almide_base::intern::Sym;
use almide_lang::types::Ty;
use crate::{IrProgram, IrTypeDecl, IrTypeDeclKind};

/// One declared record type, as the index matches it.
#[derive(Debug, Clone)]
pub struct RecordShape {
    /// The IR decl name (`R`, or `m.R` for a module type).
    pub name: Sym,
    /// The caller's spelling of the type (native: the Rust struct name).
    pub label: String,
    /// Field names and declared types, in declaration order.
    pub fields: Vec<(Sym, Ty)>,
    /// The decl's generic parameter names, in declaration order.
    pub generics: Vec<Sym>,
}

/// A match: the declared shape and, per generic parameter, the type the
/// structural record binds it to (`None` when no field pins it).
pub type ShapeMatch<'a> = (&'a RecordShape, Vec<Option<Ty>>);

/// Every declared record type. A structural record is never one of them: a
/// value of a declared type carries `Ty::Named` from the checker, and a closed
/// anonymous type is its own type (#5375, #5427).
#[derive(Debug, Clone, Default)]
pub struct RecordShapeIndex {
    shapes: Vec<RecordShape>,
}

impl RecordShapeIndex {
    /// Index the program's record decls (entry first, then each module, in
    /// declaration order), spelling each with `label`.
    pub fn build(program: &IrProgram, label: impl Fn(&IrTypeDecl) -> String) -> Self {
        let mut index = Self::default();
        let decls = program.type_decls.iter()
            .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()));
        for td in decls {
            if let IrTypeDeclKind::Record { fields } = &td.kind {
                let generics: Vec<Sym> = td.generics.iter().flatten().map(|g| g.name).collect();
                let fields: Vec<(Sym, Ty)> = fields.iter().map(|f| (f.name, f.ty.clone())).collect();
                index.shapes.push(RecordShape { name: td.name, label: label(td), fields, generics });
            }
        }
        index
    }

    /// The declared record type a structural record is: none.
    pub fn lookup(&self, _fields: &[(Sym, Ty)]) -> Option<ShapeMatch<'_>> {
        None
    }

    /// [`Self::lookup`] restricted to the generic decls: none.
    pub fn lookup_generic(&self, _fields: &[(Sym, Ty)]) -> Option<ShapeMatch<'_>> {
        None
    }

    /// Every declared shape a structural record is: none.
    pub fn matching<'a>(&'a self, _fields: &'a [(Sym, Ty)]) -> impl Iterator<Item = &'a RecordShape> + 'a {
        self.shapes.iter().filter(|_| false)
    }

    /// The declared shape's label for `fields`: none.
    pub fn label_for(&self, _fields: &[(Sym, Ty)]) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use almide_base::intern::sym;

    #[test]
    fn a_structural_record_is_no_declared_record() {
        let ix = RecordShapeIndex { shapes: vec![RecordShape {
            name: sym("R"),
            label: "R".into(),
            fields: vec![(sym("v"), Ty::String), (sym("n"), Ty::Int)],
            generics: Vec::new(),
        }] };
        let same = vec![(sym("n"), Ty::Int), (sym("v"), Ty::String)];
        assert!(ix.lookup(&same).is_none());
        assert!(ix.label_for(&same).is_none());
        assert_eq!(ix.matching(&same).count(), 0);
    }
}
