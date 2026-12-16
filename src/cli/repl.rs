use std::io::{self, BufRead};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;
use crate::lexer::{Lexer, TokenType};
use std::path::PathBuf;
use crate::{out, out_no_nl, err};

/// `almide repl` (#4590: a bare `almide` prints help instead). Without a
/// terminal on stdin nothing prompts: no banner and no `>>>`, so piped input
/// gets only the answers.
pub fn run_repl() {
    use std::io::IsTerminal;
    let interactive = io::stdin().is_terminal();
    if interactive {
        out(&format!("Almide REPL v{} — type expressions to evaluate, :q to quit",
                 env!("CARGO_PKG_VERSION")));
        super::warn_unverified_route("the REPL");
        out("");
    }

    let mut session = Session::new();
    let mut lines = Lines::new();

    loop {
        let Some(unit) = read_unit(&mut lines, interactive) else { break };
        let input = unit.trim();
        if input.is_empty() || only_comments(input) { continue; }

        if input.starts_with(':') {
            match input {
                ":q" | ":quit" => break,
                ":h" | ":help" => print_help(),
                ":history" => session.print_history(),
                ":clear" => session.clear(),
                _ => out(&format!("Unknown command: {}. Type :h for help.", input)),
            }
            continue;
        }

        session.eval(input);
    }
}

const PASTE_WAIT: Duration = Duration::from_millis(50);

struct Lines {
    read: Receiver<String>,
    held: Option<String>,
}

impl Lines {
    fn new() -> Self {
        let (send, read) = channel();
        std::thread::spawn(move || {
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else { return };
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        Lines { read, held: None }
    }

    fn next(&mut self) -> Option<String> {
        self.held.take().or_else(|| self.read.recv().ok())
    }

    fn take_if(&mut self, wanted: impl Fn(&str) -> bool) -> Option<String> {
        let line = self.held.take().or_else(|| self.read.recv_timeout(PASTE_WAIT).ok())?;
        if wanted(&line) {
            return Some(line);
        }
        self.held = Some(line);
        None
    }
}

fn read_unit(lines: &mut Lines, interactive: bool) -> Option<String> {
    let prompt = |text: &str| {
        if interactive {
            out_no_nl(text);
            crate::flush_out();
        }
    };
    prompt(">>> ");
    let mut unit = lines.next()?;
    if unit.trim().is_empty() || unit.trim_start().starts_with(':') {
        return Some(unit);
    }
    loop {
        let more = if is_incomplete(&unit) {
            prompt("... ");
            lines.next()
        } else {
            lines.take_if(|line| continues(&unit, line))
        };
        match more {
            Some(line) if line.starts_with(':') => return Some(line),
            Some(line) => {
                unit.push('\n');
                unit.push_str(&line);
            }
            None => return Some(unit),
        }
    }
}

fn only_comments(text: &str) -> bool {
    Lexer::tokenize(text).iter().all(|t| matches!(t.token_type, TokenType::Comment | TokenType::Newline | TokenType::EOF))
}

fn is_incomplete(text: &str) -> bool {
    if text.matches("\"\"\"").count() % 2 == 1 {
        return true;
    }
    let mut open = 0i64;
    let mut last = None;
    for token in Lexer::tokenize(text) {
        match token.token_type {
            TokenType::LBrace | TokenType::LParen | TokenType::LBracket => open += 1,
            TokenType::RBrace | TokenType::RParen | TokenType::RBracket => open -= 1,
            TokenType::Comment | TokenType::Newline | TokenType::EOF => continue,
            _ => {}
        }
        last = Some(token.token_type);
    }
    open > 0 || last.is_some_and(|t| awaits_operand(&t))
}

fn awaits_operand(t: &TokenType) -> bool {
    use TokenType::*;
    matches!(
        t,
        Eq | Then | Else | Not | And | Or | In | Comma | Dot | Colon | Arrow | FatArrow | Pipe | PipeArrow | ComposeArrow
            | AmpAmp | PipePipe | EqEq | BangEq | LtEq | GtEq | LAngle | RAngle | Plus | Minus | Star | Slash | Percent
            | PlusPlus | Caret | QuestionDot | QuestionQuestion | DotDot | DotDotEq | DotDotDot | DotDotLt
    )
}

fn continues(unit: &str, line: &str) -> bool {
    let Some(first) = Lexer::tokenize(line).into_iter().next() else { return false };
    matches!(first.token_type, TokenType::Else | TokenType::Then | TokenType::Pipe | TokenType::PipeArrow | TokenType::ComposeArrow | TokenType::Dot | TokenType::QuestionDot | TokenType::QuestionQuestion | TokenType::AmpAmp | TokenType::PipePipe | TokenType::Eq)
        || (line.starts_with([' ', '\t']) && !line.trim().is_empty() && is_top_level_prefix(unit.trim_start()))
}

fn defines_main(t: &str) -> bool {
    let rest = t.strip_prefix("effect ").map_or(t, str::trim_start);
    rest.strip_prefix("fn ").map(str::trim_start).and_then(|r| r.strip_prefix("main")).is_some_and(|r| r.trim_start().starts_with('('))
}

enum Kind { TopLevel, Body, Expr }

fn is_top_level_prefix(t: &str) -> bool {
    const PREFIXES: &[&str] = &["fn ", "effect fn ", "type ", "mod type ", "import "];
    PREFIXES.iter().any(|p| t.starts_with(p))
}

fn is_body_prefix(t: &str) -> bool {
    const PREFIXES: &[&str] = &["let ", "var ", "for "];
    PREFIXES.iter().any(|p| t.starts_with(p))
}

fn looks_like_assignment(t: &str) -> bool {
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') {
        i += 1;
    }
    if i == 0 {
        return false;
    }
    while i < bytes.len() && bytes[i] == b' ' { i += 1; }
    i < bytes.len() && bytes[i] == b'='
        && bytes.get(i + 1) != Some(&b'=')
        && bytes.get(i + 1) != Some(&b'>')
}

fn classify(input: &str) -> Kind {
    let t = input.trim_start();
    if is_top_level_prefix(t) {
        return Kind::TopLevel;
    }
    if is_body_prefix(t) || looks_like_assignment(t) {
        return Kind::Body;
    }
    Kind::Expr
}

struct Session {
    top: Vec<String>,
    body: Vec<String>,
    history: Vec<String>,
    repl_dir: PathBuf,
    build_dir: PathBuf,
}

impl Session {
    fn new() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let repl_dir = PathBuf::from(&home).join(".almide/repl");
        let build_dir = repl_dir.join("build");
        std::fs::create_dir_all(&build_dir).ok();
        Self { top: vec![], body: vec![], history: vec![], repl_dir, build_dir }
    }

    fn eval(&mut self, input: &str) {
        self.history.push(input.to_string());
        match classify(input) {
            Kind::TopLevel if defines_main(input) => self.run(&main_program(&self.top, input)),
            Kind::TopLevel => self.eval_top(input),
            Kind::Body => self.eval_body(input),
            Kind::Expr => self.eval_expr(input),
        }
    }

    fn eval_top(&mut self, input: &str) {
        let mut new_top = self.top.clone();
        new_top.push(input.to_string());
        let source = build_program(&new_top, &self.body, None);
        if self.compile_quiet(&source).is_ok() {
            self.top.push(input.to_string());
        }
    }

    fn eval_body(&mut self, input: &str) {
        let mut new_body = self.body.clone();
        new_body.push(input.to_string());
        let source = build_program(&self.top, &new_body, None);
        if self.compile_quiet(&source).is_ok() {
            self.body.push(input.to_string());
        }
    }

    fn eval_expr(&mut self, input: &str) {
        let shown = build_program(&self.top, &self.body, Some(input));
        if self.has_no_value(&shown) {
            let mut body = self.body.clone();
            body.push(input.to_string());
            self.run(&build_program(&self.top, &body, None));
        } else {
            self.run(&shown);
        }
    }

    fn has_no_value(&self, source: &str) -> bool {
        use crate::types::Ty;
        let path = self.source_path();
        path.to_str()
            .and_then(|path| super::lsp::type_of_main_let(source, path, "__r"))
            .is_some_and(|ty| matches!(ty, Ty::Unit | Ty::Never))
    }

    fn run(&self, source: &str) {
        match self.run_wasm_fast(source) {
            Some(Ok(result)) => {
                let result = result.trim();
                if !result.is_empty() {
                    out(result);
                }
                return;
            }
            Some(Err(runtime_err)) => {
                if !runtime_err.is_empty() {
                    err(runtime_err.trim());
                }
                return;
            }
            None => {}
        }
        match self.compile_and_run(source) {
            Ok(result) => {
                let result = result.trim();
                if !result.is_empty() {
                    out(&format!("{}", result));
                }
            }
            Err(_) => {}
        }
    }

    fn run_wasm_fast(&self, source: &str) -> Option<Result<String, String>> {
        let path = self.source_path();
        std::fs::write(&path, source).ok()?;
        let exe = std::env::current_exe().ok()?;
        let out = std::process::Command::new(exe)
            .args(["run", path.to_str()?, "--target", "wasm"])
            .output()
            .ok()?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.success() {
            return Some(Ok(String::from_utf8_lossy(&out.stdout).to_string()));
        }
        if stderr.starts_with("Error: ") {
            return Some(Err(stderr.to_string()));
        }
        None
    }

    fn compile(&self, source: &str) -> Result<String, String> {
        let path = self.source_path();
        std::fs::write(&path, source).map_err(|e| e.to_string())?;
        let path_str = path.to_str().ok_or_else(|| format!("REPL source path is not valid UTF-8: {}", path.display()))?;
        crate::try_compile(path_str, false)
    }

    fn compile_quiet(&self, source: &str) -> Result<String, String> {
        crate::SUPPRESS_WARNINGS.store(true, std::sync::atomic::Ordering::Relaxed);
        let result = self.compile(source);
        crate::SUPPRESS_WARNINGS.store(false, std::sync::atomic::Ordering::Relaxed);
        result
    }

    fn compile_and_run(&self, source: &str) -> Result<String, String> {
        let rust_code = self.compile_quiet(source)?;
        let bin = super::cargo_ice::build_recovering_from_ice(&self.build_dir, || {
            super::cargo_build_generated(&rust_code, &self.build_dir, false)
        })?;
        let output = std::process::Command::new(&bin)
            .output()
            .map_err(|e| format!("execution failed: {}", e))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.is_empty() {
                err(&format!("{}", stderr.trim()));
            }
            return Err("runtime error".into());
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    fn source_path(&self) -> PathBuf {
        self.repl_dir.join(format!("repl-{}.almd", std::process::id()))
    }

    fn print_history(&self) {
        for (i, h) in self.history.iter().enumerate() {
            out(&format!("{:>3}  {}", i + 1, h));
        }
    }

    fn clear(&mut self) {
        self.top.clear();
        self.body.clear();
        out(&format!("Session cleared."));
    }
}

fn main_program(top: &[String], main: &str) -> String {
    let mut s = String::from("import io\n");
    for decl in top {
        s.push_str(decl);
        s.push('\n');
    }
    s.push_str(main);
    s.push('\n');
    s
}

fn build_program(top: &[String], body: &[String], expr: Option<&str>) -> String {
    let mut s = String::new();
    s.push_str("import io\n");
    for decl in top {
        s.push_str(decl);
        s.push('\n');
    }
    s.push_str("\neffect fn main() -> Unit = {\n");
    for line in body {
        s.push_str("  ");
        s.push_str(line);
        s.push('\n');
    }
    if let Some(e) = expr {
        s.push_str("  let __r = ");
        s.push_str(e);
        s.push('\n');
        s.push_str("  io.print(\"${__r}\\n\")\n");
    }
    s.push_str("  io.print(\"\")\n");
    s.push_str("}\n");
    s
}

fn print_help() {
    out(&format!("Commands:"));
    out(&format!("  :q, :quit    Exit"));
    out(&format!("  :h, :help    Show this help"));
    out(&format!("  :history     Show evaluation history"));
    out(&format!("  :clear       Clear session state"));
    out("");
    out(&format!("Examples:"));
    out(&format!("  >>> 1 + 2"));
    out(&format!("  3"));
    out(&format!("  >>> let name = \"world\""));
    out(&format!("  >>> \"Hello, \" + name"));
    out(&format!("  Hello, world"));
}
