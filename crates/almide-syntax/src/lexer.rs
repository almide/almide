/// Almide lexer: Source text → Token stream.
///
/// Input:    &str (source code)
/// Output:   Vec<Token> (with line/col positions)
/// Owns:     character classification, string interpolation detection, keyword resolution
/// Does NOT: error recovery, syntax structure, semantic meaning
///
/// Principles:
/// 1. Single pass, no backtracking
/// 2. String interpolation handled inline
/// 3. Keywords resolved after identifier scan

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenType {
    Int, Float, String, InterpolatedString,
    Ident, TypeName,
    Module, Import, Type, Protocol, For, In, Fn, Let, Var, Mut,
    If, Then, Else, Match, Ok, Err, Some, None, Todo,
    True, False, Not, And, Or,
    Pub, Effect, Test,
    Guard, Break, Continue, While, Local, Mod, Fan,
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    LAngle, RAngle,
    Comma, Dot, Colon, Semicolon,
    Arrow,
    FatArrow,
    Eq,
    EqEq,
    Bang,
    BangEq,
    LtEq,
    GtEq,
    Plus, Minus, Star, Slash, Percent,
    PlusPlus,
    Pipe,
    PipeArrow,
    ComposeArrow,
    Caret,
    AmpAmp,
    PipePipe,
    Underscore,
    Question,
    QuestionDot,
    QuestionQuestion,
    DotDot,
    DotDotEq,
    DotDotDot,
    DotDotLt,
    At,
    Comment, Newline, EOF,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub token_type: TokenType,
    pub value: std::string::String,
    pub line: usize,
    pub col: usize,
    pub end_col: usize,
    /// The token's VERBATIM source text, delimiters included, for tokens whose
    /// `value` is a DECODED form — the string family (`"…"`, `'…'`, `r"…"`,
    /// `"""…"""`). `None` everywhere else, where `value` already is the source
    /// text (identifiers, numbers, operators).
    ///
    /// Two consumers need the spelling, not the value: `almide fmt`, which must
    /// reprint `"\u{3042}"` as written instead of collapsing it to `あ` (#1263),
    /// and the escape validator below, which cannot tell an escape that the
    /// decoder rejected from text that was never an escape once the value has
    /// been built (#1264).
    pub raw: Option<std::string::String>,
}

pub struct Lexer;

impl Lexer {
    pub fn tokenize(src: &str) -> Vec<Token> {
        almide_base::profile::note_source(src);
        let _phase = almide_base::profile::phase_scope(almide_base::profile::Phase::Lex);
        let mut tokens = Vec::with_capacity(src.len() / 4 + 1);
        let src = src.strip_prefix('\u{feff}').unwrap_or(src);
        let normalized;
        let src = if src.contains('\r') {
            normalized = src.replace("\r\n", "\n").replace('\r', "\n");
            &normalized
        } else {
            src
        };
        let chars: Vec<char> = src.chars().collect();
        let mut cur = Cursor { pos: 0, line: 1, col: 1 };
        while cur.pos < chars.len() {
            if lex_trivia(&chars, &mut cur, &mut tokens) { continue; }
            if lex_string_or_number(&chars, &mut cur, &mut tokens) { continue; }
            if lex_word(&chars, &mut cur, &mut tokens) { continue; }
            let (tok, len) = lex_operator(&chars, cur.pos, cur.line, cur.col);
            tokens.push(tok);
            cur.pos += len; cur.col += len;
        }

        tokens.push(Token { token_type: TokenType::EOF, value: String::new(), line: cur.line, col: cur.col, end_col: cur.col, raw: None });
        tokens
    }
}

struct Cursor { pos: usize, line: usize, col: usize }

fn lex_trivia(chars: &[char], cur: &mut Cursor, tokens: &mut Vec<Token>) -> bool {
    let ch = chars[cur.pos];
    if ch == ' ' || ch == '\t' || ch == '\r' {
        cur.pos += 1; cur.col += 1;
        return true;
    }
    if ch == '\n' {
        tokens.push(Token { token_type: TokenType::Newline, value: String::new(), line: cur.line, col: cur.col, end_col: cur.col + 1, raw: None });
        cur.pos += 1; cur.line += 1; cur.col = 1;
        return true;
    }
    let shebang = cur.pos == 0 && ch == '#' && peek(chars, 1) == Some('!');
    if shebang || (ch == '/' && peek(chars, cur.pos + 1) == Some('/')) {
        let (tok, new_pos) = lex_line_comment(chars, cur.pos, cur.line, cur.col);
        cur.col += new_pos - cur.pos;
        cur.pos = new_pos;
        tokens.push(tok);
        return true;
    }
    if ch == '/' && peek(chars, cur.pos + 1) == Some('*') {
        let start = cur.pos;
        let (start_line, start_col) = (cur.line, cur.col);
        let (p, l, c) = skip_block_comment(chars, cur.pos, cur.line, cur.col);
        let text: String = chars[start..p].iter().collect();
        tokens.push(Token {
            token_type: TokenType::Comment,
            value: text,
            line: start_line,
            col: start_col,
            end_col: c,
            raw: None,
        });
        cur.pos = p; cur.line = l; cur.col = c;
        return true;
    }
    false
}

fn lex_string_or_number(chars: &[char], cur: &mut Cursor, tokens: &mut Vec<Token>) -> bool {
    let ch = chars[cur.pos];
    let string_lexer = if ch == 'r' && peek(chars, cur.pos + 1) == Some('"') {
        Some(lex_raw_string as fn(&[char], usize, usize, usize) -> (Token, usize, usize, usize))
    } else if ch == '"' {
        Some(lex_string as fn(&[char], usize, usize, usize) -> (Token, usize, usize, usize))
    } else if ch == '\'' {
        Some(lex_single_quote_string as fn(&[char], usize, usize, usize) -> (Token, usize, usize, usize))
    } else {
        Option::None
    };
    if let Some(lexer) = string_lexer {
        let (tok, new_pos, new_line, new_col) = lexer(chars, cur.pos, cur.line, cur.col);
        tokens.push(tok);
        cur.pos = new_pos; cur.line = new_line; cur.col = new_col;
        return true;
    }
    if ch.is_ascii_digit() {
        let (tok, new_pos) = lex_number(chars, cur.pos, cur.line, cur.col);
        cur.col += new_pos - cur.pos;
        cur.pos = new_pos;
        tokens.push(tok);
        return true;
    }
    false
}

fn lex_word(chars: &[char], cur: &mut Cursor, tokens: &mut Vec<Token>) -> bool {
    let ch = chars[cur.pos];
    let is_backtick = ch == '`';
    let is_ident_start = is_ident_start_char(ch)
        || (ch == '_' && cur.pos + 1 < chars.len() && is_ident_continue_char(chars[cur.pos + 1]));
    if !is_backtick && !is_ident_start {
        return false;
    }
    let (tok, new_pos) = if is_backtick {
        match lex_backtick_ident(chars, cur.pos, cur.line, cur.col) {
            Some(pair) => pair,
            None => return false,
        }
    } else {
        lex_ident(chars, cur.pos, cur.line, cur.col)
    };
    cur.col += new_pos - cur.pos;
    cur.pos = new_pos;
    tokens.push(tok);
    true
}

fn lex_line_comment(chars: &[char], start: usize, line: usize, col: usize) -> (Token, usize) {
    let mut pos = start;
    while pos < chars.len() && chars[pos] != '\n' { pos += 1; }
    let text: String = chars[start..pos].iter().collect();
    let end_col = col + (pos - start);
    (Token { token_type: TokenType::Comment, value: text, line, col, end_col, raw: None }, pos)
}

fn skip_block_comment(chars: &[char], start: usize, line: usize, col: usize) -> (usize, usize, usize) {
    let mut pos = start + 2;
    let mut ln = line;
    let mut cl = col + 2;
    let mut depth = 1;

    while pos < chars.len() && depth > 0 {
        if chars[pos] == '/' && peek(chars, pos + 1) == Some('*') {
            depth += 1; pos += 2; cl += 2;
        } else if chars[pos] == '*' && peek(chars, pos + 1) == Some('/') {
            depth -= 1; pos += 2; cl += 2;
        } else if chars[pos] == '\n' {
            ln += 1; cl = 1; pos += 1;
        } else {
            cl += 1; pos += 1;
        }
    }

    (pos, ln, cl)
}

fn lex_raw_string(chars: &[char], start: usize, line: usize, col: usize) -> (Token, usize, usize, usize) {
    let mut pos = start + 1;
    let mut ln = line;
    let mut cl = col + 1;

    if peek(chars, pos + 1) == Some('"') && peek(chars, pos + 2) == Some('"') {
        pos += 3; cl += 3;
        let content_start = pos;
        while pos + 2 < chars.len() && !(chars[pos] == '"' && chars[pos + 1] == '"' && chars[pos + 2] == '"') {
            if chars[pos] == '\n' { ln += 1; cl = 1; } else { cl += 1; }
            pos += 1;
        }
        let value: String = chars[content_start..pos].iter().collect();
        if pos + 2 < chars.len() { pos += 3; cl += 3; }
        let raw = Some(chars[start..pos].iter().collect::<String>());
        let tok = Token { token_type: TokenType::String, value, line, col, end_col: cl, raw };
        (tok, pos, ln, cl)
    } else {
        let content_start = pos + 1;
        pos += 1; cl += 1;
        while pos < chars.len() && chars[pos] != '"' {
            if chars[pos] == '\n' { ln += 1; cl = 1; } else { cl += 1; }
            pos += 1;
        }
        let value: String = chars[content_start..pos].iter().collect();
        if pos < chars.len() { pos += 1; cl += 1; }
        let raw = Some(chars[start..pos].iter().collect::<String>());
        let tok = Token { token_type: TokenType::String, value, line, col, end_col: cl, raw };
        (tok, pos, ln, cl)
    }
}

fn advance_line_col(chars: &[char], start: usize, end: usize, line: usize, col: usize) -> (usize, usize) {
    chars[start..end].iter().fold((line, col), |(ln, cl), &c| {
        if c == '\n' { (ln + 1, 1) } else { (ln, cl + 1) }
    })
}

fn lex_string(chars: &[char], start: usize, line: usize, col: usize) -> (Token, usize, usize, usize) {
    if start + 2 < chars.len() && chars[start + 1] == '"' && chars[start + 2] == '"' {
        return lex_heredoc(chars, start, line, col);
    }

    let mut pos = start + 1;
    let mut value = String::new();
    let mut has_interpolation = false;
    let mut pair_starts: Vec<usize> = Vec::new();

    while pos < chars.len() && chars[pos] != '"' {
        pos = lex_string_char(chars, pos, &mut value, &mut has_interpolation, &mut pair_starts);
    }
    if pos < chars.len() { pos += 1; }

    let value = if has_interpolation { value } else { strip_escape_pairs(value, &pair_starts) };
    let tt = if has_interpolation { TokenType::InterpolatedString } else { TokenType::String };
    let (end_line, end_col) = advance_line_col(chars, start, pos, line, col);
    let raw = Some(chars[start..pos].iter().collect::<String>());
    (Token { token_type: tt, value, line, col, end_col, raw }, pos, end_line, end_col)
}

fn lex_single_quote_string(chars: &[char], start: usize, line: usize, col: usize) -> (Token, usize, usize, usize) {
    let mut pos = start + 1;
    let mut value = String::new();

    while pos < chars.len() && chars[pos] != '\'' {
        if chars[pos] == '\\' && pos + 1 < chars.len() {
            if let Some((c, new_pos)) = lex_numeric_escape(chars, pos) {
                value.push(c);
                pos = new_pos;
                continue;
            }
            let next = chars[pos + 1];
            match next {
                '\'' => { value.push('\''); pos += 2; }
                '\\' => { value.push('\\'); pos += 2; }
                'n' => { value.push('\n'); pos += 2; }
                't' => { value.push('\t'); pos += 2; }
                'r' => { value.push('\r'); pos += 2; }
                _ => { value.push(chars[pos]); pos += 1; }
            }
        } else {
            value.push(chars[pos]);
            pos += 1;
        }
    }
    if pos < chars.len() { pos += 1; }

    let (end_line, end_col) = advance_line_col(chars, start, pos, line, col);
    let raw = Some(chars[start..pos].iter().collect::<String>());
    (Token { token_type: TokenType::String, value, line, col, end_col, raw }, pos, end_line, end_col)
}

fn lex_heredoc(chars: &[char], start: usize, line: usize, col: usize) -> (Token, usize, usize, usize) {
    let mut pos = start + 3;
    let mut body = String::new();
    let mut has_interpolation = false;
    let mut pair_starts: Vec<usize> = Vec::new();

    while pos + 2 < chars.len() && !(chars[pos] == '"' && chars[pos + 1] == '"' && chars[pos + 2] == '"') {
        pos = lex_string_char(chars, pos, &mut body, &mut has_interpolation, &mut pair_starts);
    }
    if pos + 2 < chars.len() {
        pos += 3;
    }
    let (cur_line, cur_col) = advance_line_col(chars, start, pos, line, col);

    let body = if has_interpolation { body } else { strip_escape_pairs(body, &pair_starts) };
    let value = strip_heredoc_indent(&body);
    let tt = if has_interpolation { TokenType::InterpolatedString } else { TokenType::String };
    let raw = Some(chars[start..pos].iter().collect::<String>());
    (Token { token_type: tt, value, line, col, end_col: cur_col, raw }, pos, cur_line, cur_col)
}

fn lex_string_char(chars: &[char], pos: usize, buf: &mut String, has_interpolation: &mut bool, pair_starts: &mut Vec<usize>) -> usize {
    if chars[pos] == '\\' && pos + 1 < chars.len() {
        lex_escape(chars, pos, buf, pair_starts)
    } else if chars[pos] == '$' && pos + 1 < chars.len() && chars[pos + 1] == '{' {
        *has_interpolation = true;
        lex_interpolation(chars, pos, buf)
    } else {
        buf.push(chars[pos]);
        pos + 1
    }
}

fn lex_escape(chars: &[char], pos: usize, buf: &mut String, pair_starts: &mut Vec<usize>) -> usize {
    if let Some((c, new_pos)) = lex_numeric_escape(chars, pos) {
        buf.push(c);
        return new_pos;
    }
    match chars[pos + 1] {
        'n' => { buf.push('\n'); pos + 2 }
        't' => { buf.push('\t'); pos + 2 }
        'r' => { buf.push('\r'); pos + 2 }
        '\\' => { pair_starts.push(buf.len()); buf.push('\\'); buf.push('\\'); pos + 2 }
        '"' => { buf.push('"'); pos + 2 }
        '$' => { pair_starts.push(buf.len()); buf.push('\\'); buf.push('$'); pos + 2 }
        other => { buf.push('\\'); buf.push(other); pos + 2 }
    }
}

/// Why an escape was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeIssueKind {
    /// The character after `\` starts no escape this literal form defines.
    Unknown,
    /// `\u{...}` parsed, but the codepoint is not a Unicode scalar value
    /// (above U+10FFFF, or in the UTF-16 surrogate range D800..DFFF).
    OutOfRange,
}

/// One rejected escape, located relative to the literal's opening delimiter.
#[derive(Debug, Clone)]
pub struct EscapeIssue {
    pub kind: EscapeIssueKind,
    /// The offending source text, e.g. `\q` or `\u{110000}`.
    pub text: std::string::String,
    /// Newlines between the literal's first character and the escape.
    pub line_offset: usize,
    /// Characters since the last newline (from the literal's first character
    /// when `line_offset == 0`).
    pub col_offset: usize,
}

const DQUOTE_ESCAPES: &[char] = &['n', 't', 'r', '\\', '"', '$'];
const SQUOTE_ESCAPES: &[char] = &['n', 't', 'r', '\\', '\''];

/// Every escape in `raw` (a string token's VERBATIM source text, delimiters
/// included) that the decoder declined. Raw strings (`r"…"`, `r"""…"""`) have
/// no escape layer at all and yield nothing.
pub fn validate_literal_escapes(raw: &str) -> Vec<EscapeIssue> {
    let chars: Vec<char> = raw.chars().collect();
    let mut issues = Vec::new();
    scan_literal_escapes(&chars, &mut issues, 0, 0);
    issues
}

/// True for a character E101 refuses raw in a source file.
pub fn is_hidden_source_char(ch: char) -> bool {
    !matches!(ch, '\t' | '\n' | '\r') && almide_base::err_text::almide_rt_errtext_is_escaped(ch)
}

/// How E101 names a refused character: the Unicode name of a bidi control,
/// else the class the C-418 table row it falls in belongs to.
pub fn hidden_char_name(ch: char) -> &'static str {
    if let Some(name) = bidi_control_name(ch) {
        return name;
    }
    match ch as u32 {
        0x2028 => "LINE SEPARATOR",
        0x2029 => "PARAGRAPH SEPARATOR",
        0xE0000..=0xE007F => "TAG CHARACTER (invisible)",
        0x00..=0x1F | 0x7F..=0x9F => "CONTROL CHARACTER",
        _ => "FORMAT CHARACTER (invisible)",
    }
}

/// The Unicode name of a bidirectional control character, or `None` when `ch`
/// is not one of the nine E101 refuses.
pub fn bidi_control_name(ch: char) -> Option<&'static str> {
    Some(match ch {
        '\u{202A}' => "LEFT-TO-RIGHT EMBEDDING",
        '\u{202B}' => "RIGHT-TO-LEFT EMBEDDING",
        '\u{202C}' => "POP DIRECTIONAL FORMATTING",
        '\u{202D}' => "LEFT-TO-RIGHT OVERRIDE",
        '\u{202E}' => "RIGHT-TO-LEFT OVERRIDE",
        '\u{2066}' => "LEFT-TO-RIGHT ISOLATE",
        '\u{2067}' => "RIGHT-TO-LEFT ISOLATE",
        '\u{2068}' => "FIRST STRONG ISOLATE",
        '\u{2069}' => "POP DIRECTIONAL ISOLATE",
        _ => return None,
    })
}

/// One raw E101 character found in a token's verbatim text,
/// located the way `EscapeIssue` is: `line_offset` newlines past the token's
/// first character, `col_offset` characters past the token's first character
/// (line 0) or past the last newline (later lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiddenChar {
    pub ch: char,
    pub line_offset: usize,
    pub col_offset: usize,
}

/// Every raw E101 character in `text`.
pub fn find_hidden_chars(text: &str) -> Vec<HiddenChar> {
    if text.bytes().all(|b| matches!(b, 0x20..=0x7e | b'\t' | b'\n' | b'\r')) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let (mut line, mut col) = (0, 0);
    for ch in text.chars() {
        if ch == '\n' {
            line += 1;
            col = 0;
            continue;
        }
        if is_hidden_source_char(ch) {
            found.push(HiddenChar { ch, line_offset: line, col_offset: col });
        }
        col += 1;
    }
    found
}

fn scan_literal_escapes(chars: &[char], issues: &mut Vec<EscapeIssue>, base_line: usize, base_col: usize) {
    if chars.first() == Some(&'r') {
        return;
    }
    let (body_start, valid, interpolating) = match chars.first() {
        Some('"') if chars.len() >= 3 && chars[1] == '"' && chars[2] == '"' => (3, DQUOTE_ESCAPES, true),
        Some('"') => (1, DQUOTE_ESCAPES, true),
        Some('\'') => (1, SQUOTE_ESCAPES, false),
        _ => return,
    };
    let mut pos = body_start;
    let mut line = base_line;
    let mut col = base_col + body_start;
    while pos < chars.len() {
        let ch = chars[pos];
        if ch == '\n' {
            line += 1;
            col = 0;
            pos += 1;
            continue;
        }
        if interpolating && ch == '$' && chars.get(pos + 1) == Some(&'{') {
            let (new_pos, new_line, new_col) = skip_interpolation_for_validation(chars, pos, line, col, issues);
            pos = new_pos;
            line = new_line;
            col = new_col;
            continue;
        }
        if ch != '\\' || pos + 1 >= chars.len() {
            pos += 1;
            col += 1;
            continue;
        }
        let (end, issue) = classify_escape(chars, pos, valid);
        if let Some(kind) = issue {
            issues.push(EscapeIssue {
                kind,
                text: chars[pos..end.min(chars.len())].iter().collect(),
                line_offset: line,
                col_offset: col,
            });
        }
        col += end.min(chars.len()) - pos;
        pos = end;
    }
}

fn classify_escape(chars: &[char], pos: usize, valid: &[char]) -> (usize, Option<EscapeIssueKind>) {
    let next = chars[pos + 1];
    if next == 'x' || next == 'u' {
        if let Some((_, new_pos)) = lex_numeric_escape(chars, pos) {
            return (new_pos, None);
        }
        let (end, out_of_range) = numeric_escape_extent(chars, pos);
        let kind = if out_of_range { EscapeIssueKind::OutOfRange } else { EscapeIssueKind::Unknown };
        return (end, Some(kind));
    }
    if valid.contains(&next) {
        return (pos + 2, None);
    }
    (pos + 2, Some(EscapeIssueKind::Unknown))
}

fn numeric_escape_extent(chars: &[char], pos: usize) -> (usize, bool) {
    if chars[pos + 1] == 'x' {
        return ((pos + 4).min(chars.len()), false);
    }
    if chars.get(pos + 2) != Some(&'{') {
        return (pos + 2, false);
    }
    let mut i = pos + 3;
    let mut code: u32 = 0;
    let mut digits = 0usize;
    let mut hex_only = true;
    while let Some(&c) = chars.get(i) {
        if c == '}' { break; }
        match c.to_digit(16) {
            Some(d) => code = code.saturating_mul(16).saturating_add(d),
            None => hex_only = false,
        }
        digits += 1;
        i += 1;
        if digits > 8 { break; }
    }
    let closed = chars.get(i) == Some(&'}');
    let end = if closed { i + 1 } else { i };
    let out_of_range = closed && hex_only && digits > 0 && digits <= 6;
    (end, out_of_range)
}

fn skip_interpolation_for_validation(
    chars: &[char],
    start: usize,
    mut line: usize,
    mut col: usize,
    issues: &mut Vec<EscapeIssue>,
) -> (usize, usize, usize) {
    let mut pos = start + 2;
    col += 2;
    let mut depth = 1usize;
    while pos < chars.len() && depth > 0 {
        let c = chars[pos];
        if c == '\\' && pos + 1 < chars.len() {
            col += 2;
            pos += 2;
            continue;
        }
        if c == '"' || c == '\'' {
            let mut sink = String::new();
            let end = scan_nested_string_literal(chars, pos, &mut sink);
            scan_literal_escapes(&chars[pos..end], issues, line, col);
            for &ch in &chars[pos..end] {
                if ch == '\n' { line += 1; col = 0; } else { col += 1; }
            }
            pos = end;
            continue;
        }
        if c == '{' { depth += 1; }
        if c == '}' { depth -= 1; }
        if c == '\n' { line += 1; col = 0; } else { col += 1; }
        pos += 1;
    }
    (pos, line, col)
}

fn strip_escape_pairs(value: String, pair_starts: &[usize]) -> String {
    if pair_starts.is_empty() { return value; }
    let mut out = String::with_capacity(value.len());
    let mut next = 0;
    for (i, ch) in value.char_indices() {
        if next < pair_starts.len() && pair_starts[next] == i {
            next += 1;
            continue;
        }
        out.push(ch);
    }
    out
}

fn lex_numeric_escape(chars: &[char], pos: usize) -> Option<(char, usize)> {
    match chars.get(pos + 1)? {
        'x' => {
            let hi = chars.get(pos + 2)?.to_digit(16)?;
            let lo = chars.get(pos + 3)?.to_digit(16)?;
            char::from_u32(hi * 16 + lo).map(|c| (c, pos + 4))
        }
        'u' => {
            if *chars.get(pos + 2)? != '{' {
                return None;
            }
            let mut i = pos + 3;
            let mut code: u32 = 0;
            let mut digits = 0;
            while let Some(&c) = chars.get(i) {
                if c == '}' {
                    break;
                }
                code = code.checked_mul(16)?.checked_add(c.to_digit(16)?)?;
                digits += 1;
                if digits > 6 {
                    return None;
                }
                i += 1;
            }
            if digits == 0 || chars.get(i) != Some(&'}') {
                return None;
            }
            char::from_u32(code).map(|c| (c, i + 1))
        }
        _ => None,
    }
}

fn lex_interpolation(chars: &[char], start: usize, buf: &mut String) -> usize {
    buf.push('$');
    buf.push('{');
    let mut pos = start + 2;
    let mut depth = 1;
    while pos < chars.len() && depth > 0 {
        let c = chars[pos];
        if c == '\\' && chars.get(pos + 1) == Some(&'"') {
            pos = scan_habit_quoted_literal(chars, pos, buf);
            continue;
        }
        if c == '"' || c == '\'' {
            pos = scan_nested_string_literal(chars, pos, buf);
            continue;
        }
        if c == '{' { depth += 1; }
        if c == '}' { depth -= 1; }
        if depth > 0 { buf.push(c); }
        pos += 1;
    }
    buf.push('}');
    pos
}

fn scan_habit_quoted_literal(chars: &[char], pos: usize, buf: &mut String) -> usize {
    buf.push('"');
    let mut pos = pos + 2;
    while pos < chars.len() {
        if chars[pos] == '\\' && chars.get(pos + 1) == Some(&'"') {
            buf.push('"');
            return pos + 2;
        }
        if chars[pos] == '"' {
            buf.push('"');
            return pos + 1;
        }
        if chars[pos] == '\\' && pos + 1 < chars.len() {
            buf.push(chars[pos]);
            buf.push(chars[pos + 1]);
            pos += 2;
            continue;
        }
        buf.push(chars[pos]);
        pos += 1;
    }
    pos
}

/// Capture a nested string literal (`"…"` / `'…'`) atomically, escape pairs
/// kept verbatim; `chars[pos]` is the opening delimiter. Pushes the literal
/// (delimiters included) onto `buf` and returns the position after the
/// closing delimiter. Shared by the lexer's interpolation scan above and
/// the parser's `${...}` splitter (`parse_interpolation_expr_part`) — the
/// two scans MUST agree on where a nested literal ends, or the splitter
/// re-introduces the brace-blindness the lexer just fixed (#1073).
pub fn scan_nested_string_literal(chars: &[char], pos: usize, buf: &mut String) -> usize {
    let quote = chars[pos];
    buf.push(quote);
    let mut pos = pos + 1;
    while pos < chars.len() {
        if chars[pos] == '\\' && pos + 1 < chars.len() {
            buf.push(chars[pos]);
            buf.push(chars[pos + 1]);
            pos += 2;
            continue;
        }
        let done = chars[pos] == quote;
        buf.push(chars[pos]);
        pos += 1;
        if done { break; }
    }
    pos
}

fn strip_heredoc_indent(raw: &str) -> String {
    let lines: Vec<&str> = raw.split('\n').collect();
    if lines.is_empty() { return String::new(); }

    let start = if lines[0].trim().is_empty() { 1 } else { 0 };
    let end = if lines.len() > 1 && lines[lines.len() - 1].trim().is_empty() {
        lines.len() - 1
    } else {
        lines.len()
    };

    if start >= end { return String::new(); }

    let content = &lines[start..end];
    let indent = content.iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);

    content.iter()
        .map(|l| {
            let mut cut = indent.min(l.len());
            while cut > 0 && !l.is_char_boundary(cut) {
                cut -= 1;
            }
            &l[cut..]
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn lex_number(chars: &[char], start: usize, line: usize, col: usize) -> (Token, usize) {
    if chars[start] == '0' && start + 1 < chars.len() {
        let radix = match chars[start + 1] {
            'x' | 'X' => Some(16),
            'b' | 'B' => Some(2),
            'o' | 'O' => Some(8),
            _ => None,
        };
        if let Some(radix) = radix {
            if let Some(lexed) = lex_radix_number(chars, start, line, col, radix) {
                return lexed;
            }
        }
    }

    let mut pos = scan_digit_run(chars, start);
    let (tail_pos, is_float) = scan_float_tail(chars, pos);
    pos = tail_pos;

    let raw: String = chars[start..pos].iter().collect();
    let tt = if is_float { TokenType::Float } else { TokenType::Int };
    let end_col = col + (pos - start);
    (Token { token_type: tt, value: raw, line, col, end_col, raw: None }, pos)
}

fn lex_radix_number(
    chars: &[char],
    start: usize,
    line: usize,
    col: usize,
    radix: u32,
) -> Option<(Token, usize)> {
    let mut pos = start + 2;
    let mut digits = 0usize;
    while pos < chars.len() && (chars[pos].is_digit(radix) || chars[pos] == '_') {
        if chars[pos] != '_' {
            digits += 1;
        }
        pos += 1;
    }
    if digits == 0 {
        return None;
    }
    let raw: String = chars[start..pos].iter().collect();
    let end_col = col + (pos - start);
    Some((Token { token_type: TokenType::Int, value: raw, line, col, end_col, raw: None }, pos))
}

fn scan_float_tail(chars: &[char], mut pos: usize) -> (usize, bool) {
    let mut is_float = false;
    if pos < chars.len() && chars[pos] == '.' && pos + 1 < chars.len() && chars[pos + 1].is_ascii_digit() {
        is_float = true;
        pos = scan_digit_run(chars, pos + 1);
    }
    if pos < chars.len() && (chars[pos] == 'e' || chars[pos] == 'E') {
        is_float = true;
        pos += 1;
        if pos < chars.len() && (chars[pos] == '+' || chars[pos] == '-') { pos += 1; }
        while pos < chars.len() && chars[pos].is_ascii_digit() { pos += 1; }
    }
    (pos, is_float)
}

fn scan_digit_run(chars: &[char], mut pos: usize) -> usize {
    while pos < chars.len() && (chars[pos].is_ascii_digit() || chars[pos] == '_') { pos += 1; }
    pos
}

/// Identifier characters follow UAX #31 Default Identifiers (#1456) — the
/// rule Rust (RFC 2457), Python (PEP 3131) and ECMAScript use: a name starts
/// with an XID_Start character (or `_`, handled by the caller) and continues
/// with XID_Continue characters.
///
/// One restriction on top: a character whose COMPATIBILITY decomposition
/// differs from its canonical one (full-width Latin and digits, ligatures,
/// circled and super/subscript forms — the NFKC-only differences) is not an
/// identifier character. It lexes as `Unknown`, so the copy-paste diagnostic
/// keeps naming `ａ` (U+FF41) instead of `ａｂｃ` silently becoming a second
/// name beside `abc`. Python folds those with NFKC; Almide refuses them, and
/// folds only canonical differences (see `normalize_ident`).
pub fn is_ident_start_char(c: char) -> bool {
    c.is_ascii_alphabetic() || (!c.is_ascii() && unicode_ident::is_xid_start(c) && compat_stable(c))
}

/// Continuation counterpart of [`is_ident_start_char`].
pub fn is_ident_continue_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && unicode_ident::is_xid_continue(c) && compat_stable(c))
}

fn compat_stable(c: char) -> bool {
    use unicode_normalization::UnicodeNormalization;
    std::iter::once(c).nfkd().eq(std::iter::once(c).nfd())
}

fn normalize_ident(raw: &[char]) -> String {
    if raw.iter().all(|c| c.is_ascii()) {
        return raw.iter().collect();
    }
    use unicode_normalization::UnicodeNormalization;
    raw.iter().copied().nfc().collect()
}

fn name_token_type(value: &str) -> TokenType {
    if value.chars().next().is_some_and(|c| c.is_uppercase()) { TokenType::TypeName } else { TokenType::Ident }
}

fn lex_ident(chars: &[char], start: usize, line: usize, col: usize) -> (Token, usize) {
    let mut pos = start;
    while pos < chars.len() && is_ident_continue_char(chars[pos]) { pos += 1; }

    let value = normalize_ident(&chars[start..pos]);

    let token_type = keyword(&value).unwrap_or_else(|| name_token_type(&value));

    let end_col = col + (pos - start);
    (Token { token_type, value, line, col, end_col, raw: None }, pos)
}

fn lex_backtick_ident(chars: &[char], start: usize, line: usize, col: usize) -> Option<(Token, usize)> {
    let mut pos = start + 1;
    let ident_start = pos;
    while pos < chars.len() && is_ident_continue_char(chars[pos]) {
        pos += 1;
    }
    if pos == ident_start {
        return None;
    }
    let value = normalize_ident(&chars[ident_start..pos]);
    if pos < chars.len() && chars[pos] == '`' {
        pos += 1;
    }
    let token_type = name_token_type(&value);
    let end_col = col + (pos - start);
    Some((Token { token_type, value, line, col, end_col, raw: None }, pos))
}

const KEYWORDS: &[(&str, TokenType)] = &[
    ("module", TokenType::Module), ("import", TokenType::Import),
    ("type", TokenType::Type), ("protocol", TokenType::Protocol),
    ("for", TokenType::For), ("in", TokenType::In), ("fn", TokenType::Fn),
    ("let", TokenType::Let), ("var", TokenType::Var), ("mut", TokenType::Mut),
    ("if", TokenType::If), ("then", TokenType::Then),
    ("else", TokenType::Else), ("match", TokenType::Match),
    ("ok", TokenType::Ok), ("Ok", TokenType::Ok),
    ("err", TokenType::Err), ("Err", TokenType::Err),
    ("some", TokenType::Some), ("Some", TokenType::Some),
    ("none", TokenType::None), ("None", TokenType::None),
    ("todo", TokenType::Todo),
    ("true", TokenType::True), ("false", TokenType::False),
    ("not", TokenType::Not), ("and", TokenType::And),
    ("or", TokenType::Or),
    ("pub", TokenType::Pub), ("effect", TokenType::Effect),
    ("test", TokenType::Test),
    ("guard", TokenType::Guard), ("break", TokenType::Break),
    ("continue", TokenType::Continue), ("while", TokenType::While),
    ("local", TokenType::Local), ("mod", TokenType::Mod),
    ("fan", TokenType::Fan),
];

fn keyword(s: &str) -> Option<TokenType> {
    KEYWORDS.iter().find(|(k, _)| *k == s).map(|(_, t)| *t)
}

/// The token `s` lexes as when it is a keyword spelling (None for a name).
/// A printer that writes a name spelled like this must backtick it (#4948).
pub fn keyword_token(s: &str) -> Option<TokenType> {
    keyword(s)
}

/// Every keyword spelling, in table order — the set a name printer escapes.
pub fn keyword_spellings() -> impl Iterator<Item = &'static str> {
    KEYWORDS.iter().map(|(k, _)| *k)
}

const OPERATORS: &[(&str, TokenType, &str)] = &[
    ("..=", TokenType::DotDotEq, "..="), ("...", TokenType::DotDotDot, "..."),
    ("..<", TokenType::DotDotLt, "..<"),
    ("->", TokenType::Arrow, "->"), ("=>", TokenType::FatArrow, "=>"),
    ("==", TokenType::EqEq, "=="), ("!=", TokenType::BangEq, "!="),
    ("<=", TokenType::LtEq, "<="), (">>", TokenType::ComposeArrow, ">>"),
    (">=", TokenType::GtEq, ">="), ("++", TokenType::PlusPlus, "++"),
    ("|>", TokenType::PipeArrow, "|>"), ("&&", TokenType::AmpAmp, "&&"),
    ("||", TokenType::PipePipe, "||"), ("??", TokenType::QuestionQuestion, "??"),
    ("?.", TokenType::QuestionDot, "?."), ("..", TokenType::DotDot, ".."),
    ("**", TokenType::Caret, "^"),
    ("(", TokenType::LParen, "("), (")", TokenType::RParen, ")"),
    ("{", TokenType::LBrace, "{"), ("}", TokenType::RBrace, "}"),
    ("[", TokenType::LBracket, "["), ("]", TokenType::RBracket, "]"),
    (",", TokenType::Comma, ","), (".", TokenType::Dot, "."),
    (":", TokenType::Colon, ":"), (";", TokenType::Semicolon, ";"),
    ("=", TokenType::Eq, "="), ("!", TokenType::Bang, "!"),
    ("<", TokenType::LAngle, "<"), (">", TokenType::RAngle, ">"),
    ("+", TokenType::Plus, "+"), ("-", TokenType::Minus, "-"),
    ("*", TokenType::Star, "*"), ("/", TokenType::Slash, "/"),
    ("%", TokenType::Percent, "%"), ("|", TokenType::Pipe, "|"),
    ("^", TokenType::Caret, "^"), ("?", TokenType::Question, "?"),
    ("_", TokenType::Underscore, "_"), ("@", TokenType::At, "@"),
];

fn lex_operator(chars: &[char], pos: usize, line: usize, col: usize) -> (Token, usize) {
    for (pat, tt, val) in OPERATORS {
        let len = pat.len();
        if chars[pos..].len() >= len && pat.chars().zip(&chars[pos..]).all(|(p, &c)| p == c) {
            let tok = Token { token_type: *tt, value: (*val).to_string(), line, col, end_col: col + len, raw: None };
            return (tok, len);
        }
    }
    (Token { token_type: TokenType::Unknown, value: chars[pos].to_string(), line, col, end_col: col + 1, raw: None }, 1)
}

fn peek(chars: &[char], pos: usize) -> Option<char> {
    chars.get(pos).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bidi_controls_found_raw_and_escape_still_decodes() {
        for c in ['\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}'] {
            assert!(bidi_control_name(c).is_some(), "U+{:04X}", c as u32);
        }
        assert_eq!(bidi_control_name('\u{200F}'), None);
        let found = find_hidden_chars("ab\u{202E}\ncd\u{2066}");
        assert_eq!(
            found,
            vec![
                HiddenChar { ch: '\u{202E}', line_offset: 0, col_offset: 2 },
                HiddenChar { ch: '\u{2066}', line_offset: 1, col_offset: 2 },
            ]
        );
        assert!(find_hidden_chars("\"a\\u{202E}b\"").is_empty());
        assert_eq!(lex_string_value("let x = \"a\\u{202E}b\"\n"), "a\u{202E}b");
    }

    #[test]
    fn hidden_characters_beyond_bidi_are_found_raw() {
        for c in ['\u{2028}', '\u{2029}', '\u{200B}', '\u{200D}', '\u{2060}', '\u{FEFF}', '\u{AD}', '\u{E0001}', '\u{E0049}', '\u{E007F}', '\u{1B}', '\u{7F}', '\u{85}'] {
            assert!(is_hidden_source_char(c), "U+{:04X}", c as u32);
        }
        for c in ['\t', '\n', '\r', ' ', 'a', '\u{A0}', '\u{301}', '\u{E0080}', '日', '🎉'] {
            assert!(!is_hidden_source_char(c), "U+{:04X}", c as u32);
        }
        assert_eq!(hidden_char_name('\u{2028}'), "LINE SEPARATOR");
        assert_eq!(hidden_char_name('\u{E0049}'), "TAG CHARACTER (invisible)");
        assert_eq!(hidden_char_name('\u{200B}'), "FORMAT CHARACTER (invisible)");
        assert_eq!(hidden_char_name('\u{202E}'), "RIGHT-TO-LEFT OVERRIDE");
        assert_eq!(find_hidden_chars("a\u{E0049}\u{E0047}").len(), 2);
    }

    #[test]
    fn malformed_backtick_escape_never_yields_an_empty_ident() {
        for src in ["let `ａｂ` = 1", "let `` = 1", "let `"] {
            let tokens = Lexer::tokenize(src);
            assert!(
                !tokens.iter().any(|t| {
                    matches!(t.token_type, TokenType::Ident | TokenType::TypeName)
                        && t.value.is_empty()
                }),
                "empty-named identifier token minted for {src:?}: {:?}",
                tokens.iter().map(|t| (t.token_type, &t.value)).collect::<Vec<_>>()
            );
            assert!(
                tokens.iter().any(|t| t.token_type == TokenType::Unknown && t.value == "`"),
                "malformed escape should surface the backtick as Unknown for {src:?}"
            );
        }
    }

    #[test]
    fn well_formed_backtick_escape_still_lexes_as_a_name() {
        let tokens = Lexer::tokenize("let `type` = 1");
        let t = tokens
            .iter()
            .find(|t| t.value == "type")
            .expect("`type` should lex to a name token");
        assert_eq!(t.token_type, TokenType::Ident, "backtick escape defeats keyword-ness");
        let tokens = Lexer::tokenize("let `Protocol` = 1");
        let t = tokens.iter().find(|t| t.value == "Protocol").expect("escaped TypeName");
        assert_eq!(t.token_type, TokenType::TypeName);
    }

    #[test]
    fn heredoc_multibyte_whitespace_line_does_not_panic() {
        let src = "let x = \"\"\"\n a\n\u{3000}\n  \"\"\"\n";
        let tokens = Lexer::tokenize(src);
        let s = tokens
            .iter()
            .find(|t| t.token_type == TokenType::String)
            .expect("heredoc should lex to a String token");
        assert_eq!(s.value, "a\n\u{3000}");
    }

    #[test]
    fn heredoc_ascii_dedent_still_works() {
        let src = "let x = \"\"\"\n    one\n    two\n    \"\"\"\n";
        let tokens = Lexer::tokenize(src);
        let s = tokens
            .iter()
            .find(|t| t.token_type == TokenType::String)
            .expect("heredoc should lex to a String token");
        assert_eq!(s.value, "one\ntwo");
    }

    fn lex_string_value(src: &str) -> String {
        Lexer::tokenize(src)
            .into_iter()
            .find(|t| t.token_type == TokenType::String)
            .expect("expected a String token")
            .value
    }

    #[test]
    fn numeric_and_unicode_escapes_decode() {
        assert_eq!(lex_string_value("let x = \"\\x1b\"\n"), "\u{1b}");
        assert_eq!(lex_string_value("let x = \"\\u{41}\"\n"), "A");
        assert_eq!(lex_string_value("let x = \"\\u{3042}\"\n"), "\u{3042}");
        assert_eq!(lex_string_value("let x = \"\\u{1f600}\"\n"), "\u{1f600}");
        assert_eq!(lex_string_value("let x = \"a\\x1bb\\n\"\n"), "a\u{1b}b\n");
        assert_eq!(lex_string_value("let x = '\\x1b'\n"), "\u{1b}");
        assert_eq!(lex_string_value("let x = '\\u{41}'\n"), "A");
    }

    fn lex_kinds_and_values(src: &str) -> Vec<(TokenType, String)> {
        Lexer::tokenize(src)
            .into_iter()
            .filter(|t| matches!(t.token_type, TokenType::Int | TokenType::Ident))
            .map(|t| (t.token_type, t.value))
            .collect()
    }

    #[test]
    fn radix_prefixed_int_literals_lex() {
        for src in ["let a = 0xFF\n", "let a = 0Xff\n", "let a = 0b1010\n",
                    "let a = 0B10_10\n", "let a = 0o17\n", "let a = 0O1_7\n"] {
            let toks = lex_kinds_and_values(src);
            assert_eq!(toks.len(), 2, "expected [a, literal] in {src:?}, got {toks:?}");
            assert_eq!(toks[1].0, TokenType::Int, "literal must be a single Int in {src:?}");
            assert!(toks[1].1.starts_with('0'), "raw value keeps the prefix: {toks:?}");
        }
    }

    #[test]
    fn bare_radix_prefix_splits_into_zero_and_identifier() {
        for (src, ident) in [("let a = 0x\n", "x"), ("let a = 0b\n", "b"),
                             ("let a = 0o\n", "o"), ("let a = 0x_\n", "x_"),
                             ("let a = 0xg\n", "xg"), ("let a = 0b2\n", "b2")] {
            let toks = lex_kinds_and_values(src);
            assert_eq!(
                toks[1..],
                [(TokenType::Int, "0".to_string()), (TokenType::Ident, ident.to_string())],
                "in {src:?}"
            );
        }
    }

    #[test]
    fn malformed_numeric_escapes_pass_through() {
        assert_eq!(lex_string_value("let x = \"\\users\"\n"), "\\users");
        assert_eq!(lex_string_value("let x = \"\\xyz\"\n"), "\\xyz");
        assert_eq!(lex_string_value("let x = \"\\u{}\"\n"), "\\u{}");
        assert_eq!(lex_string_value("let x = \"\\u{d800}\"\n"), "\\u{d800}");
    }

    fn issues(raw: &str) -> Vec<(EscapeIssueKind, String)> {
        validate_literal_escapes(raw)
            .into_iter()
            .map(|i| (i.kind, i.text))
            .collect()
    }

    #[test]
    fn every_defined_escape_validates_clean() {
        for raw in [
            r#""a\nb\tc\rd""#,
            r#""back\\slash""#,
            r#""quote\"inside""#,
            r#""dollar\${notahole}""#,
            r#""\x00 \x1b \xFF""#,
            r#""\u{0} \u{3042} \u{10FFFF}""#,
            r#"'sq \n \t \r \\ \' \x41 \u{1F600}'"#,
            "\"\"\"\n  heredoc \\t body\n  \"\"\"",
        ] {
            assert!(issues(raw).is_empty(), "unexpected issue in {raw:?}: {:?}", issues(raw));
        }
    }

    #[test]
    fn unknown_escapes_are_reported_with_their_spelling() {
        assert_eq!(issues(r#""bad:\q""#), vec![(EscapeIssueKind::Unknown, "\\q".to_string())]);
        assert_eq!(issues(r#""\d+""#), vec![(EscapeIssueKind::Unknown, "\\d".to_string())]);
        assert!(issues(r#""\\d+""#).is_empty(), "a doubled backslash is one literal backslash");
        assert_eq!(issues(r#""\0""#), vec![(EscapeIssueKind::Unknown, "\\0".to_string())]);
        assert_eq!(issues(r#"'\$'"#), vec![(EscapeIssueKind::Unknown, "\\$".to_string())]);
        assert_eq!(issues(r#""\'""#), vec![(EscapeIssueKind::Unknown, "\\'".to_string())]);
    }

    #[test]
    fn out_of_range_codepoints_are_their_own_class() {
        assert_eq!(
            issues(r#""\u{110000}""#),
            vec![(EscapeIssueKind::OutOfRange, "\\u{110000}".to_string())]
        );
        assert_eq!(
            issues(r#""\u{D800}""#),
            vec![(EscapeIssueKind::OutOfRange, "\\u{D800}".to_string())]
        );
        assert_eq!(issues(r#""\u{}""#), vec![(EscapeIssueKind::Unknown, "\\u{}".to_string())]);
        assert_eq!(issues(r#""\uABCD""#), vec![(EscapeIssueKind::Unknown, "\\u".to_string())]);
        assert_eq!(issues(r#""\xZZ""#)[0].0, EscapeIssueKind::Unknown);
    }

    #[test]
    fn raw_strings_have_no_escape_layer() {
        assert!(issues(r#"r"\q \d \u{110000}""#).is_empty());
        assert!(issues("r\"\"\"\\q\"\"\"").is_empty());
    }

    #[test]
    fn interpolation_holes_are_code_and_their_nested_literals_are_checked() {
        assert!(issues(r#""a${x + 1}b""#).is_empty());
        assert_eq!(
            issues(r#""${ f("bad\q") }""#),
            vec![(EscapeIssueKind::Unknown, "\\q".to_string())]
        );
    }

    #[test]
    fn issue_position_is_relative_to_the_literal() {
        let found = validate_literal_escapes(r#""ab\q""#);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line_offset, 0);
        assert_eq!(found[0].col_offset, 3);

        let found = validate_literal_escapes("\"\"\"\nok\nbad \\q\n\"\"\"");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line_offset, 2);
        assert_eq!(found[0].col_offset, 4);
    }

    #[test]
    fn multi_line_tokens_advance_the_line_counter() {
        let cases: &[(&str, &str)] = &[
            ("plain string", "\"a\nb\nc\""),
            ("plain string, backslash-newline", "\"a\\\nb\nc\""),
            ("interpolated string", "\"${x}\nb\nc\""),
            ("interpolation hole spanning lines", "\"a${\nx\n}c\""),
            ("single-quote string", "'a\nb\nc'"),
            ("heredoc", "\"\"\"\na\nc\"\"\""),
            ("heredoc, backslash-newline", "\"\"\"\na\\\nc\"\"\""),
            ("heredoc, hole spanning lines", "\"\"\"\n${\nx}c\"\"\""),
            ("raw string", "r\"a\nb\nc\""),
            ("raw heredoc", "r\"\"\"\na\nc\"\"\""),
            ("block comment", "/* a\nb\nc */"),
            ("nested block comment", "/* a /* b\n*/\nc */"),
        ];
        for (kind, lit) in cases {
            let src = format!("let a = {lit} after\nlet zz = 1");
            let newlines = lit.matches('\n').count();
            let last_line_len = lit.rsplit('\n').next().unwrap().chars().count();
            let tokens = Lexer::tokenize(&src);
            let after = tokens.iter().find(|t| t.value == "after")
                .unwrap_or_else(|| panic!("{kind}: no `after` token"));
            assert_eq!((after.line, after.col), (1 + newlines, last_line_len + 2),
                "{kind}: token after the literal on its closing line");
            let zz = tokens.iter().find(|t| t.value == "zz")
                .unwrap_or_else(|| panic!("{kind}: no `zz` token"));
            assert_eq!((zz.line, zz.col), (2 + newlines, 5),
                "{kind}: token on the line after the literal");
        }
    }

    fn words(src: &str) -> Vec<(TokenType, String)> {
        Lexer::tokenize(src)
            .into_iter()
            .filter(|t| !matches!(t.token_type, TokenType::Newline | TokenType::EOF))
            .map(|t| (t.token_type, t.value))
            .collect()
    }

    #[test]
    fn non_ascii_identifiers_follow_xid() {
        assert_eq!(words("日本国憲法"), vec![(TokenType::Ident, "日本国憲法".to_string())]);
        assert_eq!(words("café"), vec![(TokenType::Ident, "café".to_string())]);
        assert_eq!(words("λx"), vec![(TokenType::Ident, "λx".to_string())]);
        assert_eq!(words("Δx"), vec![(TokenType::TypeName, "Δx".to_string())]);
        assert_eq!(words("_名前"), vec![(TokenType::Ident, "_名前".to_string())]);
        assert_eq!(words("x日本2"), vec![(TokenType::Ident, "x日本2".to_string())]);
        assert_eq!(words("`日本`"), vec![(TokenType::Ident, "日本".to_string())]);
        assert_eq!(
            words("名前→"),
            vec![(TokenType::Ident, "名前".to_string()), (TokenType::Unknown, "→".to_string())]
        );
    }

    #[test]
    fn identifiers_are_nfc_normalized() {
        assert_eq!(words("cafe\u{301}"), vec![(TokenType::Ident, "caf\u{e9}".to_string())]);
        assert_eq!(words("\u{304b}\u{3099}"), vec![(TokenType::Ident, "\u{304c}".to_string())]);
        let toks = Lexer::tokenize("cafe\u{301} x");
        assert_eq!((toks[0].col, toks[0].end_col, toks[1].col), (1, 6, 7));
    }

    #[test]
    fn compatibility_characters_are_not_identifier_characters() {
        assert_eq!(words("ａｂ")[0], (TokenType::Unknown, "ａ".to_string()));
        assert_eq!(
            words("x１"),
            vec![(TokenType::Ident, "x".to_string()), (TokenType::Unknown, "１".to_string())]
        );
        assert_eq!(words("\u{fb01}x")[0], (TokenType::Unknown, "\u{fb01}".to_string()));
        assert_eq!(words("①")[0], (TokenType::Unknown, "①".to_string()));
    }

    #[test]
    fn keywords_stay_ascii() {
        assert_eq!(words("let")[0].0, TokenType::Let);
        assert_eq!(words("lét")[0].0, TokenType::Ident);
    }
}
