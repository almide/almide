use std::sync::atomic::{AtomicBool, Ordering};
use almide_base::diagnostic::{Diagnostic, Level};

static COLOR_ENABLED: AtomicBool = AtomicBool::new(false);

/// Call once at startup to enable colors if stderr is a TTY.
pub fn init_color() {
    if crate::stderr_is_terminal() {
        COLOR_ENABLED.store(true, Ordering::Relaxed);
    }
}

fn escape_bidi(text: &str) -> std::borrow::Cow<'_, str> {
    almide_base::err_text::escape_hidden(text)
}

fn escaped_width(line: &str, n: usize) -> usize {
    line.chars().take(n).map(|c| {
        if almide_lang::lexer::is_hidden_source_char(c) { format!("\\u{{{:04X}}}", c as u32).len() } else { 1 }
    }).sum()
}

const ECHO_MAX: usize = 160;
const ECHO_BEFORE: usize = 60;

fn echo_window(line: &str, col0: usize) -> (String, usize) {
    if line.len() <= ECHO_MAX {
        return (line.to_string(), col0);
    }
    let (n, body) = if line.is_ascii() {
        let n = line.len();
        let start = col0.min(n).saturating_sub(ECHO_BEFORE).min(n - ECHO_MAX);
        (n, (start, line[start..start + ECHO_MAX].to_string()))
    } else {
        let n = line.chars().count();
        if n <= ECHO_MAX {
            return (line.to_string(), col0);
        }
        let start = col0.min(n).saturating_sub(ECHO_BEFORE).min(n - ECHO_MAX);
        (n, (start, line.chars().skip(start).take(ECHO_MAX).collect()))
    };
    let (start, text) = body;
    let end = start + ECHO_MAX;
    let mut out = String::new();
    let lead = usize::from(start > 0);
    if start > 0 {
        out.push('…');
    }
    out.push_str(&text);
    if end < n {
        out.push('…');
    }
    (out, (col0 - start.min(col0)) + lead)
}

struct Lines<'a> {
    source: &'a str,
    starts: std::rc::Rc<Vec<usize>>,
}

type LineIndex = (std::rc::Rc<str>, std::rc::Rc<Vec<usize>>);

thread_local! {
    static LINE_INDEX: std::cell::RefCell<Option<LineIndex>> = const { std::cell::RefCell::new(None) };
}

impl<'a> Lines<'a> {
    fn of(source: &'a str) -> Self {
        let starts = LINE_INDEX.with(|cell| {
            let mut slot = cell.borrow_mut();
            if let Some((text, starts)) = slot.as_ref()
                && **text == *source
            {
                return starts.clone();
            }
            let mut starts = vec![0];
            starts.extend(source.match_indices('\n').map(|(i, _)| i + 1).filter(|&i| i < source.len()));
            let starts = std::rc::Rc::new(starts);
            *slot = Some((std::rc::Rc::from(source), starts.clone()));
            starts
        });
        Lines { source, starts }
    }

    fn get(&self, index: usize) -> Option<&'a str> {
        let start = *self.starts.get(index)?;
        let end = self.starts.get(index + 1).map_or(self.source.len(), |&next| next - 1);
        let line = &self.source[start..end];
        let line = line.strip_suffix('\n').unwrap_or(line);
        Some(line.strip_suffix('\r').unwrap_or(line))
    }
}

fn use_color() -> bool {
    COLOR_ENABLED.load(Ordering::Relaxed)
}

const RED: &str = "\x1b[1;31m";
const YELLOW: &str = "\x1b[1;33m";
const CYAN: &str = "\x1b[1;36m";
const BLUE: &str = "\x1b[34m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

fn build_diagnostic_header(d: &Diagnostic, color: bool) -> String {
    let (prefix_color, prefix) = match d.level {
        Level::Error => (RED, "error"),
        Level::Warning => (YELLOW, "warning"),
        Level::Note => (CYAN, "note"),
    };
    let code_str = d.code.map(|c| format!("[{}]", c)).unwrap_or_default();
    if color {
        format!("{}{}{}{}: {}{}{}", prefix_color, prefix, code_str, RESET, BOLD, escape_bidi(&d.message), RESET)
    } else {
        format!("{}{}: {}", prefix, code_str, escape_bidi(&d.message))
    }
}

fn append_location_line(out: &mut String, d: &Diagnostic, color: bool) {
    match (&d.file, d.line) {
        (Some(f), Some(l)) => {
            let loc = match d.col {
                Some(c) => format!("{}:{}:{}", f, l, c),
                None => format!("{}:{}", f, l),
            };
            let arrow = if color { format!("{}-->{}", BLUE, RESET) } else { "-->".into() };
            out.push_str(&format!("\n  {} {}", arrow, loc));
        }
        (Some(f), None) => {
            let arrow = if color { format!("{}-->{}", BLUE, RESET) } else { "-->".into() };
            out.push_str(&format!("\n  {} {}", arrow, f));
        }
        (None, Some(l)) => out.push_str(&format!("\n  at line {}", l)),
        _ => {}
    }
}

fn append_note_lines(out: &mut String, d: &Diagnostic, color: bool) {
    for note in &d.notes {
        let note = escape_bidi(note);
        let line = if color { format!("{}={}  {}", DIM, RESET, note) } else { format!("= {}", note) };
        out.push_str(&format!("\n  {}", line));
    }
}

fn append_context_line(out: &mut String, d: &Diagnostic, color: bool) {
    if !d.context.is_empty() {
        let context = escape_bidi(&d.context);
        let line = if color { format!("{}in {}{}", DIM, context, RESET) } else { format!("in {}", context) };
        out.push_str(&format!("\n  {}", line));
    }
}

fn append_here_line(out: &mut String, d: &Diagnostic, color: bool) {
    if let Some(here) = &d.here_snippet {
        if !here.is_empty() {
            let here = escape_bidi(here);
            let line = if color { format!("{}here:{} {}", CYAN, RESET, here) } else { format!("here: {}", here) };
            out.push_str(&format!("\n  {}", line));
        }
    }
}

fn append_hint_line(out: &mut String, d: &Diagnostic, color: bool) {
    if !d.hint.is_empty() {
        let hint = escape_bidi(&d.hint);
        let line = if color { format!("{}hint:{} {}", CYAN, RESET, hint) } else { format!("hint: {}", hint) };
        out.push_str(&format!("\n  {}", line));
    }
}

fn append_try_snippet(out: &mut String, d: &Diagnostic, color: bool) {
    if let Some(snippet) = &d.try_snippet {
        let suffix = d.try_label_suffix();
        let label = if color { format!("{}try:{}{}", CYAN, RESET, suffix) } else { format!("try:{}", suffix) };
        out.push_str(&format!("\n  {}", label));
        for sline in snippet.lines() {
            out.push_str(&format!("\n      {}", sline));
        }
    }
}

pub fn display(d: &Diagnostic) -> String {
    let color = use_color();
    let mut out = build_diagnostic_header(d, color);
    append_location_line(&mut out, d, color);
    append_note_lines(&mut out, d, color);
    append_context_line(&mut out, d, color);
    append_here_line(&mut out, d, color);
    append_hint_line(&mut out, d, color);
    append_try_snippet(&mut out, d, color);
    out
}

pub fn to_json(d: &Diagnostic) -> String {
    let level = match d.level { Level::Error => "error", Level::Warning => "warning", Level::Note => "note" };
    let code = d.code.unwrap_or("");
    let file = d.file.as_deref().unwrap_or("");
    let line = d.line.unwrap_or(0);
    let col = d.col.unwrap_or(0);
    let end_col = match d.end_col {
        Some(c) => c.to_string(),
        None => "null".to_string(),
    };
    let secondary_items: Vec<String> = d.secondary.iter().map(|s| {
        let s_col = match s.col {
            Some(c) => c.to_string(),
            None => "null".to_string(),
        };
        format!(
            r#"{{"line":{},"col":{},"label":"{}"}}"#,
            s.line, s_col, json_escape(&s.label),
        )
    }).collect();
    let secondary = format!("[{}]", secondary_items.join(","));
    let here_json = match &d.here_snippet {
        Some(s) => format!(
            "\"{}\"",
            json_escape(s)
        ),
        None => "null".to_string(),
    };
    let try_json = match &d.try_snippet {
        Some(s) => format!(
            "\"{}\"",
            json_escape(s)
        ),
        None => "null".to_string(),
    };
    let try_replace_json = match d.try_replace_span {
        Some((l, c, e)) => format!(r#"{{"line":{},"col":{},"end_col":{}}}"#, l, c, e),
        None => "null".to_string(),
    };
    let suggestions = {
        let edits: Vec<String> = d.repair.iter()
            .flat_map(|r| r.primary.iter().chain(r.alternatives.iter()))
            .map(repair_edit_json)
            .collect();
        format!("[{}]", edits.join(","))
    };
    let repair = match &d.repair {
        None => String::new(),
        Some(r) => format!(
            r#""repair":{{"primary":{},"alternatives":[{}],"example":{}}},"#,
            r.primary.as_ref().map_or("null".to_string(), repair_edit_json),
            r.alternatives.iter().map(repair_edit_json).collect::<Vec<_>>().join(","),
            r.example.as_deref().map_or("null".to_string(), |e| format!("\"{}\"", json_escape(e))),
        ),
    };
    let notes = if d.notes.is_empty() {
        String::new()
    } else {
        let items: Vec<String> = d
            .notes
            .iter()
            .map(|n| format!("\"{}\"", json_escape(n)))
            .collect();
        format!(r#""notes":[{}],"#, items.join(","))
    };
    format!(
        r#"{{"level":"{}","code":"{}","message":"{}","hint":"{}",{}"here":{},"try":{},"try_replace":{},"applicability":"{}","suggestions":{},{}"context":"{}","file":"{}","line":{},"col":{},"end_col":{},"secondary":{}}}"#,
        level, code,
        json_escape(&d.message),
        json_escape(&d.hint),
        notes,
        here_json, try_json, try_replace_json,
        d.try_applicability.as_str(), suggestions, repair,
        json_escape(&d.context),
        json_escape(file),
        line, col, end_col, secondary,
    )
}

fn repair_edit_json(e: &almide_base::diagnostic::RepairEdit) -> String {
    format!(
        r#"{{"line":{},"col":{},"end_col":{},"replacement":"{}","applicability":"{}"}}"#,
        e.line, e.col, e.end_col, json_escape(&e.replacement), e.applicability.as_str(),
    )
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if almide_lang::lexer::is_hidden_source_char(c) => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units).iter() {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn enrich_here_snippet(d: &mut Diagnostic, source_lines: &Lines) {
    if d.here_snippet.is_none() {
        if let Some(line_num) = d.line {
            if let Some(src) = source_lines.get(line_num.saturating_sub(1)) {
                let trimmed = src.trim();
                if !trimmed.is_empty() {
                    let lead = src[..src.len() - src.trim_start().len()].chars().count();
                    let col0 = d.col.unwrap_or(1).saturating_sub(1).saturating_sub(lead);
                    d.here_snippet = Some(echo_window(trimmed, col0).0);
                }
            }
        }
    }
}

fn render_secondary_spans(out: &mut String, d: &Diagnostic, source_lines: &Lines, color: bool) {
    for sec in &d.secondary {
        let Some(src_line) = source_lines.get(sec.line.saturating_sub(1)) else { continue; };
        let full_line = src_line.trim_end();
        if full_line.is_empty() { continue; }
        let (raw_line, shifted) = echo_window(full_line, sec.col.unwrap_or(1).saturating_sub(1));
        let raw_line = raw_line.as_str();
        let trimmed = escape_bidi(raw_line);
        let max_line = d.line.unwrap_or(sec.line).max(sec.line);
        let width = format!("{}", max_line).len();
        let gutter_pad = " ".repeat(width);
        if color {
            out.push_str(&format!("\n{}{} {}|{}", gutter_pad, BLUE, RESET, BLUE));
            out.push_str(&format!("\n{}{:>width$}{} {}|{} {}",
                BLUE, sec.line, RESET, BLUE, RESET, trimmed, width = width));
        } else {
            out.push_str(&format!("\n{} |", gutter_pad));
            out.push_str(&format!("\n{:>width$} | {}", sec.line, trimmed, width = width));
        }
        if sec.col.is_none() { continue; }
        let col0 = escaped_width(raw_line, shifted);
        let dash_len = if !sec.label.is_empty() { sec.label.len().max(1) } else { 1 };
        let pad = " ".repeat(col0);
        let dashes = "-".repeat(dash_len);
        let label_suffix = if sec.label.is_empty() { String::new() } else if color {
            format!(" {}{}{}", CYAN, sec.label, RESET)
        } else {
            format!(" {}", sec.label)
        };
        if color {
            out.push_str(&format!("\n{}{} {}|{} {}{}{}{}{}{}",
                gutter_pad, BLUE, RESET, BLUE, RESET,
                pad, CYAN, dashes, RESET, label_suffix));
        } else {
            out.push_str(&format!("\n{} | {}{}{}", gutter_pad, pad, dashes, label_suffix));
        }
    }
}

fn render_span_separator(out: &mut String, d: &Diagnostic, line_num: usize, width: usize, color: bool) {
    let gutter_pad = " ".repeat(width);
    if d.secondary.is_empty() || d.secondary.iter().all(|s| s.line == line_num) {
        if color {
            out.push_str(&format!("\n{}{} {}|{}", gutter_pad, BLUE, RESET, BLUE));
        } else {
            out.push_str(&format!("\n{} |", gutter_pad));
        }
    } else {
        let ellipsis_pad = " ".repeat(width.saturating_sub(2));
        if color {
            out.push_str(&format!("\n{}{}...{}", BLUE, ellipsis_pad, RESET));
        } else {
            out.push_str(&format!("\n{}...", ellipsis_pad));
        }
    }
}

fn render_span_source_line(out: &mut String, line_num: usize, trimmed: &str, width: usize, color: bool) {
    if color {
        out.push_str(&format!("\n{}{:>width$}{} {}|{} {}",
            BLUE, line_num, RESET, BLUE, RESET, trimmed, width = width));
    } else {
        out.push_str(&format!("\n{:>width$} | {}", line_num, trimmed, width = width));
    }
}

fn render_span_carets(out: &mut String, d: &Diagnostic, col: usize, end_col: Option<usize>, width: usize, line: &str, color: bool) {
    let gutter_pad = " ".repeat(width);
    let line_len = line.chars().count();
    let col0 = col.saturating_sub(1);
    let caret_len = match end_col {
        Some(end_col) => { let end0 = end_col.saturating_sub(1); if end0 > col0 { end0 - col0 } else { 1 } }
        None => 1,
    };
    let caret_len = caret_len.min(line_len.saturating_sub(col0)).max(1);
    let start = escaped_width(line, col0);
    let caret_len = if col0 < line_len { (escaped_width(line, col0 + caret_len) - start).max(1) } else { caret_len };
    let col0 = start;
    let pad = " ".repeat(col0);
    let carets = "^".repeat(caret_len);
    let (caret_color, caret_reset) = if color {
        match d.level {
            Level::Error => (RED, RESET),
            Level::Warning => (YELLOW, RESET),
            Level::Note => (CYAN, RESET),
        }
    } else {
        ("", "")
    };
    if color {
        out.push_str(&format!("\n{}{} {}|{} {}{}{}{}",
            gutter_pad, BLUE, RESET, BLUE, RESET,
            pad, caret_color, carets));
        out.push_str(caret_reset);
    } else {
        out.push_str(&format!("\n{} | {}{}", gutter_pad, pad, carets));
    }
}

fn render_primary_span(out: &mut String, d: &Diagnostic, source_lines: &Lines, color: bool) {
    let Some(line_num) = d.line else { return; };
    let Some(source_line) = source_lines.get(line_num.saturating_sub(1)) else { return; };
    let full_line = source_line.trim_end();
    if full_line.is_empty() { return; }
    let width = format!("{}", line_num).len();
    let col0 = d.col.unwrap_or(1).saturating_sub(1);
    let (trimmed, shifted) = echo_window(full_line, col0);
    let trimmed = trimmed.as_str();

    render_span_separator(out, d, line_num, width, color);
    render_span_source_line(out, line_num, &escape_bidi(trimmed), width, color);

    if d.col.is_none() { return; }
    let end_col = d.end_col.map(|e| e.saturating_sub(col0.saturating_sub(shifted)));
    render_span_carets(out, d, shifted + 1, end_col, width, trimmed, color);
}

pub fn display_with_source(d: &Diagnostic, source: &str) -> String {
    let color = use_color();
    let source_lines = Lines::of(source);

    let mut enriched = d.clone();
    enrich_here_snippet(&mut enriched, &source_lines);
    let d = &enriched;
    let mut out = display(d);

    render_secondary_spans(&mut out, d, &source_lines, color);
    render_primary_span(&mut out, d, &source_lines, color);
    out
}

#[cfg(test)]
mod caret_tests {
    use super::{display_with_source, to_json};
    use almide_base::diagnostic::Diagnostic;

    fn caret(rendered: &str) -> (usize, usize) {
        let row = rendered.lines().rev().find(|l| l.contains('^')).expect("a caret row");
        let body = row.split_once("| ").expect("a gutter").1;
        let start = body.find('^').expect("a caret");
        (start + 1, body[start..].chars().take_while(|c| *c == '^').count())
    }

    #[test]
    fn an_unmeasured_span_points_rather_than_guessing_a_width() {
        let src = "  println(\"${list.nope([1])}\")";
        let mut d = Diagnostic::error("undefined function 'list.nope'", "h", "call to list.nope()");
        d.line = Some(1);
        d.col = Some(14);
        d.end_col = None;
        assert_eq!(caret(&display_with_source(&d, src)), (14, 1));
    }

    #[test]
    fn a_caret_never_runs_past_the_end_of_the_line() {
        let src = "let x = 1";
        let mut d = Diagnostic::error("m", "h", "c");
        d.line = Some(1);
        d.col = Some(9);
        d.end_col = Some(400);
        assert_eq!(caret(&display_with_source(&d, src)), (9, 1));
    }

    #[test]
    fn a_measured_span_underlines_its_own_width() {
        let src = "  let a = list.nope([1])";
        let mut d = Diagnostic::error("m", "h", "call to list.nope()");
        d.line = Some(1);
        d.col = Some(11);
        d.end_col = Some(20);
        assert_eq!(caret(&display_with_source(&d, src)), (11, 9));
    }

    #[test]
    fn a_bidi_control_is_echoed_as_its_escape() {
        let src = "  // a\u{202E} } \u{2066}if x then\u{2069} {";
        let mut d = Diagnostic::error("m", "h", "c");
        d.line = Some(1);
        d.col = Some(11);
        d.end_col = Some(12);
        let out = display_with_source(&d, src);
        assert!(
            !out.chars().any(|c| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')),
            "raw bidi control reached the rendered diagnostic:\n{out}"
        );
        assert!(out.contains("1 |   // a\\u{202E} } \\u{2066}if x then\\u{2069} {"), "{out}");
        assert!(out.contains("here: // a\\u{202E} }"), "{out}");
        assert_eq!(caret(&out), (6 + 8 + 3 + 1, 8));
    }

    #[test]
    fn hidden_characters_are_echoed_as_escapes() {
        let src = "  let s = \"ok\u{E0049}\u{E0047}\u{200B}\u{2028}x\"";
        let mut d = Diagnostic::error("m", "h", "c");
        d.line = Some(1);
        d.col = Some(3);
        d.end_col = Some(6);
        let out = display_with_source(&d, src);
        assert!(
            !out.chars().any(almide_lang::lexer::is_hidden_source_char),
            "raw hidden character reached the rendered diagnostic:\n{out}"
        );
        assert!(out.contains("ok\\u{E0049}\\u{E0047}\\u{200B}\\u{2028}x"), "{out}");
    }

    #[test]
    fn a_backslash_in_any_field_stays_valid_json() {
        let mut d = Diagnostic::error("say \"a\\nb\"", "use \\ here", "ctx \\ \t");
        d.file = Some(r"D:\a\almide\tests\broken.almd".to_string());
        d.here_snippet = Some(r#"let s = "\n""#.to_string());
        d.try_snippet = Some(r#"let s = "\t""#.to_string());
        d.notes = vec![r"note \ one".to_string()];
        let v: serde_json::Value = serde_json::from_str(&to_json(&d)).expect("valid JSON");
        assert_eq!(v["file"], r"D:\a\almide\tests\broken.almd");
        assert_eq!(v["message"], "say \"a\\nb\"");
        assert_eq!(v["here"], r#"let s = "\n""#);
        assert_eq!(v["context"], "ctx \\ \t");
    }

    #[test]
    fn a_long_line_is_echoed_as_a_window_around_the_span() {
        let pad = "a".repeat(1_000_000);
        let src = format!("let s = \"{pad}\" + elif + \"{pad}\"");
        let col = 10 + pad.len() + 4;
        let mut d = Diagnostic::error("'elif' is not valid in Almide", "use 'else if'", "if");
        d.line = Some(1);
        d.col = Some(col);
        d.end_col = Some(col + 4);
        let out = display_with_source(&d, &src);
        assert!(out.len() < 2_000, "a diagnostic on a 2 MB line rendered {} bytes", out.len());
        let row = out.lines().rev().find(|l| l.contains("elif") && l.contains('|')).expect("the echoed source row");
        let (c, len) = caret(&out);
        let body = row.split_once("| ").expect("a gutter").1;
        assert_eq!(body.chars().skip(c - 1).take(len).collect::<String>(), "elif", "the carets moved off the span:\n{out}");
        let short = "let x = elif";
        let mut s = Diagnostic::error("m", "h", "c");
        s.line = Some(1);
        s.col = Some(9);
        s.end_col = Some(13);
        assert!(display_with_source(&s, short).contains("1 | let x = elif"), "control: a short line is echoed whole");
    }

    #[test]
    fn the_line_index_reads_the_lines_str_lines_reads() {
        for src in ["", "a", "a\n", "a\nb", "a\r\nb\r\n", "\n\nc", "x\n\n"] {
            let lines = super::Lines::of(src);
            let want: Vec<&str> = src.lines().collect();
            let got: Vec<&str> = (0..want.len()).map(|i| lines.get(i).expect("a line")).collect();
            assert_eq!(got, want, "{src:?}");
            assert!(lines.get(want.len()).is_none_or(str::is_empty), "{src:?}: a line past the end");
        }
    }
}
