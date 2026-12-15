impl<'a> Interpreter<'a> {
    fn heap_prim(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        let out = self
            .heap_prim_handle(func, args)
            .or_else(|| self.heap_prim_alloc(func, args))
            .or_else(|| self.heap_prim_load(func, args))
            .or_else(|| self.heap_prim_store(func, args))
            .or_else(|| self.heap_prim_slot_io(func, args));
        if almide_base::env::flag("ALMIDE_HEAP_TRACE") {
            if let Some(f) = &out {
                let shown = match f {
                    Flow::Value(v) => format!("{v:?}"),
                    Flow::Unsupported(m) => format!("UNSUPPORTED: {m}"),
                    _ => "<flow>".to_string(),
                };
                eprintln!("[heap] prim.{func}({args:?}) -> {shown}");
            }
        }
        out
    }

    fn heap_prim_handle(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        if func != "handle" {
            return None;
        }
        let hint = self.handle_arg_ty.take();
        let Some(v) = args.first() else {
            return Some(Flow::Unsupported("prim.handle with no argument".into()));
        };
        Some(match self.heap_materialize_hinted(v, hint.as_ref()) {
            Ok(a) => Flow::val(Value::Int(a)),
            Err(why) => Flow::Unsupported(why),
        })
    }

    fn heap_materialize_hinted(&mut self, v: &Value, hint: Option<&Ty>) -> Result<i64, String> {
        use crate::heap::rc_key;
        use almide_lang::types::constructor::TypeConstructorId as C;
        match (v, hint) {
            (Value::List(rc), Some(Ty::Bytes)) => {
                let bytes: Result<Vec<u8>, String> = rc
                    .iter()
                    .map(|v| match v {
                        Value::Int(i) if (0..=255).contains(i) => Ok(*i as u8),
                        other => Err(format!(
                            "prim.handle of a Bytes-typed list holding a non-byte {}",
                            other.type_name()
                        )),
                    })
                    .collect();
                let a = self.heap.bind(rc_key(rc), &bytes?, crate::heap::BlockKind::Bytes);
                self.heap.keep(Rc::clone(rc));
                Ok(a as i64)
            }
            (Value::List(rc), Some(Ty::Applied(C::List | C::Set, ts))) if ts.len() == 1 => {
                let rc = Rc::clone(rc);
                let slots: Result<Vec<i64>, String> =
                    rc.iter().map(|e| self.heap_slot_hinted(e, &ts[0])).collect();
                let a = self.heap.bind_slots(rc_key(&rc), &slots?, rc.len() as u32);
                self.heap.keep(rc);
                Ok(a as i64)
            }
            (Value::Set(rc), Some(Ty::Applied(C::Set | C::List, ts))) if ts.len() == 1 => {
                let rc = Rc::clone(rc);
                let slots: Result<Vec<i64>, String> =
                    rc.iter().map(|e| self.heap_slot_hinted(e, &ts[0])).collect();
                let a = self.heap.bind_slots(rc_key(&rc), &slots?, rc.len() as u32);
                self.heap.keep(rc);
                Ok(a as i64)
            }
            (Value::Map(rc), Some(Ty::Applied(C::Map, ts)))
                if ts.len() == 2
                    && !heap_slot_is_child(&ts[0])
                    && !heap_slot_is_child(&ts[1]) =>
            {
                let rc = Rc::clone(rc);
                let entries = rc.len() as u32;
                let mut slots = Vec::with_capacity(2 * rc.len());
                for (k, v) in rc.iter() {
                    slots.push(self.heap_slot_hinted(k, &ts[0])?);
                    slots.push(self.heap_slot_hinted(v, &ts[1])?);
                }
                let a = self.heap.bind_slots(rc_key(&rc), &slots, entries);
                self.heap.keep(rc);
                Ok(a as i64)
            }
            (Value::Tuple(rc), Some(Ty::Tuple(ts))) if ts.len() == rc.len() => {
                let rc = Rc::clone(rc);
                let slots: Result<Vec<i64>, String> = rc
                    .iter()
                    .zip(ts)
                    .map(|(e, t)| self.heap_slot_hinted(e, t))
                    .collect();
                let a = self.heap.bind_slots(rc_key(&rc), &slots?, rc.len() as u32);
                self.heap.keep(rc);
                Ok(a as i64)
            }
            (Value::Result(r), Some(Ty::Applied(C::Result, ts))) if ts.len() == 2 => {
                let (payload, tag, ty) = match r {
                    Ok(v) => (v.as_ref(), 0i64, &ts[0]),
                    Err(e) => (e.as_ref(), 1i64, &ts[1]),
                };
                let slot = self.heap_result_payload_slot(payload, Some(ty))?;
                Ok(self.heap_result_block(slot, tag)? as i64)
            }
            _ => self.heap_materialize(v),
        }
    }

    fn heap_result_payload_slot(&mut self, payload: &Value, ty: Option<&Ty>) -> Result<ResultSlot, String> {
        Ok(match payload {
            Value::Unit => ResultSlot::Scalar(0),
            Value::Bool(b) => ResultSlot::Scalar(*b as i64),
            Value::Int(i) => ResultSlot::Scalar(*i),
            Value::Float(f) => ResultSlot::Scalar(f.to_bits() as i64),
            Value::Str(_) | Value::List(_) | Value::Set(_) | Value::Map(_) | Value::Tuple(_) => {
                ResultSlot::Heap(self.heap_materialize_hinted(payload, ty)?)
            }
            other => {
                return Err(format!(
                    "prim.handle of a Result holding a {} (no slot repr)",
                    other.type_name()
                ))
            }
        })
    }

    fn heap_result_block(&mut self, slot: ResultSlot, tag: i64) -> Result<u32, String> {
        let (len_field, word) = match (tag, slot) {
            (0, ResultSlot::Scalar(v)) => (0u32, v),
            (0, ResultSlot::Heap(addr)) => (1u32, addr & 0xFFFF_FFFF),
            (_, ResultSlot::Heap(addr)) => (1u32, (addr & 0xFFFF_FFFF) | (1 << 32)),
            (_, ResultSlot::Scalar(v)) => {
                if i32::try_from(v).is_err() {
                    return Err(format!(
                        "prim.handle of an err(<Int>) outside the i32 half ({v}) — no faithful slot"
                    ));
                }
                (1u32, (v & 0xFFFF_FFFF) | (1 << 32))
            }
        };
        let base = self.heap.alloc_slots(1);
        self.heap.put_len(base, len_field);
        self.heap
            .store(base + crate::heap::PAYLOAD, 8, word)
            .expect("a freshly allocated slot is inside the arena");
        Ok(base)
    }

    fn heap_slot_hinted(&mut self, e: &Value, ty: &Ty) -> Result<i64, String> {
        let int_decl = matches!(
            ty,
            Ty::Int
                | Ty::Int8
                | Ty::Int16
                | Ty::Int32
                | Ty::Int64
                | Ty::UInt8
                | Ty::UInt16
                | Ty::UInt32
                | Ty::UInt64
        );
        let opaque_decl = matches!(ty, Ty::TypeVar(_) | Ty::Unknown)
            || matches!(ty, Ty::Named(n, args) if args.is_empty() && n.as_str() == "Value");
        match e {
            Value::Int(i) if int_decl || opaque_decl => Ok(*i),
            Value::Dyn { addr, .. } if opaque_decl => Ok(*addr),
            Value::Int(i) if heap_slot_is_child(ty) => {
                use crate::heap::BlockKind as K;
                let kind = u32::try_from(*i).ok().and_then(|a| self.heap.kind(a));
                let spellable = match (kind, ty) {
                    (Some(K::Str), Ty::String) => true,
                    (Some(K::Bytes), Ty::Bytes) => true,
                    (Some(K::Slots), Ty::Applied(..) | Ty::Tuple(_)) => true,
                    (Some(K::Slots), Ty::Named(n, args))
                        if args.is_empty() && n.as_str() == "Value" =>
                    {
                        true
                    }
                    _ => false,
                };
                if spellable {
                    Ok(*i)
                } else {
                    Err(format!(
                        "prim.handle of a container holding a non-block Int, where the impl the \
                         interp RESOLVED declares element type {} — the address is not a live \
                         block whose kind can spell that type",
                        ty_short(ty)
                    ))
                }
            }
            Value::Float(_) if matches!(ty, Ty::Float | Ty::Float64) || opaque_decl => {
                heap_scalar_slot(e, "container")
            }
            Value::Bool(b) if matches!(ty, Ty::Bool) || opaque_decl => Ok(*b as i64),
            Value::Str(_) | Value::List(_) | Value::Set(_) | Value::Map(_) | Value::Tuple(_)
                if heap_slot_is_child(ty) && !opaque_decl =>
            {
                self.heap_materialize_hinted(e, Some(ty))
            }
            other => Err(format!(
                "prim.handle of a container holding a {} element, where the impl the interp RESOLVED \
                 declares element type {} — a public container fn resolves to its scalar core by name \
                 (the _str/_skv/_hval choice is a MIR pass the interp does not run), so this is that \
                 resolution and not the program's type; materializing anyway would compare heap values \
                 as raw i64 slots",
                other.type_name(),
                ty_short(ty)
            )),
        }
    }

    fn heap_materialize(&mut self, v: &Value) -> Result<i64, String> {
        use crate::heap::{rc_key, BlockKind};
        match v {
            Value::Int(i) => Ok(*i),
            Value::Dyn { addr, .. } => Ok(*addr),
            Value::Str(rc) => {
                let a = self.heap.bind(rc_key(rc), rc.as_bytes(), BlockKind::Str);
                self.heap.keep(Rc::clone(rc));
                Ok(a as i64)
            }
            Value::List(rc) => {
                let bytes: Option<Vec<u8>> = rc
                    .iter()
                    .map(|v| match v {
                        Value::Int(i) if (0..=255).contains(i) => Some(*i as u8),
                        _ => None,
                    })
                    .collect();
                if let Some(b) = bytes {
                    let a = self.heap.bind(rc_key(rc), &b, BlockKind::Bytes);
                    self.heap.keep(Rc::clone(rc));
                    return Ok(a as i64);
                }
                let rc = Rc::clone(rc);
                let slots = heap_scalar_slots(&rc, "List")?;
                let a = self.heap.bind_slots(rc_key(&rc), &slots, rc.len() as u32);
                self.heap.keep(rc);
                Ok(a as i64)
            }
            Value::Set(rc) => {
                let rc = Rc::clone(rc);
                let slots = heap_scalar_slots(&rc, "Set")?;
                let a = self.heap.bind_slots(rc_key(&rc), &slots, rc.len() as u32);
                self.heap.keep(rc);
                Ok(a as i64)
            }
            Value::Map(rc) => {
                let rc = Rc::clone(rc);
                let entries = rc.len() as u32;
                let mut slots = Vec::with_capacity(2 * rc.len());
                for (k, v) in rc.iter() {
                    for x in [k, v] {
                        slots.push(match x {
                            Value::Int(i) => *i,
                            Value::Bool(b) => *b as i64,
                            other => {
                                return Err(format!(
                                    "prim.handle of a Map holding a {} with no \
                                     declared type (its slot could not be typed back)",
                                    other.type_name()
                                ))
                            }
                        });
                    }
                }
                let a = self.heap.bind_slots(rc_key(&rc), &slots, entries);
                self.heap.keep(rc);
                Ok(a as i64)
            }
            Value::Result(r) => {
                let (payload, tag) = match r {
                    Ok(v) => (v.as_ref(), 0i64),
                    Err(e) => (e.as_ref(), 1i64),
                };
                let slot = self.heap_result_payload_slot(payload, None)?;
                Ok(self.heap_result_block(slot, tag)? as i64)
            }
            other => Err(format!(
                "prim.handle of a {} (outside the slice-2 heap family)",
                other.type_name()
            )),
        }
    }

    fn heap_prim_alloc(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        use crate::heap::BlockKind;
        let byte_kind = match func {
            "alloc_str" => Some(BlockKind::Str),
            "alloc_bytes" => Some(BlockKind::Bytes),
            _ => None,
        };
        let slot_family = matches!(
            func,
            "alloc_list"
                | "alloc_list_f64"
                | "alloc_set"
                | "alloc_map"
                | "alloc_list_str"
                | "alloc_set_str"
                | "alloc_map_str"
                | "alloc_map_skv"
                | "alloc_value"
        );
        if byte_kind.is_none() && !slot_family {
            return None;
        }
        let Some(Value::Int(n)) = args.first().filter(|v| matches!(v, Value::Int(i) if *i >= 0))
        else {
            return Some(Flow::Unsupported(format!("prim.{func} with a non-Int size")));
        };
        let bytes_wanted = if slot_family { n.checked_mul(8) } else { Some(*n) };
        const BEYOND_ANY_MACHINE: i64 = 1 << 48;
        if bytes_wanted.is_none_or(|b| b >= BEYOND_ANY_MACHINE) {
            return Some(Flow::Abort("out of memory".to_string()));
        }
        if bytes_wanted.is_none_or(|b| b > 1 << 30) {
            return Some(Flow::Unsupported(format!(
                "prim.{func}({n}) beyond the interp arena ceiling"
            )));
        }
        Some(Flow::val(Value::Int(match byte_kind {
            Some(kind) => self.heap.alloc(*n as u32, kind) as i64,
            None => self.heap.alloc_slots(*n as u32) as i64,
        })))
    }

    fn heap_prim_load(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        let w = match func {
            "load8" => 1,
            "load32" => 4,
            "load64" => 8,
            _ => return None,
        };
        let Some(a) = heap_addr(args.first()) else {
            return Some(Flow::Unsupported(format!("prim.{func} with a non-address")));
        };
        Some(match self.heap.load(a, w) {
            Some(v) => Flow::val(Value::Int(v)),
            None => Flow::Unsupported(format!(
                "prim.{func} outside this heap's arena — the backends read real \
                 memory here, so a guessed value would be a wrong vote"
            )),
        })
    }

    fn heap_prim_store(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        let w = match func {
            "store8" => 1,
            "store32" => 4,
            "store64" => 8,
            _ => return None,
        };
        let (Some(a), Some(Value::Int(v))) = (heap_addr(args.first()), args.get(1)) else {
            return Some(Flow::Unsupported(format!("prim.{func} with a non-address")));
        };
        Some(match self.heap.store(a, w, *v) {
            Some(()) => Flow::val(Value::Unit),
            None => Flow::Unsupported(format!("prim.{func} outside this heap's arena")),
        })
    }

    fn heap_prim_slot_io(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        match func {
            "store_str" => {
                let Some(a) = heap_addr(args.first()) else {
                    return Some(Flow::Unsupported("prim.store_str with a non-address".into()));
                };
                let Some(piece) = args.get(1) else {
                    return Some(Flow::Unsupported("prim.store_str with no piece".into()));
                };
                Some(match self.heap_materialize(piece) {
                    Ok(h) => match self.heap.store(a, 8, h) {
                        Some(()) => Flow::val(Value::Unit),
                        None => {
                            Flow::Unsupported("prim.store_str outside this heap's arena".into())
                        }
                    },
                    Err(why) => Flow::Unsupported(why),
                })
            }
            "load_str" | "load_handle" => {
                let Some(a) = heap_addr(args.first()) else {
                    return Some(Flow::Unsupported(format!("prim.{func} with a non-address")));
                };
                let Some(h) = self.heap.load(a, 4) else {
                    return Some(Flow::Unsupported(format!(
                        "prim.{func} outside this heap's arena"
                    )));
                };
                Some(self.child_block_value(h, func))
            }
            "random_get" => {
                let (Some(a), Some(Value::Int(len))) = (heap_addr(args.first()), args.get(1))
                else {
                    return Some(Flow::Unsupported("prim.random_get with a non-address".into()));
                };
                if *len < 0 {
                    return Some(Flow::Unsupported("prim.random_get with a negative len".into()));
                }
                use std::hash::{BuildHasher, Hasher};
                let mut word = 0u64;
                for i in 0..*len as u32 {
                    if i % 8 == 0 {
                        let mut h =
                            std::collections::hash_map::RandomState::new().build_hasher();
                        h.write_u32(i);
                        word = h.finish();
                    }
                    if self.heap.store(a + i, 1, (word & 0xff) as i64).is_none() {
                        return Some(Flow::Unsupported(
                            "prim.random_get outside this heap's arena".into(),
                        ));
                    }
                    word >>= 8;
                }
                Some(Flow::val(Value::Int(0)))
            }
            "clock_time_get" => {
                let (Some(Value::Int(id)), Some(a)) = (args.first(), heap_addr(args.get(2))) else {
                    return Some(Flow::Unsupported("prim.clock_time_get with a non-address".into()));
                };
                let ns = match id {
                    0 => std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos() as i64,
                    1 => {
                        static ORIGIN: std::sync::OnceLock<std::time::Instant> =
                            std::sync::OnceLock::new();
                        ORIGIN.get_or_init(std::time::Instant::now).elapsed().as_nanos() as i64
                    }
                    _ => {
                        return Some(Flow::Unsupported(format!(
                            "prim.clock_time_get of clock {id}"
                        )));
                    }
                };
                if self.heap.store(a, 8, ns).is_none() {
                    return Some(Flow::Unsupported(
                        "prim.clock_time_get outside this heap's arena".into(),
                    ));
                }
                Some(Flow::val(Value::Int(0)))
            }
            "rc_inc" | "rc_dec" => {
                let Some(a) = heap_addr(args.first()) else {
                    return Some(Flow::Unsupported(format!("prim.{func} with a non-address")));
                };
                if self.heap.kind(a).is_none() {
                    return Some(Flow::Unsupported(format!(
                        "prim.{func} on an address that is not a block base"
                    )));
                }
                let rc = self.heap.load(a, 4).unwrap_or(0);
                let next = if func == "rc_inc" { rc + 1 } else { rc - 1 };
                self.heap.store(a, 4, next);
                Some(Flow::val(Value::Unit))
            }
            _ => None,
        }
    }

    pub(crate) fn coerce_block_str(&mut self, v: Value) -> Value {
        let Value::Int(i) = v else { return v };
        let Some(addr) = u32::try_from(i).ok() else { return v };
        if self.heap.kind(addr) == Some(crate::heap::BlockKind::Str) {
            if let Flow::Value(s) = self.child_block_value(i, "coerce") {
                return s;
            }
        }
        v
    }

    pub(crate) fn coerce_block_list(&mut self, v: Value) -> Value {
        use crate::heap::{rc_key, BlockKind};
        let Value::Int(i) = v else { return v };
        let Some(addr) = u32::try_from(i).ok() else { return v };
        match self.heap.kind(addr) {
            Some(BlockKind::Bytes) => match self.child_block_value(i, "coerce") {
                Flow::Value(l) => l,
                _ => v,
            },
            Some(BlockKind::Slots) => {
                let Some(n) = self.heap.block_len(addr) else { return v };
                let Some(slots) = (0..n)
                    .map(|k| self.heap.slot(addr, k).map(Value::Int))
                    .collect::<Option<Vec<_>>>()
                else {
                    return v;
                };
                let rc = Rc::new(slots);
                self.heap.adopt(rc_key(&rc), addr);
                self.heap.keep(Rc::clone(&rc));
                Value::List(rc)
            }
            _ => v,
        }
    }

    fn child_block_value(&mut self, h: i64, func: &str) -> Flow {
        use crate::heap::{rc_key, BlockKind};
        let Ok(addr) = u32::try_from(h) else {
            return Flow::Unsupported(format!("prim.{func} of a slot holding a negative value"));
        };
        match self.heap.kind(addr) {
            Some(BlockKind::Str) => {
                let Some((bytes, _)) = self.heap.block_bytes(addr) else {
                    return Flow::Unsupported(format!("prim.{func} of an unreadable Str block"));
                };
                let Ok(s) = String::from_utf8(bytes) else {
                    return Flow::Unsupported(format!(
                        "prim.{func} of a Str block holding non-UTF-8 bytes"
                    ));
                };
                let rc = Rc::new(s);
                self.heap.adopt(rc_key(&rc), addr);
                self.heap.keep(Rc::clone(&rc));
                Flow::val(Value::Str(rc))
            }
            Some(BlockKind::Bytes) => {
                let Some((bytes, _)) = self.heap.block_bytes(addr) else {
                    return Flow::Unsupported(format!("prim.{func} of an unreadable Bytes block"));
                };
                let rc: Rc<Vec<Value>> =
                    Rc::new(bytes.into_iter().map(|b| Value::Int(b as i64)).collect());
                self.heap.adopt(rc_key(&rc), addr);
                self.heap.keep(Rc::clone(&rc));
                Flow::val(Value::List(rc))
            }
            Some(BlockKind::Slots) => Flow::val(Value::Int(h)),
            None => Flow::Unsupported(format!(
                "prim.{func} of a slot that does not hold a block address"
            )),
        }
    }
}

#[derive(Clone, Copy)]
enum ResultSlot {
    Scalar(i64),
    Heap(i64),
}

fn heap_addr(v: Option<&Value>) -> Option<u32> {
    match v {
        Some(Value::Int(i)) if *i >= 0 => u32::try_from(*i).ok(),
        _ => None,
    }
}

fn heap_scalar_slots(items: &[Value], shape: &'static str) -> Result<Vec<i64>, String> {
    items
        .iter()
        .map(|e| match e {
            Value::Int(i) => Ok(*i),
            Value::Bool(b) => Ok(*b as i64),
            other => Err(format!(
                "prim.handle of a {shape} holding a {} element with no \
                 declared element type (its slot could not be typed back)",
                other.type_name()
            )),
        })
        .collect()
}

fn heap_scalar_slot(e: &Value, shape: &'static str) -> Result<i64, String> {
    match e {
        Value::Int(i) => Ok(*i),
        Value::Float(f) if f.is_nan() => Err(format!(
            "prim.handle of a {shape} holding a NaN float (NaN bits are \
             arch-conditional — #1403; a bit-compare vote would be a guess)"
        )),
        Value::Float(f) => Ok(f.to_bits() as i64),
        Value::Bool(b) => Ok(*b as i64),
        other => Err(format!(
            "prim.handle of a {shape} holding a {} element (the untyped pool \
             tier runs the scalar core impls, so only scalar slots are \
             faithful — #1226 slice 2)",
            other.type_name()
        )),
    }
}

fn heap_modeled_ty(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as C;
    match ty {
        Ty::String | Ty::Bytes => true,
        Ty::Applied(C::List | C::Set, ts) if ts.len() == 1 => heap_slot_ty(&ts[0]),
        Ty::Applied(C::Map, ts) if ts.len() == 2 => heap_slot_ty(&ts[0]) && heap_slot_ty(&ts[1]),
        Ty::Tuple(ts) => ts.iter().all(heap_slot_ty),
        _ => false,
    }
}

fn heap_slot_ty(ty: &Ty) -> bool {
    !heap_slot_is_child(ty) || heap_modeled_ty(ty) || matches!(ty, Ty::Named(n, args) if args.is_empty() && n.as_str() == "Value")
}

fn heap_slot_is_child(ty: &Ty) -> bool {
    !matches!(
        ty,
        Ty::Int
            | Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::UInt64
            | Ty::Float
            | Ty::Float32
            | Ty::Float64
            | Ty::Bool
    )
}

pub(crate) fn ctor_name(c: &almide_lang::types::constructor::TypeConstructorId) -> String {
    use almide_lang::types::constructor::TypeConstructorId as C;
    match c {
        C::UserDefined(n) => n.clone(),
        other => format!("{other:?}"),
    }
}

pub(crate) fn ty_short(ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId as C;
    let args = |ts: &[Ty]| ts.iter().map(ty_short).collect::<Vec<_>>().join(", ");
    match ty {
        Ty::String => "String".into(),
        Ty::Bytes => "Bytes".into(),
        Ty::Int => "Int".into(),
        Ty::Float => "Float".into(),
        Ty::Bool => "Bool".into(),
        Ty::Tuple(ts) => format!("({})", args(ts)),
        Ty::Applied(C::Option, ts) if ts.len() == 1 => format!("{}?", ty_short(&ts[0])),
        Ty::Applied(c, ts) if ts.is_empty() => ctor_name(c),
        Ty::Applied(c, ts) => format!("{}[{}]", ctor_name(c), args(ts)),
        Ty::Named(n, ts) if ts.is_empty() => n.as_str().to_string(),
        Ty::Named(n, ts) => format!("{}[{}]", n.as_str(), args(ts)),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod ty_short_tests {
    use super::ty_short;
    use almide_lang::types::constructor::TypeConstructorId as C;
    use almide_lang::types::Ty;

    #[test]
    fn every_applied_type_renders_as_ctor_brackets() {
        for (ty, want) in [
            (Ty::Applied(C::List, vec![Ty::Int].into()), "List[Int]"),
            (Ty::Applied(C::Set, vec![Ty::String].into()), "Set[String]"),
            (
                Ty::Applied(C::Map, vec![Ty::String, Ty::Int].into()),
                "Map[String, Int]",
            ),
            (
                Ty::Applied(C::Result, vec![Ty::Int, Ty::String].into()),
                "Result[Int, String]",
            ),
            (
                Ty::Applied(C::List, vec![Ty::Applied(C::Set, vec![Ty::String].into())].into()),
                "List[Set[String]]",
            ),
            (
                Ty::Applied(C::UserDefined("Foo".into()), vec![Ty::Int].into()),
                "Foo[Int]",
            ),
            (
                Ty::Applied(C::UserDefined("Trio".into()), vec![Ty::Int, Ty::Bool, Ty::Float].into()),
                "Trio[Int, Bool, Float]",
            ),
            (Ty::Applied(C::UserDefined("Nil".into()), Default::default()), "Nil"),
        ] {
            assert_eq!(ty_short(&ty), want, "rendering drifted for {ty:?}");
        }
    }

    #[test]
    fn option_is_the_only_shorthand() {
        assert_eq!(ty_short(&Ty::Applied(C::Option, vec![Ty::Int].into())), "Int?");
        let shorthand: Vec<&str> = [
            C::List,
            C::Set,
            C::Result,
            C::Map,
            C::Bytes,
            C::Matrix,
            C::Unit,
            C::Int,
            C::Float,
            C::String,
            C::Bool,
        ]
        .iter()
        .filter(|c| {
            let rendered = ty_short(&Ty::Applied((*c).clone(), vec![Ty::Int].into()));
            !rendered.ends_with("[Int]")
        })
        .map(|_| "deviating constructor")
        .collect();
        assert!(
            shorthand.is_empty(),
            "a constructor other than Option renders as something that is not Ctor[args]: {shorthand:?}"
        );
    }

    #[test]
    fn an_applied_type_is_never_rendered_as_the_bare_word_applied() {
        for ty in [
            Ty::Applied(C::Result, vec![Ty::Int, Ty::String].into()),
            Ty::Applied(C::UserDefined("Payload".into()), vec![Ty::Bytes].into()),
            Ty::Applied(C::Matrix, vec![Ty::Float].into()),
        ] {
            let rendered = ty_short(&ty);
            assert_ne!(rendered, "Applied", "{ty:?} lost its constructor");
            assert!(
                !rendered.starts_with("Applied"),
                "{ty:?} rendered as {rendered}, which names the enum rather than the type"
            );
        }
    }
}
