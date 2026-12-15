/// Multibyte / Unicode string literals.
///
/// `to_upper`/`to_lower`/`capitalize` are ASCII-only on WASM but
/// full-Unicode natively (tracked divergence — see MEMORY), so the pool
/// is deliberately heavy on cased non-ASCII, length-changing folds
/// (`ß`→`SS`), combining sequences, and astral-plane scalars. These are
/// the inputs most likely to surface both the *known* case-fold gap and
/// any *new* string op that forgets multibyte handling.
pub const STRING_POOL: &[&str] = &[
    "",
    "hello",
    "Hello, World!",
    "日本語",
    "café",
    "cafe\u{0301}",
    "ß",
    "ﬀ",
    "Ⅷ",
    "İ",
    "ΑΒΓ",
    "αβγ",
    "Привет",
    "😀",
    "👨‍👩‍👧",
    "a\tb\nc",
    "  spaced  ",
    "\u{00A0}nbsp\u{2003}",
    "Ǆ",
    "ﬁle",
];

/// Float literals stressing formatting and rounding.
///
/// `float.to_string` round-tripping and correctly-rounded `float.parse`
/// are historic divergence clusters (Dragon4 / dec2flt). The pool spans
/// signed zero, subnormals, the largest finite magnitude, and the
/// canonical `0.1 + 0.2` shape whose shortest-decimal printing differs
/// if either target's formatter is wrong.
pub const FLOAT_POOL: &[f64] = &[
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.1,
    0.2,
    0.3,
    3.141_592_653_589_793,
    2.718_281_828_459_045,
    1e300,
    1e-300,
    5e-324,
    1.797_693_134_862_315_7e308,
    123_456_789.123_456_79,
    0.000_001,
    1_000_000.0,
    100.0,
    -42.5,
];

/// Integer literals at and around 64-bit boundaries.
///
/// Int width conversions (`to_u32`, `to_int8`, wrapping ops) and
/// overflow behaviour are codegen-sensitive. The pool pins both
/// extremes, the sign boundary, and small values used as indices/counts.
pub const INT_POOL: &[i64] = &[
    0,
    1,
    -1,
    2,
    7,
    10,
    42,
    255,
    256,
    -128,
    127,
    65535,
    2_147_483_647,
    -2_147_483_648,
    4_294_967_295,
    9_223_372_036_854_775_807,
    -9_223_372_036_854_775_808,
    1_000_000,
];

/// Small non-negative integers for loop counts, indices, and list
/// sizes — kept tiny so generated programs terminate fast and produce
/// compact output. Separate from `INT_POOL` (which probes boundaries)
/// because using `i64::MAX` as a `repeat` count would be catastrophic.
pub const SMALL_COUNT_POOL: &[i64] = &[0, 1, 2, 3, 4, 5];

/// Boolean literals (trivial, but kept as a table for symmetry so the
/// term generator never special-cases a type).
pub const BOOL_POOL: &[bool] = &[true, false];

/// Identifier stems for generated bindings. Short, collision-resistant
/// within a single program because the generator suffixes a fresh
/// counter (`v0`, `v1`, …) — the stem only adds readability to repros.
pub const VAR_STEMS: &[&str] = &["v", "x", "y", "acc", "tmp", "n", "s"];
