use std::rc::Rc;

use almide_base::intern::Sym;
use almide_ir::IrExpr;

use crate::env::Scope;
use crate::value::Value;
use crate::{Flow, Interpreter};

macro_rules! val {
    ($flow:expr) => {
        match $flow {
            Flow::Value(v) => v,
            other => return other,
        }
    };
}

impl<'a> Interpreter<'a> {
    pub(crate) fn eval_hof(
        &mut self,
        module: Sym,
        func: Sym,
        args: &[IrExpr],
        scope: &Scope,
    ) -> Flow {
        let m = module.as_str();
        let f = func.as_str();

        let mut evaled = Vec::with_capacity(args.len());
        for a in args {
            evaled.push(val!(self.eval_expr(a, scope)));
        }
        if self.pool_depth > 0
            && let (Some(Value::Int(_)), Some(a0)) = (evaled.first(), args.first())
        {
            match self.sync_value(&evaled[0], &a0.ty) {
                Ok(Some(rebuilt)) => evaled[0] = rebuilt,
                Ok(None) => {}
                Err(why) => return Flow::Unsupported(why),
            }
        }

        match (m, f) {
            ("list", _) => self.eval_hof_list(f, &evaled),
            ("map", _) => self.eval_hof_map_mod(f, &evaled),
            ("option", _) => self.eval_hof_option(f, &evaled),
            ("result", _) => self.eval_hof_result(f, &evaled),
            ("set", _) => self.eval_hof_set(f, &evaled),
            ("bytes", "map") => self.hof_bytes_map(&evaled),
            ("fs", "__fallible_fold_lines") => self.hof_fs_try_fold_lines(&evaled),
            ("fs", "for_each_line") => self.hof_fs_for_each_line(&evaled, false),
            ("fs", "__fallible_for_each_line") => self.hof_fs_for_each_line(&evaled, true),
            _ => Flow::Unsupported(format!("HOF {}.{}", m, f)),
        }
    }

    fn hof_fs_try_fold_lines(&mut self, args: &[Value]) -> Flow {
        let lines = match self.fs_walker_lines(args, "__fallible_fold_lines", "fs.fold_lines") {
            Ok(lines) => lines,
            Err(f) => return f,
        };
        let mut acc = match args.get(1) {
            Some(v) => v.clone(),
            None => return Flow::Abort("internal: __fallible_fold_lines missing init".into()),
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for line in lines {
            match self.try_step(&clo, vec![acc.clone(), Value::str(line)]) {
                Ok(v) => acc = v,
                Err(f) => return f,
            }
        }
        Flow::val(Value::Result(Ok(Box::new(acc))))
    }

    fn hof_fs_for_each_line(&mut self, args: &[Value], fallible: bool) -> Flow {
        let carrier = if fallible { "__fallible_for_each_line" } else { "for_each_line" };
        let lines = match self.fs_walker_lines(args, carrier, "fs.for_each_line") {
            Ok(lines) => lines,
            Err(f) => return f,
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for line in lines {
            if fallible {
                if let Err(f) = self.try_step(&clo, vec![Value::str(line)]) {
                    return f;
                }
            } else {
                val!(self.apply_closure(&clo, vec![Value::str(line)]));
            }
        }
        Flow::val(Value::Result(Ok(Box::new(Value::Unit))))
    }

    fn fs_walker_lines(&mut self, args: &[Value], carrier: &str, shown: &str) -> Result<Vec<String>, Flow> {
        let path = match args.first() {
            Some(v) => match self.coerce_block_str(v.clone()) {
                Value::Str(s) => s.to_string(),
                other => return Err(Flow::Unsupported(format!("fs.{carrier} with a {} path", other.type_name()))),
            },
            None => return Err(Flow::Abort(format!("internal: {carrier} missing path"))),
        };
        let text = match crate::vfs::read_text(&self.vfs, &path) {
            Ok(t) => t,
            Err(e) => {
                let m = format!("{shown}({}): {e}", almide_base::err_text::almide_rt_errtext_quote(&path));
                return Err(Flow::val(Value::Result(Err(Box::new(Value::str(m))))));
            }
        };
        let mut lines = Vec::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let (line, tail) = match rest.find('\n') {
                Some(i) => {
                    let l = &rest[..i];
                    (l.strip_suffix('\r').unwrap_or(l), &rest[i + 1..])
                }
                None => (rest, ""),
            };
            lines.push(line.to_string());
            rest = tail;
        }
        Ok(lines)
    }

    fn hof_bytes_map(&mut self, args: &[Value]) -> Flow {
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
            out.push(match val!(self.apply_closure(&clo, vec![item])) {
                Value::Int(n) => Value::Int((n as u8) as i64),
                other => other,
            });
        }
        Flow::val(Value::list(out))
    }

    fn eval_hof_list(&mut self, f: &str, evaled: &[Value]) -> Flow {
        match f {
            "map" => self.hof_map(evaled),
            "filter" => self.hof_filter(evaled, true),
            "find" => self.hof_find(evaled),
            "find_index" => self.hof_find_index(evaled),
            "any" => self.hof_any_all(evaled, true),
            "all" => self.hof_any_all(evaled, false),
            "count" => self.hof_count(evaled),
            "flat_map" => self.hof_flat_map(evaled),
            "filter_map" => self.hof_filter_map(evaled),
            "fold" => self.hof_fold(evaled),
            _ => self.eval_hof_list2(f, evaled),
        }
    }

    fn eval_hof_list2(&mut self, f: &str, evaled: &[Value]) -> Flow {
        match f {
            "reduce" => self.hof_reduce(evaled),
            "take_while" => self.hof_take_drop_while(evaled, true),
            "drop_while" => self.hof_take_drop_while(evaled, false),
            "partition" => self.hof_partition(evaled),
            "sort_by" => self.hof_sort_by(evaled),
            "each" => self.hof_each(evaled),
            "zip_with" => self.hof_zip_with(evaled),
            "unique_by" => self.hof_unique_by(evaled),
            "scan" => self.hof_scan(evaled),
            "update" => self.hof_list_update(evaled),
            "group_by" => self.hof_group_by(evaled),
            "find_map" => self.hof_find_map(evaled),
            _ => self.eval_hof_list_try(f, evaled),
        }
    }

    fn hof_group_by(&mut self, args: &[Value]) -> Flow {
        let xs = match args.first() {
            Some(Value::List(e)) => e.clone(),
            _ => return Flow::Abort("internal: list.group_by receiver not a List".into()),
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out: Vec<(Value, Value)> = Vec::new();
        for x in xs.iter() {
            let k = val!(self.apply_closure(&clo, vec![x.clone()]));
            match out.iter_mut().find(|(ek, _)| crate::value::key_eq(ek, &k)) {
                Some((_, Value::List(group))) => {
                    let mut g = (**group).clone();
                    g.push(x.clone());
                    *group = std::rc::Rc::new(g);
                }
                Some(_) => unreachable!("group values are lists by construction"),
                None => out.push((k, Value::list(vec![x.clone()]))),
            }
        }
        Flow::val(Value::Map(std::rc::Rc::new(out)))
    }

    fn eval_hof_list_try(&mut self, f: &str, evaled: &[Value]) -> Flow {
        match f {
            "__fallible_map" => self.hof_try_map(evaled),
            "__fallible_filter" => self.hof_try_filter(evaled),
            "__fallible_filter_map" => self.hof_try_filter_map(evaled),
            "__fallible_flat_map" => self.hof_try_flat_map(evaled),
            "__fallible_find" => self.hof_try_find(evaled),
            "__fallible_find_map" => self.hof_try_find_map(evaled),
            "__fallible_fold" => self.hof_try_fold(evaled),
            "__fallible_each" => self.hof_try_each(evaled),
            _ => self.eval_hof_fallible_matrix("list", f, evaled),
        }
    }

    fn eval_hof_map_mod(&mut self, f: &str, evaled: &[Value]) -> Flow {
        match f {
            "fold" => self.hof_map_fold(evaled),
            "map" => self.hof_map_map(evaled),
            "filter" => self.hof_map_filter(evaled),
            "find" => self.hof_map_find(evaled),
            "any" | "all" | "count" => self.hof_map_predicate(f, evaled),
            "update" => self.hof_map_update(evaled),
            "upsert" => self.hof_map_upsert(evaled),
            _ => self.eval_hof_fallible_matrix("map", f, evaled),
        }
    }

    fn hof_map_upsert(&mut self, args: &[Value]) -> Flow {
        let entries = match args.first() {
            Some(Value::Map(e)) => e.clone(),
            _ => return Flow::Abort("internal: map.upsert receiver not a Map".into()),
        };
        let Some(key) = args.get(1).cloned() else {
            return Flow::Abort("internal: map.upsert missing key".into());
        };
        let Some(init) = args.get(2).cloned() else {
            return Flow::Abort("internal: map.upsert missing init".into());
        };
        let clo = match Self::recv_closure(args, 3) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = (*entries).clone();
        let mut found = false;
        for pair in out.iter_mut() {
            if crate::value::key_eq(&pair.0, &key) {
                let nv = val!(self.apply_closure(&clo, vec![pair.1.clone()]));
                pair.1 = nv;
                found = true;
                break;
            }
        }
        if !found {
            out.push((key, init));
        }
        Flow::val(Value::Map(std::rc::Rc::new(out)))
    }

    fn hof_map_update(&mut self, args: &[Value]) -> Flow {
        let entries = match args.first() {
            Some(Value::Map(e)) => e.clone(),
            _ => return Flow::Abort("internal: map.update receiver not a Map".into()),
        };
        let Some(key) = args.get(1).cloned() else {
            return Flow::Abort("internal: map.update missing key".into());
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = (*entries).clone();
        for pair in out.iter_mut() {
            if crate::value::key_eq(&pair.0, &key) {
                let nv = val!(self.apply_closure(&clo, vec![pair.1.clone()]));
                pair.1 = nv;
                break;
            }
        }
        Flow::val(Value::Map(std::rc::Rc::new(out)))
    }

    fn hof_map_map(&mut self, args: &[Value]) -> Flow {
        let entries = match args.first() {
            Some(Value::Map(e)) => e.clone(),
            _ => return Flow::Abort("internal: map.map receiver not a Map".into()),
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::with_capacity(entries.len());
        for (k, v) in entries.iter() {
            let nv = val!(self.apply_closure(&clo, vec![v.clone()]));
            out.push((k.clone(), nv));
        }
        Flow::val(Value::Map(std::rc::Rc::new(out)))
    }

    fn hof_map_filter(&mut self, args: &[Value]) -> Flow {
        let entries = match args.first() {
            Some(Value::Map(e)) => e.clone(),
            _ => return Flow::Abort("internal: map.filter receiver not a Map".into()),
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        let mut out = Vec::new();
        for (k, v) in entries.iter() {
            let keep = val!(self.apply_closure(&clo, entry_args(&clo, vec![], k, v)));
            if matches!(keep, Value::Bool(true)) {
                out.push((k.clone(), v.clone()));
            }
        }
        Flow::val(Value::Map(std::rc::Rc::new(out)))
    }

    fn hof_map_predicate(&mut self, op: &str, args: &[Value]) -> Flow {
        let entries = match Self::recv_entries(args) { Ok(e) => e, Err(f) => return f };
        let clo = match Self::recv_closure(args, 1) { Ok(c) => c, Err(f) => return f };
        let mut count = 0;
        for (k, v) in entries.iter() {
            let hit = val!(self.apply_closure(&clo, entry_args(&clo, vec![], k, v)));
            let Value::Bool(hit) = hit else {
                return Flow::Abort("internal: map predicate did not return Bool".into());
            };
            if op == "any" && hit { return Flow::val(Value::Bool(true)); }
            if op == "all" && !hit { return Flow::val(Value::Bool(false)); }
            count += i64::from(hit);
        }
        Flow::val(match op { "count" => Value::Int(count), "all" => Value::Bool(true), _ => Value::Bool(false) })
    }

    fn hof_map_find(&mut self, args: &[Value]) -> Flow {
        let entries = match args.first() {
            Some(Value::Map(e)) => e.clone(),
            _ => return Flow::Abort("internal: map.find receiver not a Map".into()),
        };
        let clo = match Self::recv_closure(args, 1) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for (k, v) in entries.iter() {
            let hit = val!(self.apply_closure(&clo, entry_args(&clo, vec![], k, v)));
            if matches!(hit, Value::Bool(true)) {
                return Flow::val(Value::Option(Some(Box::new(Value::tuple(vec![
                    k.clone(),
                    v.clone(),
                ])))));
            }
        }
        Flow::val(Value::Option(None))
    }

    fn hof_map_fold(&mut self, args: &[Value]) -> Flow {
        let entries = match args.first() {
            Some(Value::Map(e)) => e.clone(),
            _ => return Flow::Abort("internal: map.fold receiver not a Map".into()),
        };
        let mut acc = match args.get(1) {
            Some(v) => v.clone(),
            None => return Flow::Abort("internal: map.fold missing init".into()),
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        for (k, v) in entries.iter() {
            acc = val!(self.apply_closure(&clo, entry_args(&clo, vec![acc], k, v)));
        }
        Flow::val(acc)
    }

    fn hof_list_update(&mut self, args: &[Value]) -> Flow {
        let mut items = match Self::recv_items(args) {
            Ok(i) => i,
            Err(f) => return f,
        };
        let idx = match args.get(1) {
            Some(Value::Int(i)) => *i,
            _ => return Flow::Abort("internal: list.update index not an Int".into()),
        };
        let clo = match Self::recv_closure(args, 2) {
            Ok(c) => c,
            Err(f) => return f,
        };
        if idx >= 0 && (idx as usize) < items.len() {
            let i = idx as usize;
            let updated = val!(self.apply_closure(&clo, vec![items[i].clone()]));
            items[i] = updated;
        }
        Flow::val(Value::list(items))
    }

    fn eval_hof_option(&mut self, f: &str, evaled: &[Value]) -> Flow {
        match f {
            "map" => self.hof_option_map(evaled),
            "flat_map" => self.hof_option_flat_map(evaled),
            "filter" => self.hof_option_filter(evaled),
            "unwrap_or_else" => self.hof_option_unwrap_or_else(evaled),
            "or_else" => self.hof_option_or_else(evaled),
            _ => self.eval_hof_fallible_matrix("option", f, evaled),
        }
    }

    fn eval_hof_result(&mut self, f: &str, evaled: &[Value]) -> Flow {
        match f {
            "map" => self.hof_result_map(evaled, false),
            "map_err" => self.hof_result_map(evaled, true),
            "flat_map" => self.hof_result_flat_map(evaled),
            "unwrap_or_else" => self.hof_result_unwrap_or_else(evaled),
            "or_else" => self.hof_result_or_else(evaled),
            "filter" => self.hof_result_filter(evaled),
            _ => Flow::Unsupported(format!("HOF result.{}", f)),
        }
    }

    fn eval_hof_set(&mut self, f: &str, evaled: &[Value]) -> Flow {
        match f {
            "map" => self.hof_set_map(evaled),
            "filter" => self.hof_set_filter(evaled),
            "any" => self.hof_any_all(evaled, true),
            "all" => self.hof_any_all(evaled, false),
            "fold" => self.hof_fold(evaled),
            _ => self.eval_hof_fallible_matrix("set", f, evaled),
        }
    }
}

include!("hofs_list.rs");
include!("hofs_carrier.rs");
include!("hofs_list_ops.rs");
include!("hofs_map_set_ops.rs");
include!("hofs_fallible.rs");

pub(crate) fn entry_args(clo: &crate::Closure, mut lead: Vec<Value>, k: &Value, v: &Value) -> Vec<Value> {
    if clo.params.len() == lead.len() + 2 {
        lead.push(k.clone());
        lead.push(v.clone());
    } else {
        lead.push(Value::tuple(vec![k.clone(), v.clone()]));
    }
    lead
}
