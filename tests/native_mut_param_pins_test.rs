use std::io::Write;
use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn run_prints(name: &str, files: &[(&str, &str)], expected: &str) {
    let dir = std::env::temp_dir().join(format!("almd_ddd_pins_{name}_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("almide.toml"),
        "[package]\nname = \"pins\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    )
    .unwrap();
    for (rel, src) in files {
        let file = dir.join(rel);
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(src.as_bytes()).unwrap();
    }
    let entry = dir.join(files[0].0);
    let out = Command::new(almide_bin())
        .args(["run", entry.to_str().unwrap()])
        .output()
        .expect("failed to spawn almide");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    std::fs::remove_dir_all(&dir).ok();
    assert!(
        out.status.success(),
        "[{name}] almide run (native) failed — the pinned native codegen bug is back?\n{stderr}"
    );
    assert_eq!(stdout.trim_end(), expected, "[{name}] wrong output");
}

#[test]
fn cross_module_receiver_borrow_mode_native() {
    run_prints(
        "recv_mode",
        &[
            (
                "src/main.almd",
                "import self.m\nimport io\n\n\
                 effect fn main() -> Unit = {\n  \
                   io.print(int.to_string(m.Box { n: 21 }.twice()))\n  \
                   let b = m.Box { n: 5 }\n  \
                   io.print(int.to_string(b.twice()))\n}\n",
            ),
            ("src/m.almd", "type Box = { n: Int }\n\nfn Box.twice(self) -> Int = self.n * 2\n"),
        ],
        "4210",
    );
}

#[test]
fn cross_module_mut_receiver_native() {
    run_prints(
        "mut_recv",
        &[
            (
                "src/main.almd",
                "import self.m\nimport io\n\n\
                 effect fn main() -> Unit = {\n  \
                   var b = m.Box { n: 1 }\n  \
                   b.bump(4)\n  \
                   io.print(int.to_string(b.n))\n  \
                   b.bump(2)\n  \
                   io.print(int.to_string(b.n))\n}\n",
            ),
            (
                "src/m.almd",
                "type Box = { n: Int }\n\n\
                 fn Box.bump(mut self: Box, by: Int) -> Unit = { self.n = self.n + by }\n",
            ),
        ],
        "57",
    );
}

#[test]
fn mut_param_whole_assign_native() {
    run_prints(
        "whole_assign",
        &[(
            "src/main.almd",
            "import io\n\n\
             type Box = { n: Int }\n\n\
             fn swap_in(mut b: Box, by: Int) -> Unit = { b = Box { n: b.n + by } }\n\n\
             effect fn main() -> Unit = {\n  \
               var b = Box { n: 1 }\n  \
               swap_in(b, 4)\n  \
               io.print(int.to_string(b.n))\n  \
               swap_in(b, 15)\n  \
               io.print(int.to_string(b.n))\n}\n",
        )],
        "520",
    );
}

#[test]
fn mut_param_protocol_bound_native() {
    run_prints(
        "proto_bound",
        &[(
            "src/main.almd",
            "import io\n\n\
             protocol Counter {\n  \
               fn bump(mut self: Self, by: Int) -> Unit\n  \
               fn read(self) -> Int\n}\n\n\
             type Tally: Counter = { n: Int }\n\n\
             fn Tally.bump(mut self: Tally, by: Int) -> Unit = { self.n = self.n + by }\n\n\
             fn Tally.read(self) -> Int = self.n\n\n\
             fn bump_twice[C: Counter](mut c: C) -> Int = {\n  \
               c.bump(1)\n  \
               c.bump(2)\n  \
               c.read()\n}\n\n\
             effect fn main() -> Unit = {\n  \
               var t = Tally { n: 10 }\n  \
               let r = bump_twice(t)\n  \
               io.print(int.to_string(r))\n  \
               io.print(int.to_string(t.n))\n}\n",
        )],
        "1313",
    );
}

#[test]
fn borrowed_param_field_and_index_assign_native() {
    run_prints(
        "field_idx_own",
        &[(
            "src/main.almd",
            "import io\n\n\
             type Tag = { name: String, n: Int }\n\n\
             fn retag(mut t: Tag, s: String) -> Unit = { t.name = s t.n = t.n + 1 }\n\n\
             fn set_slot(mut xs: List[String], s: String) -> Unit = { xs[0] = s }\n\n\
             effect fn main() -> Unit = {\n  \
               var a = Tag { name: \"orig\", n: 0 }\n  \
               retag(a, \"fresh\")\n  \
               io.print(a.name)\n  \
               io.print(int.to_string(a.n))\n  \
               var l = [\"x\", \"y\"]\n  \
               set_slot(l, \"z\")\n  \
               io.print(list.join(l, \",\"))\n}\n",
        )],
        "fresh1z,y",
    );
}
