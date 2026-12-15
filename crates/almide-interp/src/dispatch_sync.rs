impl<'a> Interpreter<'a> {
    pub(crate) fn sync_value(&self, v: &Value, ty: &Ty) -> Result<Option<Value>, String> {
        use almide_lang::types::constructor::TypeConstructorId as C;
        match (v, ty) {
            (Value::Option(Some(x)), Ty::Applied(C::Option, ts)) if ts.len() == 1 => Ok(self
                .sync_value(x, &ts[0])?
                .map(|r| Value::Option(Some(Box::new(r))))),
            (Value::Result(Ok(x)), Ty::Applied(C::Result, ts)) if ts.len() == 2 => {
                Ok(self.sync_value(x, &ts[0])?.map(|r| Value::Result(Ok(Box::new(r)))))
            }
            (Value::Result(Err(x)), Ty::Applied(C::Result, ts)) if ts.len() == 2 => {
                Ok(self.sync_value(x, &ts[1])?.map(|r| Value::Result(Err(Box::new(r)))))
            }
            (Value::Tuple(xs), Ty::Tuple(ts)) if xs.len() == ts.len() => {
                let mut rebuilt = Vec::with_capacity(xs.len());
                let mut any = false;
                for (x, t) in xs.iter().zip(ts) {
                    match self.sync_value(x, t)? {
                        Some(r) => {
                            any = true;
                            rebuilt.push(r);
                        }
                        None => rebuilt.push(x.clone()),
                    }
                }
                Ok(any.then(|| Value::tuple(rebuilt)))
            }
            (Value::List(xs), Ty::Applied(C::List, ts)) if ts.len() == 1 => {
                Ok(self.sync_elems(xs, &ts[0])?.map(Value::list))
            }
            (Value::Set(xs), Ty::Applied(C::Set, ts)) if ts.len() == 1 => {
                Ok(self.sync_elems(xs, &ts[0])?.map(|v| Value::Set(Rc::new(v))))
            }
            (Value::Map(es), Ty::Applied(C::Map, ts)) if ts.len() == 2 => {
                let mut rebuilt = Vec::with_capacity(es.len());
                let mut any = false;
                for (k, v) in es.iter() {
                    let nk = self.sync_value(k, &ts[0])?;
                    let nv = self.sync_value(v, &ts[1])?;
                    any |= nk.is_some() || nv.is_some();
                    rebuilt.push((nk.unwrap_or_else(|| k.clone()), nv.unwrap_or_else(|| v.clone())));
                }
                Ok(any.then(|| Value::Map(Rc::new(rebuilt))))
            }
            (Value::Int(i), _) => self.sync_addr(*i, ty),
            _ => Ok(None),
        }
    }

    fn sync_addr(&self, i: i64, ty: &Ty) -> Result<Option<Value>, String> {
        let Some(addr) = u32::try_from(i).ok().filter(|a| self.heap.kind(*a).is_some())
        else {
            return Ok(None);
        };
        if heap_modeled_ty(ty) {
            return match self.rebuild_addr(addr, ty) {
                Some(rebuilt) => Ok(Some(rebuilt)),
                None => Err(format!(
                    "return sync: a block has no faithful read-back \
                     under the declared return type ({})",
                    ty_short(ty)
                )),
            };
        }
        use almide_lang::types::constructor::TypeConstructorId as C;
        let payload = match ty {
            Ty::Applied(C::Result, ts) if ts.len() == 2 => Some(&ts[0]),
            Ty::Applied(C::Option, ts) if ts.len() == 1 => Some(&ts[0]),
            _ => None,
        };
        if matches!(payload, Some(Ty::Int | Ty::Float | Ty::Bool)) {
            return Ok(None);
        }
        if matches!(
            ty,
            Ty::Applied(C::List | C::Set | C::Map | C::Option | C::Result, _)
        ) {
            return Err(format!(
                "return sync: a block under an unspellable container \
                 return type ({})",
                ty_short(ty)
            ));
        }
        if matches!(ty, Ty::Named(n, args) if args.is_empty() && n.as_str() == "Value") {
            return match self.dyn_value_of(addr) {
                Some(d) => Ok(Some(d)),
                None => Err(format!(
                    "return sync: a Value-typed block at {addr} cannot \
                     be walked (unknown tag or unreadable child)"
                )),
            };
        }
        Ok(None)
    }

    fn sync_elems(&self, xs: &[Value], elem: &Ty) -> Result<Option<Vec<Value>>, String> {
        let mut rebuilt = Vec::with_capacity(xs.len());
        let mut any = false;
        for x in xs {
            match self.sync_value(x, elem)? {
                Some(r) => {
                    any = true;
                    rebuilt.push(r);
                }
                None => rebuilt.push(x.clone()),
            }
        }
        Ok(any.then_some(rebuilt))
    }

    fn dyn_node_of(&self, addr: u32, depth: u32) -> Option<crate::value::DynNode> {
        use crate::value::DynNode;
        if depth as usize > almide_base::json_limits::JSON_MAX_DEPTH
            || self.heap.kind(addr)? != crate::heap::BlockKind::Slots
        {
            return None;
        }
        let tag = self.heap.block_len(addr)?;
        Some(match tag {
            0 => DynNode::Null,
            1 => DynNode::Bool(self.heap.slot(addr, 0)? != 0),
            2 => DynNode::Int(self.heap.slot(addr, 0)?),
            3 => DynNode::Float(f64::from_bits(self.heap.slot(addr, 0)? as u64)),
            4 => {
                let child = u32::try_from(self.heap.slot(addr, 0)?).ok()?;
                let (bytes, kind) = self.heap.block_bytes(child)?;
                if kind != crate::heap::BlockKind::Str {
                    return None;
                }
                DynNode::Str(String::from_utf8(bytes).ok()?)
            }
            5 => {
                let n = self.heap.cap_field(addr)?;
                let mut xs = Vec::with_capacity(n as usize);
                for i in 0..n {
                    let child = u32::try_from(self.heap.slot(addr, i)?).ok()?;
                    xs.push(self.dyn_node_of(child, depth + 1)?);
                }
                DynNode::Arr(xs)
            }
            6 => {
                let pairs = self.heap.cap_field(addr)? / 2;
                let mut out = Vec::with_capacity(pairs as usize);
                for i in 0..pairs {
                    let kaddr = u32::try_from(self.heap.slot(addr, 2 * i)?).ok()?;
                    let (kb, kk) = self.heap.block_bytes(kaddr)?;
                    if kk != crate::heap::BlockKind::Str {
                        return None;
                    }
                    let vaddr = u32::try_from(self.heap.slot(addr, 2 * i + 1)?).ok()?;
                    out.push((
                        String::from_utf8(kb).ok()?,
                        self.dyn_node_of(vaddr, depth + 1)?,
                    ));
                }
                DynNode::Obj(out)
            }
            _ => return None,
        })
    }

    fn dyn_value_of(&self, addr: u32) -> Option<Value> {
        Some(Value::Dyn {
            addr: addr as i64,
            node: Rc::new(self.dyn_node_of(addr, 0)?),
        })
    }

    fn rebuild_addr(&self, addr: u32, ty: &Ty) -> Option<Value> {
        use almide_lang::types::constructor::TypeConstructorId as C;
        use crate::heap::BlockKind as K;
        match ty {
            Ty::String | Ty::Bytes => {
                let (bytes, kind) = self.heap.block_bytes(addr)?;
                Some(match kind {
                    K::Str => Value::str(String::from_utf8(bytes).ok()?),
                    K::Bytes => {
                        Value::list(bytes.into_iter().map(|b| Value::Int(b as i64)).collect())
                    }
                    K::Slots => return None,
                })
            }
            Ty::Applied(C::List, ts) if ts.len() == 1 => {
                Some(Value::list(self.rebuild_seq(addr, &ts[0])?))
            }
            Ty::Applied(C::Set, ts) if ts.len() == 1 => {
                Some(Value::Set(Rc::new(self.rebuild_seq(addr, &ts[0])?)))
            }
            Ty::Applied(C::Map, ts) if ts.len() == 2 => self.rebuild_map(addr, &ts[0], &ts[1]),
            Ty::Tuple(ts) => {
                if self.heap.kind(addr)? != crate::heap::BlockKind::Slots
                    || self.heap.block_len(addr)? as usize != ts.len()
                {
                    return None;
                }
                let elems: Option<Vec<Value>> = ts
                    .iter()
                    .enumerate()
                    .map(|(i, t)| self.rebuild_slot(self.heap.slot(addr, i as u32)?, t))
                    .collect();
                Some(Value::tuple(elems?))
            }
            _ => None,
        }
    }

    fn rebuild_seq(&self, addr: u32, elem: &Ty) -> Option<Vec<Value>> {
        match self.heap.kind(addr)? {
            crate::heap::BlockKind::Bytes if matches!(elem, Ty::Int | Ty::Int64) => {
                let (bytes, _) = self.heap.block_bytes(addr)?;
                Some(bytes.into_iter().map(|b| Value::Int(b as i64)).collect())
            }
            crate::heap::BlockKind::Slots => {
                let n = self.heap.block_len(addr)?;
                (0..n)
                    .map(|i| self.rebuild_slot(self.heap.slot(addr, i)?, elem))
                    .collect()
            }
            _ => None,
        }
    }

    fn rebuild_slot(&self, s: i64, elem: &Ty) -> Option<Value> {
        use almide_lang::types::constructor::TypeConstructorId as C;
        match elem {
            Ty::Int | Ty::Int64 | Ty::Int8 | Ty::Int16 | Ty::Int32 => Some(Value::Int(s)),
            Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 => Some(Value::Int(s)),
            Ty::Float | Ty::Float64 => Some(Value::Float(f64::from_bits(s as u64))),
            Ty::Bool => Some(Value::Bool(s != 0)),
            Ty::String
            | Ty::Bytes
            | Ty::Tuple(_)
            | Ty::Applied(C::List | C::Set | C::Map | C::Option | C::Result, _) => {
                self.rebuild_addr(u32::try_from(s).ok()?, elem)
            }
            Ty::Named(n, args) if args.is_empty() && n.as_str() == "Value" => {
                self.dyn_value_of(u32::try_from(s).ok()?)
            }
            _ => Some(Value::Int(s)),
        }
    }

    fn rebuild_map(&self, addr: u32, kty: &Ty, vty: &Ty) -> Option<Value> {
        if self.heap.kind(addr)? != crate::heap::BlockKind::Slots {
            return None;
        }
        let len = self.heap.block_len(addr)?;
        let k_heap = heap_slot_is_child(kty);
        let v_heap = heap_slot_is_child(vty);
        let entries = if k_heap && v_heap { len / 2 } else { len };
        let mut pairs = Vec::with_capacity(entries as usize);
        for i in 0..entries {
            let (kslot, vslot) = if k_heap && v_heap {
                (self.heap.slot(addr, 2 * i)?, self.heap.slot(addr, 2 * i + 1)?)
            } else if k_heap {
                (self.heap.slot(addr, i)?, self.heap.slot(addr, len + i)?)
            } else {
                (self.heap.slot(addr, 2 * i)?, self.heap.slot(addr, 2 * i + 1)?)
            };
            pairs.push((self.rebuild_slot(kslot, kty)?, self.rebuild_slot(vslot, vty)?));
        }
        Some(Value::Map(Rc::new(pairs)))
    }
}
