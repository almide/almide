use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn resolve_named_fn(&self, name: &str) -> Option<usize> {
        self.cur_module
            .and_then(|m| {
                self.table.by_name.get(&format!("{m}.{name}")).or_else(|| {
                    name.contains('.').then(|| self.table.by_name.get(&format!("{m}.{m}.{name}"))).flatten()
                })
            })
            .or_else(|| self.table.by_name.get(name))
            .copied()
            .or_else(|| self.resolve_qualified(name))
            .or_else(|| self.resolve_method_suffix(name))
    }

    pub(crate) fn resolve_method_suffix(&self, name: &str) -> Option<usize> {
        if !name.contains('.') {
            return None;
        }
        let suffix = format!(".{name}");
        let mut hits = self.table.by_name.iter().filter(|(k, _)| k.ends_with(&suffix));
        let first = hits.next()?;
        if hits.next().is_some() {
            return None;
        }
        Some(*first.1)
    }

    pub(crate) fn resolve_qualified(&self, key: &str) -> Option<usize> {
        self.table.by_name.get(key).copied().or_else(|| {
            let impl_fn = crate::whitelist::impl_of_surface(key)?;
            let exempt = crate::whitelist::tier_of(impl_fn)?;
            let i = self.table.impl_index.get(impl_fn).copied()?;
            let info = &self.table.infos[i];
            let coupled = |t: &SliceTy| {
                match t {
                    SliceTy::Option(_)
                    | SliceTy::Result(..)
                    | SliceTy::Map(..)
                    | SliceTy::Set(_)
                    | SliceTy::Tuple(_)
                    | SliceTy::Named(_) => true,
                    SliceTy::List(h) => self.types.el(*h).slot_size() == 4,
                    _ => false,
                }
            };
            if !exempt && (info.params.iter().any(coupled) || info.ret.as_ref().is_some_and(coupled))
            {
                return None;
            }
            Some(i)
        })
    }
}
