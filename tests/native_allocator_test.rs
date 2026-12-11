//! A native module may set the program's allocator (#5130): a `native/*.rs`
//! shim with a `#[global_allocator]`, as a `[native-deps]` mimalloc is
//! installed. The release build then links no backtrace split (its printer
//! allocates through the default allocator), and `--heap-cap`, which sets its
//! own allocator, is refused with a reason instead of rustc's duplicate
//! `#[global_allocator]` error. The allocator here is std's `System` wrapped
//! in a counter, so the test needs no crate from the network.

use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

const COUNTING: &str = r#"pub struct Counting;
pub static ALLOCATIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
// SAFETY: every call is forwarded to the system allocator unchanged.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, l) }
    }
}
#[global_allocator]
static ALMIDE_NATIVE_GLOBAL: Counting = Counting;
pub fn allocations() -> i64 {
    ALLOCATIONS.load(std::sync::atomic::Ordering::Relaxed) as i64
}
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("native")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("almide.toml"), "[package]\nname = \"alloc\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(root.join("native/counting.rs"), COUNTING).unwrap();
    std::fs::write(
        root.join("src/main.almd"),
        "@extern(rust, \"crate::counting\", \"allocations\")\nfn allocations() -> Int\n\neffect fn main() -> Unit = {\n  let xs = list.range(0, 1000) |> list.map((i) => int.to_string(i))\n  println(\"${list.len(xs)} ${allocations() > 0}\")\n}\n",
    )
    .unwrap();
    dir
}

#[test]
fn a_native_allocator_serves_the_release_build() {
    let dir = project();
    let out = dir.path().join("bin");
    let built = Command::new(almide())
        .args(["build", "src/main.almd", "--release", "-o"])
        .arg(&out)
        .current_dir(dir.path())
        .output()
        .expect("run almide");
    assert!(built.status.success(), "build failed: {}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&out).output().expect("run the binary");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "1000 true\n");
}

#[test]
fn heap_cap_is_refused_beside_a_native_allocator() {
    let dir = project();
    let built = Command::new(almide())
        .args(["build", "src/main.almd", "--heap-cap", "1000000", "-o", "bin"])
        .current_dir(dir.path())
        .output()
        .expect("run almide");
    assert!(!built.status.success());
    let err = String::from_utf8_lossy(&built.stderr);
    assert!(err.contains("--heap-cap sets the program's allocator, and a native module of this project sets it too"), "{err}");
}
