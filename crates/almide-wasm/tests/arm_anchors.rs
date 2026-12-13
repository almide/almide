use almide::wasm_route::{render_wasm_routed, ModuleSource, RouteOptions};

const ARMS: &str = "fn width(c: Bool, x: Int) -> Int = {
  var n = 0
  if c then { n = string.len(int.to_string(x) + \"a\") } else { n = string.len(int.to_string(x) + \"bb\") }
  n
}

effect fn main() -> Unit = println(\"${width(true, 12)} ${width(false, 345)}\")
";

#[test]
fn both_arms_of_an_if_stay_anchored_after_the_unused_locals_are_dropped() {
    almide_wasm::witness::start_collecting();
    let opts = RouteOptions { library: true, ..RouteOptions::default() };
    let routed = render_wasm_routed("arms.almd", ARMS, ModuleSource::Disk { dep_paths: &[] }, opts).expect("the program builds");
    let (shipped, fmap) = almide_wasm_run::wasi::to_wasi_mapped(&routed.bytes, &routed.host_ops).expect("the module ships");
    let ((_, _), anchors, _) =
        almide_wasm::witness::bundle::records_with_anchors(&routed.bytes, &shipped, None, &fmap).expect("the anchors locate");
    let frames = anchors.lines().find(|l| l.starts_with("rc ")).expect("the rc frames");
    let width = frames.split(';').find(|f| f.contains('(')).expect("the frame with the branch");
    let (then, other) = width.split_once('|').unwrap().1.split_once('|').expect("two arms");
    for arm in [then, other] {
        let at = arm.split('^').nth(1).unwrap_or_else(|| panic!("an arm lost its anchor: {width}"));
        assert!(at.starts_with('@') && !at.starts_with("@?"), "an arm is anchored to no instruction: {width}");
    }
}
