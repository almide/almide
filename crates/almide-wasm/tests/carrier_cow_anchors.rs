fn anchors_verdict(rel: &str, text: &str) -> Result<String, String> {
    use almide::wasm_route::{render_wasm_routed, ModuleSource, RouteOptions};
    almide_wasm::witness::start_collecting();
    let opts = RouteOptions { library: true, ..RouteOptions::default() };
    let routed = render_wasm_routed(rel, text, ModuleSource::Disk { dep_paths: &[] }, opts).map_err(|e| format!("{e:?}"))?;
    let shipped = routed.stock_wasi().map_err(|e| format!("{e}"))?;
    let (_, fmap) = almide_wasm_run::wasi::to_wasi_mapped(&routed.bytes, &routed.host_ops).map_err(|e| format!("{e}"))?;
    let ((records, uncertified), anchors, coverage) =
        almide_wasm::witness::bundle::records_with_anchors(&routed.bytes, &shipped, None, &fmap)?;
    let bundle = almide_wasm::witness::bundle::render("carrier_cow_anchors", rel, None, &records, &uncertified, Some(&coverage));
    almide_anchor_check::check(&shipped, bundle.as_bytes(), &anchors).map(|r| r.init_sites.to_string())
}

const SHARED: &str = r#"fn f(x: String) -> Option[Option[String]] = some(some(x + "!"))

fn g(x: Option[Option[String]]) -> Option[Option[String]] = x

fn m(y: Option[Option[String]]) -> Option[String] = g(y)!

fn r(x: String) -> Result[String, String] = ok(x + "?")

fn same(x: Result[String, String]) -> Result[String, String] = x

fn opt(y: Result[String, String]) -> String = same(y)? ?? "z"

fn res(y: Result[String, String]) -> Result[String, String] = ok(same(y)! + ".")

fn main() -> Unit = {
  let y = f("ab")
  let a = m(y)
  let b = m(y)
  println("${a ?? "none"} ${b ?? "none"}")
  let s = r("cd")
  println("${opt(s)} ${opt(s)} ${res(s) ?? "-"} ${res(s) ?? "-"}")
}
"#;

#[test]
fn a_carrier_made_unique_before_its_payload_is_moved_out_passes_the_anchor_check() {
    if let Err(e) = anchors_verdict("carrier_cow_anchors.almd", SHARED) {
        panic!("the anchor check refuses the carrier uniqueness step: {e}");
    }
}
