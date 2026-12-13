fn almide_stdout_try_flush() -> bool {
    let _ = std::io::Write::flush(&mut std::io::stdout());
    true
}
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
