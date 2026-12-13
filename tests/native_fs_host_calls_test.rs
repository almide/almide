use std::path::Path;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn coq_list(list: &str) -> Vec<String> {
    let v = std::fs::read_to_string(root().join("proofs/NativeCalls.v")).unwrap();
    let start = v.find(&format!("Definition {list} ")).unwrap_or_else(|| panic!("NativeCalls.v defines {list}"));
    let body = &v[start..start + v[start..].find("].").expect("the list ends")];
    body.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

fn trusted_base_row(title: &str, prefix: &str) -> Vec<String> {
    let t = std::fs::read_to_string(root().join("proofs/TRUSTED_BASE.md")).unwrap();
    let start = t.find(title).unwrap_or_else(|| panic!("TRUSTED_BASE.md has the row {title}"));
    let row = &t[start..start + t[start..].find("\n\n").unwrap()];
    row.split('`').skip(1).step_by(2).filter(|n| n.starts_with(prefix)).map(str::to_string).collect()
}

#[test]
fn the_four_copies_of_the_named_set_agree() {
    let mir: Vec<String> = almide_mir::host_ops::NATIVE_FS_HOST_CALLS.iter().map(|s| s.to_string()).collect();
    let verify: Vec<String> = almide_verify::NATIVE_FS_HOST_CALLS.iter().map(|s| s.to_string()).collect();
    assert!(!mir.is_empty());
    assert_eq!(coq_list("native_fs_host_calls"), mir, "NativeCalls.v's native_fs_host_calls differs from host_ops::NATIVE_FS_HOST_CALLS");
    assert_eq!(verify, mir, "almide-verify's NATIVE_FS_HOST_CALLS differs from host_ops::NATIVE_FS_HOST_CALLS");
    assert_eq!(trusted_base_row("**Native fs host calls (#4006 class E).**", "almide_rt_fs_"), mir, "the TRUSTED_BASE.md row names a different set");
}

#[test]
fn the_four_copies_of_the_unix_set_agree() {
    let mir: Vec<String> = almide_mir::host_ops::NATIVE_UNIX_HOST_CALLS.iter().map(|s| s.to_string()).collect();
    let verify: Vec<String> = almide_verify::NATIVE_UNIX_HOST_CALLS.iter().map(|s| s.to_string()).collect();
    assert_eq!(mir.len(), 12);
    assert_eq!(coq_list("native_unix_host_calls"), mir, "NativeCalls.v's native_unix_host_calls differs from host_ops::NATIVE_UNIX_HOST_CALLS");
    assert_eq!(verify, mir, "almide-verify's NATIVE_UNIX_HOST_CALLS differs from host_ops::NATIVE_UNIX_HOST_CALLS");
    assert_eq!(trusted_base_row("**Native unix host calls.**", "almide_rt_unix_"), mir, "the TRUSTED_BASE.md row names a different set");
    let fs = almide_mir::host_ops::NATIVE_FS_HOST_CALLS.len();
    for (i, sym) in almide_mir::host_ops::NATIVE_UNIX_HOST_CALLS.iter().enumerate() {
        assert_eq!(almide_mir::host_ops::native_host_id(sym), Some(fs + i));
    }
    let rows = almide_mir::host_ops::native_row_host_calls().len();
    assert_eq!(almide_mir::host_ops::native_host_call_count(), fs + mir.len() + rows);
}

#[test]
fn the_row_calls_are_the_host_op_table_s_and_their_copies_agree() {
    use almide_mir::host_ops::{native_host_class, native_host_id, native_row_host_calls, CAP_MODULES, HOST_OPS};
    let mut derived: Vec<String> = Vec::new();
    for m in CAP_MODULES.iter().filter(|m| native_host_class(m).is_none()) {
        for row in HOST_OPS.iter().filter(|o| o.module == *m) {
            if !derived.iter().any(|s| s == row.symbol) {
                derived.push(row.symbol.to_string());
            }
        }
    }
    let mir: Vec<String> = native_row_host_calls().iter().map(|s| s.to_string()).collect();
    assert_eq!(mir, derived, "host_ops::native_row_host_calls is not the table's derivation");
    for module in ["process", "http", "net", "env"] {
        assert!(HOST_OPS.iter().any(|o| o.module == module && derived.iter().any(|s| s == o.symbol)), "{module}: no row call");
    }
    assert_eq!(coq_list("native_row_host_calls"), mir, "NativeCalls.v's native_row_host_calls differs from the derivation");
    let verify: Vec<String> = almide_verify::NATIVE_ROW_HOST_CALLS.iter().map(|s| s.to_string()).collect();
    assert_eq!(verify, mir, "almide-verify's NATIVE_ROW_HOST_CALLS differs from the derivation");
    let base = almide_mir::host_ops::NATIVE_FS_HOST_CALLS.len() + almide_mir::host_ops::NATIVE_UNIX_HOST_CALLS.len();
    for (i, sym) in native_row_host_calls().iter().enumerate() {
        assert_eq!(native_host_id(sym), Some(base + i));
    }
    for o in HOST_OPS {
        assert!(native_host_class(o.module).is_some() || mir.iter().any(|s| s == o.symbol), "{}.{}: no host id", o.module, o.func);
    }
}

#[test]
fn every_unix_host_op_is_named_and_served() {
    use almide_mir::host_ops::{HOST_OPS, NATIVE_UNIX_HOST_CALLS};
    let rows: Vec<&str> = HOST_OPS.iter().filter(|o| o.module == "unix").map(|o| o.symbol).collect();
    assert_eq!(rows.len(), NATIVE_UNIX_HOST_CALLS.len());
    for sym in NATIVE_UNIX_HOST_CALLS {
        let row = HOST_OPS.iter().find(|o| o.module == "unix" && o.symbol == *sym);
        let row = row.unwrap_or_else(|| panic!("{sym} is the symbol of no unix host op"));
        let call = format!("unix.{}", row.func);
        assert!(
            almide_mir::native_floor::has_native_host_route(&call),
            "{sym} is named but `{call}` is not on the native floor: {:?}",
            almide_mir::native_floor::refusal(&call)
        );
    }
}

#[test]
fn every_named_call_is_an_fs_host_op_the_floor_serves_and_every_served_one_is_named() {
    use almide_mir::host_ops::{HOST_OPS, NATIVE_FS_HOST_CALLS};
    for sym in NATIVE_FS_HOST_CALLS {
        let row = HOST_OPS.iter().find(|o| o.module == "fs" && o.symbol == *sym);
        let row = row.unwrap_or_else(|| panic!("{sym} is the symbol of no fs host op"));
        let call = format!("fs.{}", row.func);
        assert!(
            almide_mir::native_floor::has_native_host_route(&call),
            "{sym} is named but `{call}` is not on the native floor: {:?}",
            almide_mir::native_floor::refusal(&call)
        );
    }
    for o in HOST_OPS.iter().filter(|o| o.module == "fs") {
        let call = format!("fs.{}", o.func);
        if almide_mir::native_floor::has_native_host_route(&call) {
            assert!(NATIVE_FS_HOST_CALLS.contains(&o.symbol), "`{call}` is on the floor but {} is not named", o.symbol);
        }
    }
}

#[test]
fn named_host_boundary_accepts_optional_bytes_and_rejects_unknown_ids() {
    use almide_verify::{check, Property, NATIVE_FS_HOST_CALLS, NATIVE_UNIX_HOST_CALLS};
    let id = NATIVE_FS_HOST_CALLS.iter()
        .position(|name| *name == "almide_rt_fs_read_bytes_if_exists").unwrap();
    assert!(check(Property::NativeCalls, format!("||| {id}\nid").as_bytes()));
    let named = NATIVE_FS_HOST_CALLS.len() + NATIVE_UNIX_HOST_CALLS.len() + almide_verify::NATIVE_ROW_HOST_CALLS.len();
    assert!(check(Property::NativeCalls, format!("||| {}\nid", named - 1).as_bytes()));
    for unknown in [named, usize::MAX] {
        assert!(!check(Property::NativeCalls, format!("||| {unknown}\nid").as_bytes()));
    }
    assert!(!check(Property::NativeCalls, format!("||| {id}\nidd").as_bytes()));
    let poison = include_str!("../proofs/poisoned-certs/native-calls/4006-host-outside-set.cert");
    let host = poison.lines().next().unwrap().rsplit('|').next().unwrap();
    assert_eq!(host.parse::<usize>().unwrap(), named);
    assert!(!check(Property::NativeCalls, poison.as_bytes()));
}
