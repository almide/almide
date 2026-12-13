const STACK_GLUE: &str = r#"
VIS fn almide_stack_guard_install() {
    #[cfg(all(any(target_os = "linux", target_os = "macos"), not(miri)))]
    almide_stack_guard::install();
    // A host module's worker threads (`http.serve`) are the fan workers':
    // the main thread's stack and this handler.
    let _ = ALMIDE_HOST_WORKER.set((almide_worker_thread, almide_stack_guard_register));
}
VIS fn almide_stack_guard_register() {
    #[cfg(all(any(target_os = "linux", target_os = "macos"), not(miri)))]
    almide_stack_guard::register();
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn almide_stack_guard_stdout() {
    // Never waits and never makes the buffer: a writer the overflow
    // interrupted keeps the lock, and its partial line stays unwritten.
    if let Ok(held) = ALMIDE_STDOUT_BUF.try_lock() {
        if let Some(w) = held.as_ref() {
            almide_stack_guard::raw_write(1, w.buffer());
        }
    }
}
"#;

pub(crate) fn stack_guard_prelude(vis: &str) -> String {
    let mut s = String::from(almide_base::native_stack_guard::NATIVE_STACK_GUARD);
    s.push_str(&STACK_GLUE.replace("VIS ", vis));
    s
}
