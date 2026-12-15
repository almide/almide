use std::process::{Child, Stdio};

use crate::git_source::GitSource;

/// `ssh -o SendEnv=GIT_PROTOCOL [-p PORT] [-l USER] -- HOST git-upload-pack '/a/b[.git]'`,
/// with stdin and stdout piped for the git protocol.
pub fn launch(source: &GitSource, dot_git: bool) -> std::io::Result<Child> {
    let mut cmd = std::process::Command::new("ssh");
    cmd.arg("-o").arg("SendEnv=GIT_PROTOCOL");
    if let Some(port) = source.port {
        cmd.arg("-p").arg(port.to_string());
    }
    if let Some(user) = &source.user {
        cmd.arg("-l").arg(user.as_str());
    }
    cmd.arg("--")
        .arg(source.host.as_str())
        .arg(format!("git-upload-pack '{}'", source.remote_path(dot_git)))
        .env("GIT_PROTOCOL", "version=2")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
}
