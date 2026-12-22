#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    B,
    C,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HelperSig {
    modes: Vec<u8>,
    lines: Vec<String>,
    names: Vec<Option<u32>>,
    events: Vec<String>,
}

impl HelperSig {
    pub(crate) fn new(params: &[Mode]) -> Self {
        let mut s = HelperSig::default();
        for (k, m) in params.iter().enumerate() {
            s.modes.push(u8::from(*m == Mode::C));
            s.lines.push(String::new());
            s.names.push(Some(k as u32));
        }
        s
    }

    pub(crate) fn object(&mut self, name: Option<u32>) -> usize {
        self.lines.push(String::new());
        self.names.push(name);
        self.lines.len() - 1
    }

    pub(crate) fn rc(&mut self, obj: usize, kind: char) {
        debug_assert!(matches!(kind, 'a' | 'd'));
        self.lines[obj].push(kind);
        self.events.push(match self.names[obj] {
            Some(l) => format!("{kind}{l}"),
            None => format!("{kind}-"),
        });
    }

    pub(crate) fn op(&mut self, obj: usize, c: char) {
        debug_assert!(matches!(c, 'i' | 'm'));
        self.lines[obj].push(c);
    }

    fn mark_lines(&mut self, c: char) {
        for l in &mut self.lines {
            l.push(c);
        }
    }

    pub(crate) fn branch(&mut self) {
        self.mark_lines('{');
        self.events.push("(".into());
    }

    pub(crate) fn arm(&mut self) {
        self.mark_lines('|');
        self.events.push("|".into());
    }

    pub(crate) fn exit(&mut self) {
        self.mark_lines('x');
    }

    pub(crate) fn join(&mut self) {
        self.mark_lines('}');
        self.events.push(")".into());
    }

    pub(crate) fn loop_open(&mut self) {
        self.mark_lines('(');
    }

    pub(crate) fn loop_close(&mut self) {
        self.mark_lines(')');
    }

    pub(crate) fn record(&self) -> String {
        let modes: Vec<String> = self.modes.iter().map(u8::to_string).collect();
        format!("{}|{}", modes.join(" "), self.lines.join("\n"))
    }

    pub(crate) fn events(&self) -> String {
        self.events.join(" ")
    }
}

pub(crate) fn signed(idx: u32, (f, sig): (wasm_encoder::Function, HelperSig)) -> (u32, wasm_encoder::Function, Option<HelperSig>) {
    (idx, f, Some(sig))
}

pub(crate) fn per_program(h: &crate::work::Helper) -> Option<(wasm_encoder::Function, HelperSig)> {
    match h {
        crate::work::Helper::CowElems { inc_elems } => Some(crate::runtime_alloc::emit_cow_elems(*inc_elems)),
        crate::work::Helper::BytesAppendZeros => Some(crate::runtime_grow::emit_bytes_append_zeros()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_log_renders_its_record_and_its_events() {
        let mut s = HelperSig::new(&[Mode::C, Mode::C]);
        let base = s.object(None);
        s.branch();
        s.op(1, 'm');
        s.op(0, 'm');
        s.exit();
        s.arm();
        s.join();
        s.op(base, 'i');
        s.op(1, 'm');
        s.rc(0, 'd');
        s.op(base, 'm');
        assert_eq!(s.record(), "1 1|{mx|}d\n{mx|}m\n{x|}im");
        assert_eq!(s.events(), "( | ) d0");
    }
}
