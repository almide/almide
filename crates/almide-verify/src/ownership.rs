#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Inc,
    Alias,
    Dec,
    MoveOut,
    Reuse,
    Borrow,
    ShareOut,
    Take,
    Probe,
    Reclaim,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Op(Op),
    Loop(Vec<Op>),
    CondLoop(Vec<Op>, Vec<Op>),
    Branch(Vec<Op>, Vec<Op>),
    BranchRet(bool, Vec<Op>, Vec<Op>),
    BranchAbort(bool, Vec<Op>, Vec<Op>),
    Nest(Vec<Node>, Vec<Node>),
    Poison,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    At(Op),
    Br(Vec<Node>, Vec<Node>),
}

fn nexec(ns: &[Node], mut rc: i64) -> Option<i64> {
    for n in ns {
        rc = match n {
            Node::At(o) => exec(std::slice::from_ref(o), rc)?,
            Node::Br(t, e) => {
                let (rt, re) = (nexec(t, rc)?, nexec(e, rc)?);
                (rt == re).then_some(rt)?
            }
        };
    }
    Some(rc)
}

fn nflat(ns: &[Node]) -> Option<Vec<Op>> {
    ns.iter().map(|n| if let Node::At(o) = n { Some(*o) } else { None }).collect()
}

fn parse_byte(b: u8) -> Option<Op> {
    match b.to_ascii_lowercase() {
        b'i' => Some(Op::Inc),
        b'a' => Some(Op::Alias),
        b'd' => Some(Op::Dec),
        b'm' => Some(Op::MoveOut),
        b'r' => Some(Op::Reuse),
        b'b' => Some(Op::Borrow),
        b's' => Some(Op::ShareOut),
        b'k' => Some(Op::Take),
        b'u' => Some(Op::Probe),
        b'w' => Some(Op::Reclaim),
        _ => None,
    }
}

fn is_xmark(b: u8) -> bool {
    b == b'x' || b == b'X'
}

fn is_tmark(b: u8) -> bool {
    b == b't' || b == b'T'
}

fn exec(ops: &[Op], mut rc: i64) -> Option<i64> {
    for op in ops {
        rc = match op {
            Op::Inc | Op::Alias | Op::Take => rc + 1,
            Op::Dec | Op::MoveOut | Op::Reclaim if rc <= 0 => return None,
            Op::Dec | Op::MoveOut | Op::Reclaim => rc - 1,
            Op::Reuse => return None,
            Op::Borrow | Op::Probe if rc <= 0 => return None,
            Op::Borrow | Op::Probe => rc,
            Op::ShareOut => rc,
        };
    }
    Some(rc)
}

fn exec_line(items: &[Item], mut rc: i64) -> Option<i64> {
    for item in items {
        rc = match item {
            Item::Op(o) => exec(std::slice::from_ref(o), rc)?,
            Item::Loop(body) => (exec(body, rc)? == rc).then_some(rc)?,
            Item::CondLoop(then_b, else_b) => {
                let (rt, re) = (exec(then_b, rc)?, exec(else_b, rc)?);
                (rt == rc && re == rc).then_some(rc)?
            }
            Item::Branch(then_b, else_b) => {
                let (rt, re) = (exec(then_b, rc)?, exec(else_b, rc)?);
                (rt == re).then_some(rt)?
            }
            Item::BranchRet(ret_then, then_b, else_b) => {
                let (rt, re) = (exec(then_b, rc)?, exec(else_b, rc)?);
                let (exiting, surviving) = if *ret_then { (rt, re) } else { (re, rt) };
                (exiting == 0).then_some(surviving)?
            }
            Item::BranchAbort(ab_then, then_b, else_b) => {
                let (rt, re) = (exec(then_b, rc)?, exec(else_b, rc)?);
                if *ab_then { re } else { rt }
            }
            Item::Nest(then_b, else_b) => {
                let (rt, re) = (nexec(then_b, rc)?, nexec(else_b, rc)?);
                (rt == re).then_some(rt)?
            }
            Item::Poison => return None,
        };
    }
    Some(rc)
}

fn check_line(items: &[Item]) -> bool {
    exec_line(items, 0) == Some(0)
}

#[derive(Default)]
struct Brx {
    in_else: bool,
    then_exited: bool,
    else_exited: bool,
    then_aborted: bool,
    else_aborted: bool,
    malformed: bool,
    then_ops: Vec<Node>,
    else_ops: Vec<Node>,
    stack: Vec<(bool, Vec<Node>, Vec<Node>)>,
}

impl Brx {
    fn close(self) -> Item {
        let then_term = self.then_exited || self.then_aborted;
        let else_term = self.else_exited || self.else_aborted;
        let (Some(t), Some(e)) = (nflat(&self.then_ops), nflat(&self.else_ops)) else {
            return if self.malformed || then_term || else_term {
                Item::Poison
            } else {
                Item::Nest(self.then_ops, self.else_ops)
            };
        };
        if self.malformed || (then_term && else_term) {
            Item::Poison
        } else if self.then_exited {
            Item::BranchRet(true, t, e)
        } else if self.else_exited {
            Item::BranchRet(false, t, e)
        } else if self.then_aborted {
            Item::BranchAbort(true, t, e)
        } else if self.else_aborted {
            Item::BranchAbort(false, t, e)
        } else {
            Item::Branch(t, e)
        }
    }

    fn add(&mut self, n: Node) {
        if let Some((fe, ft, fl)) = self.stack.last_mut() {
            if *fe { fl.push(n) } else { ft.push(n) }
        } else if self.in_else {
            self.malformed |= self.else_exited || self.else_aborted;
            self.else_ops.push(n);
        } else {
            self.malformed |= self.then_exited || self.then_aborted;
            self.then_ops.push(n);
        }
    }

    fn step(&mut self, b: u8) {
        if is_xmark(b) || is_tmark(b) {
            let abort = is_tmark(b);
            if self.in_else {
                self.malformed |= self.else_exited || self.else_aborted;
                self.else_exited |= !abort;
                self.else_aborted |= abort;
            } else {
                self.malformed |= self.then_exited || self.then_aborted;
                self.then_exited |= !abort;
                self.then_aborted |= abort;
            }
        } else if let Some(op) = parse_byte(b) {
            self.add(Node::At(op));
        }
    }
}

#[derive(Default)]
struct Cond {
    in_else: bool,
    then_ops: Vec<Op>,
    else_ops: Vec<Op>,
}

impl Cond {
    fn step(&mut self, b: u8) {
        if let Some(op) = parse_byte(b) {
            let arm = if self.in_else { &mut self.else_ops } else { &mut self.then_ops };
            arm.push(op);
        }
    }
}

fn is_struct(b: u8) -> bool {
    matches!(b, b'{' | b'}' | b'[' | b']' | b'(' | b')' | b'|')
}

#[derive(Default)]
struct LineState {
    items: Vec<Item>,
    loop_body: Option<Vec<Op>>,
    cond: Option<Cond>,
    branch: Option<Brx>,
}

impl LineState {
    fn finish(mut self) -> Vec<Item> {
        if self.branch.is_some() || self.cond.is_some() || self.loop_body.is_some() {
            self.items.push(Item::Poison);
        }
        self.items
    }

    fn step(&mut self, b: u8) {
        if self.branch.is_some() {
            self.step_branch(b);
        } else if is_xmark(b) || is_tmark(b) {
            self.items.push(Item::Poison);
        } else if self.cond.is_some() {
            self.step_cond(b);
        } else {
            self.step_plain(b);
        }
    }

    fn step_branch(&mut self, b: u8) {
        let Some(brx) = self.branch.as_mut() else { return };
        let nested = !brx.stack.is_empty();
        match b {
            b'{' => {
                if !nested {
                    brx.malformed |= if brx.in_else {
                        brx.else_exited || brx.else_aborted
                    } else {
                        brx.then_exited || brx.then_aborted
                    };
                }
                brx.stack.push((false, Vec::new(), Vec::new()));
            }
            b'|' if nested => match brx.stack.last_mut() {
                Some((fe, _, _)) if !*fe => *fe = true,
                _ => self.poison_region(),
            },
            b'}' if nested => match brx.stack.pop() {
                Some((true, t, e)) => brx.add(Node::Br(t, e)),
                _ => self.poison_region(),
            },
            _ if nested && (is_xmark(b) || is_tmark(b)) => self.poison_region(),
            b'|' if !brx.in_else => brx.in_else = true,
            b'}' if brx.in_else => {
                let closed = self.branch.take().map(Brx::close);
                self.items.extend(closed);
            }
            _ if is_struct(b) => self.poison_region(),
            _ => brx.step(b),
        }
    }

    fn step_cond(&mut self, b: u8) {
        let Some(cond) = self.cond.as_mut() else { return };
        match b {
            b'|' if !cond.in_else => cond.in_else = true,
            b']' if cond.in_else => {
                let cond = self.cond.take().unwrap_or_default();
                self.items.push(Item::CondLoop(cond.then_ops, cond.else_ops));
            }
            _ if is_struct(b) => {
                self.cond = None;
                self.items.push(Item::Poison);
            }
            _ => cond.step(b),
        }
    }

    fn poison_region(&mut self) {
        self.branch = None;
        self.items.push(Item::Poison);
    }

    fn step_plain(&mut self, b: u8) {
        match b {
            b'{' => self.branch = Some(Brx::default()),
            b'[' => self.cond = Some(Cond::default()),
            b'(' => {
                if self.loop_body.take().is_some() {
                    self.items.push(Item::Poison);
                } else {
                    self.loop_body = Some(Vec::new());
                }
            }
            b')' => match self.loop_body.take() {
                Some(body) => self.items.push(Item::Loop(body)),
                None => self.items.push(Item::Poison),
            },
            b'|' | b'}' | b']' => self.items.push(Item::Poison),
            _ => {
                if let Some(op) = parse_byte(b) {
                    match self.loop_body.as_mut() {
                        Some(body) => body.push(op),
                        None => self.items.push(Item::Op(op)),
                    }
                }
            }
        }
    }
}

fn parse(witness: &[u8]) -> Vec<Vec<Item>> {
    witness
        .split(|&b| b == b'\n')
        .map(|line| {
            let mut state = LineState::default();
            for &b in line {
                state.step(b);
            }
            state.finish()
        })
        .collect()
}

fn guard_ops(ops: &[Op]) -> Vec<Op> {
    ops.iter()
        .flat_map(|o| match o {
            Op::Alias => vec![Op::Borrow, Op::Alias],
            Op::ShareOut => vec![Op::Borrow, Op::ShareOut],
            other => vec![*other],
        })
        .collect()
}

fn guard_item(item: &Item) -> Vec<Item> {
    match item {
        Item::Op(o) => guard_ops(std::slice::from_ref(o)).into_iter().map(Item::Op).collect(),
        Item::Loop(body) => vec![Item::Loop(guard_ops(body))],
        Item::CondLoop(t, e) => vec![Item::CondLoop(guard_ops(t), guard_ops(e))],
        Item::Branch(t, e) => vec![Item::Branch(guard_ops(t), guard_ops(e))],
        Item::BranchRet(f, t, e) => vec![Item::BranchRet(*f, guard_ops(t), guard_ops(e))],
        Item::BranchAbort(f, t, e) => vec![Item::BranchAbort(*f, guard_ops(t), guard_ops(e))],
        Item::Nest(t, e) => vec![Item::Nest(nguard(t), nguard(e))],
        Item::Poison => vec![Item::Poison],
    }
}

fn nguard(ns: &[Node]) -> Vec<Node> {
    ns.iter()
        .flat_map(|n| match n {
            Node::At(o) => guard_ops(std::slice::from_ref(o)).into_iter().map(Node::At).collect(),
            Node::Br(t, e) => vec![Node::Br(nguard(t), nguard(e))],
        })
        .collect()
}

fn nfree(ns: &[Node], bad: Op) -> bool {
    ns.iter().all(|n| match n {
        Node::At(o) => *o != bad,
        Node::Br(t, e) => nfree(t, bad) && nfree(e, bad),
    })
}

fn guard_line(items: &[Item]) -> Vec<Item> {
    match items.split_first() {
        Some((Item::Op(Op::Inc), rest)) => std::iter::once(Item::Op(Op::Inc))
            .chain(rest.iter().flat_map(guard_item))
            .collect(),
        _ => items.to_vec(),
    }
}

pub(crate) fn check_xc(witness: &[u8]) -> bool {
    parse(witness).iter().all(|line| check_line(&guard_line(line)) && drained(line))
}

fn item_probe_free(item: &Item) -> bool {
    let free = |ops: &[Op]| !ops.contains(&Op::Probe);
    match item {
        Item::Op(o) => *o != Op::Probe,
        Item::Loop(b) => free(b),
        Item::CondLoop(t, e) | Item::Branch(t, e) | Item::BranchRet(_, t, e) | Item::BranchAbort(_, t, e) => {
            free(t) && free(e)
        }
        Item::Nest(t, e) => nfree(t, Op::Probe) && nfree(e, Op::Probe),
        Item::Poison => true,
    }
}

fn drained_post(items: &[Item]) -> bool {
    match items {
        [] => true,
        [Item::Op(Op::Probe), rest @ ..] => drained_post(rest),
        [Item::Op(Op::Dec | Op::MoveOut)] => true,
        [Item::Loop(b), rest @ ..] => b.iter().all(|o| *o == Op::Probe) && drained_post(rest),
        _ => false,
    }
}

fn drained(items: &[Item]) -> bool {
    match items {
        [] => true,
        [Item::Op(Op::Probe), rest @ ..] => drained_post(rest),
        [Item::Op(_), rest @ ..] => drained(rest),
        [Item::Loop(b), rest @ ..] => {
            if !b.contains(&Op::Probe) {
                drained(rest)
            } else {
                b.iter().all(|o| *o == Op::Probe) && drained_post(rest)
            }
        }
        [c, rest @ ..] => item_probe_free(c) && drained(rest),
    }
}

fn item_no_reuse(item: &Item) -> bool {
    let free = |ops: &[Op]| !ops.contains(&Op::Reuse);
    match item {
        Item::Op(o) => *o != Op::Reuse,
        Item::Loop(b) => free(b),
        Item::CondLoop(t, e) | Item::Branch(t, e) | Item::BranchRet(_, t, e) | Item::BranchAbort(_, t, e) => free(t) && free(e),
        Item::Nest(t, e) => nfree(t, Op::Reuse) && nfree(e, Op::Reuse),
        Item::Poison => false,
    }
}

pub(crate) fn check_sig_cert(witness: &[u8]) -> bool {
    let (left, right) = crate::nat::split_bar(witness);
    let modes = crate::nat::pnats(left);
    let lines = parse(right);
    if !modes.iter().all(crate::nat::Nat::le_one) || lines.len() < modes.len() {
        return false;
    }
    let params_ok = modes.iter().zip(&lines).all(|(m, line)| {
        let seeded: Vec<Item> = if m.as_index() == Some(0) {
            line.clone()
        } else {
            std::iter::once(Item::Op(Op::Inc)).chain(line.iter().cloned()).collect()
        };
        line.iter().all(item_no_reuse) && check_line(&seeded)
    });
    params_ok && lines[modes.len()..].iter().all(|line| check_line(&guard_line(line)))
}

pub(crate) fn native_lines_ok(modes: &[crate::nat::Nat], body: &[u8]) -> bool {
    let lines = parse(body);
    if lines.len() < modes.len() {
        return false;
    }
    let params_ok = modes.iter().zip(&lines).all(|(m, line)| {
        let seeded: Vec<Item> = if m.as_index() == Some(0) {
            line.clone()
        } else {
            std::iter::once(Item::Op(Op::Inc)).chain(line.iter().cloned()).collect()
        };
        line.iter().all(item_no_reuse) && check_line(&guard_line(&seeded))
    });
    params_ok && lines[modes.len()..].iter().all(|line| check_line(&guard_line(line)))
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_helper_signature_is_judged_from_its_declared_entry_count() {
        assert!(check_sig_cert(b"1 1|{mx|}d\nm"));
        assert!(!check_sig_cert(b"0 1|{mx|}d\nm"));
        assert!(!check_sig_cert(b"1|"));
        assert!(check_sig_cert(b"0|"));
        assert!(!check_sig_cert(b"1|{d|}"));
        assert!(check_sig_cert(b"0|\nim"));
        assert!(!check_sig_cert(b"0|\ni"));
        assert!(check_sig_cert(b"0|s"));
        assert!(!check_sig_cert(b"2|d"));
        assert!(!check_sig_cert(b"1 1|d"));
    }
    use super::*;

    #[test]
    fn an_arm_share_out_is_the_results_credit_never_the_arguments() {
        assert!(check_xc(b"s\nid"));
        assert!(check_xc(b"isd\nid"));
        assert!(!check_xc(b"sd"));
        assert!(!check_xc(b"ids"));
        assert!(!check_xc(b"s\ni"));
    }

    #[test]
    fn a_region_reclaim_discharges_one_credit_like_a_release() {
        assert!(check_xc(b"iw"));
        assert!(check_xc(b"IW"));
        assert!(!check_xc(b"w"));
        assert!(!check_xc(b"iwd"));
        assert!(!check_xc(b"iww"));
        assert!(!check_xc(b"iiw"));
    }

    #[test]
    fn a_taken_over_param_through_sibling_exits() {
        assert!(check_xc(b"i{|dx}{|dx}d"));
        assert!(check_xc(b"i{|dx}{|dx}d\n{|imx}{|x}\n{|imx}\nim"));
        assert!(!check_xc(b"i{|ddx}{|dx}d"));
        assert!(!check_xc(b"i{|dx}{|dx}dad"));
        assert!(!check_xc(b"i{|d}add"));
        assert!(!check_xc(b"i{|x}d"));
    }

    #[test]
    fn a_nested_branch_folds_at_every_depth() {
        assert!(check_xc(b"i{a{d|m}|}d"));
        assert!(check_xc(b"i{{a{d|m}|}|b}d"));
        for w in [&b"i{{dd|}|}d"[..], b"i{{a|}|}d", b"i{{d|m}a|}d", b"i{{d|m}|a}d", b"i{{dx|}|}d", b"i{{d|d}x|}d", b"i{{(d)|}|}d", b"i{{d|}|d"] {
            assert!(!check_xc(w), "{}", String::from_utf8_lossy(w));
        }
        assert!(check_xc(b"{i{am|b}d|i{b|am}d}"));
    }

    #[test]
    fn a_delimiter_inside_a_branch_arm_poisons() {
        assert!(parse(b"{(i)|}")[0].contains(&Item::Poison));
        assert!(parse(b"[{i|}|]")[0].contains(&Item::Poison));
    }

    #[test]
    fn a_branch_closed_inside_an_open_loop_lands_before_the_loop() {
        assert_eq!(
            parse(b"(i{d|d})"),
            vec![vec![Item::Branch(vec![Op::Dec], vec![Op::Dec]), Item::Loop(vec![Op::Inc])]]
        );
    }

    #[test]
    fn a_second_open_paren_poisons() {
        assert!(parse(b"(i(d)")[0].contains(&Item::Poison));
    }

    #[test]
    fn a_region_open_at_end_of_line_poisons() {
        for w in [&b"(i{d"[..], b"{|id", b"[i|d", b"(id", b"{|id\nid"] {
            assert!(parse(w)[0].contains(&Item::Poison), "{}", String::from_utf8_lossy(w));
        }
    }

    #[test]
    fn a_stray_separator_or_closer_poisons() {
        for w in [&b"i|d"[..], b"id}", b"id]", b"id)", b"(i|d)", b"{i|d|}", b"[i|d|]"] {
            assert!(parse(w)[0].contains(&Item::Poison), "{}", String::from_utf8_lossy(w));
        }
    }

    #[test]
    fn the_witness_mutation_lab_cells_are_rejected() {
        for (good, mutants) in [("{|id}", ["{id}", "{|id"]), ("{|im}", ["{im}", "{|im"])] {
            assert!(check_xc(good.as_bytes()), "{good}");
            for m in mutants {
                assert!(!check_xc(m.as_bytes()), "{m}");
            }
        }
        assert!(!check_xc(b"{i|d}"));
        assert!(!check_xc(b"{id}"));
        assert!(check_xc(b"i{d|d}"));
        assert!(!check_xc(b"i{|dd}"));
    }
}
