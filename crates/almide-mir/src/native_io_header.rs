// A forced server stop flushes through this (ADR-0020 §5.6). std's stdout is
// one line-buffered handle for the process, so what any thread printed is in
// it; the flush waits only for a write in progress.
fn almide_stdout_try_flush() -> bool {
    let _ = std::io::Write::flush(&mut std::io::stdout());
    true
}
// The native floor shares std's line-buffered stdout with its println shims.
// A threaded fan substitutes its timeline sink for these three functions.
fn almide_stdout_flush() {
    let _ = std::io::Write::flush(&mut std::io::stdout());
}
fn almide_stdout_write_bytes(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    let _ = std::io::Write::write_all(&mut out, bytes);
    if bytes.contains(&b'\n') || std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        let _ = std::io::Write::flush(&mut out);
    }
}
fn almide_stderr_write_bytes(bytes: &[u8]) {
    almide_stdout_flush();
    let _ = std::io::Write::write_all(&mut std::io::stderr().lock(), bytes);
}
