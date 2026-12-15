#![allow(dead_code)]

use std::fmt;

/// A `#[cfg(test)]` block whose end was never found: the stripper refuses to
/// guess, and refuses to delete the rest of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnterminatedTestBlock {
    /// The file the text came from, as a label for the message.
    pub file: String,
    /// 1-based line the unterminated block opened on.
    pub line: usize,
}

impl fmt::Display for UnterminatedTestBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: unterminated `#[cfg(test)]` block — its closing brace was never found, \
             so the test-block stripper refuses to delete from here to end of file (#2511). \
             Check the braces in this block, including the ones inside string literals.",
            self.file, self.line
        )
    }
}

impl std::error::Error for UnterminatedTestBlock {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scan {
    Code,
    LineComment,
    BlockComment(u32),
    Str,
    RawStr(usize),
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip_char_or_lifetime(b: &[char], i: usize) -> usize {
    if i + 1 < b.len() && b[i + 1] == '\\' {
        let mut j = i + 1;
        while j < b.len() {
            if b[j] == '\\' {
                j += 2;
                continue;
            }
            if b[j] == '\'' {
                return j + 1;
            }
            j += 1;
        }
        return b.len();
    }
    if i + 2 < b.len() && b[i + 2] == '\'' {
        return i + 3;
    }
    i + 1
}

fn scan_line(line: &str, state: &mut Scan) -> (i32, bool) {
    let b: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    let mut delta = 0i32;
    let mut closed = false;
    while i < b.len() {
        match *state {
            Scan::LineComment => break,
            Scan::BlockComment(depth) => {
                if b[i] == '*' && i + 1 < b.len() && b[i + 1] == '/' {
                    *state = if depth <= 1 { Scan::Code } else { Scan::BlockComment(depth - 1) };
                    i += 2;
                } else if b[i] == '/' && i + 1 < b.len() && b[i + 1] == '*' {
                    *state = Scan::BlockComment(depth + 1);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            Scan::Str => {
                if b[i] == '\\' {
                    i += 2;
                } else if b[i] == '"' {
                    *state = Scan::Code;
                    i += 1;
                } else {
                    i += 1;
                }
            }
            Scan::RawStr(hashes) => {
                if b[i] == '"' {
                    let mut k = 0usize;
                    while k < hashes && i + 1 + k < b.len() && b[i + 1 + k] == '#' {
                        k += 1;
                    }
                    if k == hashes {
                        *state = Scan::Code;
                        i += 1 + hashes;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            Scan::Code => i = scan_code_char(&b, i, state, &mut delta, &mut closed),
        }
    }
    if *state == Scan::LineComment {
        *state = Scan::Code;
    }
    (delta, closed)
}

fn scan_code_char(b: &[char], i: usize, state: &mut Scan, delta: &mut i32, closed: &mut bool) -> usize {
    match b[i] {
        '{' => {
            *delta += 1;
            i + 1
        }
        '}' => {
            *delta -= 1;
            *closed = true;
            i + 1
        }
        '/' if i + 1 < b.len() && b[i + 1] == '/' => {
            *state = Scan::LineComment;
            i + 2
        }
        '/' if i + 1 < b.len() && b[i + 1] == '*' => {
            *state = Scan::BlockComment(1);
            i + 2
        }
        '"' => {
            *state = Scan::Str;
            i + 1
        }
        '\'' => skip_char_or_lifetime(b, i),
        c if is_ident_start(c) => {
            let start = i;
            let mut j = i;
            while j < b.len() && is_ident_continue(b[j]) {
                j += 1;
            }
            let word: String = b[start..j].iter().collect();
            if matches!(word.as_str(), "r" | "br" | "cr") && j < b.len() && (b[j] == '"' || b[j] == '#') {
                let mut hashes = 0usize;
                let mut k = j;
                while k < b.len() && b[k] == '#' {
                    hashes += 1;
                    k += 1;
                }
                if k < b.len() && b[k] == '"' {
                    *state = Scan::RawStr(hashes);
                    return k + 1;
                }
            }
            j
        }
        _ => i + 1,
    }
}

/// Delete every `#[cfg(test)]` / `mod tests` block from `src`, counting braces in code
/// only. `file` labels the text in the error message.
///
/// Returns `Err(UnterminatedTestBlock)` when a block's end is never reached, rather than
/// deleting the remainder of the file.
pub fn strip_test_blocks(src: &str, file: &str) -> Result<String, UnterminatedTestBlock> {
    let mut out = String::new();
    let mut depth = 0i32;
    let mut in_test_mod = false;
    let mut opened_at = 0usize;
    let mut state = Scan::Code;
    for (idx, line) in src.lines().enumerate() {
        let code_at_line_start = state == Scan::Code;
        let trimmed = line.trim();
        if !in_test_mod
            && code_at_line_start
            && (trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("mod tests"))
        {
            in_test_mod = true;
            depth = 0;
            opened_at = idx + 1;
        }
        let (delta, closed) = scan_line(line, &mut state);
        if in_test_mod {
            depth += delta;
            if depth <= 0 && closed {
                in_test_mod = false;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if in_test_mod {
        return Err(UnterminatedTestBlock { file: file.to_string(), line: opened_at });
    }
    Ok(out)
}
