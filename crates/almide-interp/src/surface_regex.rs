use std::rc::Rc;

use almide_base::intern::sym;

use crate::value::Value;
use crate::{Flow, Interpreter};

fn value_of(flow: Flow) -> Result<Value, Flow> {
    match flow {
        Flow::Value(v) => Ok(v),
        other => Err(other),
    }
}

fn regex_record(pattern: Value) -> Value {
    Value::Record { name: Some(sym("Regex")), fields: Rc::new(vec![(sym("pattern"), pattern)]) }
}

fn pattern_of(re: &Value) -> Option<Value> {
    let Value::Record { fields, .. } = re else { return None };
    fields.iter().find(|(k, _)| k.as_str() == "pattern").map(|(_, v)| v.clone())
}

fn unmark(c: &Value) -> Option<Value> {
    let Value::Str(s) = c else { return None };
    Some(Value::Option(s.strip_prefix('1').map(|t| Box::new(Value::str(t.to_string())))))
}

fn groups_of(m: &[Value]) -> Option<Value> {
    let gs: Option<Vec<Value>> = m.iter().skip(1).map(unmark).collect();
    Some(Value::list(gs?))
}

fn matches(scan: &Value) -> Option<Vec<Vec<Value>>> {
    let items = scan.as_iter_slice()?;
    let k = match items.first() {
        Some(Value::Str(s)) => s.parse::<i64>().unwrap_or(1),
        _ => 1,
    };
    let body = items.get(1..).unwrap_or(&[]);
    let width = usize::try_from(k + 1).ok().filter(|w| *w > 0)?;
    let n = (body.len() as i64 - 1).div_euclid(k + 1).max(0) as usize;
    Some(body[..n * width].chunks(width).map(|c| c.to_vec()).collect())
}

impl<'a> Interpreter<'a> {
    pub(crate) fn surface_regex(&mut self, f: &str, args: &[Value]) -> Option<Flow> {
        if f == "new" {
            let [p] = args else { return None };
            return Some(self.forward("regex", "__new", std::slice::from_ref(p)).map_value(regex_record));
        }
        if f == "compile" {
            let [p] = args else { return None };
            return Some(match value_of(self.forward("regex", "__check", std::slice::from_ref(p))) {
                Ok(Value::Str(why)) if why.is_empty() => Flow::val(Value::Result(Ok(Box::new(regex_record(p.clone()))))),
                Ok(why @ Value::Str(_)) => Flow::val(Value::Result(Err(Box::new(why)))),
                Ok(_) => return None,
                Err(flow) => flow,
            });
        }
        if f == "escape" {
            let [Value::Str(s)] = args else { return None };
            let out: String = s
                .chars()
                .flat_map(|c| {
                    let esc = "\\.+*?()|[]{}^$".contains(c);
                    esc.then_some('\\').into_iter().chain(std::iter::once(c))
                })
                .collect();
            return Some(Flow::val(Value::str(out)));
        }
        let (re, rest) = args.split_first()?;
        let mut call = vec![pattern_of(re)?];
        call.extend(rest.iter().cloned());
        let thin = match (f, rest.len()) {
            ("is_match", 1) => Some("__is_match"),
            ("is_full_match", 1) => Some("__full_match"),
            ("full_match", 1) => Some("__full_match"),
            ("find", 1) => Some("__find"),
            ("find_all", 1) => Some("__find_all"),
            ("replace", 2) => Some("__replace"),
            ("replace_first", 2) => Some("__replace_first"),
            ("split", 1) => Some("__split"),
            _ => None,
        };
        if let Some(g) = thin {
            return Some(self.forward("regex", g, &call));
        }
        match (f, rest.len()) {
            ("index_of", 1) => Some(match value_of(self.forward("regex", "__index_of", &call)) {
                Ok(Value::Int(i)) => Flow::val(Value::Option((i >= 0).then(|| Box::new(Value::Int(i))))),
                Ok(_) => return None,
                Err(flow) => flow,
            }),
            ("captures", 1) => Some(match value_of(self.forward("regex", "__captures", &call)) {
                Ok(Value::Option(None)) => Flow::val(Value::Option(None)),
                Ok(Value::Option(Some(cs))) => {
                    let cs: Option<Vec<Value>> = cs.as_iter_slice()?.iter().map(unmark).collect();
                    Flow::val(Value::Option(Some(Box::new(Value::list(cs?)))))
                }
                Ok(_) => return None,
                Err(flow) => flow,
            }),
            ("captures_all", 1) => {
                call.push(Value::Bool(false));
                Some(match value_of(self.forward("regex", "__scan", &call)) {
                    Ok(scan) => {
                        let all: Option<Vec<Value>> = matches(&scan)?.iter().map(|m| groups_of(m)).collect();
                        Flow::val(Value::list(all?))
                    }
                    Err(flow) => flow,
                })
            }
            ("replace_with", 2) => self.scan_splice(call, false),
            ("replace_first_with", 2) => self.scan_splice(call, true),
            _ => None,
        }
    }

    fn scan_splice(&mut self, mut call: Vec<Value>, first: bool) -> Option<Flow> {
        let Value::Closure(clo) = call.pop()? else { return None };
        call.push(Value::Bool(first));
        Some(match value_of(self.forward("regex", "__scan", &call)) {
            Ok(scan) => self.splice(&scan, &clo)?,
            Err(flow) => flow,
        })
    }

    fn splice(&mut self, scan: &Value, clo: &Rc<crate::value::Closure>) -> Option<Flow> {
        let mut out = String::new();
        for m in matches(scan)? {
            let Some(Value::Str(field)) = m.first() else { return None };
            out.push_str(field);
            match value_of(self.apply_closure(clo, vec![groups_of(&m)?])) {
                Ok(Value::Str(r)) => out.push_str(&r),
                Ok(_) => return None,
                Err(flow) => return Some(flow),
            }
        }
        match scan.as_iter_slice()?.last() {
            Some(Value::Str(tail)) => out.push_str(tail),
            Some(_) => return None,
            None => {}
        }
        Some(Flow::val(Value::str(out)))
    }
}

trait MapValue {
    fn map_value(self, f: impl FnOnce(Value) -> Value) -> Flow;
}

impl MapValue for Flow {
    fn map_value(self, f: impl FnOnce(Value) -> Value) -> Flow {
        match self {
            Flow::Value(v) => Flow::Value(f(v)),
            other => other,
        }
    }
}
