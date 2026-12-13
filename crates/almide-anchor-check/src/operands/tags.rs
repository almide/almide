use super::*;

include!("writes_memory_table.rs");

macro_rules! define_may_write_memory {
    ($( @$proposal:ident $op:ident $({ $($arg:ident: $argty:ty),* })? => $visit:ident ($($ann:tt)*))*) => {
        pub(crate) fn may_write_memory(op: &Op<'_>) -> bool {
            if store_width(op).is_some() {
                return true;
            }
            #[allow(unreachable_patterns)]
            match op {
                $( Op::$op { .. } => writes_memory!($op), )*
                _ => true,
            }
        }
    };
}
wasmparser::for_each_operator!(define_may_write_memory);

pub(crate) fn readonly_calls(bodies: &[Body<'_>], imports: u32) -> HashSet<u32> {
    let mut ro = vec![true; bodies.len()];
    loop {
        let mut changed = false;
        for i in 0..bodies.len() {
            if !ro[i] {
                continue;
            }
            let ops = &bodies[i].ops;
            let writes = ops.iter().enumerate().any(|(k, op)| match op {
                Op::Call { .. } if matches!(ops.get(k + 1), Some(Op::Unreachable)) => false,
                Op::Call { function_index } | Op::ReturnCall { function_index } => {
                    function_index.checked_sub(imports).and_then(|d| ro.get(d as usize).copied()) != Some(true)
                }
                o => may_write_memory(o),
            });
            if writes {
                ro[i] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    (0..bodies.len()).filter(|&i| ro[i]).map(|i| i as u32 + imports).collect()
}

impl Flow<'_, '_> {
    pub(crate) fn with_readonly(mut self, ro: HashSet<u32>) -> Self {
        self.ro_calls = ro;
        self
    }

    fn may_write(&self, op: &Op<'_>) -> bool {
        match op {
            Op::Call { function_index } if self.ro_calls.contains(function_index) => false,
            o => may_write_memory(o),
        }
    }

    fn forward(&self, u: usize, p: usize) -> bool {
        let mut c = self.parent[u];
        while let Some(s) = c {
            if matches!(self.b.ops[s], Op::Loop { .. }) && self.close[s] < p {
                return false;
            }
            c = self.parent[s];
        }
        true
    }

    fn same_since(&self, x: &T, y: &T, fuel: u32) -> bool {
        if fuel == 0 {
            return false;
        }
        let (cx, cy) = (chain(x), chain(y));
        let kept = |s1: Src, u: usize, v: usize| u < v && self.forward(u, v) && !self.window(u, v).into_iter().any(|k| self.writes(k, s1));
        if cx.iter().any(|&(s1, u)| cy.iter().any(|&(s2, v)| s1 == s2 && kept(s1, u, v))) {
            return true;
        }
        match (pl(x), pl(y)) {
            (T::Const(a), T::Const(b)) => a == b,
            (T::Op(n, xs), T::Op(m, ys)) => n == m && xs.len() == ys.len() && xs.iter().zip(ys).all(|(a, b)| self.same_since(a, b, fuel - 1)),
            (T::Load { name: n1, off: o1, addr: a1, site: s1 }, T::Load { name: n2, off: o2, addr: a2, site: s2 }) => {
                n1 == n2
                    && o1 == o2
                    && s1 < s2
                    && self.forward(*s1, *s2)
                    && self.same_since(a1, a2, fuel - 1)
                    && !self.window(*s1, *s2).into_iter().any(|k| self.may_write(&self.b.ops[k]))
            }
            _ => false,
        }
    }

    fn implied_tags(&self, q: usize, c: u64, fuel: u32) -> Vec<T> {
        if fuel == 0 {
            return Vec::new();
        }
        let arg = |p: usize, k: usize| self.b.args.get(p).and_then(|a| a.get(k)).copied().flatten();
        match self.b.ops[q] {
            Op::I32Eq => {
                let mut out = Vec::new();
                for (l, k) in [(arg(q, 0), arg(q, 1)), (arg(q, 1), arg(q, 0))] {
                    if let (Some(l), Some(k)) = (l, k) {
                        let tag_load = matches!(self.b.ops[l], Op::I32Load { memarg } if memarg.offset == PAYLOAD as u64);
                        let case = matches!(self.b.ops[k], Op::I32Const { value } if i64::from(value) == c as i64);
                        if tag_load && case {
                            out.push(self.arg(l, 0, FUEL));
                        }
                    }
                }
                out
            }
            Op::End => {
                let Some(s) = (0..q).rev().find(|&s| self.close[s] == q) else { return Vec::new() };
                if !matches!(self.b.ops[s], Op::If { .. }) {
                    return Vec::new();
                }
                let Some(e) = (s + 1..q).find(|&k| self.parent[k] == Some(s) && matches!(self.b.ops[k], Op::Else)) else {
                    return Vec::new();
                };
                if !arg(q, 0).is_some_and(|v| v > e && matches!(self.b.ops[v], Op::I32Const { value: 0 })) {
                    return Vec::new();
                }
                let mut out = Vec::new();
                if let Some(cq) = arg(s, 0) {
                    out.extend(self.implied_tags(cq, c, fuel - 1));
                }
                if let Some(tv) = arg(e, 0) {
                    out.extend(self.implied_tags(tv, c, fuel - 1));
                }
                out
            }
            _ => Vec::new(),
        }
    }
}

pub(crate) fn case_guarded(fl: &Flow<'_, '_>, p: usize, c: u64) -> Result<(), String> {
    let addr = fl.arg(p, 0, FUEL);
    let mut s = fl.parent[p];
    while let Some(i) = s {
        let then_arm = matches!(fl.b.ops[i], Op::If { .. })
            && !(i + 1..p).any(|k| fl.parent[k] == Some(i) && matches!(fl.b.ops[k], Op::Else));
        if then_arm {
            if let Some(q) = fl.b.args.get(i).and_then(|a| a.first()).copied().flatten() {
                if fl.implied_tags(q, c, 16).iter().any(|x| fl.same_since(x, &addr, FUEL)) {
                    return Ok(());
                }
            }
        }
        s = fl.parent[i];
    }
    Err(format!("no enclosing test of tag {c} on its address {addr:?}"))
}

#[cfg(test)]
mod writes_memory_tests {
    use super::*;

    #[test]
    fn an_operator_outside_the_read_only_table_may_write() {
        assert!(may_write_memory(&Op::Suspend { tag_index: 0 }));
        assert!(may_write_memory(&Op::Switch { cont_type_index: 0, tag_index: 0 }));
        assert!(may_write_memory(&Op::Call { function_index: 0 }));
        assert!(may_write_memory(&Op::MemoryFill { mem: 0 }));
        assert!(!may_write_memory(&Op::LocalGet { local_index: 0 }));
        assert!(!may_write_memory(&Op::I32Add));
        assert!(!may_write_memory(&Op::MemorySize { mem: 0 }));
    }
}
