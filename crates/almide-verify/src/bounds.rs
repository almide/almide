use crate::nat::Nat;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq)]
enum Item {
    Check(Nat),
    Read(Nat),
    Write(Nat),
    Set(Nat),
    Exit(Nat),
    Loop(Vec<Item>),
    Branch(Vec<Item>, Vec<Item>),
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\n' | b'\r' | b'\t')
}

fn prog_at(s: &[u8], mut i: usize) -> Option<(Vec<Item>, usize)> {
    let mut items = Vec::new();
    loop {
        let Some(&c) = s.get(i) else { return Some((items, i)) };
        match c {
            b'}' | b'|' | b';' => return Some((items, i)),
            _ if is_space(c) => i += 1,
            b'c' | b'a' | b'w' | b's' | b'e' => {
                let start = i + 1;
                let end = start + s[start..].iter().take_while(|b| b.is_ascii_digit()).count();
                if end == start {
                    return None;
                }
                let n = Nat::from_digits(&s[start..end]);
                items.push(match c {
                    b'c' => Item::Check(n),
                    b'a' => Item::Read(n),
                    b'w' => Item::Write(n),
                    b'e' => Item::Exit(n),
                    _ => Item::Set(n),
                });
                i = end;
            }
            b'L' => {
                if s.get(i + 1) != Some(&b'{') {
                    return None;
                }
                let (body, j) = prog_at(s, i + 2)?;
                if s.get(j) != Some(&b'}') {
                    return None;
                }
                items.push(Item::Loop(body));
                i = j + 1;
            }
            b'B' => {
                if s.get(i + 1) != Some(&b'{') {
                    return None;
                }
                let (thn, j) = prog_at(s, i + 2)?;
                if s.get(j) != Some(&b'|') {
                    return None;
                }
                let (els, k) = prog_at(s, j + 1)?;
                if s.get(k) != Some(&b'}') {
                    return None;
                }
                items.push(Item::Branch(thn, els));
                i = k + 1;
            }
            _ => return None,
        }
    }
}

enum Stretch {
    List(Vec<Item>),
    Routine(Vec<crate::rbounds::Item>),
    Proc(crate::nat::Nat, crate::procs::Proc),
    Lin(crate::nat::Nat, crate::lin::Proc),
}

fn parse(s: &[u8]) -> Option<Vec<Stretch>> {
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        let first = (i..s.len()).find(|&k| !is_space(s[k]));
        let q = crate::lin::stretch_start(s, i);
        let (p, j) = match first {
            _ if s.get(q) == Some(&b'Q') => {
                let ((id, d), j) = crate::lin::parse_lproc(s, q + 1)?;
                (Stretch::Lin(id, d), j)
            }
            Some(k) if s[k] == b'R' => {
                let (p, j) = crate::rbounds::parse_routine(s, k + 1)?;
                (Stretch::Routine(p), j)
            }
            Some(k) if s[k] == b'P' => {
                let ((id, d), j) = crate::procs::parse_proc(s, k + 1)?;
                (Stretch::Proc(id, d), j)
            }
            _ => {
                let (p, j) = prog_at(s, i)?;
                (Stretch::List(p), j)
            }
        };
        out.push(p);
        match s.get(j) {
            None => return Some(out),
            Some(b';') => i = j + 1,
            Some(_) => return None,
        }
    }
}

type Known = BTreeSet<Nat>;

fn kills(items: &[Item], out: &mut Known) {
    for it in items {
        match it {
            Item::Set(n) => {
                out.insert(n.clone());
            }
            Item::Loop(body) => kills(body, out),
            Item::Branch(t, e) => {
                kills(t, out);
                kills(e, out);
            }
            _ => {}
        }
    }
}

fn check(mut kn: Known, items: &[Item]) -> Option<Known> {
    let mut left: Vec<Known> = Vec::new();
    for it in items {
        match it {
            Item::Exit(n) => {
                left.push(kn.clone());
                kn.insert(n.clone());
            }
            Item::Check(n) => {
                kn.insert(n.clone());
            }
            Item::Read(n) | Item::Write(n) => {
                if !kn.contains(n) {
                    return None;
                }
            }
            Item::Set(n) => {
                kn.remove(n);
            }
            Item::Loop(body) => {
                let mut ks = Known::new();
                kills(body, &mut ks);
                let k0: Known = kn.difference(&ks).cloned().collect();
                let kb = check(k0.clone(), body)?;
                if !k0.is_subset(&kb) {
                    return None;
                }
                kn = k0;
            }
            Item::Branch(t, e) => {
                let kt = check(kn.clone(), t)?;
                let ke = check(kn, e)?;
                kn = kt.intersection(&ke).cloned().collect();
            }
        }
    }
    for l in left {
        kn = kn.intersection(&l).cloned().collect();
    }
    Some(kn)
}

pub(crate) fn check_bounds_cert(witness: &[u8]) -> bool {
    match parse(witness) {
        Some(ps) => {
            let mut table = Vec::new();
            let mut ltable = Vec::new();
            let mut ok = true;
            for p in ps {
                ok &= match p {
                    Stretch::List(p) => check(Known::new(), &p).is_some(),
                    Stretch::Routine(p) => crate::rbounds::accepts(&p),
                    Stretch::Proc(id, d) => {
                        table.push((id, d));
                        true
                    }
                    Stretch::Lin(id, d) => {
                        ltable.push((id, d));
                        true
                    }
                };
            }
            ok && crate::procs::procs_ok(&table) && crate::lin::procs_ok(&ltable)
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coq_examples() {
        assert!(check_bounds_cert(b"c0 a0 c1 a1 w0 w1"));
        assert!(check_bounds_cert(b"L{ s0 c0 a0 } ; B{ c3 | c3 a3 } a3"));
        assert!(!check_bounds_cert(b"c0 s0 a0"));
        assert!(!check_bounds_cert(b"c0 ; a0"));
        assert!(!check_bounds_cert(b"B{ c0 | } a0"));
        assert!(!check_bounds_cert(b"c0 a0 x"));
        assert!(!check_bounds_cert(b"c a0"));
        assert!(!check_bounds_cert(b"L{ c0 a0"));
        assert!(!check_bounds_cert(b"c0 a0 }"));
    }

    #[test]
    fn the_spatial_cert_controls() {
        assert!(check_bounds_cert(b"c0 a0 a0"));
        assert!(check_bounds_cert(b"L{ s0 c0 a0 }"));
        assert!(check_bounds_cert(b"c0 L{ a0 s1 }"));
        assert!(check_bounds_cert(b"c0 a0 w0"));
        assert!(!check_bounds_cert(b"a0"));
        assert!(!check_bounds_cert(b"w0"));
        assert!(!check_bounds_cert(b"c0 L{ a0 s0 }"));
        assert!(!check_bounds_cert(b"c1 a0"));
        assert!(check_bounds_cert(b"L{ e0 a0 s0 }"));
        assert!(!check_bounds_cert(b"L{ a0 e0 s0 }"));
        assert!(!check_bounds_cert(b"L{ e0 s0 a0 }"));
        assert!(!check_bounds_cert(b"e1 a0"));
        assert!(!check_bounds_cert(b"L{ e0 } a0"));
    }

    #[test]
    fn slots_compare_as_numbers_and_the_empty_witness_is_vacuous() {
        assert!(check_bounds_cert(b"c007 a7"));
        assert!(check_bounds_cert(b"c0a0"));
        assert!(check_bounds_cert(b""));
        assert!(check_bounds_cert(b";"));
        assert!(!check_bounds_cert(b"L {c0}"));
        assert!(!check_bounds_cert(b"c0 | a0"));
    }

    #[test]
    fn a_long_stretch_needs_no_recursion() {
        let mut w = String::from("c0");
        for _ in 0..200_000 {
            w.push_str(" a0");
        }
        assert!(check_bounds_cert(w.as_bytes()));
        let mut w = String::new();
        for _ in 0..200_000 {
            w.push_str("e0 a0 ");
        }
        assert!(check_bounds_cert(w.as_bytes()));
    }
}
