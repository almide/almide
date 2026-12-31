thread_local! {
    static FAN_RENDERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn fan_rendered() -> bool {
    FAN_RENDERED.with(|c| c.get())
}

pub(crate) fn require_fan_runtime() {
    FAN_RENDERED.with(|c| c.set(true));
}

pub(crate) fn fan_rendered_reset() {
    FAN_RENDERED.with(|c| c.set(false));
}

fn split_arm_line(line: &str) -> Option<(String, String, String)> {
    let rest = line.trim().strip_prefix("let mut ")?.strip_suffix(';')?;
    let (lhs, expr) = rest.split_once(" = ")?;
    let (v, t) = lhs.split_once(": ")?;
    Some((v.to_string(), t.to_string(), expr.to_string()))
}

pub(crate) fn render_fan_group<'f>(
    func: &'f MirFunction,
    i: usize,
    ops: &mut impl Iterator<Item = (usize, &'f Op)>,
    sink: NativeSink<'_, '_>,
) -> Result<bool, LowerError> {
    let NativeSink { user_fns, sigs, tys, out, indent, used_shims } = sink;
    let Op::CallFn { name, .. } = &func.ops[i] else { return Ok(false) };
    let Some(arm) = crate::fan_native::arm(name) else { return Ok(false) };
    if arm.index != 0 {
        return Err(wall(format!("native: fan arm `{name}` reached before its group's first arm")));
    }
    let k = arm.count;
    let spawn = if arm.waits { "almide_fan_spawn_wait" } else { "almide_fan_spawn" };
    let mut handles = Vec::new();
    let mut spawns = String::new();
    let mut marks = String::new();
    for j in 0..k {
        let at = i + j;
        let want = crate::fan_native::arm_name(arm.group, j);
        let Some(Op::CallFn { dst, name, args, result }) = func.ops.get(at) else {
            return Err(wall(format!("native: fan group {} is not {k} consecutive arm calls", arm.group)));
        };
        if *name != want {
            return Err(wall(format!("native: fan group {} is not {k} consecutive arm calls", arm.group)));
        }
        for a in args {
            if let CallArg::Handle(v) = a {
                writeln!(marks, "almide_str_block::almide_str_mark_reachable(&{});", var(*v)).expect("writing to a String cannot fail");
            }
        }
        let mut line = String::new();
        render_call_fn(
            NativeCall { dst, name, args, result },
            NativeSink { user_fns, sigs, tys, out: &mut line, indent: 0, used_shims },
        )?;
        let Some((v, t, expr)) = split_arm_line(&line) else {
            return Err(wall(format!("native: fan arm `{name}` renders as more than one bound call")));
        };
        writeln!(
            spawns,
            "let __almide_fan_h{j} = {spawn}(__almide_s, || {{ let __almide_fan_e = almide_fan_enter(__almide_fan_g, {j}); {expr} }});"
        )
        .expect("writing to a String cannot fail");
        handles.push((v, t));
    }
    for _ in 1..k {
        ops.next();
    }
    let pad = "    ".repeat(indent);
    let vars: Vec<String> = handles.iter().map(|(v, _)| format!("mut {v}")).collect();
    let types: Vec<&str> = handles.iter().map(|(_, t)| t.as_str()).collect();
    let takes: Vec<String> = (0..k).map(|j| format!("almide_fan_take(__almide_fan_h{j})")).collect();
    for l in marks.lines() {
        writeln!(out, "{pad}{l}").expect("writing to a String cannot fail");
    }
    writeln!(out, "{pad}almide_stdout_flush();").expect("writing to a String cannot fail");
    writeln!(out, "{pad}let __almide_fan_go = almide_fan_group({k}); let __almide_fan_g = &__almide_fan_go;").expect("writing to a String cannot fail");
    writeln!(out, "{pad}let ({}): ({}) = std::thread::scope(|__almide_s| {{", vars.join(", "), types.join(", ")).expect("writing to a String cannot fail");
    for l in spawns.lines() {
        writeln!(out, "{pad}    {l}").expect("writing to a String cannot fail");
    }
    writeln!(out, "{pad}    ({})", takes.join(", ")).expect("writing to a String cannot fail");
    writeln!(out, "{pad}}});").expect("writing to a String cannot fail");
    FAN_RENDERED.with(|c| c.set(true));
    Ok(true)
}

pub(crate) fn fan_glue() -> String {
    let mut s = String::from(
        "// #4006 family H: the fan runtime (crates/almide-codegen/src/prelude_fan.rs, verbatim)\n\
         // and the glue this render's header needs.\n\
         use std::process::exit as almide_process_exit;\n\
         fn almide_stdout_try_flush() -> bool { let _ = std::io::Write::flush(&mut std::io::stdout()); true }\n\
         fn almide_stdout_with<R>(f: impl FnOnce(&mut std::io::StdoutLock<'static>) -> R) -> R { f(&mut std::io::stdout().lock()) }\n\
         fn almide_stdout_flush() { let _ = std::io::Write::flush(&mut std::io::stdout()); }\n\
         fn almide_stdout_write_bytes(bytes: &[u8]) { almide_out_write(false, bytes); }\n\
         fn almide_stderr_write_bytes(bytes: &[u8]) { almide_stdout_flush(); almide_out_write(true, bytes); }\n\
         fn almide_stdout_is_terminal() -> bool { std::io::IsTerminal::is_terminal(&std::io::stdout()) }\n\
         fn almide_stack_guard_register() {\n    #[cfg(all(any(target_os = \"linux\", target_os = \"macos\"), not(miri)))]\n    almide_stack_guard::register();\n}\n\
         fn almide_v1_out(err: bool, args: std::fmt::Arguments<'_>, newline: bool) {\n\
         \x20   if almide_fan_active() { let mut v: std::vec::Vec<u8> = std::vec::Vec::new(); let _ = std::io::Write::write_fmt(&mut v, args); if newline { v.push(b'\\n'); } return almide_out_write(err, &v); }\n\
         \x20   if err { let mut e = std::io::stderr().lock(); let _ = std::io::Write::write_fmt(&mut e, args); if newline { let _ = std::io::Write::write_all(&mut e, b\"\\n\"); } }\n\
         \x20   else { let mut o = std::io::stdout().lock(); let _ = std::io::Write::write_fmt(&mut o, args); if newline { let _ = std::io::Write::write_all(&mut o, b\"\\n\"); } }\n\
         }\n\
         macro_rules! println { () => { almide_v1_out(false, format_args!(\"\"), true) }; ($($a:tt)*) => { almide_v1_out(false, format_args!($($a)*), true) }; }\n\
         macro_rules! print { ($($a:tt)*) => { almide_v1_out(false, format_args!($($a)*), false) }; }\n\
         macro_rules! eprintln { () => { almide_v1_out(true, format_args!(\"\"), true) }; ($($a:tt)*) => { almide_v1_out(true, format_args!($($a)*), true) }; }\n\
         macro_rules! eprint { ($($a:tt)*) => { almide_v1_out(true, format_args!($($a)*), false) }; }\n\
         fn almide_v1_exit(code: i32) -> ! { almide_fan_trap_wait(); almide_at_exit_run(); almide_stdout_flush(); almide_process_exit(code) }\n",
    );
    s.push_str(&almide_codegen::fan_timeline_prelude_text());
    s.push('\n');
    s
}

pub(crate) fn route_exits(program: &str) -> String {
    let routed = crate::native_floor::route_process_exits(program, "almide_v1_exit")
        .replace(
            "if std::io::Write::write_all(&mut std::io::stdout().lock(), line).is_err() { print!(\"{}\", String::from_utf8_lossy(line)) }",
            "print!(\"{}\", String::from_utf8_lossy(line))",
        )
        .replace(STDOUT_LINE_DIRECT, "println!(\"{}\", args)")
        .replace(STDERR_LINE_DIRECT, "eprintln!(\"{}\", args)");
    for direct in [STDOUT_LINE_DIRECT, STDERR_LINE_DIRECT] {
        assert!(!routed.contains(direct), "fan render: a print shim still writes to the stream directly: {direct}");
    }
    routed
}

const STDOUT_LINE_DIRECT: &str = "almide_v1_fmt_line(&mut std::io::stdout().lock(), args, |a| print!(\"{}\\n\", a))";
const STDERR_LINE_DIRECT: &str = "almide_v1_fmt_line(&mut std::io::stderr().lock(), args, |a| eprint!(\"{}\\n\", a))";
