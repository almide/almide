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

fn tool_available() -> bool {
    Command::new(almide_bin()).arg("--version").output().is_ok()
}

fn emitted(source: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("almide-decode-borrow-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("prog.almd");
    std::fs::write(&src, source).unwrap();
    let output = Command::new(almide_bin())
        .args([src.to_str().unwrap(), "--target", "rust"])
        .output()
        .expect("failed to spawn almide");
    let rust = String::from_utf8_lossy(&output.stdout).to_string();
    std::fs::remove_dir_all(&dir).ok();
    assert!(output.status.success(), "--target rust emit failed:\n{}", String::from_utf8_lossy(&output.stderr));
    rust
}

const SRC: &str = "type Address: Codec = { city: String }\n\
    type User: Codec = { name: String, tags: List[String], address: Address, homes: List[Address], alt: Address? }\n\
    fn main() -> Unit = {\n\
      let v = value.object([(\"name\", value.string(\"a\")), (\"tags\", value.array([])), (\"address\", value.object([(\"city\", value.string(\"t\"))])), (\"homes\", value.array([]))])\n\
      match User.decode(v) { ok(u) => println(u.name), err(e) => println(e) }\n\
    }\n";

#[test]
fn derived_decode_takes_its_input_by_reference() {
    if !tool_available() { eprintln!("skipping: almide binary not available"); return; }
    let rust = emitted(SRC, "sig");
    assert!(rust.contains("pub fn User_decode(__almide_ir1_v: &AlmideValue)"), "derived decode must borrow its AlmideValue input:\n{}", grep(&rust, "_decode("));
    assert!(rust.contains("pub fn Address_decode(__almide_ir1_v: &AlmideValue)"), "nested record decode must borrow too:\n{}", grep(&rust, "_decode("));
    assert!(rust.contains("User_decode(&v)"), "the call site hands over a borrow, not a copy:\n{}", grep(&rust, "User_decode("));
    assert!(rust.contains("Address_decode((almide_rt_value_field_ref_at(__almide_ir1_v, \"address\", 2))?)"), "a nested field decodes a BORROW into the object — no copy of the field:\n{}", grep(&rust, "Address_decode("));
}

#[test]
fn every_field_read_is_a_borrowed_lookup() {
    if !tool_available() { eprintln!("skipping: almide binary not available"); return; }
    let rust = emitted(SRC, "field-ref");
    let decode = rust.lines().skip_while(|l| !l.starts_with("pub fn User_decode(")).take_while(|l| !l.starts_with('}')).collect::<Vec<_>>().join("\n");
    assert!(decode.contains("almide_rt_value_as_string((almide_rt_value_field_ref_at(__almide_ir1_v, \"name\", 0))?)"), "a primitive field is read straight off the borrowed lookup:\n{decode}");
    assert!(decode.contains("almide_rt___decode_list_string((almide_rt_value_field_ref_at(__almide_ir1_v, \"tags\", 1))?)"), "a List[String] field hands the primitive list decoder a borrow:\n{decode}");
    assert!(!decode.contains("almide_rt_value_field(__almide_ir1_v"), "an owned field lookup survived in the decode body — that is a copy nobody needs:\n{decode}");
}

#[test]
fn derived_field_reads_carry_their_declaration_slot() {
    if !tool_available() { eprintln!("skipping: almide binary not available"); return; }
    let rust = emitted(SRC, "slot");
    let decode = rust.lines().skip_while(|l| !l.starts_with("pub fn User_decode(")).take_while(|l| !l.starts_with('}')).collect::<Vec<_>>().join("\n");
    for (key, slot) in [("name", 0), ("tags", 1), ("address", 2), ("homes", 3)] {
        assert!(decode.contains(&format!("(almide_rt_value_field_ref_at(__almide_ir1_v, \"{key}\", {slot}))?")), "field `{key}` must carry slot {slot}:\n{decode}");
    }
    assert!(!decode.contains("almide_rt_value_field_ref(__almide_ir1_v"), "a derived field read without its slot hint:\n{decode}");
    let address = rust.lines().skip_while(|l| !l.starts_with("pub fn Address_decode(")).take_while(|l| !l.starts_with('}')).collect::<Vec<_>>().join("\n");
    assert!(address.contains("(almide_rt_value_field_ref_at(__almide_ir1_v, \"city\", 0))?"), "the nested record's own decode is hinted too:\n{address}");

    let user_src = "type Point: Codec = { x: Int, y: Int }\n\
        effect fn read_y(v: Value) -> Int = value.as_int(value.get(v, \"y\")!)!\n\
        effect fn main() -> Unit = {\n\
          let v = value.object([(\"x\", value.int(1)), (\"y\", value.int(2))])\n\
          println(int.to_string(read_y(v)!))\n\
        }\n";
    let rust = emitted(user_src, "slot-user");
    let read_y = rust.lines().skip_while(|l| !l.starts_with("pub fn read_y(")).take_while(|l| !l.starts_with('}')).collect::<Vec<_>>().join("\n");
    assert!(read_y.contains("almide_rt_value_get("), "the user's lookup is still a runtime field read:\n{read_y}");
    assert!(!read_y.contains("_field_ref_at("), "a user's value.get must not be slot-hinted:\n{read_y}");
}

#[test]
fn list_and_option_drivers_take_the_by_reference_twin() {
    if !tool_available() { eprintln!("skipping: almide binary not available"); return; }
    let rust = emitted(SRC, "drivers");
    assert!(rust.contains("almide_rt_value_decode_list_ref((almide_rt_value_field_ref_at(__almide_ir1_v, \"homes\", 3))?, Address_decode)"),
        "a List[Record] field must route to the `&AlmideValue` list driver with the by-ref element decoder:\n{}", grep(&rust, "decode_list"));
    assert!(!rust.contains("almide_rt_value_decode_list(&"), "the by-value list driver must never receive a borrow:\n{}", grep(&rust, "decode_list"));
    assert!(rust.contains("__decode_option_Address(__almide_ir1_v: &AlmideValue, __almide_ir1_key: AlmideString)"), "the derived option worker borrows its AlmideValue too:\n{}", grep(&rust, "__decode_option_Address"));
}

const OPT_MATRIX_SRC: &str = "type WithDefault: Codec = { city: String, zip: String = \"0\" }\n\
    type Plain: Codec = { city: String }\n\
    type Rec: Codec = { name: String, a: WithDefault?, b: Plain?, c: List[Int]?, d: Int?, tag: String = \"t\", xs: List[Int] = [] }\n\
    fn main() -> Unit = {\n\
      let v = value.object([(\"name\", value.string(\"a\"))])\n\
      match Rec.decode(v) { ok(r) => println(r.name), err(e) => println(e) }\n\
    }\n";

#[test]
fn primitive_option_and_default_helpers_borrow_the_document() {
    if !tool_available() { eprintln!("skipping: almide binary not available"); return; }
    let rust = emitted(OPT_MATRIX_SRC, "opt-matrix");
    for decode in ["WithDefault_decode", "Plain_decode", "Rec_decode"] {
        assert!(rust.contains(&format!("pub fn {decode}(__almide_ir1_v: &AlmideValue)")),
            "every derived decode borrows its document, defaulted fields or not (#2052):\n{}", grep(&rust, "_decode("));
    }
    assert!(rust.contains("almide_rt_value_decode_option_custom_ref(__almide_ir1_v, AlmideString::from(\"a\"), WithDefault_decode)"),
        "an Option[record-with-default] field routes to the by-reference option driver:\n{}", grep(&rust, "decode_option_custom"));
    assert!(rust.contains("almide_rt_value_decode_option_custom_ref(__almide_ir1_v, AlmideString::from(\"b\"), Plain_decode)"),
        "an Option[record] field routes to the by-reference option driver:\n{}", grep(&rust, "decode_option_custom"));
    assert!(!rust.contains("almide_rt_value_decode_option_custom("),
        "the by-value option driver must never be handed a borrowed document:\n{}", grep(&rust, "decode_option_custom"));
    assert!(rust.contains("almide_rt___decode_option_int(__almide_ir1_v, AlmideString::from(\"d\"))"),
        "a primitive Option field hands the helper the borrowed document, not a clone:\n{}", grep(&rust, "__decode_option_int"));
    assert!(rust.contains("almide_rt___decode_default_string(__almide_ir1_v, AlmideString::from(\"tag\")"),
        "a defaulted scalar field hands the helper the borrowed document:\n{}", grep(&rust, "__decode_default_string"));
    assert!(rust.contains("almide_rt___decode_default_list_int(__almide_ir1_v, AlmideString::from(\"xs\")"),
        "a defaulted list field hands the helper the borrowed document:\n{}", grep(&rust, "__decode_default_list_int"));
    assert!(!rust.contains("__almide_ir1_v.clone()"),
        "no whole-document clone survives in a derived decode:\n{}", grep(&rust, "__almide_ir1_v.clone()"));
}

fn grep(rust: &str, needle: &str) -> String {
    rust.lines().filter(|l| l.contains(needle)).collect::<Vec<_>>().join("\n")
}
