use crate::nat::{pnats, split_bar, split_semi, subset, Nat};

struct Node {
    declared: Vec<Nat>,
    direct: Vec<Nat>,
    callees: Vec<Nat>,
}

fn parse_node(segment: &[u8]) -> Node {
    let (declared, rest) = split_bar(segment);
    let (direct, callees) = split_bar(rest);
    Node { declared: pnats(declared), direct: pnats(direct), callees: pnats(callees) }
}

fn reach(prog: &[Node], start: usize) -> Vec<Nat> {
    let mut seen = vec![false; prog.len()];
    let mut queue = vec![start];
    seen[start] = true;
    let mut caps = Vec::new();
    while let Some(i) = queue.pop() {
        caps.extend(prog[i].direct.iter().cloned());
        for callee in prog[i].callees.iter().filter_map(Nat::as_index) {
            if callee < prog.len() && !seen[callee] {
                seen[callee] = true;
                queue.push(callee);
            }
        }
    }
    caps
}

pub(crate) fn check_prog_cert(witness: &[u8]) -> bool {
    let prog: Vec<Node> = split_semi(witness).into_iter().map(parse_node).collect();
    (0..prog.len()).all(|i| subset(&prog[i].declared, &reach(&prog, i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_out_of_range_callee_reaches_nothing() {
        assert!(check_prog_cert(b"||9"));
        assert!(check_prog_cert(b"0|0|99999999999999999999999999"));
        assert!(!check_prog_cert(b"|0|9"));
    }

    #[test]
    fn a_callee_capability_is_charged_to_the_caller() {
        assert!(check_prog_cert(b"||;0|0|"));
        assert!(!check_prog_cert(b"||1;0|0|"));
    }

    #[test]
    fn a_cycle_terminates_and_folds_both_sides() {
        assert!(check_prog_cert(b"0|0|1;0||0"));
        assert!(!check_prog_cert(b"|0|1;0||0"));
    }
}
