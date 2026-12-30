fn anchors_verdict(rel: &str, text: &str) -> Result<String, String> {
    use almide::wasm_route::{render_wasm_routed, ModuleSource, RouteOptions};
    almide_wasm::witness::start_collecting();
    let opts = RouteOptions { library: true, ..RouteOptions::default() };
    let routed = render_wasm_routed(rel, text, ModuleSource::Disk { dep_paths: &[] }, opts).map_err(|e| format!("{e:?}"))?;
    let shipped = routed.stock_wasi().map_err(|e| format!("{e}"))?;
    let (_, fmap) = almide_wasm_run::wasi::to_wasi_mapped(&routed.bytes, &routed.host_ops).map_err(|e| format!("{e}"))?;
    let ((records, uncertified), anchors, coverage) =
        almide_wasm::witness::bundle::records_with_anchors(&routed.bytes, &shipped, None, &fmap)?;
    let bundle = almide_wasm::witness::bundle::render("fan_arm_anchors", rel, None, &records, &uncertified, Some(&coverage));
    almide_anchor_check::check(&shipped, bundle.as_bytes(), &anchors).map(|r| r.init_sites.to_string())
}

const FAN_SITE: &str = "__fan_site_";

const ARMS: &str = r#"type P = { n: Int, tag: String }

fn made(n: Int) -> P = { n: n * 2, tag: "t${n}" }

fn picked(xs: List[Int], i: Int) -> Int = xs[i] + (list.get(xs, i + 1) ?? 0)

fn grown(n: Int) -> List[Int] = {
  var ys = [n, n + 1]
  for k in 0..<n {
    list.push(ys, k)
  }
  ys[0] = n * 3
  ys
}

fn checked(n: Int) -> Result[String, String] = if n > 0 then ok("p${n}") else err("neg")

effect fn main() -> Unit = {
  let xs = [4, 5, 6]
  let (p, a, g) = fan {
    made(xs[0])
    picked(xs, 1)
    grown(xs[2])
  }
  println("${p.n} ${p.tag} ${a} ${g}")
  let (s, t) = fan {
    checked(list.len(xs))
    checked(2)
  }
  println("${s} ${t}")
}
"#;

#[test]
fn arms_offered_to_a_parallel_host_leave_no_event_of_their_pruned_function_in_the_certificate() {
    let ir = almide_spine::s5::lower_to_ir("fan_arm_anchors.almd", ARMS).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the arms");
    let sites = |b: &[u8]| b.windows(FAN_SITE.len()).filter(|w| *w == FAN_SITE.as_bytes()).count();
    assert!(sites(&bytes) >= 2, "both blocks are offered to the host");
    let init_sites = anchors_verdict("fan_arm_anchors.almd", ARMS).unwrap_or_else(|e| panic!("the anchor check refuses the arms: {e}"));
    assert_ne!(init_sites, "0", "the shipped bodies keep their sites");
}
