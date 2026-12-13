pub(crate) fn enabled(var: &str) -> bool {
    almide_base::env::flag(var)
}

pub(crate) fn enabled_for(var: &str, want: &str) -> bool {
    almide_base::env::var(var).is_some_and(|v| v == want)
}

pub(crate) fn trace(var: &str, line: impl FnOnce() -> String) {
    if enabled(var) {
        eprintln!("{}", line());
    }
}

pub(crate) fn trace_for(var: &str, want: &str, line: impl FnOnce() -> String) {
    if enabled_for(var, want) {
        eprintln!("{}", line());
    }
}
