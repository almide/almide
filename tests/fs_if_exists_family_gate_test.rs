#[test]
fn fs_if_exists_family_is_exactly_the_content_readers() {
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib/fs.almd"),
    )
    .expect("read stdlib/fs.almd");
    for f in [
        "fn read_text_if_exists(path: String) -> Result[String?, String]",
        "fn read_bytes_if_exists(path: String) -> Result[Bytes?, String]",
        "fn read_lines_if_exists(path: String) -> Result[List[String]?, String]",
    ] {
        assert!(src.contains(f), "content-reader family cell missing: {f}");
    }
    let count = src.matches("_if_exists(").count();
    assert_eq!(
        count, 3,
        "the _if_exists family changed size ({count} != 3) — update the family \
         rule (stdlib/fs.almd comment + this gate) in the same PR"
    );
}
