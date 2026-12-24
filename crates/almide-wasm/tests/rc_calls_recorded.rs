use std::sync::{Mutex, MutexGuard, PoisonError};

static COLLECTOR: Mutex<()> = Mutex::new(());

fn hold() -> MutexGuard<'static, ()> {
    COLLECTOR.lock().unwrap_or_else(PoisonError::into_inner)
}

fn anchors_verdict(text: &str) -> Result<(), String> {
    use almide::wasm_route::{render_wasm_routed, ModuleSource, RouteOptions};
    let _one = hold();
    let rel = "rc_calls_recorded.almd";
    almide_wasm::witness::start_collecting();
    let opts = RouteOptions { library: true, ..RouteOptions::default() };
    let routed = render_wasm_routed(rel, text, ModuleSource::Disk { dep_paths: &[] }, opts).map_err(|e| format!("{e:?}"))?;
    let shipped = routed.stock_wasi().map_err(|e| format!("{e}"))?;
    let (_, fmap) = almide_wasm_run::wasi::to_wasi_mapped(&routed.bytes, &routed.host_ops).map_err(|e| format!("{e}"))?;
    let ((records, uncertified), anchors, coverage) =
        almide_wasm::witness::bundle::records_with_anchors(&routed.bytes, &shipped, None, &fmap)?;
    let bundle = almide_wasm::witness::bundle::render("rc_calls_recorded", rel, None, &records, &uncertified, Some(&coverage));
    almide_anchor_check::check(&shipped, bundle.as_bytes(), &anchors).map(|_| ())
}

fn recorded(text: &str) {
    if let Err(e) = anchors_verdict(text) {
        panic!("{e}\n{text}");
    }
}

#[test]
fn standard_input_is_read_through_blocks_that_are_released() {
    recorded("import io\n\neffect fn main() -> Unit = println(io.read_all())\n");
    recorded("import io\n\neffect fn main() -> Unit = println(io.read_line() ?? \"end\")\n");
}

#[test]
fn an_http_body_is_made_text_through_blocks_that_are_released() {
    recorded(
        "import http\n\neffect fn fetch(u: String) -> Result[String, String] = http.get(u)\n\neffect fn main() -> Unit = println(fetch(\"http://127.0.0.1:1/\") ?? \"none\")\n",
    );
}

#[test]
fn a_random_draw_releases_its_bytes_and_shares_what_it_picks() {
    for draw in ["float.to_string(random.float())", "random.choice(xs) ?? \"none\"", "list.join(random.shuffle(xs), \" \")"] {
        recorded(&format!(
            "import random\n\neffect fn main() -> Unit = {{\n  let xs = [\"a\" + int.to_string(1), \"b\"]\n  println({draw})\n  println(list.join(xs, \" \"))\n}}\n"
        ));
    }
}

#[test]
fn nested_map_sets_each_release_the_key_they_do_not_store() {
    for depth in 2..=5 {
        let built = (0..depth).fold("map.new()".to_string(), |m, i| format!("map.set({m}, \"k{i}\", {i})"));
        recorded(&format!("fn main() -> Unit = {{\n  let m = {built}\n  println(int.to_string(map.len(m)))\n}}\n"));
    }
}

#[test]
fn a_flattened_option_shares_what_it_hands_out() {
    recorded(
        "fn second(xs: List[String?]) -> String = option.flatten(list.get(xs, 1)) ?? \"\"\n\nfn main() -> Unit = println(second([some(\"a\"), some(\"b\" + int.to_string(1))]))\n",
    );
}

#[test]
fn each_chunk_of_a_file_fold_shares_the_start_value() {
    recorded(
        r#"import fs

effect fn main() -> Unit = {
  let parts = fs.fold_lines_chunked("lines.txt", 2, map.new(), (m: Map[String, Int], l: String) => map.set(m, l, 1))!
  println(int.to_string(list.len(parts)))
}
"#,
    );
}

#[test]
fn a_collection_read_from_a_record_is_released_when_it_is_copied() {
    for (ty, edit) in [
        ("Set[String]", "set.insert(b.held, k)"),
        ("Set[String]", "set.remove(b.held, k)"),
        ("Map[String, String]", "map.remove(b.held, k)"),
        ("Map[String, String]", "map.set(b.held, k, k)"),
        ("Map[String, Int]", "map.remove(b.held, k)"),
    ] {
        let empty = if ty.starts_with("Set") { "set.new()" } else { "map.new()" };
        let len = if ty.starts_with("Set") { "set.len" } else { "map.len" };
        recorded(&format!(
            "type Held = {{ n: Int, held: {ty} }}\n\nfn edit(b: Held, k: String) -> Held = Held {{ ...b, held: {edit} }}\n\nfn main() -> Unit = {{\n  let b = Held {{ n: 1, held: {empty} }}\n  println(int.to_string({len}(edit(edit(b, \"a\"), \"b\" + \"c\").held)))\n}}\n"
        ));
    }
}

#[test]
fn a_payload_evaluated_before_its_box_is_recorded_as_stored() {
    for made in ["some(part(s)!)", "ok(part(s)!)"] {
        let (ret, arm) = if made.starts_with("some") { ("String?", "some(x)") } else { ("Result[String, String]", "ok(x)") };
        recorded(&format!(
            "fn part(s: String) -> String! = if string.len(s) > 1 then ok(s + \"!\") else err(\"short \" + s)\n\nfn make(s: String) -> {ret}! = ok({made})\n\neffect fn main() -> Unit = {{\n  for s in [\"q\", \"qq\"] {{\n    match make(s) {{\n      ok({arm}) => println(x),\n      ok(_) => println(\"other\"),\n      err(e) => println(e),\n    }}\n  }}\n}}\n"
        ));
    }
}

#[test]
fn a_list_checked_in_a_loop_is_told_from_a_map_made_in_its_old_variable() {
    recorded(
        r#"fn count(ws: List[String]) -> Map[String, Int] =
  ws |> list.fold(map.new(), (m, w) => map.set(m, w, (map.get(m, w) ?? 0) + 1))

effect fn main() -> Unit = {
  let keys = list.range(0, 21) |> list.flat_map((n) => ["abcd", "abce"] |> list.map((p) => string.take(string.repeat(p, 6), n)))
  var m: Map[String, Int] = map.new()
  for k in keys {
    m[k] = (map.get(m, k) ?? 0) + 1
  }
  println("${map.len(m)} ${map.len(count(keys))}")
}
"#,
    );
}
