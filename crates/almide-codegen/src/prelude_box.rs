const BODY: &str = include_str!("prelude_box_body.rs");

pub(crate) fn box_prelude(vis: &str) -> String {
    BODY.replace("pub ", vis)
}
