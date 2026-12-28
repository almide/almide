use crate::{Flow, Interpreter, Value};
use std::cell::{Cell, RefCell};

const NOBODY: i64 = -1;

/// `fan.min` over a duration, its arms run one at a time in source order.
pub(crate) struct Race {
    winner: Cell<i64>,
    printed_before: RefCell<Vec<(usize, usize)>>,
}

impl Default for Race {
    fn default() -> Self {
        Race { winner: Cell::new(NOBODY), printed_before: RefCell::new(Vec::new()) }
    }
}

impl Interpreter<'_> {
    pub(crate) fn race_prim_rt(&mut self, symbol: &str, args: &[Value]) -> Flow {
        let int = |i: usize| match args.get(i) {
            Some(Value::Int(n)) => *n,
            _ => 0,
        };
        let live = Self::omega_replay() < 0;
        let answer = match symbol.strip_prefix(&almide_ir::runtime_use::race_prim("")) {
            Some("open") => {
                self.race.winner.set(NOBODY);
                self.wall_now_ns().saturating_add(int(0)).min(i64::MAX - 1)
            }
            Some("go") if !live => i64::from(int(1) == Self::omega_replay()),
            Some("go") => {
                let limit = int(0).min(self.t_deadline.get());
                i64::from(self.race.winner.get() == NOBODY && self.wall_now_ns() < limit)
            }
            Some("enter") => {
                self.race.printed_before.borrow_mut().push((self.stdout.len(), self.stderr.len()));
                let saved = self.t_deadline.get();
                if live && int(0) < saved {
                    self.t_deadline.set(int(0));
                }
                self.det_region_depth.set(self.det_region_depth.get() + 1);
                saved
            }
            Some("exit") => {
                self.race.winner.set(NOBODY);
                self.leave_deadline(int(0));
                0
            }
            Some("claim") => {
                let won = int(2) == 1;
                if won {
                    self.race.printed_before.borrow_mut().pop();
                    self.race.winner.set(int(1));
                } else {
                    self.discard_an_arm();
                }
                i64::from(won)
            }
            Some("close") => {
                let winner = self.race.winner.replace(NOBODY);
                if almide_base::env::flag("ALMIDE_OMEGA_RECORD") {
                    let recorded = if winner == NOBODY { i64::MAX } else { winner };
                    self.stderr.push_str(&format!("__ALMD_OMEGA {recorded}\n"));
                }
                if live && self.wall_hit() {
                    return Flow::Cut;
                }
                winner
            }
            _ => return Flow::Unsupported(format!("budget prim `{symbol}`")),
        };
        Flow::val(Value::Int(answer))
    }

    pub(crate) fn leave_race_arm(&mut self, saved: i64) {
        self.race.winner.set(NOBODY);
        self.discard_an_arm();
        self.leave_deadline(saved);
    }

    fn discard_an_arm(&mut self) {
        if let Some((out, err)) = self.race.printed_before.borrow_mut().pop() {
            self.stdout.truncate(out);
            self.stderr.truncate(err);
        }
    }
}
