//! The host face of a module fn copies a `mut` parameter in and writes it back
//! after the call, beside the call's result `__almide_r`. The copy was named
//! `__almide_<param>`, so a parameter named `r` read the result back instead
//! of the buffer and the standard codegen's Rust did not compile (#5257).
use std::process::Command;

#[test]
fn a_mut_param_of_any_name_is_written_back() {
    for name in ["r", "b", "arg_r", "ret"] {
        let dir = tempfile::tempdir().expect("scratch");
        let write = |path: &str, body: String| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
            std::fs::write(path, body).expect("write");
        };
        write("almide.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n".into());
        write("src/buf.almd", format!("fn poke(mut {name}: Bytes, at: Int) -> Unit = bytes.put_u8({name}, at, 7)\n"));
        write(
            "src/main.almd",
            "import self.buf\n\nfn main() -> Unit = {\n  var b = bytes.zeros(4)\n  buf.poke(b, 1)\n  println(\"${bytes.get_u8(b, 1) ?? 0}\")\n}\n".into(),
        );
        // The standard codegen: the verified render never writes this face here.
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["run", "--no-verified", "src/main.almd"])
            .env("ALMIDE_NO_VERIFIED_OK", "1")
            .current_dir(dir.path())
            .output()
            .expect("almide run");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "7\n", "param `{name}`: {}", String::from_utf8_lossy(&out.stderr));
    }
}
