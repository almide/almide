#[derive(Clone, Debug)]
pub struct AlmideSet<T> {
    items: std::vec::Vec<Option<T>>,
    dead: usize,
    lookup: AlmideKeyLookup,
}

impl<T> Default for AlmideSet<T> {
    fn default() -> Self { AlmideSet::new() }
}

impl<T> AlmideSet<T> {
    pub fn new() -> Self {
        AlmideSet { items: std::vec::Vec::new(), dead: 0, lookup: AlmideKeyLookup::Linear }
    }
    pub fn len(&self) -> usize {
        self.items.len() - self.dead
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn iter(&self) -> std::iter::Flatten<std::slice::Iter<'_, Option<T>>> {
        self.items.iter().flatten()
    }
}

impl<T: PartialEq + 'static> AlmideSet<T> {
    #[inline]
    fn position_with<Q: ?Sized + AlmideKeySame>(&self, value: &Q, h: Option<u64>) -> Option<usize>
    where T: std::borrow::Borrow<Q> {
        let is_v = |e: &Option<T>| matches!(e, Some(x) if x.borrow().almide_key_same(value));
        match (&self.lookup, h) {
            (AlmideKeyLookup::Built(ix), Some(h)) => ix.find(h, |p| is_v(&self.items[p])),
            _ => self.items.iter().position(is_v),
        }
    }

    #[inline]
    fn position<Q: ?Sized + AlmideKeySame + AlmideMapKey>(&self, value: &Q) -> Option<usize>
    where T: std::borrow::Borrow<Q> {
        if let Some(found) = self.lookup.ordered_position(value) {
            return found;
        }
        self.position_with(value, self.lookup.hash_for(value))
    }

    fn to_ordered(&mut self) {
        self.items.retain(Option::is_some);
        self.dead = 0;
        self.lookup.rebuild_ordered(self.items.iter().flatten());
    }

    #[inline]
    fn note_push(&mut self, h: Option<u64>) {
        if let AlmideKeyLookup::Built(ix) = &mut self.lookup {
            if let Some(h) = h {
                ix.push(h);
            }
            if ix.flooded() {
                self.to_ordered();
            }
            return;
        }
        if matches!(self.lookup, AlmideKeyLookup::Linear) && self.items.len() >= ALMIDE_MAP_INDEX_THRESHOLD {
            self.lookup.build(self.items.iter().flatten(), self.items.len());
        }
    }

    /// Append if absent (preserves first-seen order). Returns true if inserted.
    pub fn insert(&mut self, value: T) -> bool {
        if let Some(found) = self.lookup.ordered_position(&value) {
            if found.is_some() {
                return false;
            }
            let p = self.items.len();
            let b = value.almide_key_bytes();
            self.items.push(Some(value));
            if let (AlmideKeyLookup::Ordered(t), Some(b)) = (&mut self.lookup, b) {
                t.insert(b, p);
            }
            return true;
        }
        let h = self.lookup.hash_for(&value);
        if self.position_with(&value, h).is_some() {
            return false;
        }
        self.items.push(Some(value));
        self.note_push(h);
        true
    }
    pub fn contains<Q: ?Sized + AlmideKeySame + AlmideMapKey>(&self, value: &Q) -> bool
    where T: std::borrow::Borrow<Q> {
        self.position(value).is_some()
    }
    /// Remove, keeping the order of the survivors: an indexed set leaves a
    /// hole (amortized O(1), #3691), a linear one shifts. Returns true if
    /// present.
    pub fn remove(&mut self, value: &T) -> bool {
        let Some(i) = self.position(value) else { return false };
        if let AlmideKeyLookup::Ordered(t) = &mut self.lookup {
            if let Some(b) = value.almide_key_bytes() {
                t.remove(&b);
            }
            self.items[i] = None;
            self.dead += 1;
            if self.dead * 2 > self.items.len() {
                self.to_ordered();
            }
            return true;
        }
        let AlmideKeyLookup::Built(ix) = &mut self.lookup else {
            self.items.remove(i);
            return true;
        };
        ix.kill(i);
        self.items[i] = None;
        self.dead += 1;
        if self.dead * 2 > self.items.len() {
            let items = &self.items;
            ix.retain(|p| items[p].is_some());
            self.items.retain(Option::is_some);
            self.dead = 0;
        }
        true
    }
}

impl<T: AlmideRepr> AlmideRepr for AlmideSet<T> {
    fn almide_repr(&self) -> String {
        let mut o = String::from("set.from_list([");
        for (i, e) in self.iter().enumerate() {
            if i > 0 { o.push_str(", "); }
            o.push_str(&e.almide_repr());
        }
        o.push_str("])");
        o
    }
}

impl<T: PartialEq + 'static> PartialEq for AlmideSet<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|x| other.contains(x))
    }
}

impl<T: PartialEq + 'static> FromIterator<T> for AlmideSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut s = AlmideSet::new();
        for x in iter {
            s.insert(x);
        }
        s
    }
}

impl<T: PartialEq + 'static, const N: usize> From<[T; N]> for AlmideSet<T> {
    fn from(arr: [T; N]) -> Self {
        arr.into_iter().collect()
    }
}

impl<T> IntoIterator for AlmideSet<T> {
    type Item = T;
    type IntoIter = std::iter::Flatten<std::vec::IntoIter<Option<T>>>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter().flatten()
    }
}

impl<'a, T> IntoIterator for &'a AlmideSet<T> {
    type Item = &'a T;
    type IntoIter = std::iter::Flatten<std::slice::Iter<'a, Option<T>>>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter().flatten()
    }
}

pub fn almide_rt_set_new<T>() -> AlmideSet<T> { AlmideSet::new() }
pub fn almide_rt_set_from_list<T: PartialEq + Clone + 'static>(xs: &[T]) -> AlmideSet<T> { xs.iter().cloned().collect() }
pub fn almide_rt_set_insert<T: PartialEq + Clone + 'static>(s: &AlmideSet<T>, value: T) -> AlmideSet<T> { let mut s = s.clone(); s.insert(value); s }
pub fn almide_rt_set_remove<T: PartialEq + Clone + 'static>(s: &AlmideSet<T>, value: T) -> AlmideSet<T> { let mut s = s.clone(); s.remove(&value); s }
pub fn almide_rt_set_insert_owned<T: PartialEq + Clone + 'static>(mut s: AlmideSet<T>, value: T) -> AlmideSet<T> { s.insert(value); s }
pub fn almide_rt_set_remove_owned<T: PartialEq + Clone + 'static>(mut s: AlmideSet<T>, value: T) -> AlmideSet<T> { s.remove(&value); s }
pub fn almide_rt_set_contains<T: PartialEq + 'static, Q: ?Sized + AlmideKeySame + AlmideMapKey>(s: &AlmideSet<T>, value: &Q) -> bool
where T: std::borrow::Borrow<Q> { s.contains(value) }
pub fn almide_rt_set_len<T>(s: &AlmideSet<T>) -> i64 { s.len() as i64 }
pub fn almide_rt_set_is_empty<T>(s: &AlmideSet<T>) -> bool { s.is_empty() }
pub fn almide_rt_set_to_list<T: Clone>(s: &AlmideSet<T>) -> AlmideList<T> { s.iter().cloned().collect() }
pub fn almide_rt_set_union<T: PartialEq + Clone + 'static>(a: &AlmideSet<T>, b: &AlmideSet<T>) -> AlmideSet<T> {
    let mut r = a.clone();
    for x in b.iter() { r.insert(x.clone()); }
    r
}
pub fn almide_rt_set_intersection<T: PartialEq + Clone + 'static>(a: &AlmideSet<T>, b: &AlmideSet<T>) -> AlmideSet<T> {
    a.iter().filter(|x| b.contains(x)).cloned().collect()
}
pub fn almide_rt_set_difference<T: PartialEq + Clone + 'static>(a: &AlmideSet<T>, b: &AlmideSet<T>) -> AlmideSet<T> {
    a.iter().filter(|x| !b.contains(x)).cloned().collect()
}
pub fn almide_rt_set_symmetric_difference<T: PartialEq + Clone + 'static>(a: &AlmideSet<T>, b: &AlmideSet<T>) -> AlmideSet<T> {
    let mut r: AlmideSet<T> = a.iter().filter(|x| !b.contains(x)).cloned().collect();
    for x in b.iter() { if !a.contains(x) { r.insert(x.clone()); } }
    r
}
pub fn almide_rt_set_is_subset<T: PartialEq + 'static>(a: &AlmideSet<T>, b: &AlmideSet<T>) -> bool { a.iter().all(|x| b.contains(x)) }
pub fn almide_rt_set_is_disjoint<T: PartialEq + 'static>(a: &AlmideSet<T>, b: &AlmideSet<T>) -> bool { a.iter().all(|x| !b.contains(x)) }
pub fn almide_rt_set_filter<T: PartialEq + Clone + 'static>(s: &AlmideSet<T>, f: std::rc::Rc<dyn Fn(T) -> bool>) -> AlmideSet<T> { let f = move |a| f(a); s.iter().filter(|x| f((*x).clone())).cloned().collect() }
pub fn almide_rt_set_map<T: PartialEq + Clone, U: PartialEq + 'static>(s: &AlmideSet<T>, f: std::rc::Rc<dyn Fn(T) -> U>) -> AlmideSet<U> { let f = move |a| f(a); s.iter().cloned().map(f).collect() }
pub fn almide_rt_set_fold<T: Clone, B>(s: &AlmideSet<T>, init: B, f: std::rc::Rc<dyn Fn(B, T) -> B>) -> B { let f = move |a, b| f(a, b); s.iter().cloned().fold(init, f) }
pub fn almide_rt_set_each<T: Clone>(s: &AlmideSet<T>, f: std::rc::Rc<dyn Fn(T)>) { let f = move |a| f(a); for x in s { f(x.clone()); } }
pub fn almide_rt_set_any<T: Clone>(s: &AlmideSet<T>, f: std::rc::Rc<dyn Fn(T) -> bool>) -> bool { let f = move |a| f(a); s.iter().any(|x| f(x.clone())) }
pub fn almide_rt_set_all<T: Clone>(s: &AlmideSet<T>, f: std::rc::Rc<dyn Fn(T) -> bool>) -> bool { let f = move |a| f(a); s.iter().all(|x| f(x.clone())) }
