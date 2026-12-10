/// Diagnostic rendering: display, source-annotated display, and JSON output.
///
/// Moved from almide-base so that rendering logic (colors, formatting) lives
/// in the CLI binary, while the foundation crate keeps only data + constructors.

use std::sync::atomic::{AtomicBool, Ordering};
use almide_base::diagnostic::{Diagnostic, Level};

static COLOR_ENABLED: AtomicBool = AtomicBool::new(false);

/// Call once at startup to enable colors if stderr is a TTY.
pub fn init_color() {
    if crate::stderr_is_terminal() {
        COLOR_ENABLED.store(true, Ordering::Relaxed);
    }
}

/// #4092 / #4266: a raw character E101 refuses (`is_hidden_source_char`: a
/// bidi control, U+2028 / U+2029, a zero-width or Tags-block character, a raw
/// control) echoed into the terminal reorders, breaks or hides the rendered
/// line — and hands invisible text to the agent reading the diagnostic. Every
/// echoed source line shows it as its escape `\u{202E}` instead, as rustc does
/// for the bidi controls.
/// #4819: the same escape for the message, hint, notes and context — a parse
/// error quoting the character it stopped at carried it raw.
fn escape_bidi(text: &str) -> std::borrow::Cow<'_, str> {
    almide_base::err_text::escape_hidden(text)
}

/// The rendered width of `line`'s first `n` characters once `escape_bidi` has
/// run, so padding and carets stay under the characters they point at.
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

// ANSI codes
const RED: &str = "\x1b[1;31m";
const YELLOW: &str = "\x1b[1;33m";
const CYAN: &str = "\x1b[1;36m";
const BLUE: &str = "\x1b[34m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

/// `display`'s header-line ("error[E001]: message") builder. Extracted
/// verbatim.
fn build_diagnostic_header(d: &Diagnostic, color: bool) -> String {
    let (prefix_color, prefix) = match d.level {
        Level::Error => (RED, "error"),
        Level::Warning => (YELLOW, "warning"),
    };
    let code_str = d.code.map(|c| format!("[{}]", c)).unwrap_or_default();
    if color {
        format!("{}{}{}{}: {}{}{}", prefix_color, prefix, code_str, RESET, BOLD, escape_bidi(&d.message), RESET)
    } else {
        format!("{}{}: {}", prefix, code_str, escape_bidi(&d.message))
    }
}

/// `display`'s `--> file:line:col` location-line appender. Extracted
/// verbatim — appends only to `out`, no early return (this was itself a
/// fall-through `match` arm, not a tail).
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

/// `display`'s `= <note>` fact rows (`Diagnostic::notes`), before the `in` row.
fn append_note_lines(out: &mut String, d: &Diagnostic, color: bool) {
    for note in &d.notes {
        let note = escape_bidi(note);
        let line = if color { format!("{}={}  {}", DIM, RESET, note) } else { format!("= {}", note) };
        out.push_str(&format!("\n  {}", line));
    }
}

/// `display`'s `in <context>` line appender. Extracted verbatim.
fn append_context_line(out: &mut String, d: &Diagnostic, color: bool) {
    if !d.context.is_empty() {
        let context = escape_bidi(&d.context);
        let line = if color { format!("{}in {}{}", DIM, context, RESET) } else { format!("in {}", context) };
        out.push_str(&format!("\n  {}", line));
    }
}

/// `display`'s `here: <snippet>` line appender. Extracted verbatim.
fn append_here_line(out: &mut String, d: &Diagnostic, color: bool) {
    if let Some(here) = &d.here_snippet {
        if !here.is_empty() {
            let here = escape_bidi(here);
            let line = if color { format!("{}here:{} {}", CYAN, RESET, here) } else { format!("here: {}", here) };
            out.push_str(&format!("\n  {}", line));
        }
    }
}

/// `display`'s `hint: <text>` line appender. Extracted verbatim.
fn append_hint_line(out: &mut String, d: &Diagnostic, color: bool) {
    if !d.hint.is_empty() {
        let hint = escape_bidi(&d.hint);
        let line = if color { format!("{}hint:{} {}", CYAN, RESET, hint) } else { format!("hint: {}", hint) };
        out.push_str(&format!("\n  {}", line));
    }
}

/// `display`'s `try:` snippet block appender. Extracted verbatim.
fn append_try_snippet(out: &mut String, d: &Diagnostic, color: bool) {
    if let Some(snippet) = &d.try_snippet {
        // #1312: the applicability suffix tells a reader — human or model —
        // whether the toolchain will apply this or they have to choose.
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
    let level = match d.level { Level::Error => "error", Level::Warning => "warning" };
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
    // #1312: the structured-suggestion view. Additive and forward-compatible
    // — an array so a diagnostic can grow to several alternatives without a
    // schema break, while `try` / `try_replace` keep serving the existing
    // single-fix consumers. `applicability` is the tag a fixer must branch on:
    // only "machine-applicable" may be applied unattended.
    // #2149: every span-exact edit of `repair` — `primary` first, then the
    // `alternatives` — in the element shape this array always had.
    let suggestions = {
        let edits: Vec<String> = d.repair.iter()
            .flat_map(|r| r.primary.iter().chain(r.alternatives.iter()))
            .map(repair_edit_json)
            .collect();
        format!("[{}]", edits.join(","))
    };
    // #2149: the structured repair — `{"primary":…|null,"alternatives":[…],
    // "example":"…"|null}`. Emitted ONLY when the diagnostic carries one, for
    // the byte-stability reason `notes` states below.
    let repair = match &d.repair {
        None => String::new(),
        Some(r) => format!(
            r#""repair":{{"primary":{},"alternatives":[{}],"example":{}}},"#,
            r.primary.as_ref().map_or("null".to_string(), repair_edit_json),
            r.alternatives.iter().map(repair_edit_json).collect::<Vec<_>>().join(","),
            r.example.as_deref().map_or("null".to_string(), |e| format!("\"{}\"", json_escape(e))),
        ),
    };
    // #1997: `notes` is emitted ONLY when the diagnostic carries one, so a
    // diagnostic without notes keeps the exact bytes it had before the field
    // existed — the check-parity manifest and the greenfield
    // `check_file_json` query compare this stdout byte-for-byte, and an
    // always-present empty array would have rewritten every row.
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
    // Manual JSON to avoid serde dependency in this module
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

/// One `RepairEdit` as the JSON object `suggestions` and `repair` share.
fn repair_edit_json(e: &almide_base::diagnostic::RepairEdit) -> String {
    format!(
        r#"{{"line":{},"col":{},"end_col":{},"replacement":"{}","applicability":"{}"}}"#,
        e.line, e.col, e.end_col, json_escape(&e.replacement), e.applicability.as_str(),
    )
}

/// JSON string-body escaping for every string field. The older fields used to
/// escape only `"` and newlines, so a backslash — every Windows path in `file`,
/// a `\n` quoted in a message — made the line invalid JSON.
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
            // #4266: JSON leaves Cf / Zl / Zp / Tags raw, so a hidden
            // character quoted into a message or `here` would reach the agent
            // reading `--json` invisibly. Write it as `\uXXXX` (a surrogate
            // pair above the BMP), which every JSON reader decodes back.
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

/// `display_with_source`'s `here_snippet` auto-population step. Extracted
/// verbatim — writes only `d.here_snippet`, reads only `source_lines`.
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

/// `display_with_source`'s secondary-span rendering loop (declaration sites,
/// etc.). Extracted verbatim — appends only to `out`, its `continue`s stay
/// loop-local (they never exited the enclosing function in the original
/// either, since this was itself a `for` loop body).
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
        // Dash underline with label for secondary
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

/// `display_with_source`'s primary-span + caret rendering tail. Extracted
/// verbatim — appends only to `out`; every original `return out;` (this was
/// the function's true tail, so those early exits just stopped appending)
/// becomes a bare `return;` from this `&mut String` accumulator helper,
/// which is exactly equivalent since the caller returns `out` right after
/// calling this regardless of how far it got.
/// `render_primary_span`'s separator line between the previous rendering
/// and this span: a plain gutter bar when the primary line has no distant
/// secondary spans, or an ellipsis when there's a gap. Extracted verbatim.
fn render_span_separator(out: &mut String, d: &Diagnostic, line_num: usize, width: usize, color: bool) {
    let gutter_pad = " ".repeat(width);
    // Separator between secondary and primary if they exist
    if d.secondary.is_empty() || d.secondary.iter().all(|s| s.line == line_num) {
        if color {
            out.push_str(&format!("\n{}{} {}|{}", gutter_pad, BLUE, RESET, BLUE));
        } else {
            out.push_str(&format!("\n{} |", gutter_pad));
        }
    } else {
        // Ellipsis between distant spans
        let ellipsis_pad = " ".repeat(width.saturating_sub(2));
        if color {
            out.push_str(&format!("\n{}{}...{}", BLUE, ellipsis_pad, RESET));
        } else {
            out.push_str(&format!("\n{}...", ellipsis_pad));
        }
    }
}

/// `render_primary_span`'s `NNN | source text` line. Extracted verbatim.
fn render_span_source_line(out: &mut String, line_num: usize, trimmed: &str, width: usize, color: bool) {
    if color {
        out.push_str(&format!("\n{}{:>width$}{} {}|{} {}",
            BLUE, line_num, RESET, BLUE, RESET, trimmed, width = width));
    } else {
        out.push_str(&format!("\n{:>width$} | {}", line_num, trimmed, width = width));
    }
}

/// `render_primary_span`'s caret-underline row.
///
/// The caret measures SOURCE, so its width may only ever come from a span or
/// from the line. The no-`end_col` arm used to fall back to
/// `d.context.len()` — the length of a human-readable string — which drew as
/// many carets as the message happened to have characters: 19 under
/// `list.nope([1])}")` for "call to list.nope()", and 42 running past the end
/// of a 37-column line for "this expression with an unconstrained type". A
/// span the checker could not measure is a span of unknown width, and the
/// honest rendering of unknown width is to point at where it starts.
fn render_span_carets(out: &mut String, d: &Diagnostic, col: usize, end_col: Option<usize>, width: usize, line: &str, color: bool) {
    let gutter_pad = " ".repeat(width);
    let line_len = line.chars().count();
    let col0 = col.saturating_sub(1);
    let caret_len = match end_col {
        Some(end_col) => { let end0 = end_col.saturating_sub(1); if end0 > col0 { end0 - col0 } else { 1 } }
        None => 1,
    };
    // Never underline past the end of the line: an end_col from a re-based
    // sub-parse (string interpolation) can overshoot the text it names.
    let caret_len = caret_len.min(line_len.saturating_sub(col0)).max(1);
    // Measured in source characters above; drawn in rendered columns, where an
    // escaped bidi control is eight wide (#4092).
    let start = escaped_width(line, col0);
    let caret_len = if col0 < line_len { (escaped_width(line, col0 + caret_len) - start).max(1) } else { caret_len };
    let col0 = start;
    let pad = " ".repeat(col0);
    let carets = "^".repeat(caret_len);
    let (caret_color, caret_reset) = if color {
        match d.level {
            Level::Error => (RED, RESET),
            Level::Warning => (YELLOW, RESET),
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

    // Caret underline
    if d.col.is_none() { return; }
    let end_col = d.end_col.map(|e| e.saturating_sub(col0.saturating_sub(shifted)));
    render_span_carets(out, d, shifted + 1, end_col, width, trimmed, color);
}

pub fn display_with_source(d: &Diagnostic, source: &str) -> String {
    let color = use_color();
    let source_lines = Lines::of(source);

    // Auto-populate `here_snippet` from the primary span's source line
    // (if not already set) so plain `display()` consumers still see the
    // inline `here:` row. The gutter-formatted source below is the
    // full Here/Try/Hint triple's visual context.
    let mut enriched = d.clone();
    enrich_here_snippet(&mut enriched, &source_lines);
    let d = &enriched;
    let mut out = display(d);

    // Render secondary spans first (declaration sites, etc.)
    render_secondary_spans(&mut out, d, &source_lines, color);
    // Render primary span
    render_primary_span(&mut out, d, &source_lines, color);
    out
}

#[cfg(test)]
mod caret_tests {
    use super::{display_with_source, to_json};
    use almide_base::diagnostic::Diagnostic;

    /// (1-based column the caret run starts at, its length) — everything the
    /// caret row asserts, with the gutter and padding read rather than
    /// trimmed away.
    fn caret(rendered: &str) -> (usize, usize) {
        let row = rendered.lines().rev().find(|l| l.contains('^')).expect("a caret row");
        let body = row.split_once("| ").expect("a gutter").1;
        let start = body.find('^').expect("a caret");
        (start + 1, body[start..].chars().take_while(|c| *c == '^').count())
    }

    /// The caret measures source. A span the checker could not measure has
    /// unknown width, and the width of the message is not a substitute: the
    /// fallback used to be `context.len()`, which drew 19 carets for "call to
    /// list.nope()" and 42 for "this expression with an unconstrained type",
    /// covering text the diagnostic was never about.
    #[test]
    fn an_unmeasured_span_points_rather_than_guessing_a_width() {
        let src = "  println(\"${list.nope([1])}\")";
        let mut d = Diagnostic::error("undefined function 'list.nope'", "h", "call to list.nope()");
        d.line = Some(1);
        d.col = Some(14);
        d.end_col = None;
        assert_eq!(caret(&display_with_source(&d, src)), (14, 1));
    }

    /// A span from a re-based sub-parse can overshoot the line it names, and a
    /// caret row longer than the source line is nonsense on its face.
    #[test]
    fn a_caret_never_runs_past_the_end_of_the_line() {
        let src = "let x = 1";
        let mut d = Diagnostic::error("m", "h", "c");
        d.line = Some(1);
        d.col = Some(9);
        d.end_col = Some(400);
        assert_eq!(caret(&display_with_source(&d, src)), (9, 1));
    }

    /// A measured span still underlines exactly what it measured.
    #[test]
    fn a_measured_span_underlines_its_own_width() {
        let src = "  let a = list.nope([1])";
        let mut d = Diagnostic::error("m", "h", "call to list.nope()");
        d.line = Some(1);
        d.col = Some(11);
        d.end_col = Some(20);
        assert_eq!(caret(&display_with_source(&d, src)), (11, 9));
    }

    /// #4092: a raw bidi control in an echoed source line would reorder the
    /// terminal's rendering of it; the line shows the escape instead, and the
    /// caret still lands under the character the diagnostic names.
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
        // col 11 is U+2066: after `  // a` (6), the 8-wide escape of U+202E,
        // ` } ` (3) — so the caret starts at rendered column 18, 8 wide.
        assert_eq!(caret(&out), (6 + 8 + 3 + 1, 8));
    }

    /// #4266: tag characters, U+2028 and zero-width characters are echoed as
    /// escapes too — a diagnostic must not carry hidden text to its reader.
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

    /// Every string field is valid JSON whatever it holds. A Windows path in
    /// `file` used to be written with bare backslashes, so every `--json`
    /// line on Windows failed to parse.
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
