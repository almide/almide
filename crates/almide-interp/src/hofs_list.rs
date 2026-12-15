impl<'a> Interpreter<'a> {
    fn recv_items(args: &[Value]) -> Result<Vec<Value>, Flow> {
        match args.first().and_then(|v| v.as_iter_items()) {
            Some(items) => Ok(items),
            None if matches!(args.first(), Some(Value::Range { .. })) => Err(Flow::Unsupported(
                "range materialization beyond the interp cap (both backends take the C-197 resource path or count the range)".into(),
            )),
            None => Err(Flow::Abort("internal: HOF receiver not iterable".into())),
        }
    }

    fn recv_closure(args: &[Value], idx: usize) -> Result<Rc<crate::Closure>, Flow> {
        match args.get(idx) {
            Some(Value::Closure(c)) => Ok(c.clone()),
            _ => Err(Flow::Abort(format!(
                "internal: HOF arg {} not a closure",
                idx
            ))),
        }
    }

    fn hof_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(val!(self.apply_closure(&clo, vec![item])));
        }
        Flow::val(Value::list(out))
    }

    fn hof_filter(&mut self, args: &[Value], keep_true: bool) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for item in items {
            let keep = val!(self.apply_closure(&clo, vec![item.clone()]));
            if matches!(keep, Value::Bool(b) if b == keep_true) {
                out.push(item);
            }
        }
        Flow::val(Value::list(out))
    }

    fn hof_find(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            let hit = val!(self.apply_closure(&clo, vec![item.clone()]));
            if matches!(hit, Value::Bool(true)) {
                return Flow::val(Value::Option(Some(Box::new(item))));
            }
        }
        Flow::val(Value::Option(None))
    }

    fn hof_find_index(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for (i, item) in items.into_iter().enumerate() {
            let hit = val!(self.apply_closure(&clo, vec![item]));
            if matches!(hit, Value::Bool(true)) {
                return Flow::val(Value::Option(Some(Box::new(Value::Int(i as i64)))));
            }
        }
        Flow::val(Value::Option(None))
    }

    fn hof_find_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            let r = val!(self.apply_closure(&clo, vec![item]));
            if matches!(r, Value::Option(Some(_))) {
                return Flow::val(r);
            }
        }
        Flow::val(Value::Option(None))
    }

    fn hof_any_all(&mut self, args: &[Value], is_any: bool) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            let r = val!(self.apply_closure(&clo, vec![item]));
            let b = matches!(r, Value::Bool(true));
            if is_any && b {
                return Flow::val(Value::Bool(true));
            }
            if !is_any && !b {
                return Flow::val(Value::Bool(false));
            }
        }
        Flow::val(Value::Bool(!is_any))
    }

    fn hof_count(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut n = 0i64;
        for item in items {
            let r = val!(self.apply_closure(&clo, vec![item]));
            if matches!(r, Value::Bool(true)) {
                n += 1;
            }
        }
        Flow::val(Value::Int(n))
    }

    fn hof_flat_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for item in items {
            let r = val!(self.apply_closure(&clo, vec![item]));
            match r.as_iter_items() {
                Some(sub) => out.extend(sub),
                None => {
                    return Flow::Abort("internal: flat_map closure did not return a list".into())
                }
            }
        }
        Flow::val(Value::list(out))
    }

    fn hof_filter_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for item in items {
            let r = val!(self.apply_closure(&clo, vec![item]));
            if let Value::Option(Some(v)) = r {
                out.push(*v);
            }
        }
        Flow::val(Value::list(out))
    }

    fn hof_fold(&mut self, args: &[Value]) -> Flow {
        if let Some(Value::Range { start, end, inclusive: false }) = args.first() {
            let (start, end) = (*start, *end);
            let mut acc = match args.get(1) {
                Some(v) => v.clone(),
                None => return Flow::Abort("internal: fold missing init".into()),
            };
            let clo = match Self::recv_closure(args, 2) {
                Ok(c) => c,
                Err(f) => return f,
            };
            let mut x = start;
            while x < end {
                acc = val!(self.apply_closure(&clo, vec![acc, Value::Int(x)]));
                x += 1;
            }
            return Flow::val(acc);
        }
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let mut acc = match args.get(1) {
            Some(v) => v.clone(),
            None => return Flow::Abort("internal: fold missing init".into()),
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            acc = val!(self.apply_closure(&clo, vec![acc, item]));
        }
        Flow::val(acc)
    }

    fn hof_reduce(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut iter = items.into_iter();
        let mut acc = match iter.next() {
            Some(v) => v,
            None => return Flow::val(Value::Option(None)),
        };
        for item in iter {
            acc = val!(self.apply_closure(&clo, vec![acc, item]));
        }
        Flow::val(Value::Option(Some(Box::new(acc))))
    }

    fn hof_take_drop_while(&mut self, args: &[Value], take: bool) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut split = items.len();
        for (i, item) in items.iter().enumerate() {
            let r = val!(self.apply_closure(&clo, vec![item.clone()]));
            if !matches!(r, Value::Bool(true)) {
                split = i;
                break;
            }
        }
        let out: Vec<Value> = if take {
            items[..split].to_vec()
        } else {
            items[split..].to_vec()
        };
        Flow::val(Value::list(out))
    }

    fn hof_partition(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let (mut yes, mut no) = (Vec::new(), Vec::new());
        for item in items {
            let r = val!(self.apply_closure(&clo, vec![item.clone()]));
            if matches!(r, Value::Bool(true)) {
                yes.push(item);
            } else {
                no.push(item);
            }
        }
        Flow::val(Value::tuple(vec![Value::list(yes), Value::list(no)]))
    }

    fn hof_sort_by(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut keyed: Vec<(Value, Value)> = Vec::with_capacity(items.len());
        for item in items {
            let key = val!(self.apply_closure(&clo, vec![item.clone()]));
            keyed.push((key, item));
        }
        if let Err(flow) = self.with_total_order(|order| {
            keyed.sort_by(|(ka, _), (kb, _)| order.cmp(ka, kb).unwrap_or(std::cmp::Ordering::Equal))
        }) {
            return flow;
        }
        Flow::val(Value::list(keyed.into_iter().map(|(_, item)| item).collect()))
    }

    fn hof_each(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            val!(self.apply_closure(&clo, vec![item]));
        }
        Flow::val(Value::Unit)
    }

    fn hof_zip_with(&mut self, args: &[Value]) -> Flow {
        let a = match args.first().and_then(|v| v.as_iter_items()) {
            Some(i) => i,
            None => return Flow::Abort("internal: zip_with arg 0 not iterable".into()),
        };
        let b = match args.get(1).and_then(|v| v.as_iter_items()) {
            Some(i) => i,
            None => return Flow::Abort("internal: zip_with arg 1 not iterable".into()),
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for (x, y) in a.into_iter().zip(b.into_iter()) {
            out.push(val!(self.apply_closure(&clo, vec![x, y])));
        }
        Flow::val(Value::list(out))
    }

    fn hof_unique_by(&mut self, args: &[Value]) -> Flow {
        let xs = match args.first().and_then(|v| v.as_iter_items()) {
            Some(i) => i,
            None => return Flow::Abort("internal: unique_by arg 0 not iterable".into()),
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut seen: Vec<Value> = Vec::new();
        let mut out = Vec::new();
        for x in xs {
            let k = val!(self.apply_closure(&clo, vec![x.clone()]));
            if !seen.iter().any(|s| s == &k) {
                seen.push(k);
                out.push(x);
            }
        }
        Flow::val(Value::list(out))
    }

    fn hof_scan(&mut self, args: &[Value]) -> Flow {
        let xs = match args.first().and_then(|v| v.as_iter_items()) {
            Some(i) => i,
            None => return Flow::Abort("internal: scan arg 0 not iterable".into()),
        };
        let mut acc = match args.get(1) {
            Some(v) => v.clone(),
            None => return Flow::Abort("internal: scan missing init".into()),
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for x in xs {
            acc = val!(self.apply_closure(&clo, vec![acc.clone(), x]));
            out.push(acc.clone());
        }
        Flow::val(Value::list(out))
    }
}

impl<'a> Interpreter<'a> {
    fn try_step(&mut self, clo: &Rc<crate::Closure>, args: Vec<Value>) -> Result<Value, Flow> {
        let r = match self.apply_closure(clo, args) {
            Flow::Value(v) => v,
            other => return Err(other),
        };
        let r = match (&r, clo.ret_ty.as_ref()) {
            (Value::Result(_), _) => r,
            (_, Some(t)) if t.is_result() => Value::Result(Ok(Box::new(r))),
            _ => r,
        };
        match r {
            Value::Result(Ok(v)) => Ok(*v),
            Value::Result(Err(e)) => Err(Flow::val(Value::Result(Err(e)))),
            other => Err(Flow::Unsupported(format!(
                "`__fallible_*` callback returned {} (expected a Result — the \
                 fallible HOF form is only instantiated for a propagating \
                 callback, ADR-0006)",
                other.type_name()
            ))),
        }
    }

    fn hof_try_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match self.try_step(&clo, vec![item]) {
                Ok(v) => out.push(v),
                Err(f) => return f,
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::list(out)))))
    }

    fn hof_try_filter(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for item in items {
            match self.try_step(&clo, vec![item.clone()]) {
                Ok(Value::Bool(true)) => out.push(item),
                Ok(_) => {}
                Err(f) => return f,
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::list(out)))))
    }

    fn hof_try_filter_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for item in items {
            match self.try_step(&clo, vec![item]) {
                Ok(Value::Option(Some(v))) => out.push(*v),
                Ok(_) => {}
                Err(f) => return f,
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::list(out)))))
    }

    fn hof_try_flat_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for item in items {
            let v = match self.try_step(&clo, vec![item]) {
                Ok(v) => v,
                Err(f) => return f,
            };
            match v.as_iter_items() {
                Some(sub) => out.extend(sub),
                None => {
                    return Flow::Unsupported(
                        "`list.__fallible_flat_map` callback returned a non-list ok payload".into(),
                    )
                }
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::list(out)))))
    }

    fn hof_try_find(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            match self.try_step(&clo, vec![item.clone()]) {
                Ok(Value::Bool(true)) => {
                    return Flow::val(Value::Result(Ok(Box::new(Value::Option(Some(Box::new(
                        item,
                    )))))))
                }
                Ok(_) => {}
                Err(f) => return f,
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::Option(None)))))
    }

    fn hof_try_find_map(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            match self.try_step(&clo, vec![item]) {
                Ok(hit @ Value::Option(Some(_))) => return Flow::val(Value::Result(Ok(Box::new(hit)))),
                Ok(_) => {}
                Err(f) => return f,
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::Option(None)))))
    }

    fn hof_try_fold(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let mut acc = match args.get(1) {
            Some(v) => v.clone(),
            None => return Flow::Abort("internal: __fallible_fold missing init".into()),
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            match self.try_step(&clo, vec![acc.clone(), item]) {
                Ok(v) => acc = v,
                Err(f) => return f,
            }
        }
        Flow::val(Value::Result(Ok(Box::new(acc))))
    }

    fn hof_try_each(&mut self, args: &[Value]) -> Flow {
        let items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for item in items {
            if let Err(f) = self.try_step(&clo, vec![item]) {
                return f;
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::Unit))))
    }
}
