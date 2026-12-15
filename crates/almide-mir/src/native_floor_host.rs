const HOST_MODULES: &[&str] = &["fs", "unix"];

fn host_source(module: &str) -> Option<&'static str> {
    almide_codegen::generated::rust_runtime::RUST_RUNTIME_MODULES
        .iter()
        .find(|(m, _)| *m == module)
        .map(|(_, s)| *s)
}

fn host_module_of_text_in(idx: &RuntimeIndex, text: &str) -> Option<&'static str> {
    let t = text.as_ptr() as usize;
    if let Some(m) = idx.host_built.get(&t) {
        return Some(m);
    }
    HOST_MODULES.iter().copied().find(|m| {
        host_source(m).is_some_and(|src| {
            let s = src.as_ptr() as usize;
            t >= s && t + text.len() <= s + src.len()
        })
    })
}

fn host_own_names(module: &str) -> &'static BTreeSet<&'static str> {
    static OWN: OnceLock<Vec<(&'static str, BTreeSet<&'static str>)>> = OnceLock::new();
    static NONE: BTreeSet<&'static str> = BTreeSet::new();
    let all = OWN.get_or_init(|| {
        HOST_MODULES
            .iter()
            .map(|m| {
                let mut out = BTreeSet::new();
                if let Some(src) = host_source(m) {
                    out.extend(defined_names(src));
                    out.extend(thread_local_names(src));
                }
                (*m, out)
            })
            .collect()
    });
    all.iter().find(|(m, _)| *m == module).map_or(&NONE, |(_, s)| s)
}
