#[derive(Clone)]
enum AlmideRxNode {
    Lit(char),
    Dot,
    Class(std::vec::Vec<(char, char)>, bool),
    AnchorStart,
    AnchorEnd,
    WordBoundary(bool),
    Group(std::vec::Vec<std::vec::Vec<AlmideRxPiece>>, usize),
}

#[derive(Clone)]
struct AlmideRxPiece {
    node: AlmideRxNode,
    min: usize,
    max: Option<usize>,
    lazy: bool,
}

struct AlmideRxPat {
    alts: std::vec::Vec<std::vec::Vec<AlmideRxPiece>>,
    ncap: usize,
    multiline: bool,
    size: usize,
}

fn rx_flag_group(chars: &[char]) -> Option<(usize, bool, bool)> {
    if !chars.starts_with(&['(', '?']) {
        return None;
    }
    let (mut i, mut m, mut ic) = (2, false, false);
    while i < chars.len() && (chars[i] == 'i' || chars[i] == 'm') {
        if chars[i] == 'm' { m = true } else { ic = true }
        i += 1;
    }
    (i > 2 && i < chars.len() && chars[i] == ')').then_some((i + 1, m, ic))
}

fn rx_fold_case(alts: &mut [std::vec::Vec<AlmideRxPiece>]) {
    fn fold_ranges(ranges: &mut std::vec::Vec<(char, char)>) {
        let mut extra = std::vec::Vec::new();
        for &(lo, hi) in ranges.iter() {
            for (a, z, d) in [('a', 'z', -32i32), ('A', 'Z', 32i32)] {
                let (l, h) = (lo.max(a), hi.min(z));
                if l <= h {
                    let sh = |c: char| char::from_u32((c as i32 + d) as u32).unwrap_or(c);
                    extra.push((sh(l), sh(h)));
                }
            }
        }
        ranges.extend(extra);
    }
    for seq in alts.iter_mut() {
        for piece in seq.iter_mut() {
            match &mut piece.node {
                AlmideRxNode::Lit(c) if c.is_ascii_alphabetic() => {
                    let (l, u) = (c.to_ascii_lowercase(), c.to_ascii_uppercase());
                    piece.node = AlmideRxNode::Class(::std::vec![(l, l), (u, u)], false);
                }
                AlmideRxNode::Class(ranges, _) => fold_ranges(ranges),
                AlmideRxNode::Group(inner, _) => rx_fold_case(inner),
                _ => {}
            }
        }
    }
}

type AlmideRxCaps = std::vec::Vec<Option<(usize, usize)>>;

fn rx_compile(pat: &str) -> AlmideRxPat {
    let chars: std::vec::Vec<char> = pat.chars().collect();
    let mut pos = 0usize;
    let mut ncap = 0usize;
    let (mut multiline, mut icase) = (false, false);
    if let Some((len, m, ic)) = rx_flag_group(&chars) {
        pos = len;
        multiline = m;
        icase = ic;
    }
    let mut alts = rx_parse_alts(&chars, &mut pos, &mut ncap, false);
    if icase {
        rx_fold_case(&mut alts);
    }
    AlmideRxPat { alts, ncap, multiline, size: chars.len() }
}

fn rx_parse_alts(chars: &[char], pos: &mut usize, ncap: &mut usize, in_group: bool) -> std::vec::Vec<std::vec::Vec<AlmideRxPiece>> {
    let mut alts: std::vec::Vec<std::vec::Vec<AlmideRxPiece>> = ::std::vec![::std::vec![]];
    while *pos < chars.len() {
        if chars[*pos] == ')' && in_group { break; }
        if chars[*pos] == '|' {
            *pos += 1;
            alts.push(::std::vec![]);
            continue;
        }
        let piece = rx_parse_piece(chars, pos, ncap);
        if let Some(last) = alts.last_mut() { last.push(piece); }
    }
    alts
}

fn rx_parse_piece(chars: &[char], pos: &mut usize, ncap: &mut usize) -> AlmideRxPiece {
    let node = rx_parse_atom(chars, pos, ncap);
    let atom_end = *pos;
    let (min, max) = if *pos < chars.len() {
        match chars[*pos] {
            '*' => { *pos += 1; (0, None) }
            '+' => { *pos += 1; (1, None) }
            '?' => { *pos += 1; (0, Some(1)) }
            '{' => {
                if let Some((min, max, consumed)) = rx_parse_brace(chars, *pos) {
                    *pos += consumed;
                    (min, max)
                } else {
                    (1, Some(1))
                }
            }
            _ => (1, Some(1)),
        }
    } else {
        (1, Some(1))
    };
    let quantified = *pos > atom_end;
    let lazy = quantified && *pos < chars.len() && chars[*pos] == '?';
    if lazy {
        *pos += 1;
    }
    AlmideRxPiece { node, min, max, lazy }
}

fn rx_parse_brace(chars: &[char], start: usize) -> Option<(usize, Option<usize>, usize)> {
    let mut i = start + 1;
    let mut min_digits = String::new();
    while i < chars.len() && chars[i].is_ascii_digit() {
        min_digits.push(chars[i]);
        i += 1;
    }
    if min_digits.is_empty() { return None; }
    let min: usize = min_digits.parse().ok()?;
    let max = if i < chars.len() && chars[i] == ',' {
        i += 1;
        let mut max_digits = String::new();
        while i < chars.len() && chars[i].is_ascii_digit() {
            max_digits.push(chars[i]);
            i += 1;
        }
        if max_digits.is_empty() { None } else { Some(max_digits.parse().ok()?) }
    } else {
        Some(min)
    };
    if i < chars.len() && chars[i] == '}' {
        Some((min, max, i - start + 1))
    } else {
        None
    }
}

fn rx_parse_atom(chars: &[char], pos: &mut usize, ncap: &mut usize) -> AlmideRxNode {
    let c = chars[*pos];
    *pos += 1;
    match c {
        '.' => AlmideRxNode::Dot,
        '^' => AlmideRxNode::AnchorStart,
        '$' => AlmideRxNode::AnchorEnd,
        '\\' => rx_parse_escape(chars, pos),
        '[' => rx_parse_class(chars, pos),
        '(' => {
            let non_capturing = chars[*pos..].starts_with(&['?', ':']);
            let ci = if non_capturing {
                *pos += 2;
                0
            } else {
                *ncap += 1;
                *ncap
            };
            let alts = rx_parse_alts(chars, pos, ncap, true);
            if *pos < chars.len() && chars[*pos] == ')' { *pos += 1; }
            AlmideRxNode::Group(alts, ci)
        }
        _ => AlmideRxNode::Lit(c),
    }
}

fn rx_parse_escape(chars: &[char], pos: &mut usize) -> AlmideRxNode {
    if *pos >= chars.len() { return AlmideRxNode::Lit('\\'); }
    let c = chars[*pos];
    *pos += 1;
    match c {
        'd' => AlmideRxNode::Class(::std::vec![('0', '9')], false),
        'D' => AlmideRxNode::Class(::std::vec![('0', '9')], true),
        'w' => AlmideRxNode::Class(::std::vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], false),
        'W' => AlmideRxNode::Class(::std::vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], true),
        's' => AlmideRxNode::Class(::std::vec![(' ', ' '), ('\t', '\r')], false),
        'S' => AlmideRxNode::Class(::std::vec![(' ', ' '), ('\t', '\r')], true),
        'b' => AlmideRxNode::WordBoundary(true),
        'B' => AlmideRxNode::WordBoundary(false),
        'n' => AlmideRxNode::Lit('\n'),
        't' => AlmideRxNode::Lit('\t'),
        'r' => AlmideRxNode::Lit('\r'),
        _ => AlmideRxNode::Lit(c),
    }
}

fn rx_parse_class(chars: &[char], pos: &mut usize) -> AlmideRxNode {
    let neg = *pos < chars.len() && chars[*pos] == '^';
    if neg { *pos += 1; }
    let mut ranges: std::vec::Vec<(char, char)> = ::std::vec![];
    if *pos < chars.len() && chars[*pos] == ']' {
        ranges.push((']', ']'));
        *pos += 1;
    }
    while *pos < chars.len() && chars[*pos] != ']' {
        if chars[*pos] == '\\' && *pos + 1 < chars.len() {
            *pos += 1;
            let esc = chars[*pos];
            *pos += 1;
            match esc {
                'd' => { ranges.push(('0', '9')); continue; }
                'w' => { ranges.extend_from_slice(&[('a','z'),('A','Z'),('0','9'),('_','_')]); continue; }
                's' => { ranges.extend_from_slice(&[(' ',' '),('\t','\r')]); continue; }
                'D' => {  ranges.push((esc, esc)); continue; }
                'n' => { ranges.push(('\n', '\n')); continue; }
                't' => { ranges.push(('\t', '\t')); continue; }
                'r' => { ranges.push(('\r', '\r')); continue; }
                _ => { ranges.push((esc, esc)); continue; }
            }
        }
        let c = chars[*pos];
        *pos += 1;
        if *pos + 1 < chars.len() && chars[*pos] == '-' && chars[*pos + 1] != ']' {
            *pos += 1;
            let end = chars[*pos];
            *pos += 1;
            ranges.push((c, end));
        } else {
            ranges.push((c, c));
        }
    }
    if *pos < chars.len() { *pos += 1; }
    AlmideRxNode::Class(ranges, neg)
}

const ALMIDE_RX_MAX_STATES: u64 = 20_000;

const ALMIDE_RX_MAX_NEST: usize = 250;

#[derive(Clone, Copy)]
struct AlmideRxSize {
    n: u64,
    nullable: bool,
    depth: u64,
}

fn rx_sat(x: u64) -> u64 {
    x.min(ALMIDE_RX_MAX_STATES + 1)
}

fn rx_brace_end(chars: &[char], start: usize) -> Option<usize> {
    let digits = |mut i: usize| {
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let d1 = digits(start + 1);
    if d1 == start + 1 || d1 >= chars.len() {
        return None;
    }
    if chars[d1] == '}' {
        return Some(d1 + 1);
    }
    if chars[d1] != ',' {
        return None;
    }
    let d2 = digits(d1 + 1);
    (d2 < chars.len() && chars[d2] == '}').then_some(d2 + 1)
}

fn rx_count(chars: &[char], from: usize, to: usize) -> u64 {
    chars[from..to].iter().fold(0u64, |acc, c| rx_sat(acc * 10 + (*c as u64 - '0' as u64)))
}

fn rx_check(pat: &str) -> Option<String> {
    match rx_states(pat) {
        Err(reason) => Some(reason),
        Ok(states) if states > ALMIDE_RX_MAX_STATES => Some(format!("pattern too large: more than {ALMIDE_RX_MAX_STATES} states")),
        Ok(_) => None,
    }
}

fn rx_states(pat: &str) -> Result<u64, String> {
    let chars: std::vec::Vec<char> = pat.chars().collect();
    let mut pos = rx_flag_group(&chars).map_or(0, |(len, _, _)| len);
    let size = rx_check_alts(&chars, &mut pos, 0).map_err(|reason| reason.to_string())?;
    if pos < chars.len() {
        return Err("unmatched )".to_string());
    }
    Ok(rx_sat(size.n + 1) * (size.depth + 1))
}

fn rx_check_alts(chars: &[char], pos: &mut usize, nest: usize) -> Result<AlmideRxSize, std::borrow::Cow<'static, str>> {
    let mut size = AlmideRxSize { n: 0, nullable: false, depth: 0 };
    let mut arms = 0u64;
    loop {
        let seq = rx_check_seq(chars, pos, nest)?;
        arms += 1;
        size.n = rx_sat(size.n + seq.n);
        size.nullable |= seq.nullable;
        size.depth = size.depth.max(seq.depth);
        if *pos < chars.len() && chars[*pos] == '|' {
            *pos += 1;
        } else {
            break;
        }
    }
    size.n = rx_sat(size.n + 2 * (arms - 1));
    Ok(size)
}

fn rx_check_seq(chars: &[char], pos: &mut usize, nest: usize) -> Result<AlmideRxSize, std::borrow::Cow<'static, str>> {
    let mut size = AlmideRxSize { n: 0, nullable: true, depth: 0 };
    while *pos < chars.len() && chars[*pos] != '|' && chars[*pos] != ')' {
        let piece = rx_check_piece(chars, pos, nest)?;
        size.n = rx_sat(size.n + piece.n);
        size.nullable &= piece.nullable;
        size.depth = size.depth.max(piece.depth);
    }
    Ok(size)
}

fn rx_group_syntax(chars: &[char], at: usize) -> &'static str {
    let next = chars.get(at).copied();
    let after = chars.get(at + 1).copied();
    match next {
        Some('P') if after == Some('<') => "named groups are not supported",
        Some('<') if after != Some('=') && after != Some('!') => "named groups are not supported",
        Some('<') | Some('=') | Some('!') => "lookaround is not supported",
        Some('i') | Some('m') => "flags are only supported at the start of the pattern",
        _ => "unsupported group syntax",
    }
}

fn rx_check_piece(chars: &[char], pos: &mut usize, nest: usize) -> Result<AlmideRxSize, std::borrow::Cow<'static, str>> {
    let c = chars[*pos];
    let mut kind = 0;
    let mut body = AlmideRxSize { n: 0, nullable: false, depth: 0 };
    let mut capturing = false;
    match c {
        '*' | '+' | '?' => return Err("nothing to repeat".into()),
        '{' => {
            return Err(if rx_brace_end(chars, *pos).is_some() { "nothing to repeat" } else { "malformed repetition" }.into());
        }
        '(' => {
            *pos += 1;
            if *pos < chars.len() && chars[*pos] == '?' {
                if chars.get(*pos + 1) != Some(&':') {
                    return Err(rx_group_syntax(chars, *pos + 1).into());
                }
                *pos += 2;
            } else {
                capturing = true;
            }
            if nest + 1 > ALMIDE_RX_MAX_NEST {
                return Err(format!("groups nested deeper than {ALMIDE_RX_MAX_NEST}").into());
            }
            body = rx_check_alts(chars, pos, nest + 1)?;
            if *pos >= chars.len() {
                return Err("unclosed group".into());
            }
            *pos += 1;
            kind = 2;
        }
        '[' => {
            *pos += 1;
            rx_check_class(chars, pos)?;
        }
        '\\' => {
            if *pos + 1 >= chars.len() {
                return Err("trailing backslash".into());
            }
            let e = chars[*pos + 1];
            *pos += 2;
            match e {
                'b' | 'B' => kind = 1,
                'd' | 'D' | 'w' | 'W' | 's' | 'S' | 'n' | 't' | 'r' => {}
                _ if e.is_ascii_alphanumeric() => return Err(format!("unsupported escape \\{e}").into()),
                _ => {}
            }
        }
        '^' | '$' => {
            *pos += 1;
            kind = 1;
        }
        _ => *pos += 1,
    }
    let (mut min, mut max) = (1u64, Some(1u64));
    if *pos < chars.len() {
        let q = chars[*pos];
        let mut quantified = true;
        match q {
            '*' => (min, max) = (0, None),
            '+' => (min, max) = (1, None),
            '?' => (min, max) = (0, Some(1)),
            '{' => match rx_brace_end(chars, *pos) {
                None => return Err("malformed repetition".into()),
                Some(end) => {
                    let consumed = end - *pos;
                    let close = end - 1;
                    let comma = chars[*pos..close].iter().position(|&c| c == ',').map(|i| *pos + i);
                    min = rx_count(chars, *pos + 1, comma.unwrap_or(close));
                    max = match comma {
                        None => Some(min),
                        Some(k) if k + 1 == close => None,
                        Some(k) => Some(rx_count(chars, k + 1, close)),
                    };
                    if max.is_some_and(|m| min > m) {
                        return Err("repetition minimum exceeds maximum".into());
                    }
                    *pos += consumed - 1;
                }
            },
            _ => quantified = false,
        }
        if quantified {
            *pos += 1;
            if *pos < chars.len() && chars[*pos] == '?' {
                *pos += 1;
            }
        }
    }
    Ok(match kind {
        1 => AlmideRxSize { n: 1, nullable: true, depth: 0 },
        0 => {
            let n = match max {
                None => min + 3,
                Some(m) => min + 2 * (m - min),
            };
            AlmideRxSize { n: rx_sat(n), nullable: min == 0, depth: 0 }
        }
        _ => {
            let copies = rx_sat(max.unwrap_or(min + 1));
            let splits = match max {
                None => 1,
                Some(m) => m - min,
            };
            let per = body.n + 1 + capturing as u64;
            let tracked = (min, max) != (1, Some(1)) && body.nullable;
            AlmideRxSize {
                n: rx_sat(copies * per + rx_sat(splits)),
                nullable: min == 0 || body.nullable,
                depth: if max == Some(0) { tracked as u64 } else { body.depth + tracked as u64 },
            }
        }
    })
}

fn rx_check_class(chars: &[char], pos: &mut usize) -> Result<(), std::borrow::Cow<'static, str>> {
    if *pos < chars.len() && chars[*pos] == '^' {
        *pos += 1;
    }
    if *pos < chars.len() && chars[*pos] == ']' {
        *pos += 1;
    }
    loop {
        if *pos >= chars.len() {
            return Err("unclosed character class".into());
        }
        let c = chars[*pos];
        if c == ']' {
            *pos += 1;
            return Ok(());
        }
        if c == '\\' {
            if *pos + 1 >= chars.len() {
                return Err("unclosed character class".into());
            }
            let e = chars[*pos + 1];
            *pos += 2;
            match e {
                'd' | 'w' | 's' | 'n' | 't' | 'r' => {}
                _ if e.is_ascii_alphanumeric() => return Err(format!("unsupported escape \\{e} in a class").into()),
                _ => {}
            }
            continue;
        }
        *pos += 1;
        if *pos + 1 < chars.len() && chars[*pos] == '-' && chars[*pos + 1] != ']' {
            let hi = chars[*pos + 1];
            if hi == '\\' || c > hi {
                return Err("invalid class range".into());
            }
            *pos += 2;
        }
    }
}

fn rx_node_matches(node: &AlmideRxNode, c: char) -> bool {
    match node {
        AlmideRxNode::Lit(l) => *l == c,
        AlmideRxNode::Dot => c != '\n',
        AlmideRxNode::Class(ranges, neg) => {
            let hit = ranges.iter().any(|(lo, hi)| *lo <= c && c <= *hi);
            hit != *neg
        }
        _ => false,
    }
}

type AlmideRxSeq = std::vec::Vec<AlmideRxPiece>;

const ALMIDE_RX_DONE: usize = usize::MAX;

#[derive(Clone, Copy)]
struct AlmideRxPc<'a> {
    seq: &'a AlmideRxSeq,
    si: usize,
}

impl<'a> AlmideRxPc<'a> {
    fn piece(self) -> &'a AlmideRxPiece {
        &self.seq[self.si]
    }

    fn next(self) -> Self {
        AlmideRxPc { seq: self.seq, si: self.si + 1 }
    }
}

#[derive(Clone, Copy)]
enum AlmideRxGoal<'a> {
    Seq { pc: AlmideRxPc<'a>, p: usize, k: usize },
    Alts { alts: &'a std::vec::Vec<AlmideRxSeq>, ai: usize, p: usize, k: usize },
    Inst { pc: AlmideRxPc<'a>, p: usize, count: usize, k: usize },
    Lazy { pc: AlmideRxPc<'a>, p: usize, count: usize, k: usize },
    Back { pc: AlmideRxPc<'a>, start: usize, count: usize, k: usize },
    Run { k: usize, p: usize },
    Fail,
}

#[derive(Clone, Copy)]
struct AlmideRxFrame<'a> {
    pc: AlmideRxPc<'a>,
    start: usize,
    count: usize,
    next: usize,
}

struct AlmideRxChoice<'a> {
    goal: AlmideRxGoal<'a>,
    frames: usize,
    trail: usize,
}

struct AlmideRxVm<'a> {
    cx: AlmideRxCx<'a>,
    end_at: Option<usize>,
    track: bool,
    caps: AlmideRxCaps,
    frames: std::vec::Vec<AlmideRxFrame<'a>>,
    choices: std::vec::Vec<AlmideRxChoice<'a>>,
    trail: std::vec::Vec<(usize, Option<(usize, usize)>)>,
    steps: usize,
    budget: usize,
    gave_up: bool,
}

struct AlmideRxCx<'a> {
    s: &'a [char],
    multiline: bool,
}

fn rx_is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn rx_at_boundary(s: &[char], p: usize) -> bool {
    let before = p > 0 && rx_is_word(s[p - 1]);
    let after = p < s.len() && rx_is_word(s[p]);
    before != after
}

fn rx_zero_width(cx: &AlmideRxCx, node: &AlmideRxNode, p: usize) -> Option<bool> {
    match node {
        AlmideRxNode::AnchorStart => Some(p == 0 || (cx.multiline && cx.s[p - 1] == '\n')),
        AlmideRxNode::AnchorEnd => Some(p == cx.s.len() || (cx.multiline && cx.s[p] == '\n')),
        AlmideRxNode::WordBoundary(want) => Some(rx_at_boundary(cx.s, p) == *want),
        _ => None,
    }
}

impl<'a> AlmideRxVm<'a> {
    fn new(rx: &AlmideRxPat, s: &'a [char], end_at: Option<usize>, track: bool) -> Self {
        AlmideRxVm {
            cx: AlmideRxCx { s, multiline: rx.multiline },
            end_at,
            track,
            caps: ::std::vec![None; rx.ncap],
            frames: std::vec::Vec::new(),
            choices: std::vec::Vec::new(),
            trail: std::vec::Vec::new(),
            steps: 0,
            budget: usize::MAX,
            gave_up: false,
        }
    }

    fn exec(&mut self, alts: &'a std::vec::Vec<AlmideRxSeq>, p: usize) -> Option<usize> {
        self.frames.clear();
        self.choices.clear();
        self.trail.clear();
        self.caps.iter_mut().for_each(|c| *c = None);
        let mut goal = self.alts(alts, 0, p, ALMIDE_RX_DONE);
        loop {
            self.steps += 1;
            if self.steps > self.budget {
                self.gave_up = true;
                return None;
            }
            goal = match goal {
                AlmideRxGoal::Seq { pc, p, k } => self.seq(pc, p, k),
                AlmideRxGoal::Alts { alts, ai, p, k } => self.alts(alts, ai, p, k),
                AlmideRxGoal::Inst { pc, p, count, k } => self.inst(pc, p, count, k),
                AlmideRxGoal::Lazy { pc, p, count, k } => self.lazy(pc, p, count, k),
                AlmideRxGoal::Run { k: ALMIDE_RX_DONE, p } if self.end_at.map_or(true, |e| e == p) => return Some(p),
                AlmideRxGoal::Run { k, p } if k != ALMIDE_RX_DONE => self.resume(k, p),
                _ => self.backtrack()?,
            }
        }
    }

    fn push(&mut self, goal: AlmideRxGoal<'a>) {
        self.choices.push(AlmideRxChoice { goal, frames: self.frames.len(), trail: self.trail.len() });
    }

    fn backtrack(&mut self) -> Option<AlmideRxGoal<'a>> {
        let top = self.choices.len().checked_sub(1)?;
        let AlmideRxChoice { goal, frames, trail } = self.choices[top];
        for (slot, saved) in self.trail.drain(trail..).rev() {
            self.caps[slot] = saved;
        }
        self.frames.truncate(frames);
        if let AlmideRxGoal::Back { pc, start, count, k } = goal {
            if count > pc.piece().min {
                self.choices[top].goal = AlmideRxGoal::Back { pc, start, count: count - 1, k };
            } else {
                self.choices.pop();
            }
            return Some(AlmideRxGoal::Seq { pc: pc.next(), p: start + count, k });
        }
        self.choices.pop();
        Some(goal)
    }

    fn alts(&mut self, alts: &'a std::vec::Vec<AlmideRxSeq>, ai: usize, p: usize, k: usize) -> AlmideRxGoal<'a> {
        let Some(seq) = alts.get(ai) else { return AlmideRxGoal::Fail };
        if ai + 1 < alts.len() {
            self.push(AlmideRxGoal::Alts { alts, ai: ai + 1, p, k });
        }
        AlmideRxGoal::Seq { pc: AlmideRxPc { seq, si: 0 }, p, k }
    }

    fn seq(&mut self, mut pc: AlmideRxPc<'a>, p: usize, k: usize) -> AlmideRxGoal<'a> {
        while let Some(piece) = pc.seq.get(pc.si) {
            match rx_zero_width(&self.cx, &piece.node, p) {
                Some(true) => pc.si += 1,
                Some(false) => return AlmideRxGoal::Fail,
                None if matches!(piece.node, AlmideRxNode::Group(..)) => return self.rep(pc, p, 0, k),
                None if piece.lazy => return self.lazy(pc, p, 0, k),
                None => return self.greedy(pc, p, k),
            }
        }
        AlmideRxGoal::Run { k, p }
    }

    fn atom_at(&self, pc: AlmideRxPc<'a>, p: usize) -> bool {
        self.cx.s.get(p).is_some_and(|&c| rx_node_matches(&pc.piece().node, c))
    }

    fn greedy(&mut self, pc: AlmideRxPc<'a>, p: usize, k: usize) -> AlmideRxGoal<'a> {
        let piece = pc.piece();
        let max = piece.max.unwrap_or(usize::MAX);
        let mut n = 0;
        while n < max && self.atom_at(pc, p + n) {
            n += 1;
        }
        self.steps += n;
        if n < piece.min {
            return AlmideRxGoal::Fail;
        }
        if n > piece.min {
            self.push(AlmideRxGoal::Back { pc, start: p, count: n - 1, k });
        }
        AlmideRxGoal::Seq { pc: pc.next(), p: p + n, k }
    }

    fn lazy(&mut self, pc: AlmideRxPc<'a>, mut p: usize, mut count: usize, k: usize) -> AlmideRxGoal<'a> {
        let piece = pc.piece();
        let max = piece.max.unwrap_or(usize::MAX);
        loop {
            let more = count < max && self.atom_at(pc, p);
            if count >= piece.min {
                if more {
                    self.push(AlmideRxGoal::Lazy { pc, p: p + 1, count: count + 1, k });
                }
                return AlmideRxGoal::Seq { pc: pc.next(), p, k };
            }
            if !more {
                return AlmideRxGoal::Fail;
            }
            p += 1;
            count += 1;
            self.steps += 1;
        }
    }

    fn rep(&mut self, pc: AlmideRxPc<'a>, p: usize, count: usize, k: usize) -> AlmideRxGoal<'a> {
        let piece = pc.piece();
        let more = piece.max.map_or(true, |m| count < m);
        let stop = AlmideRxGoal::Seq { pc: pc.next(), p, k };
        match (count >= piece.min, more, piece.lazy) {
            (false, false, _) => AlmideRxGoal::Fail,
            (true, false, _) => stop,
            (false, true, _) => self.inst(pc, p, count, k),
            (true, true, true) => {
                self.push(AlmideRxGoal::Inst { pc, p, count, k });
                stop
            }
            (true, true, false) => {
                self.push(stop);
                self.inst(pc, p, count, k)
            }
        }
    }

    fn inst(&mut self, pc: AlmideRxPc<'a>, p: usize, count: usize, k: usize) -> AlmideRxGoal<'a> {
        let AlmideRxNode::Group(alts, _) = &pc.piece().node else { return AlmideRxGoal::Fail };
        let frame = self.frames.len();
        self.frames.push(AlmideRxFrame { pc, start: p, count: count + 1, next: k });
        self.alts(alts, 0, p, frame)
    }

    fn resume(&mut self, k: usize, p: usize) -> AlmideRxGoal<'a> {
        let f = self.frames[k];
        if k + 1 == self.frames.len() && k >= self.choices.last().map_or(0, |c| c.frames) {
            self.frames.pop();
        }
        let piece = f.pc.piece();
        if let AlmideRxNode::Group(_, ci) = piece.node {
            if ci > 0 && self.track {
                self.capture(ci - 1, f.start, p);
            }
        }
        if p != f.start {
            return self.rep(f.pc, p, f.count, f.next);
        }
        if f.count < piece.min {
            AlmideRxGoal::Fail
        } else {
            AlmideRxGoal::Seq { pc: f.pc.next(), p, k: f.next }
        }
    }

    fn capture(&mut self, slot: usize, start: usize, end: usize) {
        if !self.choices.is_empty() {
            self.trail.push((slot, self.caps[slot]));
        }
        self.caps[slot] = Some((start, end));
    }
}

fn rx_backtrack_find_at<'a>(vm: &mut AlmideRxVm<'a>, rx: &'a AlmideRxPat, start: usize) -> Option<(usize, usize)> {
    for i in start..=vm.cx.s.len() {
        if let Some(end) = vm.exec(&rx.alts, i) {
            return Some((i, end));
        }
        if vm.gave_up {
            return None;
        }
    }
    None
}

const ALMIDE_RX_PIKE_STATES: usize = 20000;

const ALMIDE_RX_NOWHERE: usize = usize::MAX;

#[derive(Clone, Copy)]
enum AlmideRxInst {
    Char(usize),
    Assert(usize),
    Split(usize, usize),
    Jmp(usize),
    GStart(usize),
    GEnd { ci: usize, tracked: bool, outer: usize, empty: usize, nonempty: usize },
    CLoop { level: usize, min: usize, max: Option<usize>, lazy: bool, exit: usize },
    CEnd { ci: usize, tracked: bool, outer: usize, lp: usize },
    CReset(usize),
    Match,
    Fail,
}

struct AlmideRxProg {
    insts: std::vec::Vec<AlmideRxInst>,
    nodes: std::vec::Vec<AlmideRxNode>,
    depth: std::vec::Vec<usize>,
    width: usize,
    regs: usize,
    first: Option<std::vec::Vec<usize>>,
}

fn rx_first_atoms(insts: &[AlmideRxInst]) -> Option<std::vec::Vec<usize>> {
    let mut seen = ::std::vec![false; insts.len()];
    let mut todo = ::std::vec![0usize];
    let mut atoms: std::vec::Vec<usize> = std::vec::Vec::new();
    while let Some(pc) = todo.pop() {
        if pc >= insts.len() || seen[pc] {
            continue;
        }
        seen[pc] = true;
        match insts[pc] {
            AlmideRxInst::Char(node) => atoms.push(node),
            AlmideRxInst::Assert(_) | AlmideRxInst::Match => return None,
            AlmideRxInst::Split(a, b) => todo.extend([a, b]),
            AlmideRxInst::Jmp(a) => todo.push(a),
            AlmideRxInst::GStart(_) => todo.push(pc + 1),
            AlmideRxInst::GEnd { empty, nonempty, .. } => todo.extend([empty, nonempty]),
            AlmideRxInst::CLoop { min, exit, .. } => {
                todo.push(pc + 1);
                if min == 0 {
                    todo.push(exit);
                }
            }
            AlmideRxInst::CEnd { .. } | AlmideRxInst::CReset(_) => todo.push(pc + 1),
            AlmideRxInst::Fail => {}
        }
    }
    Some(atoms)
}

struct AlmideRxComp<'a> {
    insts: std::vec::Vec<AlmideRxInst>,
    nodes: std::vec::Vec<AlmideRxNode>,
    index: std::collections::HashMap<*const AlmideRxNode, usize>,
    pat: std::marker::PhantomData<&'a AlmideRxPat>,
    depth: std::vec::Vec<usize>,
    cur: usize,
    deepest: usize,
    over: bool,
    counted: bool,
    level: usize,
    levels: usize,
}

fn rx_nullable(alts: &[AlmideRxSeq]) -> bool {
    alts.iter().any(|seq| {
        seq.iter().all(|piece| {
            piece.min == 0
                || match &piece.node {
                    AlmideRxNode::AnchorStart | AlmideRxNode::AnchorEnd | AlmideRxNode::WordBoundary(_) => true,
                    AlmideRxNode::Group(inner, _) => rx_nullable(inner),
                    _ => false,
                }
        })
    })
}

impl<'a> AlmideRxComp<'a> {
    fn node(&mut self, node: &'a AlmideRxNode) -> usize {
        let next = self.nodes.len();
        let i = *self.index.entry(node as *const AlmideRxNode).or_insert(next);
        if i == next {
            self.nodes.push(node.clone());
        }
        i
    }

    fn emit(&mut self, inst: AlmideRxInst) -> usize {
        self.insts.push(inst);
        self.depth.push(self.cur);
        if !self.counted && self.insts.len() * (self.deepest + 1) > ALMIDE_RX_PIKE_STATES {
            self.over = true;
        }
        self.insts.len() - 1
    }

    fn here(&self) -> usize {
        self.insts.len()
    }

    fn patch(&mut self, at: &[usize], to: usize) {
        const HOLE: usize = usize::MAX - 1;
        for &i in at {
            self.insts[i] = match self.insts[i] {
                AlmideRxInst::Split(a, b) => AlmideRxInst::Split(if a == HOLE { to } else { a }, if b == HOLE { to } else { b }),
                AlmideRxInst::Jmp(_) => AlmideRxInst::Jmp(to),
                AlmideRxInst::GEnd { ci, tracked, outer, empty, nonempty } => AlmideRxInst::GEnd {
                    ci,
                    tracked,
                    outer,
                    empty: if empty == HOLE { to } else { empty },
                    nonempty: if nonempty == HOLE { to } else { nonempty },
                },
                AlmideRxInst::CLoop { level, min, max, lazy, .. } => AlmideRxInst::CLoop { level, min, max, lazy, exit: to },
                other => other,
            };
        }
    }

    fn alts(&mut self, alts: &'a [AlmideRxSeq]) {
        const HOLE: usize = usize::MAX - 1;
        let mut ends = std::vec::Vec::new();
        for (i, seq) in alts.iter().enumerate() {
            if self.over {
                return;
            }
            if i + 1 < alts.len() {
                let split = self.emit(AlmideRxInst::Split(self.here() + 1, HOLE));
                self.seq(seq);
                ends.push(self.emit(AlmideRxInst::Jmp(HOLE)));
                let next = self.here();
                self.patch(&[split], next);
            } else {
                self.seq(seq);
            }
        }
        let end = self.here();
        self.patch(&ends, end);
    }

    fn seq(&mut self, seq: &'a [AlmideRxPiece]) {
        for piece in seq {
            if self.over {
                return;
            }
            match &piece.node {
                AlmideRxNode::AnchorStart | AlmideRxNode::AnchorEnd | AlmideRxNode::WordBoundary(_) => {
                    let n = self.node(&piece.node);
                    self.emit(AlmideRxInst::Assert(n));
                }
                AlmideRxNode::Group(alts, ci) => self.group(piece, alts, *ci),
                node => self.atom(piece, node),
            }
        }
    }

    fn atom(&mut self, piece: &'a AlmideRxPiece, node: &'a AlmideRxNode) {
        const HOLE: usize = usize::MAX - 1;
        if piece.max.is_some_and(|mx| piece.min > mx) {
            self.emit(AlmideRxInst::Fail);
            return;
        }
        let n = self.node(node);
        if self.counted && rx_copies(piece.min, piece.max) > 1 {
            self.counted_loop(piece.min, piece.max, piece.lazy, false, 0, |comp| {
                comp.emit(AlmideRxInst::Char(n));
            });
            return;
        }
        for _ in 0..piece.min {
            if self.over {
                return;
            }
            self.emit(AlmideRxInst::Char(n));
        }
        let mut exits = std::vec::Vec::new();
        match piece.max {
            None => {
                let top = self.here();
                let split = self.emit(AlmideRxInst::Split(HOLE, HOLE));
                let body = self.emit(AlmideRxInst::Char(n));
                self.emit(AlmideRxInst::Jmp(top));
                let exit = self.here();
                self.insts[split] = if piece.lazy { AlmideRxInst::Split(exit, body) } else { AlmideRxInst::Split(body, exit) };
            }
            Some(mx) => {
                for _ in piece.min..mx {
                    if self.over {
                        return;
                    }
                    let split = self.emit(AlmideRxInst::Split(HOLE, HOLE));
                    let body = self.emit(AlmideRxInst::Char(n));
                    self.insts[split] = if piece.lazy { AlmideRxInst::Split(HOLE, body) } else { AlmideRxInst::Split(body, HOLE) };
                    exits.push(split);
                }
                let exit = self.here();
                self.patch(&exits, exit);
            }
        }
    }

    fn group(&mut self, piece: &'a AlmideRxPiece, alts: &'a [AlmideRxSeq], ci: usize) {
        const HOLE: usize = usize::MAX - 1;
        let (min, max, lazy) = (piece.min, piece.max, piece.lazy);
        if max.is_some_and(|mx| min > mx) {
            self.emit(AlmideRxInst::Fail);
            return;
        }
        let tracked = (min, max) != (1, Some(1)) && rx_nullable(alts);
        if self.counted && rx_copies(min, max) > 1 {
            self.counted_loop(min, max, lazy, tracked, ci, |comp| {
                if ci > 0 {
                    comp.emit(AlmideRxInst::GStart(ci));
                }
                comp.alts(alts);
            });
            return;
        }
        let outer = self.cur;
        if tracked && outer + 1 > self.deepest {
            self.deepest = outer + 1;
        }
        let last = max.unwrap_or(min);
        let mut exits = std::vec::Vec::new();
        let mut c = 0;
        loop {
            if self.over {
                return;
            }
            let more = max.map_or(true, |mx| c < mx);
            if !more {
                break;
            }
            let r_c = self.here();
            if c >= min {
                let split = if lazy { self.emit(AlmideRxInst::Split(HOLE, r_c + 1)) } else { self.emit(AlmideRxInst::Split(r_c + 1, HOLE)) };
                exits.push(split);
            }
            if tracked {
                self.cur += 1;
            }
            if ci > 0 {
                self.emit(AlmideRxInst::GStart(ci));
            }
            self.alts(alts);
            let loops = max.is_none() && c == min;
            let empty = if c + 1 < min { ALMIDE_RX_NOWHERE } else { HOLE };
            let nonempty = if loops { r_c } else { self.here() + 1 };
            let end = self.emit(AlmideRxInst::GEnd { ci, tracked, outer, empty, nonempty });
            if tracked {
                self.cur -= 1;
            }
            exits.push(end);
            if loops || c >= last {
                break;
            }
            c += 1;
        }
        let exit = self.here();
        self.patch(&exits, exit);
    }

    fn counted_loop(&mut self, min: usize, max: Option<usize>, lazy: bool, tracked: bool, ci: usize, body: impl FnOnce(&mut Self)) {
        const HOLE: usize = usize::MAX - 1;
        let level = self.level;
        self.level += 1;
        self.levels = self.levels.max(self.level);
        let outer = self.cur;
        if tracked && outer + 1 > self.deepest {
            self.deepest = outer + 1;
        }
        let lp = self.emit(AlmideRxInst::CLoop { level, min, max, lazy, exit: HOLE });
        if tracked {
            self.cur += 1;
        }
        body(self);
        self.emit(AlmideRxInst::CEnd { ci, tracked, outer, lp });
        if tracked {
            self.cur -= 1;
        }
        self.level -= 1;
        let exit = self.emit(AlmideRxInst::CReset(level));
        self.patch(&[lp], exit);
    }
}

fn rx_copies(min: usize, max: Option<usize>) -> usize {
    max.unwrap_or(min.saturating_add(1))
}

fn rx_program(rx: &AlmideRxPat) -> Option<AlmideRxProg> {
    rx_program_as(rx, false).or_else(|| rx_program_as(rx, true))
}

fn rx_program_as(rx: &AlmideRxPat, counted: bool) -> Option<AlmideRxProg> {
    let mut comp = AlmideRxComp {
        insts: std::vec::Vec::new(),
        nodes: std::vec::Vec::new(),
        index: std::collections::HashMap::new(),
        pat: std::marker::PhantomData,
        depth: std::vec::Vec::new(),
        cur: 0,
        deepest: 0,
        over: false,
        counted,
        level: 0,
        levels: 0,
    };
    comp.alts(&rx.alts);
    comp.emit(AlmideRxInst::Match);
    if comp.over {
        return None;
    }
    let first = rx_first_atoms(&comp.insts);
    Some(AlmideRxProg { insts: comp.insts, nodes: comp.nodes, depth: comp.depth, width: comp.deepest + 1, regs: comp.levels, first })
}

struct AlmideRxThreads {
    pcs: std::vec::Vec<(usize, usize)>,
    slots: std::vec::Vec<usize>,
    seen: std::vec::Vec<u64>,
    stamp: u64,
    table: std::vec::Vec<u64>,
    cap: usize,
    used: usize,
}

impl AlmideRxThreads {
    fn new(states: usize) -> Self {
        AlmideRxThreads { pcs: std::vec::Vec::new(), slots: std::vec::Vec::new(), seen: ::std::vec![0; states], stamp: 0, table: std::vec::Vec::new(), cap: 0, used: 0 }
    }

    fn clear(&mut self) {
        self.pcs.clear();
        self.slots.clear();
        self.stamp += 1;
        self.used = 0;
    }

    fn visit(&mut self, pc: usize, d: usize, regs: &[usize]) -> bool {
        let entry = 3 + regs.len();
        if (self.used + 1) * 2 > self.cap {
            self.grow(entry);
        }
        let cap = self.cap;
        let mut i = rx_hash(pc, d, regs, cap - 1);
        loop {
            let at = i * entry;
            if self.table[at] != self.stamp {
                self.table[at] = self.stamp;
                self.table[at + 1] = pc as u64;
                self.table[at + 2] = d as u64;
                for (k, &r) in regs.iter().enumerate() {
                    self.table[at + 3 + k] = r as u64;
                }
                self.used += 1;
                return true;
            }
            if self.table[at + 1] == pc as u64
                && self.table[at + 2] == d as u64
                && regs.iter().enumerate().all(|(k, &r)| self.table[at + 3 + k] == r as u64)
            {
                return false;
            }
            i = (i + 1) & (cap - 1);
        }
    }

    fn grow(&mut self, entry: usize) {
        let old_cap = self.cap;
        let cap = if old_cap == 0 { 1024 } else { old_cap * 2 };
        let old = std::mem::replace(&mut self.table, ::std::vec![0; cap * entry]);
        self.cap = cap;
        for e in 0..old_cap {
            let at = e * entry;
            if old[at] != self.stamp {
                continue;
            }
            let regs: std::vec::Vec<usize> = old[at + 3..at + entry].iter().map(|&r| r as usize).collect();
            let mut i = rx_hash(old[at + 1] as usize, old[at + 2] as usize, &regs, cap - 1);
            while self.table[i * entry] == self.stamp {
                i = (i + 1) & (cap - 1);
            }
            self.table[i * entry..(i + 1) * entry].copy_from_slice(&old[at..at + entry]);
        }
    }
}

fn rx_hash(pc: usize, d: usize, regs: &[usize], mask: usize) -> usize {
    let mut h = pc & mask;
    h = (h * 40503 + (d & mask)) & mask;
    for &r in regs {
        h = (h * 40503 + (r & mask)) & mask;
    }
    (h * 40503) & mask
}

enum AlmideRxStep {
    Go(usize, usize),
    Restore(usize, usize),
}

const ALMIDE_RX_UNSET: usize = usize::MAX;

struct AlmideRxPike {
    clist: AlmideRxThreads,
    nlist: AlmideRxThreads,
    stack: std::vec::Vec<AlmideRxStep>,
    scratch: std::vec::Vec<usize>,
    found: std::vec::Vec<usize>,
    track: bool,
    nslots: usize,
    ncap_slots: usize,
    regs: usize,
}

impl AlmideRxPike {
    fn new(prog: &AlmideRxProg, ncap: usize, track: bool) -> Self {
        let states = if prog.regs > 0 { 0 } else { prog.insts.len() * prog.width };
        let ncap_slots = if track { 1 + 3 * ncap } else { 1 };
        let nslots = ncap_slots + prog.regs;
        AlmideRxPike {
            clist: AlmideRxThreads::new(states),
            nlist: AlmideRxThreads::new(states),
            stack: std::vec::Vec::new(),
            scratch: ::std::vec![ALMIDE_RX_UNSET; nslots],
            found: ::std::vec![ALMIDE_RX_UNSET; nslots],
            track,
            nslots,
            ncap_slots,
            regs: prog.regs,
        }
    }

    fn add(&mut self, prog: &AlmideRxProg, cx: &AlmideRxCx, next: bool, pc: usize, d: usize, p: usize) {
        let w = prog.width;
        let list = if next { &mut self.nlist } else { &mut self.clist };
        let slots = &mut self.scratch;
        let stack = &mut self.stack;
        stack.push(AlmideRxStep::Go(pc, d));
        while let Some(step) = stack.pop() {
            let (pc, d) = match step {
                AlmideRxStep::Restore(slot, v) => {
                    slots[slot] = v;
                    continue;
                }
                AlmideRxStep::Go(pc, d) => (pc, d),
            };
            let r0 = self.ncap_slots;
            if self.regs > 0 {
                let pass = matches!(prog.insts[pc], AlmideRxInst::CEnd { .. } | AlmideRxInst::CReset(_) | AlmideRxInst::GStart(_));
                if !pass && !list.visit(pc, d, &slots[r0..r0 + self.regs]) {
                    continue;
                }
            } else {
                let key = pc * w + d;
                if list.seen[key] == list.stamp {
                    continue;
                }
                list.seen[key] = list.stamp;
            }
            match prog.insts[pc] {
                AlmideRxInst::Char(_) | AlmideRxInst::Match => {
                    list.pcs.push((pc, d));
                    list.slots.extend_from_slice(slots);
                }
                AlmideRxInst::Assert(node) => {
                    if rx_zero_width(cx, &prog.nodes[node], p) == Some(true) {
                        stack.push(AlmideRxStep::Go(pc + 1, d));
                    }
                }
                AlmideRxInst::Split(a, b) => {
                    stack.push(AlmideRxStep::Go(b, d));
                    stack.push(AlmideRxStep::Go(a, d));
                }
                AlmideRxInst::Jmp(a) => stack.push(AlmideRxStep::Go(a, d)),
                AlmideRxInst::GStart(ci) => {
                    if self.track {
                        let slot = 3 * ci;
                        stack.push(AlmideRxStep::Restore(slot, slots[slot]));
                        slots[slot] = p;
                    }
                    stack.push(AlmideRxStep::Go(pc + 1, d));
                }
                AlmideRxInst::GEnd { ci, tracked, outer, empty, nonempty } => {
                    if ci > 0 && self.track {
                        let (s0, s1) = (3 * ci - 2, 3 * ci - 1);
                        stack.push(AlmideRxStep::Restore(s0, slots[s0]));
                        stack.push(AlmideRxStep::Restore(s1, slots[s1]));
                        slots[s0] = slots[3 * ci];
                        slots[s1] = p;
                    }
                    let is_empty = tracked && d <= outer;
                    let to = if is_empty { empty } else { nonempty };
                    if to != ALMIDE_RX_NOWHERE {
                        stack.push(AlmideRxStep::Go(to, d.min(outer)));
                    }
                }
                AlmideRxInst::CLoop { level, min, max, lazy, exit } => {
                    let c = slots[r0 + level];
                    if max.is_some_and(|mx| c >= mx) {
                        stack.push(AlmideRxStep::Go(exit, d));
                    } else if c >= min {
                        let (first, second) = if lazy { (exit, pc + 1) } else { (pc + 1, exit) };
                        stack.push(AlmideRxStep::Go(second, d));
                        stack.push(AlmideRxStep::Go(first, d));
                    } else {
                        stack.push(AlmideRxStep::Go(pc + 1, d));
                    }
                }
                AlmideRxInst::CEnd { ci, tracked, outer, lp } => {
                    if ci > 0 && self.track {
                        let (s0, s1) = (3 * ci - 2, 3 * ci - 1);
                        stack.push(AlmideRxStep::Restore(s0, slots[s0]));
                        stack.push(AlmideRxStep::Restore(s1, slots[s1]));
                        slots[s0] = slots[3 * ci];
                        slots[s1] = p;
                    }
                    let AlmideRxInst::CLoop { level, min, max, .. } = prog.insts[lp] else { continue };
                    let reg = r0 + level;
                    let c = slots[reg];
                    if tracked && d <= outer {
                        if c + 1 >= min {
                            stack.push(AlmideRxStep::Go(pc + 1, d.min(outer)));
                        }
                    } else {
                        stack.push(AlmideRxStep::Restore(reg, c));
                        slots[reg] = if max.is_none() { (c + 1).min(min) } else { c + 1 };
                        stack.push(AlmideRxStep::Go(lp, d.min(outer)));
                    }
                }
                AlmideRxInst::CReset(level) => {
                    let reg = r0 + level;
                    stack.push(AlmideRxStep::Restore(reg, slots[reg]));
                    slots[reg] = 0;
                    stack.push(AlmideRxStep::Go(pc + 1, d));
                }
                AlmideRxInst::Fail => {}
            }
        }
    }

    fn seed(&mut self, prog: &AlmideRxProg, cx: &AlmideRxCx, next: bool, p: usize) {
        self.scratch.iter_mut().for_each(|s| *s = ALMIDE_RX_UNSET);
        self.scratch[self.ncap_slots..].iter_mut().for_each(|r| *r = 0);
        self.scratch[0] = p;
        self.add(prog, cx, next, 0, 0, p);
    }

    fn skip(prog: &AlmideRxProg, cx: &AlmideRxCx, first: &[usize], p: usize) -> Option<usize> {
        (p..cx.s.len()).find(|&q| first.iter().any(|&node| rx_node_matches(&prog.nodes[node], cx.s[q])))
    }

    fn search(&mut self, prog: &AlmideRxProg, cx: &AlmideRxCx, start: usize, anchored: bool, end_at: Option<usize>, any: bool) -> Option<usize> {
        let mut found: Option<usize> = None;
        let len = cx.s.len();
        let first = if anchored { None } else { prog.first.as_deref() };
        let mut p = start;
        if let Some(first) = first {
            p = Self::skip(prog, cx, first, p)?;
        }
        self.clist.clear();
        self.seed(prog, cx, false, p);
        loop {
            self.nlist.clear();
            let c = cx.s.get(p).copied();
            for i in 0..self.clist.pcs.len() {
                let (pc, _) = self.clist.pcs[i];
                let at = i * self.nslots;
                match prog.insts[pc] {
                    AlmideRxInst::Match => {
                        if end_at.map_or(true, |e| e == p) {
                            self.found.copy_from_slice(&self.clist.slots[at..at + self.nslots]);
                            found = Some(p);
                            if any {
                                return found;
                            }
                            break;
                        }
                    }
                    AlmideRxInst::Char(node) => {
                        if c.is_some_and(|c| rx_node_matches(&prog.nodes[node], c)) {
                            self.scratch.copy_from_slice(&self.clist.slots[at..at + self.nslots]);
                            self.add(prog, cx, true, pc + 1, prog.depth[pc], p + 1);
                        }
                    }
                    _ => {}
                }
            }
            if p >= len {
                break;
            }
            if found.is_none() && !anchored {
                match first {
                    Some(first) if self.nlist.pcs.is_empty() => {
                        let Some(q) = Self::skip(prog, cx, first, p + 1) else { break };
                        self.clist.clear();
                        self.seed(prog, cx, false, q);
                        p = q;
                        continue;
                    }
                    _ => self.seed(prog, cx, true, p + 1),
                }
            }
            if self.nlist.pcs.is_empty() && (found.is_some() || anchored) {
                break;
            }
            std::mem::swap(&mut self.clist, &mut self.nlist);
            p += 1;
        }
        found
    }
}

struct AlmideRxCompiled {
    rx: AlmideRxPat,
    prog: Option<AlmideRxProg>,
    pikes: std::cell::RefCell<[Option<AlmideRxPike>; 2]>,
    invalid: Option<String>,
}

fn rx_compiled(pat: &str) -> AlmideRxCompiled {
    let invalid = rx_check(pat);
    let rx = rx_compile(if invalid.is_none() { pat } else { "" });
    let prog = if invalid.is_none() { rx_program(&rx) } else { None };
    AlmideRxCompiled { rx, prog, pikes: std::cell::RefCell::new([None, None]), invalid }
}

fn rx_valid(pat: &str) -> std::rc::Rc<AlmideRxCompiled> {
    let rx = rx_cached(pat);
    if let Some(reason) = &rx.invalid {
        almide_abort(format!("invalid regex: {reason}"));
    }
    rx
}

const ALMIDE_RX_CACHE: usize = 1024;
const ALMIDE_RX_CACHE_BYTES: usize = 1 << 20;

struct AlmideRxCache {
    entries: std::vec::Vec<(std::rc::Rc<str>, std::rc::Rc<AlmideRxCompiled>)>,
    index: std::collections::HashMap<std::rc::Rc<str>, usize, std::hash::BuildHasherDefault<AlmideRxHasher>>,
    bytes: usize,
    seed: u64,
}

#[derive(Default)]
struct AlmideRxHasher(u64);

impl AlmideRxHasher {
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl std::hash::Hasher for AlmideRxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

impl AlmideRxCache {
    fn evict(&mut self, i: usize) {
        let (key, _) = self.entries.swap_remove(i);
        self.index.remove(&key);
        self.bytes -= key.len();
        if let Some((moved, _)) = self.entries.get(i) {
            self.index.insert(moved.clone(), i);
        }
    }

    fn pick(&mut self, n: usize) -> usize {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        (x % n as u64) as usize
    }
}

thread_local! {
    static ALMIDE_RX_COMPILED: std::cell::RefCell<AlmideRxCache> = std::cell::RefCell::new(AlmideRxCache {
        entries: std::vec::Vec::new(),
        index: std::collections::HashMap::default(),
        bytes: 0,
        seed: 0x9E37_79B9_7F4A_7C15,
    });
}

fn rx_cached(pat: &str) -> std::rc::Rc<AlmideRxCompiled> {
    let hit = ALMIDE_RX_COMPILED.with(|cache| {
        let cache = cache.borrow();
        cache.index.get(pat).map(|&i| cache.entries[i].1.clone())
    });
    if let Some(rc) = hit {
        return rc;
    }
    let rc = std::rc::Rc::new(rx_compiled(pat));
    if pat.len() <= ALMIDE_RX_CACHE_BYTES {
        ALMIDE_RX_COMPILED.with(|cache| {
            let mut cache = cache.borrow_mut();
            while !cache.entries.is_empty()
                && (cache.entries.len() >= ALMIDE_RX_CACHE || cache.bytes + pat.len() > ALMIDE_RX_CACHE_BYTES)
            {
                let n = cache.entries.len();
                let i = cache.pick(n);
                cache.evict(i);
            }
            let key: std::rc::Rc<str> = std::rc::Rc::from(pat);
            let at = cache.entries.len();
            cache.index.insert(key.clone(), at);
            cache.bytes += key.len();
            cache.entries.push((key, rc.clone()));
        });
    }
    rc
}

const ALMIDE_RX_WALK_STEPS: usize = 4;

struct AlmideRxMatcher<'a> {
    c: &'a AlmideRxCompiled,
    track: bool,
    pike: Option<AlmideRxPike>,
    vm: AlmideRxVm<'a>,
}

impl<'a> AlmideRxMatcher<'a> {
    fn new(c: &'a AlmideRxCompiled, s: &'a [char], track: bool) -> Self {
        let mut vm = AlmideRxVm::new(&c.rx, s, None, track);
        if c.prog.is_some() {
            vm.budget = ALMIDE_RX_WALK_STEPS.saturating_mul(c.rx.size + 1).saturating_mul(s.len() + 1);
        }
        AlmideRxMatcher { c, track, pike: None, vm }
    }

    fn pike(&mut self) -> Option<(&AlmideRxProg, &mut AlmideRxPike)> {
        if !self.vm.gave_up {
            return None;
        }
        let prog = self.c.prog.as_ref()?;
        if self.pike.is_none() {
            let kept = self.c.pikes.borrow_mut()[self.track as usize].take();
            self.pike = Some(kept.unwrap_or_else(|| AlmideRxPike::new(prog, self.c.rx.ncap, self.track)));
        }
        Some((prog, self.pike.as_mut()?))
    }

    fn find_at(&mut self, start: usize) -> Option<(usize, usize)> {
        if !self.vm.gave_up {
            let found = rx_backtrack_find_at(&mut self.vm, &self.c.rx, start);
            if !self.vm.gave_up {
                return found;
            }
        }
        let cx = AlmideRxCx { s: self.vm.cx.s, multiline: self.vm.cx.multiline };
        let (prog, pike) = self.pike()?;
        let end = pike.search(prog, &cx, start, false, None, false)?;
        let (first, track) = (pike.found[0], pike.track);
        if track {
            let found = pike.found.clone();
            for (i, cap) in self.vm.caps.iter_mut().enumerate() {
                let (s0, s1) = (found[3 * i + 1], found[3 * i + 2]);
                *cap = if s0 == ALMIDE_RX_UNSET { None } else { Some((s0, s1)) };
            }
        }
        Some((first, end))
    }

    fn is_match(&mut self) -> bool {
        self.find_at(0).is_some()
    }

    fn full_match(&mut self) -> bool {
        let len = self.vm.cx.s.len();
        if !self.vm.gave_up {
            self.vm.end_at = Some(len);
            let matched = self.vm.exec(&self.c.rx.alts, 0).is_some();
            if !self.vm.gave_up {
                return matched;
            }
        }
        let cx = AlmideRxCx { s: self.vm.cx.s, multiline: self.vm.cx.multiline };
        match self.pike() {
            Some((prog, pike)) => pike.search(prog, &cx, 0, true, Some(len), false).is_some(),
            None => false,
        }
    }

    fn caps(&self) -> &AlmideRxCaps {
        &self.vm.caps
    }
}

impl Drop for AlmideRxMatcher<'_> {
    fn drop(&mut self) {
        if let Some(pike) = self.pike.take() {
            self.c.pikes.borrow_mut()[self.track as usize] = Some(pike);
        }
    }
}

/// "" when `pat` is accepted, else why it is refused (regex.compile's err).
pub fn almide_regex_check(pat: &str) -> AlmideString { let __almide_v: String = rx_cached(pat).invalid.clone().unwrap_or_default(); __almide_v.into_almide() }

/// `pat` itself when it is accepted; aborts with `Error: invalid regex:
/// <reason>` when not (regex.new, C-395).
pub fn almide_regex_new(pat: &str) -> AlmideString { let __almide_v: String = { rx_valid(pat); pat.to_string() }; __almide_v.into_almide() }

/// The code-point index where the leftmost match starts, or -1.
pub fn almide_regex_index_of(pat: &str, s: &str) -> i64 {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut m = AlmideRxMatcher::new(&rx, &chars, false);
    m.find_at(0).map_or(-1, |(start, _)| start as i64)
}

fn rx_mark(chars: &[char], span: Option<(usize, usize)>) -> String {
    match span {
        Some((a, b)) => std::iter::once('1').chain(chars[a..b].iter().copied()).collect(),
        None => "0".to_string(),
    }
}

/// The matches the way split and replace walk them, with their groups:
/// [groups + 1 as decimal, field, (whole, group 1, ...) marked as rx_mark
/// does, field, ..., the trailing field]. A field is the text from the end of
/// the previous match to the start of this one. `first` stops after one match
/// (replace_first_with). regex.captures_all, replace_with and
/// replace_first_with read it.
pub fn almide_regex_scan(pat: &str, s: &str, first: bool) -> AlmideList<AlmideString> { let __almide_v: std::vec::Vec<String> = (|| {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut vm = AlmideRxMatcher::new(&rx, &chars, true);
    let mut out: std::vec::Vec<String> = ::std::vec![(rx.rx.ncap + 1).to_string()];
    let (mut last, mut scan) = (0usize, 0usize);
    while scan <= chars.len() {
        let Some((start, end)) = vm.find_at(scan) else { break };
        out.push(chars[last..start].iter().collect());
        out.push(rx_mark(&chars, Some((start, end))));
        let caps = vm.caps().clone();
        out.extend(caps.iter().map(|c| rx_mark(&chars, *c)));
        last = end;
        scan = if end > start { end } else { end + 1 };
        if first {
            break;
        }
    }
    out.push(chars[last..].iter().collect());
    out
})(); AlmideList::from(__almide_v).into_almide() }

pub fn almide_regex_is_match(pat: &str, s: &str) -> bool {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut m = AlmideRxMatcher::new(&rx, &chars, false);
    m.is_match()
}

pub fn almide_regex_full_match(pat: &str, s: &str) -> bool {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut m = AlmideRxMatcher::new(&rx, &chars, false);
    m.full_match()
}

pub fn almide_regex_find(pat: &str, s: &str) -> Option<AlmideString> { let __almide_v: Option<String> = (|| {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut vm = AlmideRxMatcher::new(&rx, &chars, false);
    vm.find_at(0).map(|(start, end)| chars[start..end].iter().collect())
})(); __almide_v.into_almide() }

pub fn almide_regex_find_all(pat: &str, s: &str) -> AlmideList<AlmideString> { let __almide_v: std::vec::Vec<String> = (|| {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut vm = AlmideRxMatcher::new(&rx, &chars, false);
    let mut results: std::vec::Vec<String> = ::std::vec![];
    let mut pos = 0;
    while pos <= chars.len() {
        if let Some((start, end)) = vm.find_at(pos) {
            results.push(chars[start..end].iter().collect());
            pos = if end > start { end } else { end + 1 };
        } else {
            break;
        }
    }
    results
})(); AlmideList::from(__almide_v).into_almide() }

pub fn almide_regex_replace(pat: &str, s: &str, rep: &str) -> AlmideString { let __almide_v: String = (|| {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut vm = AlmideRxMatcher::new(&rx, &chars, false);
    let mut result = String::new();
    let mut pos = 0;
    while pos <= chars.len() {
        if let Some((start, end)) = vm.find_at(pos) {
            result.extend(&chars[pos..start]);
            result.push_str(rep);
            pos = if end > start {
                end
            } else {
                if end < chars.len() {
                    result.push(chars[end]);
                }
                end + 1
            };
        } else {
            result.extend(&chars[pos..]);
            break;
        }
    }
    result
})(); __almide_v.into_almide() }

pub fn almide_regex_replace_first(pat: &str, s: &str, rep: &str) -> AlmideString { let __almide_v: String = (|| {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut vm = AlmideRxMatcher::new(&rx, &chars, false);
    if let Some((start, end)) = vm.find_at(0) {
        let mut result = String::new();
        result.extend(&chars[..start]);
        result.push_str(rep);
        result.extend(&chars[end..]);
        result
    } else {
        s.to_string()
    }
})(); __almide_v.into_almide() }

/// A field is the text BETWEEN two matches, so the split point and the scan
/// position are two different things — conflating them is what made a
/// zero-width match eat a character (#2129): `split("^", "abc")` answered
/// `["a", "bc"]`, moving the `a` out of the field it belongs to, where Python,
/// Rust and Go all answer `["", "abc"]`.
///
/// The rule is the one those three share: walk the matches exactly as
/// `find_all` does (an empty match advances the scan by one character so the
/// walk terminates), emit the text from the previous match's END to this
/// match's START as a field, and ALWAYS emit the trailing field — including
/// when it is empty, which is how `split("$", "a")` is `["a", ""]` rather than
/// `["a"]`. Sharing `find_all`'s walk is what keeps the two answers consistent
/// with each other, which matters more than matching any one engine's
/// treatment of an empty alternation arm (there the three disagree among
/// themselves).
pub fn almide_regex_split(pat: &str, s: &str) -> AlmideList<AlmideString> { let __almide_v: std::vec::Vec<String> = (|| {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut vm = AlmideRxMatcher::new(&rx, &chars, false);
    let mut results: std::vec::Vec<String> = ::std::vec![];
    let (mut last, mut scan) = (0usize, 0usize);
    while scan <= chars.len() {
        let Some((start, end)) = vm.find_at(scan) else { break };
        results.push(chars[last..start].iter().collect());
        last = end;
        scan = if end > start { end } else { end + 1 };
    }
    results.push(chars[last..].iter().collect());
    results
})(); AlmideList::from(__almide_v).into_almide() }

/// Index 0 is the WHOLE match, 1.. are the groups — the shape every mainstream
/// regex API uses (Rust `Captures::get(0)`, Python `m.group(0)`, JS `match[0]`,
/// PCRE), and the one `docs/stdlib/regex.md` always documented. The groups-only
/// return this replaced made `caps[1]` silently mean the SECOND group to anyone
/// carrying the universal habit over (almide#1432).
///
/// `None` now means exactly one thing: the pattern did not match. It previously
/// also came back for a pattern with NO groups, conflating "matched nothing to
/// capture" with "did not match" — with a full match at index 0 that case has a
/// real answer, `some([whole])`.
pub fn almide_regex_captures(pat: &str, s: &str) -> Option<AlmideList<AlmideString>> { let __almide_v: Option<std::vec::Vec<String>> = (|| {
    let rx = rx_valid(pat);
    let chars: std::vec::Vec<char> = s.chars().collect();
    let mut vm = AlmideRxMatcher::new(&rx, &chars, true);
    let (mstart, mend) = vm.find_at(0)?;
    let mut result = ::std::vec![rx_mark(&chars, Some((mstart, mend)))];
    result.extend(vm.caps().iter().map(|c| rx_mark(&chars, *c)));
    Some(result)
})(); __almide_v.map(AlmideList::from).into_almide() }
