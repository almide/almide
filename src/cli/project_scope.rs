pub(crate) fn confined(root: &std::path::Path, base: &std::path::Path, p: &str, key: &str) -> Result<std::path::PathBuf, String> {
    if p.is_empty() || p.starts_with('-') {
        return Err(format!("argument `{}` = `{}` is not a path: a tool argument is never a flag", key, p));
    }
    let joined = base.join(p);
    let mut head = joined.as_path();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let real_head = loop {
        if let Ok(c) = head.canonicalize() {
            break c;
        }
        match (head.parent(), head.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                head = parent;
            }
            _ => return Err(format!("argument `{}` = `{}` does not resolve", key, p)),
        }
    };
    let mut real = real_head;
    for part in rest.iter().rev() {
        if part == ".." {
            real.pop();
        } else if part != "." {
            real.push(part);
        }
    }
    if !real.starts_with(root) {
        return Err(format!(
            "argument `{}` = `{}` is outside the project root {} — a tool serving a project only reads that project",
            key,
            p,
            root.display()
        ));
    }
    Ok(real)
}

pub(crate) fn is_skipped_dir(name: &str) -> bool {
    (name.starts_with('.') && name != "." && name != "..") || name == "target" || name == "node_modules"
}

pub(crate) fn has_ignore_marker(dir: &std::path::Path) -> bool {
    dir.join(".almideignore").is_file()
}
