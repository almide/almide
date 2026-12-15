use std::cmp::Ordering;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Nat(Vec<u8>);

impl Nat {
    pub(crate) fn from_digits(digits: &[u8]) -> Nat {
        let first = digits.iter().position(|&d| d != b'0').unwrap_or(digits.len());
        Nat(digits[first..].to_vec())
    }

    pub(crate) fn le_one(&self) -> bool {
        self.0.is_empty() || self.0 == b"1"
    }

    pub(crate) fn add(&self, other: &Nat) -> Nat {
        let (a, b) = (&self.0, &other.0);
        let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
        let (mut i, mut j, mut carry) = (a.len(), b.len(), 0u8);
        while i > 0 || j > 0 || carry > 0 {
            let x = if i > 0 { i -= 1; a[i] - b'0' } else { 0 };
            let y = if j > 0 { j -= 1; b[j] - b'0' } else { 0 };
            let d = x + y + carry;
            out.push(b'0' + d % 10);
            carry = d / 10;
        }
        out.reverse();
        Nat::from_digits(&out)
    }

    pub(crate) fn as_index(&self) -> Option<usize> {
        if self.0.len() > 18 {
            return None;
        }
        self.0.iter().try_fold(0usize, |acc, &d| {
            acc.checked_mul(10)?.checked_add(usize::from(d - b'0'))
        })
    }
}

impl Ord for Nat {
    fn cmp(&self, other: &Nat) -> Ordering {
        self.0.len().cmp(&other.0.len()).then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for Nat {
    fn partial_cmp(&self, other: &Nat) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(crate) fn pnats(s: &[u8]) -> Vec<Nat> {
    s.split(|b| !b.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .map(Nat::from_digits)
        .collect()
}

pub(crate) fn split_bar(s: &[u8]) -> (&[u8], &[u8]) {
    match s.iter().position(|&b| b == b'|') {
        Some(i) => (&s[..i], &s[i + 1..]),
        None => (s, &[]),
    }
}

pub(crate) fn split_semi(s: &[u8]) -> Vec<&[u8]> {
    s.split(|&b| b == b';').collect()
}

pub(crate) fn subset(sup: &[Nat], sub: &[Nat]) -> bool {
    let sup: BTreeSet<&Nat> = sup.iter().collect();
    sub.iter().all(|x| sup.contains(x))
}

pub(crate) fn subset_cert(witness: &[u8]) -> bool {
    let (sup, sub) = split_bar(witness);
    subset(&pnats(sup), &pnats(sub))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Nat {
        Nat::from_digits(s.as_bytes())
    }

    #[test]
    fn leading_zeros_do_not_change_the_value() {
        assert_eq!(n("007"), n("7"));
        assert_eq!(n("000"), n("0"));
        assert!(n("10") > n("9"));
        assert!(n("100000000000000000000000") > n("99999999999999999999999"));
    }

    #[test]
    fn pnats_treats_every_non_digit_as_a_separator() {
        assert_eq!(pnats(b" 1 22,3|4"), vec![n("1"), n("22"), n("3"), n("4")]);
        assert!(pnats(b"").is_empty());
    }

    #[test]
    fn split_semi_keeps_empty_segments() {
        assert_eq!(split_semi(b""), vec![&b""[..]]);
        assert_eq!(split_semi(b"a;"), vec![&b"a"[..], &b""[..]]);
    }

    #[test]
    fn add_is_exact_past_any_machine_word() {
        assert_eq!(n("0").add(&n("0")), n("0"));
        assert_eq!(n("8").add(&n("4")), n("12"));
        assert_eq!(n("999").add(&n("1")), n("1000"));
        assert_eq!(n("99999999999999999999999").add(&n("1")), n("100000000000000000000000"));
    }

    #[test]
    fn as_index_refuses_what_does_not_fit() {
        assert_eq!(n("12").as_index(), Some(12));
        assert_eq!(n("0").as_index(), Some(0));
        assert_eq!(n("1000000000000000000000").as_index(), None);
    }
}
