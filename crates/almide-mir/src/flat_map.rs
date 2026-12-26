use crate::ValueId;

/// A map from value to `V` kept as one ordered run. Values are numbered in the order they are
/// made, so an insert is almost always a push, and the copy a branch takes is one block copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlatMap<V>(Vec<(ValueId, V)>);

impl<V> Default for FlatMap<V> {
    fn default() -> Self {
        FlatMap(Vec::new())
    }
}

pub(crate) struct Entry<'m, V> {
    map: &'m mut FlatMap<V>,
    key: ValueId,
}

impl<'m, V> Entry<'m, V> {
    pub(crate) fn or_insert(self, value: V) -> &'m mut V {
        let at = match self.map.find(self.key) {
            Ok(at) => at,
            Err(at) => {
                self.map.0.insert(at, (self.key, value));
                at
            }
        };
        &mut self.map.0[at].1
    }
}

impl<V> FlatMap<V> {
    pub(crate) fn new() -> Self {
        FlatMap::default()
    }

    fn find(&self, k: ValueId) -> Result<usize, usize> {
        match self.0.last() {
            None => Err(0),
            Some((last, _)) if *last < k => Err(self.0.len()),
            _ => self.0.binary_search_by_key(&k, |(key, _)| *key),
        }
    }

    pub(crate) fn get(&self, k: &ValueId) -> Option<&V> {
        self.find(*k).ok().map(|at| &self.0[at].1)
    }

    pub(crate) fn get_mut(&mut self, k: &ValueId) -> Option<&mut V> {
        self.find(*k).ok().map(|at| &mut self.0[at].1)
    }

    pub(crate) fn contains_key(&self, k: &ValueId) -> bool {
        self.find(*k).is_ok()
    }

    pub(crate) fn insert(&mut self, k: ValueId, v: V) -> Option<V> {
        match self.find(k) {
            Ok(at) => Some(std::mem::replace(&mut self.0[at].1, v)),
            Err(at) => {
                self.0.insert(at, (k, v));
                None
            }
        }
    }

    pub(crate) fn remove(&mut self, k: &ValueId) -> Option<V> {
        self.find(*k).ok().map(|at| self.0.remove(at).1)
    }

    pub(crate) fn entry(&mut self, key: ValueId) -> Entry<'_, V> {
        Entry { map: self, key }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&ValueId, &V)> {
        self.0.iter().map(|(k, v)| (k, v))
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &ValueId> {
        self.0.iter().map(|(k, _)| k)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.0.iter().map(|(_, v)| v)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.0.iter_mut().map(|(_, v)| v)
    }

    /// Every key either side holds, in order, with what each side holds for it.
    pub(crate) fn beside<'a>(&'a self, other: &'a FlatMap<V>) -> impl Iterator<Item = (ValueId, Option<&'a V>, Option<&'a V>)> {
        let (mut a, mut b) = (self.0.iter().peekable(), other.0.iter().peekable());
        std::iter::from_fn(move || {
            let k = match (a.peek(), b.peek()) {
                (Some((x, _)), Some((y, _))) => *x.min(y),
                (Some((x, _)), None) => *x,
                (None, Some((y, _))) => *y,
                (None, None) => return None,
            };
            Some((k, a.next_if(|(x, _)| *x == k).map(|(_, v)| v), b.next_if(|(y, _)| *y == k).map(|(_, v)| v)))
        })
    }

    /// The union of both, in order; `both` settles a key the two sides share.
    pub(crate) fn merged(&self, other: &FlatMap<V>, both: impl Fn(&V, &V) -> V) -> FlatMap<V>
    where
        V: Clone,
    {
        let pick = |x: Option<&V>, y: Option<&V>| match (x, y) {
            (Some(x), Some(y)) => both(x, y),
            (x, y) => x.or(y).expect("a key one side holds").clone(),
        };
        FlatMap(self.beside(other).map(|(k, x, y)| (k, pick(x, y))).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The ordered run answers as the tree map the verifier used before it, step by step.
    #[test]
    fn answers_as_a_tree_map() {
        let (mut flat, mut tree) = (FlatMap::new(), BTreeMap::new());
        let mut x = 7u32;
        for step in 0..4000u32 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let k = ValueId(if step % 3 == 0 { step } else { (x >> 8) % 300 });
            match (x >> 4) % 4 {
                0 => assert_eq!(flat.remove(&k), tree.remove(&k)),
                1 => {
                    *flat.entry(k).or_insert(0) += 1;
                    *tree.entry(k).or_insert(0) += 1;
                }
                _ => assert_eq!(flat.insert(k, step), tree.insert(k, step)),
            }
            assert_eq!(flat.get(&k), tree.get(&k));
            assert_eq!(flat.contains_key(&ValueId(step % 300)), tree.contains_key(&ValueId(step % 300)));
        }
        assert!(flat.iter().eq(tree.iter()));
    }

    #[test]
    fn a_merge_keeps_every_key_once_and_in_order() {
        let of = |ks: &[u32]| ks.iter().fold(FlatMap::new(), |mut m, k| { m.insert(ValueId(*k), *k as i64); m });
        let m = of(&[1, 3, 5]).merged(&of(&[2, 3, 9]), |a, b| a * 10 + b);
        assert!(m.iter().map(|(k, v)| (k.0, *v)).eq([(1, 1), (2, 2), (3, 33), (5, 5), (9, 9)]));
    }
}
