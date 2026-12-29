use almide_wasm::host_ops::RaceStep;
use std::collections::BTreeMap;

const NOBODY: i64 = -1;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stream {
    Out,
    ErrLine,
    ErrRaw,
}

pub(crate) type Printed = Vec<(Stream, Vec<u8>)>;

#[derive(Default)]
struct Entered {
    printed: Printed,
    turns: BTreeMap<i32, Printed>,
    turn: Option<i32>,
}

impl Entered {
    fn page(&mut self) -> &mut Printed {
        match self.turn {
            Some(arm) => self.turns.entry(arm).or_default(),
            None => &mut self.printed,
        }
    }

    fn of(mut self, arm: Option<i32>) -> Printed {
        let turn = arm.and_then(|arm| self.turns.remove(&arm));
        self.printed.extend(turn.into_iter().flatten());
        self.printed
    }
}

pub(crate) struct Race {
    winner: i64,
    open_arms: Vec<Entered>,
}

impl Default for Race {
    fn default() -> Self {
        Race { winner: NOBODY, open_arms: Vec::new() }
    }
}

impl Race {
    pub(crate) fn keep(&mut self, stream: Stream, bytes: &[u8]) -> bool {
        let Some(arm) = self.open_arms.last_mut() else { return false };
        arm.page().push((stream, bytes.to_vec()));
        true
    }

    pub(crate) fn step(&mut self, step: i32, arm: i32, succeeded: bool) -> Option<(i64, Printed)> {
        let mut shown = Vec::new();
        let answer = match RaceStep::of(step)? {
            RaceStep::Open => {
                self.winner = NOBODY;
                0
            }
            RaceStep::Undecided => i64::from(self.winner == NOBODY),
            RaceStep::Enter => {
                self.open_arms.push(Entered::default());
                0
            }
            RaceStep::Cut => {
                self.winner = NOBODY;
                self.open_arms.pop();
                0
            }
            RaceStep::Claim => {
                let printed = self.open_arms.pop().unwrap_or_default().of(Some(arm));
                self.winner = if succeeded { i64::from(arm) } else { NOBODY };
                if succeeded {
                    match self.open_arms.last_mut() {
                        Some(outer) => outer.page().extend(printed),
                        None => shown = printed,
                    }
                }
                i64::from(succeeded)
            }
            RaceStep::Turn => {
                if let Some(entered) = self.open_arms.last_mut() {
                    entered.turn = (arm >= 0).then_some(arm);
                }
                0
            }
            RaceStep::Close => std::mem::replace(&mut self.winner, NOBODY),
        };
        Some((answer, shown))
    }

    pub(crate) fn end(&mut self) -> Printed {
        self.winner = NOBODY;
        std::mem::take(&mut self.open_arms).into_iter().flat_map(|e| { let turn = e.turn; e.of(turn) }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(r: &mut Race, s: RaceStep, arm: i32, ok: bool) -> (i64, Printed) {
        r.step(s as i32, arm, ok).expect("a declared step")
    }

    #[test]
    fn only_the_winner_is_shown_and_a_nested_winner_waits_for_its_outer_arm() {
        let mut r = Race::default();
        assert!(!r.keep(Stream::Out, b"outside"));
        step(&mut r, RaceStep::Open, 0, false);
        step(&mut r, RaceStep::Enter, 0, false);
        assert!(r.keep(Stream::Out, b"lost"));
        assert!(step(&mut r, RaceStep::Claim, 0, false) == (0, Vec::new()));
        step(&mut r, RaceStep::Enter, 0, false);
        step(&mut r, RaceStep::Open, 0, false);
        step(&mut r, RaceStep::Enter, 0, false);
        assert!(r.keep(Stream::Out, b"inner"));
        assert!(step(&mut r, RaceStep::Claim, 2, true) == (1, Vec::new()));
        assert_eq!(step(&mut r, RaceStep::Undecided, 0, false).0, 0);
        assert_eq!(step(&mut r, RaceStep::Close, 0, false).0, 2);
        assert_eq!(step(&mut r, RaceStep::Undecided, 0, false).0, 1);
        assert!(step(&mut r, RaceStep::Claim, 1, true) == (1, vec![(Stream::Out, b"inner".to_vec())]));
        assert_eq!(step(&mut r, RaceStep::Close, 0, false).0, 1);
        assert!(r.step(99, 0, false).is_none());
    }

    #[test]
    fn each_overlapping_arm_keeps_its_own_output() {
        let mut r = Race::default();
        for won in [true, false] {
            step(&mut r, RaceStep::Open, 0, false);
            step(&mut r, RaceStep::Enter, 0, false);
            for (arm, said) in [(0, b"a1"), (1, b"b1"), (0, b"a2"), (1, b"b2")] {
                step(&mut r, RaceStep::Turn, arm, false);
                r.keep(Stream::Out, said);
            }
            if won {
                step(&mut r, RaceStep::Turn, -1, false);
                assert!(step(&mut r, RaceStep::Claim, 1, true).1 == vec![(Stream::Out, b"b1".to_vec()), (Stream::Out, b"b2".to_vec())]);
                assert_eq!(step(&mut r, RaceStep::Close, 0, false).0, 1);
            }
        }
        assert!(r.end() == vec![(Stream::Out, b"b1".to_vec()), (Stream::Out, b"b2".to_vec())], "the arm that ends the program");
    }

    #[test]
    fn an_ending_program_shows_the_arms_it_was_in() {
        let mut r = Race::default();
        step(&mut r, RaceStep::Enter, 0, false);
        r.keep(Stream::Out, b"a");
        step(&mut r, RaceStep::Enter, 0, false);
        r.keep(Stream::ErrLine, b"b");
        assert!(r.end() == vec![(Stream::Out, b"a".to_vec()), (Stream::ErrLine, b"b".to_vec())]);
        assert!(!r.keep(Stream::Out, b"after"));
    }
}
