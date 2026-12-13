/// The deepest container nesting a JSON value may have.
pub const JSON_MAX_DEPTH: usize = 1000;

/// The err text for a value nested past [`JSON_MAX_DEPTH`].
pub fn json_depth_error() -> String {
    format!("json: nesting deeper than {}", JSON_MAX_DEPTH)
}
