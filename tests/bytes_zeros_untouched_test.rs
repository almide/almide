#![cfg(unix)]

#[path = "support/cpu_time.rs"]
mod cpu_time;
use cpu_time::reap_cpu_time;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SOURCE: &str = r#"import env

effect fn main() -> Unit = {
  let n = int.parse(list.last(env.args()) ?? "0") ?? 0
  var b = bytes.buf(n)
  bytes.put_int(b, n - 1, 9, U8)
  println("${bytes.len(b)} ${bytes.get_int(b, n - 1, U8)} ${bytes.get_int(b, n / 2, U8)} ${bytes.get_int(b, 0, U8)}")
}
"#;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

fn built() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-bytes-zeros-untouched-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("zeros.almd"), SOURCE).expect("write");
    let o = Command::new(env!("CARGO_BIN_EXE_almide")).args(["build", "zeros.almd", "-o", "zeros"]).current_dir(&dir).output().expect("almide");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    dir
}

fn cpu_time_of(dir: &PathBuf, n: u64) -> Duration {
    let started = Instant::now();
    let mut child = Command::new(dir.join("zeros")).arg(n.to_string()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("spawn");
    let (mut out, mut err) = (child.stdout.take().expect("stdout"), child.stderr.take().expect("stderr"));
    let (code, cpu) = reap_cpu_time(child, started, Duration::from_secs(120)).unwrap_or_else(|| panic!("a Buf of {n} zero bytes was not made in 120 s"));
    let (mut said, mut complained) = (String::new(), String::new());
    out.read_to_string(&mut said).expect("stdout");
    err.read_to_string(&mut complained).expect("stderr");
    assert_eq!((code, said.as_str()), (0, format!("{n} 9 0 0\n").as_str()), "{complained}");
    cpu
}

#[test]
fn a_buf_of_a_gib_of_zeros_costs_no_more_to_make_than_one_of_a_mib() {
    let dir = built();
    let small = cpu_time_of(&dir, MIB);
    let large = cpu_time_of(&dir, GIB);
    assert!(
        large < small + Duration::from_millis(250),
        "bytes.buf(1 GiB) took {large:?} of CPU time where bytes.buf(1 MiB) took {small:?}: its zero bytes were written, not handed over zeroed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
