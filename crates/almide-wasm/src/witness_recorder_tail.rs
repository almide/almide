use super::*;

impl WitnessRecorder {
    pub(crate) fn probe_parked_temp(&mut self, local: u32, window: u64) {
        if self.branches.dead() {
            return;
        }
        let parked = match self.log.as_slice() {
            [.., Ev::Birth(b), Ev::Op(i, 'i'), Ev::Op(d, 'd')] if b == i && i == d => Some(*b),
            _ => None,
        };
        let Some(o) = parked else {
            self.poisoned = true;
            return;
        };
        let at = self.log.len() - 1;
        self.log.insert(at, Ev::Op(o, 'u'));
        crate::witness::rc::event_at('u', Some(local), window);
    }

    pub(crate) fn probe_cursor(&mut self, local: u32, window: u64) {
        if !self.held_ops(local, "u") {
            self.poisoned = true;
        } else if !self.branches.dead() {
            crate::witness::rc::event_at('u', Some(local), window);
        }
    }

    pub(crate) fn held_nothing_yet(&mut self, local: u32) {
        self.slot_unheld(local, true);
    }

    pub(crate) fn slot_unheld(&mut self, local: u32, owner: bool) {
        self.fresh_obj(local, owner);
    }

    pub(crate) fn take_into(&mut self, local: u32, window: u64) {
        if !self.held_ops(local, "k") {
            self.poisoned = true;
        } else if !self.branches.dead() {
            crate::witness::rc::event_at('k', Some(local), window);
        }
    }

    pub(crate) fn settle_local(&mut self, local: u32, op: char) {
        if self.branches.dead() {
            return;
        }
        if !self.held_ops(local, op.encode_utf8(&mut [0; 4])) {
            self.poisoned = true;
        }
        self.log(Ev::Bind { local, obj: u32::MAX, owner: false });
    }

    /// An owned temporary born here whose later events the site names by
    /// object (a `!` operand carrier: moved out on the err arm, released
    /// on the ok path).
    pub fn temp_born(&mut self) -> u32 {
        let o = self.new_obj();
        self.ops(o, "i");
        o
    }

    /// Record `ops` on an object a site holds by id ([`Self::temp_born`]).
    pub fn temp_ops(&mut self, o: u32, ops: &str) {
        self.ops(o, ops);
    }

    /// #4278: an arm's SHARE-OUT — on this path the arm answers with its
    /// argument's block as its owned result, after an `rc_inc` on it. The
    /// +1 is the result's credit (its line is born `i` by the consumer), so
    /// the argument's line records `s`: +0 there, a liveness probe on an
    /// owned line, and the RC byte check holds it to the `rc_inc` inside the
    /// arm's window read through `local`. `None`: the argument is no frame
    /// variable (a temporary, a view, a global) — its own line takes the `s`.
    pub fn arm_share_out(&mut self, local: Option<u32>) -> bool {
        match local {
            Some(l) => self.held_ops(l, "s"),
            None => {
                let o = self.view_obj();
                self.ops(o, "s");
                true
            }
        }
    }

    /// `ok(x)` in an effect fn's raw position over a borrowed `x` (data.rs
    /// `lower_err_raise`): the node's `rc_inc` is the consumer's credit, so
    /// `x`'s line records the share-out `s`, as an arm's (#4278). `None`: no
    /// frame variable — a view's own line takes it.
    pub fn carrier_share_out(&mut self, local: Option<u32>) -> bool {
        match local {
            Some(l) => self.held_ops(l, "s"),
            None => {
                let o = self.view_obj();
                self.ops(o, "s");
                true
            }
        }
    }

    /// The share a borrowed `!` carrier takes before it propagates.
    pub fn share_local(&mut self, local: u32) -> bool {
        self.held_ops(local, "a")
    }

    /// Is the code being emitted right now unreachable on every path?
    pub fn dead(&self) -> bool {
        self.branches.dead()
    }

    /// Arm the next ReturnError exit as a recorded propagation.
    pub fn arm_err_exit(&mut self) {
        self.err_exit_armed = true;
    }

    /// Was the ReturnError exit being emitted armed? (Disarms it.)
    pub fn take_err_exit(&mut self) -> bool {
        std::mem::take(&mut self.err_exit_armed)
    }

    pub fn poison(&mut self) {
        self.poisoned = true;
    }

    /// Withdraw this frame's certificate: the first reason wins (the
    /// shape that turned the recorder away is the one to count).
    pub fn decline(&mut self, reason: &str) {
        if self.declined.is_none() {
            self.declined = Some(reason.to_string());
        }
    }

    pub(crate) fn event_totals(&self) -> (usize, usize, usize) {
        let mut n = (0, 0, 0);
        for ev in &self.log {
            if let Ev::Op(_, c) | Ev::LOp(_, c) = ev {
                match c {
                    'a' | 's' => n.0 += 1,
                    'd' => n.1 += 1,
                    'i' => n.2 += 1,
                    _ => {}
                }
            }
        }
        n
    }

    pub fn certificate(&self) -> String {
        match self.verdict_text() {
            Some(s) => s,
            None => render_log(&self.log, self.next_obj),
        }
    }

    fn verdict_text(&self) -> Option<String> {
        if self.poisoned {
            return Some("!poison\n".to_string());
        }
        if let Some(r) = &self.declined {
            return Some(format!("{DECLINE_PREFIX}{r}\n"));
        }
        if !self.branches.settled() {
            return Some("!poison\n".to_string());
        }
        None
    }

    pub(crate) fn into_cert(self) -> Cert {
        match self.verdict_text() {
            Some(s) => Cert::Text(s),
            None => Cert::Log(self.log, self.next_obj),
        }
    }
}

/// The proven balance rule, mirrored: per stream, `i`/`a` = +1, `d`/`m` =
/// −1, `b` = +0 at a count above 0 (no read after the release), every
/// prefix nonnegative (no release at rc 0), final balance zero (no leak).
/// Arm braces are phase-B vocabulary — their presence here is out of subset
/// and fails.
pub fn balanced(cert: &str) -> bool {
    for line in cert.lines() {
        let mut bal: i64 = 0;
        for c in line.chars() {
            match c {
                'i' | 'a' => bal += 1,
                'd' | 'm' | 'w' => bal -= 1,
                'b' if bal > 0 => {}
                's' => {}
                _ => return false,
            }
            if bal < 0 {
                return false;
            }
        }
        if bal != 0 {
            return false;
        }
    }
    true
}
