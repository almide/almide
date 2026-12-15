impl<'a> Interpreter<'a> {
    pub(crate) fn eval_container_op(
        &mut self,
        module: &str,
        func: &str,
        args: &[Value],
    ) -> Option<Flow> {
        let tys = self.container_arg_tys.take();
        if is_inplace_mutating_op(module, func) {
            return Some(Flow::Unsupported(format!(
                "in-place container mutation `{module}.{func}` reached through a \
                 residual-UFCS method call (the receiver was evaluated to a value \
                 before dispatch, so its binding cannot be written back)"
            )));
        }
        if let Some(Value::Int(i)) = args.first() {
            if u32::try_from(*i).ok().and_then(|a| self.heap.kind(a)).is_some() {
                return None;
            }
        }
        type Op<'a> = fn(&mut Interpreter<'a>, &str, &[Value]) -> Option<Flow>;
        let op: Op<'a> = match module {
            "list" => Self::eval_container_op_list,
            "map" => Self::eval_container_op_map,
            "set" => Self::eval_container_op_set,
            "option" => Self::eval_container_op_option,
            "result" => Self::eval_container_op_result,
            _ => return None,
        };
        let op: Op<'a> = match (module, func) {
            ("list", "sum") => Self::numeric_list_fold(tys.as_deref())?,
            ("list", "product") => Self::numeric_list_fold(tys.as_deref())?,
            _ => op,
        };
        if self.pool_depth > 0 {
            match self.sync_container_args(args, tys.as_deref()) {
                Ok(Some(synced)) => return op(self, func, &synced),
                Ok(None) => {}
                Err(why) => return Some(Flow::Unsupported(why)),
            }
        }
        op(self, func, args)
    }

    fn sync_container_args(&self, args: &[Value], tys: Option<&[almide_lang::types::Ty]>) -> Result<Option<Vec<Value>>, String> {
        let Some(tys) = tys.filter(|t| t.len() == args.len()) else { return Ok(None) };
        let mut out = Vec::with_capacity(args.len());
        let mut any = false;
        for (v, ty) in args.iter().zip(tys) {
            match self.sync_value(v, ty)? {
                Some(r) => {
                    any = true;
                    out.push(r);
                }
                None => out.push(v.clone()),
            }
        }
        Ok(any.then_some(out))
    }

    fn eval_container_op_list(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        match func {
            "len" | "length" => Some(self.list_len(args)),
            "is_empty" => Some(self.list_is_empty(args)),
            "reverse" => Some(self.list_reverse(args)),
            "first" | "head" => Some(self.list_first(args)),
            "last" => Some(self.list_last(args)),
            "get" => Some(self.list_get(args)),
            "contains" => Some(self.list_contains(args)),
            "index_of" => Some(self.list_index_of(args)),
            "append" => Some(self.list_append(args)),
            "with_capacity" => Some(Flow::val(Value::list(Vec::new()))),
            "concat" => Some(self.list_concat(args)),
            "chunk" => Some(self.list_chunk(args)),
            "window" => Some(self.list_window(args)),
            "repeat" => Self::list_repeat(args),
            _ => self.eval_container_op_list_agg(func, args),
        }
    }

    fn list_chunk(&mut self, args: &[Value]) -> Flow {
        let (Some(Value::List(xs)), Some(Value::Int(n))) = (args.first(), args.get(1)) else {
            return Flow::Abort("internal: list.chunk bad args".into());
        };
        if *n <= 0 {
            return Flow::Abort("chunk size must be positive".into());
        }
        let total = xs.len() as i64;
        let n = if *n < 0 { total.max(1) } else { *n };
        let out: Vec<Value> = xs
            .chunks(usize::try_from(n).unwrap_or(usize::MAX).max(1))
            .map(|c| Value::list(c.to_vec()))
            .collect();
        Flow::val(Value::list(out))
    }

    fn list_window(&mut self, args: &[Value]) -> Flow {
        let (Some(Value::List(xs)), Some(Value::Int(n))) = (args.first(), args.get(1)) else {
            return Flow::Abort("internal: list.window bad args".into());
        };
        if *n <= 0 {
            return Flow::Abort("window size must be positive".into());
        }
        let total = xs.len() as i64;
        if *n < 0 || *n > total {
            return Flow::val(Value::list(Vec::new()));
        }
        let out: Vec<Value> = xs
            .windows(*n as usize)
            .map(|w| Value::list(w.to_vec()))
            .collect();
        Flow::val(Value::list(out))
    }

    fn list_repeat(args: &[Value]) -> Option<Flow> {
        const MAX_ELEMS: i64 = (1 << 31) / 8;
        const ARENA_ELEMS: i64 = (1 << 30) / 8;
        let (Some(x), Some(Value::Int(n))) = (args.first(), args.get(1)) else {
            return Some(Flow::Abort("internal: list.repeat bad args".into()));
        };
        if *n > MAX_ELEMS {
            return Some(Flow::Abort("repeat result too large".into()));
        }
        if *n > ARENA_ELEMS {
            return None;
        }
        Some(Flow::val(Value::list(vec![x.clone(); (*n).max(0) as usize])))
    }

    fn list_dedup(&mut self, args: &[Value]) -> Flow {
        let Some(Value::List(xs)) = args.first() else {
            return Flow::Abort("internal: list.dedup bad args".into());
        };
        let mut r: Vec<Value> = Vec::new();
        for x in xs.iter() {
            if r.last() != Some(x) {
                r.push(x.clone());
            }
        }
        Flow::val(Value::list(r))
    }

    fn list_unique(&mut self, args: &[Value]) -> Flow {
        let Some(Value::List(xs)) = args.first() else {
            return Flow::Abort("internal: list.unique bad args".into());
        };
        let mut r: Vec<Value> = Vec::new();
        for x in xs.iter() {
            if !r.contains(x) {
                r.push(x.clone());
            }
        }
        Flow::val(Value::list(r))
    }

    fn list_flatten(&mut self, args: &[Value]) -> Flow {
        let Some(Value::List(xss)) = args.first() else {
            return Flow::Abort("internal: list.flatten bad args".into());
        };
        let mut r: Vec<Value> = Vec::new();
        for xs in xss.iter() {
            match xs {
                Value::List(inner) => r.extend(inner.iter().cloned()),
                other => {
                    return Flow::Abort(format!(
                        "internal: list.flatten over a {} element",
                        other.type_name()
                    ))
                }
            }
        }
        Flow::val(Value::list(r))
    }

    fn list_intersperse(&mut self, args: &[Value]) -> Flow {
        let (Some(Value::List(xs)), Some(sep)) = (args.first(), args.get(1)) else {
            return Flow::Abort("internal: list.intersperse bad args".into());
        };
        let mut r: Vec<Value> = Vec::with_capacity(xs.len().saturating_mul(2));
        for (i, x) in xs.iter().enumerate() {
            if i > 0 {
                r.push(sep.clone());
            }
            r.push(x.clone());
        }
        Flow::val(Value::list(r))
    }

    fn list_zip(&mut self, args: &[Value]) -> Flow {
        let (Some(Value::List(xs)), Some(Value::List(ys))) = (args.first(), args.get(1)) else {
            return Flow::Abort("internal: list.zip bad args".into());
        };
        let r: Vec<Value> = xs
            .iter()
            .zip(ys.iter())
            .map(|(a, b)| Value::tuple(vec![a.clone(), b.clone()]))
            .collect();
        Flow::val(Value::list(r))
    }

    #[allow(clippy::type_complexity)]
    fn numeric_list_fold(
        tys: Option<&[almide_lang::types::Ty]>,
    ) -> Option<fn(&mut Interpreter<'a>, &str, &[Value]) -> Option<Flow>> {
        match list_elem_ty(tys)? {
            almide_lang::types::Ty::Int => Some(Self::eval_container_op_list_agg_int),
            almide_lang::types::Ty::Float => Some(Self::list_float_fold),
            _ => None,
        }
    }

    fn eval_container_op_list_agg_int(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        match func {
            "sum" => Some(self.list_sum(args)),
            _ => Some(self.list_product(args)),
        }
    }

    fn list_float_fold(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        let items = args.first().and_then(|v| v.as_iter_items())?;
        let (init, step): (f64, fn(f64, f64) -> f64) =
            if func == "sum" { (0.0, |a, b| a + b) } else { (1.0, |a, b| a * b) };
        let mut acc = init;
        for v in items.iter() {
            let Value::Float(f) = v else { return None };
            acc = step(acc, *f);
        }
        Some(Flow::val(Value::Float(acc)))
    }

    fn eval_container_op_list_agg(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        match func {
            "__sum_int" => Some(self.list_sum(args)),
            "__to_string_int" => list_repr_cell(args),
            "__to_string_float" => list_repr_cell(args),
            "__to_string_bool" => list_repr_cell(args),
            "__to_string_str" => list_repr_cell(args),
            "__eq_int" => list_eq_cell(args),
            "__eq_float" => list_eq_cell(args),
            "__eq_bool" => list_eq_cell(args),
            "__eq_str" => list_eq_cell(args),
            "__eq_any" => list_eq_cell(args),
            "dedup" => Some(self.list_dedup(args)),
            "unique" => Some(self.list_unique(args)),
            "flatten" => Some(self.list_flatten(args)),
            "intersperse" => Some(self.list_intersperse(args)),
            "zip" => Some(self.list_zip(args)),
            "__product_int" => Some(self.list_product(args)),
            "min" => Some(self.list_min_max(args, false)),
            "max" => Some(self.list_min_max(args, true)),
            "__join_string" => Some(self.list_join(args)),
            "join" if matches!(args.get(1), Some(Value::Str(_))) => Some(self.list_join(args)),
            "sort" => Some(self.list_sort(args)),
            "enumerate" => Some(self.list_enumerate(args)),
            _ => self.eval_container_op_list_slice(func, args),
        }
    }

    fn eval_container_op_list_slice(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        self.eval_list_slice_a(func, args)
            .or_else(|| self.eval_list_slice_b(func, args))
    }

    fn eval_list_slice_a(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        let items = args.first().and_then(|v| v.as_iter_items())?;
        let n = items.len();
        let count = |i: i64| -> usize { if i < 0 { 0 } else { (i as usize).min(n) } };
        let int_arg = |k: usize| -> Option<i64> {
            match args.get(k) { Some(Value::Int(i)) => Some(*i), _ => None }
        };
        let out = |v: Vec<Value>| Some(Flow::val(Value::list(v)));
        match func {
            "take" => out(items[..count(int_arg(1)?)].to_vec()),
            "drop" => out(items[count(int_arg(1)?)..].to_vec()),
            "take_end" => { let k = count(int_arg(1)?); out(items[n - k..].to_vec()) }
            "drop_end" => { let k = count(int_arg(1)?); out(items[..n - k].to_vec()) }
            _ => None,
        }
    }

    fn eval_list_slice_b(&mut self, func: &str, args: &[Value]) -> Option<Flow> {
        let items = args.first().and_then(|v| v.as_iter_items())?;
        let n = items.len();
        let count = |i: i64| -> usize { if i < 0 { 0 } else { (i as usize).min(n) } };
        let index = |i: i64| -> Option<usize> {
            if i < 0 { None } else { let u = i as usize; (u < n).then_some(u) }
        };
        let int_arg = |k: usize| -> Option<i64> {
            match args.get(k) { Some(Value::Int(i)) => Some(*i), _ => None }
        };
        let out = |v: Vec<Value>| Some(Flow::val(Value::list(v)));
        match func {
            "slice" => {
                let start = count(int_arg(1)?);
                let end = count(int_arg(2)?).max(start);
                out(items[start..end].to_vec())
            }
            "set" => {
                let mut v = items.clone();
                if let Some(i) = index(int_arg(1)?) { v[i] = args.get(2)?.clone(); }
                out(v)
            }
            "remove_at" => {
                let mut v = items.clone();
                if let Some(i) = index(int_arg(1)?) { v.remove(i); }
                out(v)
            }
            "insert" => {
                let raw = int_arg(1)?;
                let at = if raw < 0 { n } else { (raw as usize).min(n) };
                let mut v = items.clone();
                v.insert(at, args.get(2)?.clone());
                out(v)
            }
            "swap" => {
                let mut v = items.clone();
                match (index(int_arg(1)?), index(int_arg(2)?)) {
                    (Some(i), Some(j)) => v.swap(i, j),
                    _ => {}
                }
                out(v)
            }
            _ => None,
        }
    }

    fn list_len(&mut self, args: &[Value]) -> Flow {
        match args.first() {
            Some(v) => match v.as_iter_slice().map(<[Value]>::len).or_else(|| v.as_iter_items().map(|i| i.len())) {
                Some(n) => Flow::val(Value::Int(n as i64)),
                None if matches!(v, Value::Range { start, end, inclusive } if crate::value::range_beyond_any_machine(*start, *end, *inclusive)) => {
                    Flow::Abort("out of memory".to_string())
                }
                None if matches!(v, Value::Range { .. }) => Flow::Unsupported(
                    "range materialization beyond the interp cap (both backends take the C-197 resource path)".into(),
                ),
                None => Flow::Abort("internal: list.len on non-list".into()),
            },
            None => Flow::Abort("internal: list.len no arg".into()),
        }
    }

    fn list_is_empty(&mut self, args: &[Value]) -> Flow {
        match args.first().and_then(|v| v.as_iter_slice().map(<[Value]>::is_empty).or_else(|| v.as_iter_items().map(|i| i.is_empty()))) {
            Some(b) => Flow::val(Value::Bool(b)),
            None if matches!(args.first(), Some(Value::Range { .. })) => Flow::Unsupported(
                "range materialization beyond the interp cap (both backends take the C-197 resource path)".into(),
            ),
            None => Flow::Abort("internal: list.is_empty on non-list".into()),
        }
    }

    fn list_reverse(&mut self, args: &[Value]) -> Flow {
        match args.first().and_then(|v| v.as_iter_items()) {
            Some(mut items) => {
                items.reverse();
                Flow::val(Value::list(items))
            }
            None => Flow::Abort("internal: list.reverse on non-list".into()),
        }
    }

    fn list_first(&mut self, args: &[Value]) -> Flow {
        match args.first() {
            Some(v) => match v.as_iter_slice() {
                Some(items) => Flow::val(Value::Option(items.first().cloned().map(Box::new))),
                None => match v.as_iter_items() {
                    Some(items) => Flow::val(Value::Option(items.first().cloned().map(Box::new))),
                    None => Flow::Abort("internal: list.first on non-list".into()),
                },
            },
            None => Flow::Abort("internal: list.first on non-list".into()),
        }
    }

    fn list_last(&mut self, args: &[Value]) -> Flow {
        match args.first() {
            Some(v) => match v.as_iter_slice() {
                Some(items) => Flow::val(Value::Option(items.last().cloned().map(Box::new))),
                None => match v.as_iter_items() {
                    Some(items) => Flow::val(Value::Option(items.last().cloned().map(Box::new))),
                    None => Flow::Abort("internal: list.last on non-list".into()),
                },
            },
            None => Flow::Abort("internal: list.last on non-list".into()),
        }
    }

    fn list_contains(&mut self, args: &[Value]) -> Flow {
        match (args.first(), args.get(1)) {
            (Some(v), Some(x)) => match v.as_iter_slice() {
                Some(items) => Flow::val(Value::Bool(items.contains(x))),
                None => match v.as_iter_items() {
                    Some(items) => Flow::val(Value::Bool(items.contains(x))),
                    None => Flow::Abort("internal: list.contains bad args".into()),
                },
            },
            _ => Flow::Abort("internal: list.contains bad args".into()),
        }
    }

    fn list_index_of(&mut self, args: &[Value]) -> Flow {
        fn pos(items: &[Value], x: &Value) -> Flow {
            Flow::val(Value::Option(
                items.iter().position(|e| e == x).map(|i| Box::new(Value::Int(i as i64))),
            ))
        }
        match (args.first(), args.get(1)) {
            (Some(v), Some(x)) => match v.as_iter_slice() {
                Some(items) => pos(items, x),
                None => match v.as_iter_items() {
                    Some(items) => pos(&items, x),
                    None => Flow::Abort("internal: list.index_of bad args".into()),
                },
            },
            _ => Flow::Abort("internal: list.index_of bad args".into()),
        }
    }

    fn list_append(&mut self, args: &[Value]) -> Flow {
        match (args.first().and_then(|v| v.as_iter_items()), args.get(1)) {
            (Some(mut items), Some(x)) => {
                items.push(x.clone());
                Flow::val(Value::list(items))
            }
            _ => Flow::Abort("internal: list.append bad args".into()),
        }
    }

    fn list_concat(&mut self, args: &[Value]) -> Flow {
        match (
            args.first().and_then(|v| v.as_iter_items()),
            args.get(1).and_then(|v| v.as_iter_items()),
        ) {
            (Some(mut a), Some(b)) => {
                a.extend(b);
                Flow::val(Value::list(a))
            }
            _ => Flow::Abort("internal: list.concat bad args".into()),
        }
    }

    fn list_enumerate(&mut self, args: &[Value]) -> Flow {
        match args.first().and_then(|v| v.as_iter_items()) {
            Some(items) => Flow::val(Value::list(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| Value::tuple(vec![Value::Int(i as i64), v]))
                    .collect(),
            )),
            None => Flow::Abort("internal: list.enumerate on non-list".into()),
        }
    }

    fn list_get(&mut self, args: &[Value]) -> Flow {
        fn at(items: &[Value], i: i64) -> Flow {
            if i < 0 || (i as usize) >= items.len() {
                Flow::val(Value::Option(None))
            } else {
                Flow::val(Value::Option(Some(Box::new(items[i as usize].clone()))))
            }
        }
        match (args.first(), args.get(1)) {
            (Some(v), Some(Value::Int(i))) => match v.as_iter_slice() {
                Some(items) => at(items, *i),
                None => match v.as_iter_items() {
                    Some(items) => at(&items, *i),
                    None => Flow::Abort("internal: list.get bad args".into()),
                },
            },
            _ => Flow::Abort("internal: list.get bad args".into()),
        }
    }

    fn list_sum(&mut self, args: &[Value]) -> Flow {
        match args.first().and_then(|v| v.as_iter_items()) {
            Some(items) => {
                if items.iter().all(|v| matches!(v, Value::Int(_))) {
                    let s: i64 = items
                        .iter()
                        .map(|v| if let Value::Int(n) = v { *n } else { 0 })
                        .fold(0i64, |a, b| a.wrapping_add(b));
                    Flow::val(Value::Int(s))
                } else {
                    let s: f64 = items
                        .iter()
                        .map(|v| match v {
                            Value::Float(f) => *f,
                            Value::Int(n) => *n as f64,
                            _ => 0.0,
                        })
                        .sum();
                    Flow::val(Value::Float(s))
                }
            }
            None => Flow::Abort("internal: list.sum on non-list".into()),
        }
    }

    fn list_product(&mut self, args: &[Value]) -> Flow {
        match args.first().and_then(|v| v.as_iter_items()) {
            Some(items) => {
                if items.iter().all(|v| matches!(v, Value::Int(_))) {
                    let p: i64 = items
                        .iter()
                        .map(|v| if let Value::Int(n) = v { *n } else { 1 })
                        .fold(1i64, |a, b| a.wrapping_mul(b));
                    Flow::val(Value::Int(p))
                } else {
                    let p: f64 = items
                        .iter()
                        .map(|v| match v {
                            Value::Float(f) => *f,
                            Value::Int(n) => *n as f64,
                            _ => 1.0,
                        })
                        .product();
                    Flow::val(Value::Float(p))
                }
            }
            None => Flow::Abort("internal: list.product on non-list".into()),
        }
    }

    fn list_join(&mut self, args: &[Value]) -> Flow {
        match (args.first().and_then(|v| v.as_iter_items()), args.get(1)) {
            (Some(items), Some(Value::Str(sep))) => {
                let parts: Vec<String> = items.iter().map(|v| v.display_bare()).collect();
                Flow::val(Value::str(parts.join(sep.as_str())))
            }
            _ => Flow::Abort("internal: list.join bad args".into()),
        }
    }

    fn list_sort(&mut self, args: &[Value]) -> Flow {
        match args.first().and_then(|v| v.as_iter_items()) {
            Some(mut items) => {
                let mut ok = true;
                let sorted = self.with_total_order(|order| {
                    items.sort_by(|a, b| {
                        order.cmp(a, b).unwrap_or_else(|| {
                            ok = false;
                            std::cmp::Ordering::Equal
                        })
                    })
                });
                if let Err(flow) = sorted {
                    flow
                } else if ok {
                    Flow::val(Value::list(items))
                } else {
                    Flow::Abort("internal: list.sort on non-comparable elements".into())
                }
            }
            None => Flow::Abort("internal: list.sort on non-list".into()),
        }
    }

    fn list_min_max(&mut self, args: &[Value], want_max: bool) -> Flow {
        match args.first().and_then(|v| v.as_iter_items()) {
            Some(items) => {
                let picked = self.with_total_order(|order| {
                    let mut best: Option<Value> = None;
                    for v in items {
                        let take = match &best {
                            None => true,
                            Some(b) => match order.cmp(&v, b) {
                                Some(ord) => if want_max { ord.is_gt() } else { ord.is_lt() },
                                None => return Flow::Unsupported("list.min/max on non-comparable elements".into()),
                            },
                        };
                        if take { best = Some(v); }
                    }
                    Flow::val(Value::Option(best.map(Box::new)))
                });
                picked.unwrap_or_else(|flow| flow)
            }
            None => Flow::Abort("internal: list.min/max on non-list".into()),
        }
    }
}

pub(crate) fn is_inplace_mutating_op(module: &str, func: &str) -> bool {
    let func = if module == "bytes" { func.strip_prefix("__").unwrap_or(func) } else { func };
    if module == "bytes"
        && (func.starts_with("set_")
            || func.starts_with("put_")
            || func.starts_with("append_"))
        && crate::inplace::bytes_write_op(func).is_some()
    {
        return true;
    }
    matches!(
        (module, func),
        ("list", "push")
            | ("list", "pop")
            | ("list", "clear")
            | ("map", "clear")
            | ("string", "push")
            | ("string", "clear")
            | ("bytes", "push")
            | ("bytes", "pop")
            | ("bytes", "clear")
            | ("bytes", "fill")
            | ("bytes", "copy_from")
            | ("bytes", "copy_within")
    )
}

fn list_elem_ty(tys: Option<&[almide_lang::types::Ty]>) -> Option<&almide_lang::types::Ty> {
    use almide_lang::types::constructor::TypeConstructorId as C;
    match tys?.first()? {
        almide_lang::types::Ty::Applied(C::List, a) if a.len() == 1 => a.first(),
        _ => None,
    }
}

fn list_repr_cell(args: &[Value]) -> Option<Flow> {
    args.first().map(|xs| Flow::val(Value::str(xs.almide_repr())))
}

fn list_eq_cell(args: &[Value]) -> Option<Flow> {
    match args {
        [a, b] => Some(Flow::val(Value::Bool(a == b))),
        _ => None,
    }
}
