//! Program text for `xtarget-fuzz inspect` (proofs/stdlib-inspection.toml):
//! from one catalogued signature, the timing programs of criterion 2, the
//! diamond project of criterion 5. Text only — the runs and verdicts live in
//! `src/inspect.rs`.
//!
//! Instantiation is fixed, not random: every free type variable is `Int`
//! (a pinned Map-key / Result-error slot is `String`), so the same function
//! always yields the same programs and two runs measure the same thing.

use std::collections::HashMap;
use std::fmt::Write;

use super::catalogue::Signature;
use super::nominal;
use super::sig_type::SigType;
use super::types::{coll_module, render_print, GenType};
use super::Project;

/// One function, instantiated, with the parameter its size is measured in.
#[derive(Debug, Clone)]
pub struct Target {
    pub name: String,
    params: Vec<(String, SigType)>,
    subst: HashMap<String, GenType>,
    ret: GenType,
    /// The parameter scaled to `n` (the first List / Map / Set / String / Bytes / Matrix / Value one, else a
    /// size-like Int); `None`: the function has no size to scale.
    pub size_param: Option<usize>,
    /// A parameter of the return type: the function can rebind it in a loop,
    /// a tail call and a fold (criterion 2's use-shapes).
    pub rebind_param: Option<usize>,
    /// The `mut` parameter: bound with `var`, and in the diamond each path
    /// mutates its own copy and prints it.
    mut_param: Option<usize>,
    /// The function's [`SHAPE_RECIPES`] entry, if it has one.
    recipe: Option<&'static Recipe>,
    /// The function's [`ROUTED`] entry: its probes run inside a handler the
    /// router called, the routed request filling that parameter.
    routed: Option<&'static Routed>,
    /// An in-domain argument derived from the declaration ([`Domain`]),
    /// for the parameter at the index, when no recipe names the function.
    domain: Option<(usize, Domain)>,
    /// A type variable was free (not pinned by the signature): the function
    /// is inspected at a heap instantiation too ([`Self::new_filled`]).
    pub generic: bool,
    /// What the free type variables were bound to, as the verdicts label
    /// each instantiation (`Int`; `Bytes` for `[B: Body]` at the Int fill).
    pub vars: String,
    /// The bindings of a target whose type variables are all pinned (a Map
    /// key is String): its one instantiation is labelled with them, since it
    /// is the heap instantiation the ledger asks for.
    pub pinned: String,
    /// The literal-only parameters (E117): written inline at every call,
    /// never bound to a name first ([`Signature::literal_at`]).
    literal: Vec<(usize, &'static [&'static str])>,
    /// An `effect fn` (a hostless one, catalogue.rs): the diamond's paths
    /// are effect functions too.
    effect: bool,
    /// The decoder the result is observed through ([`super::catalogue::LEG_DEPENDENT_ENCODERS`]).
    observe: Option<&'static str>,
    /// A host-decided result (ADR-0027 D3): observed through its declared
    /// properties, never its value.
    verdict: Option<&'static super::verdicts::Verdict>,
    /// A `-> Never` function ([`super::catalogue::NEVER_RETURNING`]): every
    /// probe calls it once, as its last statement, and is judged by the
    /// exit it makes ([`Self::expected_exit`]); `ret` stands as `Unit`.
    never: bool,
}

/// An argument inside the function's domain, derived from its declaration
/// rather than from its name (#3671): the generic values made the parsers
/// return `err`, the checked conversions `none`, and those runs measured the
/// refusal instead of the function.
#[derive(Debug, Clone, PartialEq)]
enum Domain {
    /// The inverse of a decoder `X -> Result[P]` / `Option[P]`: what its
    /// module's own producer `P -> X` makes of a payload — a payload of size
    /// n when P has a size. A numeral (an Int or Float printed by its own
    /// module) has no size of its own, so it scales by n leading zero digits,
    /// which every positional numeral reads as the same number.
    Inverse {
        producer: String,
        payload: GenType,
        numeral: bool,
    },
}

impl Domain {
    fn expr(&self, n: u64) -> String {
        match self {
            Domain::Inverse {
                producer,
                payload,
                numeral: true,
            } => format!("string.repeat(\"0\", {n}) + {producer}({})", small(payload)),
            Domain::Inverse {
                producer,
                payload,
                numeral: false,
            } if has_size(payload) => format!("{producer}({})", sized(payload, n)),
            Domain::Inverse {
                producer, payload, ..
            } => format!("{producer}({})", small(payload)),
        }
    }

    /// The argument grows with n.
    fn scales(&self) -> bool {
        matches!(self, Domain::Inverse { numeral: true, .. })
            || matches!(self, Domain::Inverse { payload, .. } if has_size(payload))
    }

    /// The domain of a one-parameter function returning a Result or an
    /// Option, from its signature and its module's catalogued functions.
    fn derive(
        sig: &Signature,
        x: &GenType,
        ret: &GenType,
        catalogue: &[Signature],
    ) -> Option<Domain> {
        let payload = match ret {
            GenType::Result(p) | GenType::Option(p) => (**p).clone(),
            _ => return None,
        };
        // Producers are matched on closed types only: a generic one has no
        // fixed `P -> X` to invert.
        let closed = HashMap::new();
        let producers: Vec<&Signature> = catalogue
            .iter()
            .filter(|g| {
                g.module == sig.module
                    && g.func != sig.func
                    && !g.effect
                    && g.mut_param.is_none()
                    && g.params.len() == 1
            })
            .filter(|g| {
                g.params[0].instantiate(&closed).as_ref() == Some(&payload)
                    && g.ret.instantiate(&closed).as_ref() == Some(x)
            })
            .collect();
        let producer = match producers.as_slice() {
            [g] => *g,
            many => {
                let dual = inverse_name(&sig.func)?;
                *many.iter().find(|g| g.func == dual)?
            }
        };
        // A numeral is what the number type's own module prints it as
        // (`int.to_string`, `float.to_string`), not a character.
        let numeral = *x == GenType::String
            && matches!(
                (&payload, producer.module),
                (GenType::Int, "int") | (GenType::Float, "float")
            );
        Some(Domain::Inverse {
            producer: format!("{}.{}", producer.module, producer.func),
            payload,
            numeral,
        })
    }
}

/// The function a decoder undoes, when its module has more than one
/// producer of the decoder's input (`int.to_string` and `int.to_hex` both
/// print an Int): by the stdlib's naming convention `from_X` undoes `to_X`,
/// `decode..` undoes `encode..`, `parse_X` undoes `to_X`, and `parse`
/// undoes `to_string`. A
/// convention over name SHAPES, not a list of functions: a decoder that
/// follows it is covered when it is added, and one that does not is left to
/// the generic values (and to [`SHAPE_RECIPES`]).
fn inverse_name(f: &str) -> Option<String> {
    if let Some(x) = f.strip_prefix("from_") {
        return Some(format!("to_{x}"));
    }
    if f.contains("decode") {
        return Some(f.replace("decode", "encode"));
    }
    if let Some(x) = f.strip_prefix("parse_") {
        return Some(format!("to_{x}"));
    }
    (f == "parse").then(|| "to_string".to_string())
}

/// A value of `t` has a size [`sized`] can grow.
fn has_size(t: &GenType) -> bool {
    matches!(
        t,
        GenType::List(_)
            | GenType::Map(_)
            | GenType::Set(_)
            | GenType::String
            | GenType::Bytes
            | GenType::Matrix
            | GenType::Value
            | GenType::Nominal(_)
            | GenType::Coll(..)
    )
}

const SIZE_LIKE_INT: &[&str] = &["n", "count", "times", "len", "size", "end", "width"];

/// Element-typed parameters a search compares against: given a value no
/// sized input holds, so the search scans to the end (its worst case).
const SEARCH_PARAMS: &[&str] = &[
    "x", "value", "elem", "item", "needle", "target", "sub", "pattern", "from",
];

/// The arguments of a function whose operands must agree in shape (#3637):
/// each named parameter takes its expression, `{n}` standing for the size,
/// and `size` is the parameter the size is measured in (when the recipe
/// gives it no expression it takes the generic sized value). The generic
/// values (`matrix.zeros(n, 2)`, 2×2 operands, 2 for every count) violate
/// these functions' preconditions, so every shape exited 1.
///
/// A recipe also declares its input in-domain: every probe of the function
/// stops with [`OFF_DOMAIN`] when the call still returns `none` or `false`
/// (and with [`ERR_PATH`] on `err`, as every Result-returning call does).
#[derive(Debug)]
struct Recipe {
    func: &'static str,
    size: &'static str,
    args: &'static [(&'static str, &'static str)],
}

/// n keys `k<i * 7919 mod 1000003>`: distinct (7919 is invertible mod the
/// prime) and in no run of consecutive numerals.
const SCATTERED_MAP: &str = "list.range(0, {n}) |> list.fold(map.new(), (m, i) => map.set(m, \"k${i * 7919 % 1000003}\", {small_elem}))";
/// The present key of the map's `({i} * 7919 mod n)`-th entry.
const SCATTERED_KEY: &str = "\"k${{i} * 7919 % {n} * 7919 % 1000003}\"";

/// n bytes with no short period, for the zlib codecs.
const CODEC_BYTES: &str = "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))";

pub mod effect_recipes;

const SHAPE_RECIPES: &[Recipe] = &[
    // Element-wise over two matrices of one shape: the second operand takes
    // the sized operand's shape (the generic 2×2 refused every call).
    Recipe { func: "matrix.zip_with", size: "a", args: &[("b", "matrix.zeros({n}, 2)")] },
    // A fixed-width conversion is in domain only for a value in range: 7 at
    // whatever numeric type the source variable takes (a sized Int or BigInt
    // panics). Sizeless: the conversion of one value.
    // A product of n ones: the fold's n multiplications at one limb each.
    Recipe { func: "list.product", size: "xs", args: &[("xs", "list.repeat({one_elem}, {n})")] },
    Recipe { func: "deque.product", size: "d", args: &[("d", "deque.from_list(list.repeat({one_elem}, {n}))")] },
    Recipe { func: "int8.from", size: "", args: &[("x", "{seven}")] },
    Recipe { func: "int16.from", size: "", args: &[("x", "{seven}")] },
    Recipe { func: "int32.from", size: "", args: &[("x", "{seven}")] },
    Recipe { func: "int64.from", size: "", args: &[("x", "{seven}")] },
    Recipe { func: "uint8.from", size: "", args: &[("x", "{seven}")] },
    Recipe { func: "uint16.from", size: "", args: &[("x", "{seven}")] },
    Recipe { func: "uint32.from", size: "", args: &[("x", "{seven}")] },
    Recipe { func: "uint64.from", size: "", args: &[("x", "{seven}")] },
    // #4106: the message is the size (the key is fixed, one block, a
    // Secret[Bytes] like the tag — security table row 20). A verify
    // call is in-domain only with the right tag — the MAC of the same key and
    // message, computed once outside the timed calls — so it runs the full
    // compare and answers true; a 2-byte generic tag is refused
    // by the length check before any compare.
    Recipe { func: "hash.hmac_sha256", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))")] },
    Recipe { func: "hash.is_valid_hmac_sha256", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))"), ("tag", "hash.hmac_sha256(secret.new(bytes.from_string(\"key\")), bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))")] },
    Recipe { func: "hash.hmac_sha512", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))")] },
    Recipe { func: "hash.is_valid_hmac_sha512", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))"), ("tag", "hash.hmac_sha512(secret.new(bytes.from_string(\"key\")), bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))")] },
    // Equal operands: the whole walk runs and the answer is true (a length
    // mismatch is answered before the walk).
    Recipe { func: "bytes.is_equal_constant_time", size: "a", args: &[("a", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))")] },
    Recipe { func: "string.is_equal_constant_time", size: "a", args: &[("a", "string.repeat(\"aé\", {n})"), ("b", "string.repeat(\"aé\", {n})")] },
    // Decoders must be timed on input they accept (#3666): the generic
    // `string.repeat("aé", n)` is refused at its first character, so every
    // shape measured the early-error exit. n bytes of every value, encoded;
    // the encoding runs once, outside the timed calls.
    Recipe { func: "base64.decode", size: "s", args: &[("s", "base64.encode(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256)))")] },
    Recipe {
        func: "base64.decode_url",
        size: "s",
        args: &[("s", "base64.encode_url(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256)))")],
    },
    // 2n hex digits.
    Recipe { func: "hex.decode", size: "s", args: &[("s", "hex.encode(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256)))")] },
    // A TOML document of n keys in one table, each a fixed-width integer:
    // each key costs a map lookup and the tables are made once at the end,
    // after a sort of the keys, so the declared order is n log n.
    Recipe {
        func: "toml.parse",
        size: "text",
        args: &[("text", "list.range(0, {n}) |> list.map((i) => \"k\" + int.to_string(100000000 + i) + \" = \" + int.to_string(100000000 + i)) |> list.join(\"\\n\")")],
    },
    // A core module exporting n memories by name: the export section is the
    // one that grows, each export read whole. The section's length and count
    // are LEB128 numbers padded to five bytes, which the format allows.
    Recipe {
        func: "wasm.surface",
        size: "b",
        args: &[(
            "b",
            "((leb) => bytes.from_list([0, 97, 115, 109, 1, 0, 0, 0, 7] + leb(13 * {n} + 5) + leb({n}) + (list.range(0, {n}) |> list.flat_map((i) => [10] + bytes.to_list(bytes.from_string(\"e\" + int.to_string(100000000 + i))) + [2, 0]))))((x: Int) => [x % 128 + 128, x / 128 % 128 + 128, x / 16384 % 128 + 128, x / 2097152 % 128 + 128, x / 268435456])",
        )],
    },
    // A schema of n properties, each a small schema: `check` reads every one.
    Recipe {
        func: "jsonschema.check",
        size: "schema",
        args: &[("schema", "value.object([(\"type\", value.string(\"object\")), (\"properties\", value.object(list.range(0, {n}) |> list.map((i) => (\"p\" + int.to_string(100000000 + i), value.object([(\"type\", value.string(\"integer\")), (\"minimum\", value.int(0))])))))])")],
    },
    // An array of n integers under a fixed schema that checks each item:
    // every item is evaluated and meets it, so the whole walk runs.
    Recipe {
        func: "jsonschema.errors",
        size: "instance",
        args: &[
            ("schema", "value.object([(\"type\", value.string(\"array\")), (\"items\", value.object([(\"type\", value.string(\"integer\")), (\"minimum\", value.int(0))]))])"),
            ("instance", "value.array(list.range(0, {n}) |> list.map((i) => value.int(100000000 + i)))"),
        ],
    },
    // A JSON array of n fixed-width ints: its length is a·n + b.
    Recipe {
        func: "json.parse",
        size: "text",
        args: &[("text", "\"[\" + (list.range(0, {n}) |> list.map((i) => int.to_string(100000000 + i)) |> list.join(\",\")) + \"]\"")],
    },
    // The entries below are keyed by name because what makes their input
    // valid is stated only in the doc comment, and no type separates it
    // (#3671). `String -> Bool` is the type of every validator: the class of
    // characters each accepts ("All ASCII 0-9", "All whitespace", "Has
    // letters, all uppercase") is prose, and the generic "aéaé…" is refused
    // at its first character, so the full scan was never measured.
    Recipe { func: "string.is_digit", size: "s", args: &[("s", "string.repeat(\"0123456789\", {n})")] },
    Recipe { func: "string.is_whitespace", size: "s", args: &[("s", "string.repeat(\" \\t\", {n})")] },
    // Uppercase, with the two-byte letter the generic string carries.
    Recipe { func: "string.is_upper", size: "s", args: &[("s", "string.repeat(\"AÉ\", {n})")] },
    // UTF-8 byte offsets "none if bad or mid-char": the generic end 2 lands
    // inside `é`. 3 is the end of one whole "aé".
    Recipe { func: "string.byte_slice", size: "s", args: &[("s", "string.repeat(\"aé\", {n})"), ("start", "0"), ("end", "3")] },
    // A lookup "err / none if missing": the key the sized object holds last
    // (its keys are `k<100000000 + i>`), so the hit scans the whole object.
    Recipe { func: "value.get", size: "v", args: &[("key", "\"k${100000000 + {n} - 1}\"")] },
    Recipe { func: "value.get_int", size: "v", args: &[("key", "\"k${100000000 + {n} - 1}\"")] },
    // The header readers (`http.header` / `header_values`) are generic over
    // `HttpMessage` (R-http-12): a protocol-bounded type variable is not in the
    // generator's type universe yet, so they carry no recipe here.
    // A router refuses two routes with one pattern: n distinct patterns.
    Recipe {
        func: "http.router",
        size: "xs",
        args: &[(
            "xs",
            "list.range(0, {n}) |> list.map((i) => http.route(\"GET /r${100000000 + i}/{id}\", (req) => http.response(200, http.param(req, \"id\") ?? \"-\")))",
        )],
    },
    // The name the route binds: the probes run inside its handler, the
    // routed request filling `req` ([`ROUTED`]), so the lookup hits.
    Recipe { func: "http.param", size: "req", args: &[("name", "\"id\"")] },
    // An attribute name is valid only by its doc comment (a name, not a URL or
    // event-handler attribute): the generic "aéaé…" name aborts before the
    // value is escaped. The value (the URL) is the size.
    Recipe { func: "html.attr", size: "value", args: &[("name", "\"title\""), ("value", "string.repeat(\"aé\", {n})")] },
    Recipe {
        func: "html.url_attr",
        size: "url",
        args: &[("name", "\"href\""), ("url", "\"https://example.com/\" + string.repeat(\"aé\", {n})")],
    },
    // n pass-through middleware: what `wrap` composes.
    Recipe { func: "http.wrap", size: "middleware", args: &[("middleware", "list.range(0, {n}) |> list.map((i) => (next) => next)")] },
    // A pattern is not a needle (SEARCH_PARAMS): n copies of every directive.
    Recipe { func: "datetime.format", size: "pattern", args: &[("pattern", "string.repeat(\"%Y-%m-%d %H:%M:%S|\", {n})")] },
    // Deleting an absent key is a no-op. The plain call's per-iteration
    // step re-sets "k0" (see `vary`), so deleting "k0" hits on every call,
    // and the map holds "k0" from the start for the diamond.
    Recipe {
        func: "map.remove",
        size: "m",
        args: &[("m", "map.set({sized}, \"k0\", {small_elem})"), ("key", "\"k0\"")],
    },
    // The asserts' passing path, the one a stamp claims: a failing assert
    // aborts the probe. `contains` and `snapshot` scale with the strings
    // they compare (the needle at the end, two equal strings).
    // `{sized}` / `{small}` follow the instantiation: at Int n against 2, at
    // String "aé"×n against "aé" (a longer string with the same prefix
    // compares greater). Int literals made the [vars=String] probe E001.
    Recipe { func: "testing.assert_gt", size: "a", args: &[("a", "{sized}"), ("b", "{small}")] },
    Recipe { func: "testing.assert_lt", size: "b", args: &[("a", "{small}"), ("b", "{sized}")] },
    Recipe { func: "testing.assert_approx", size: "a", args: &[("a", "float.from({n})"), ("b", "float.from({n})"), ("tolerance", "0.5")] },
    Recipe { func: "testing.assert_contains", size: "haystack", args: &[("haystack", "string.repeat(\"a\", {n}) + \"b\""), ("needle", "\"b\"")] },
    Recipe { func: "testing.assert_snapshot", size: "actual", args: &[("actual", "string.repeat(\"aé\", {n})"), ("expected", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "testing.assert_some", size: "o", args: &[("o", "some({sized_elem})")] },
    Recipe { func: "testing.assert_ok", size: "r", args: &[("r", "ok({sized_elem})")] },
    Recipe { func: "testing.assert_none", size: "", args: &[("o", "none")] },
    Recipe { func: "testing.assert_err", size: "", args: &[("r", "err(\"e\")")] },
    // Dedup builders over scattered elements (see `{sized_scattered}`).
    Recipe { func: "set.from_list", size: "xs", args: &[("xs", "{sized_scattered}")] },
    Recipe { func: "list.unique", size: "xs", args: &[("xs", "{sized_scattered}")] },
    // The minimum's comparisons at a cost independent of n (`{sized_flat}`).
    Recipe { func: "list.min", size: "xs", args: &[("xs", "{sized_flat}")] },
    // A lookup's key walks the present keys, one per step: a single fixed
    // key measured one probe path (see `per_step`), and a hit is the
    // success path the stamp claims. The keys are scattered (SCATTERED_MAP):
    // with n consecutive numerals the wasm index's mean probe fell by 20%
    // from n = 20000 to 80000 and then held, a series no class fits.
    Recipe { func: "map.get", size: "m", args: &[("m", SCATTERED_MAP), ("key", SCATTERED_KEY)] },
    Recipe { func: "map.contains", size: "m", args: &[("m", SCATTERED_MAP), ("key", SCATTERED_KEY)] },
    Recipe {
        func: "map.set",
        size: "m",
        args: &[("m", SCATTERED_MAP), ("key", SCATTERED_KEY), ("value", "{small}")],
    },
    // The count is the size, whatever the element: at String the element
    // is otherwise the first sized parameter, and the probe measured copying
    // one long string twice.
    Recipe { func: "list.repeat", size: "n", args: &[("n", "{n}")] },
    Recipe { func: "list.iterate", size: "n", args: &[("n", "{n}")] },
    // The codecs over n bytes that do not repeat in any short period (a run
    // of zeros is one LZ77 match on native); a decoder's input is its own
    // encoder's output, so the run decodes successfully on both legs.
    Recipe { func: "zlib.compress", size: "b", args: &[("b", CODEC_BYTES)] },
    Recipe { func: "zlib.compress_level", size: "b", args: &[("b", CODEC_BYTES), ("level", "6")] },
    Recipe { func: "zlib.deflate", size: "b", args: &[("b", CODEC_BYTES)] },
    Recipe { func: "zlib.deflate_level", size: "b", args: &[("b", CODEC_BYTES), ("level", "6")] },
    Recipe { func: "zlib.gzip", size: "b", args: &[("b", CODEC_BYTES)] },
    Recipe { func: "zlib.decompress", size: "b", args: &[("b", "zlib.compress(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!")] },
    Recipe { func: "zlib.inflate", size: "b", args: &[("b", "zlib.deflate(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!")] },
    Recipe { func: "zlib.gunzip", size: "b", args: &[("b", "zlib.gzip(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!")] },
    // The capped decoders: the same encoded input, and a cap above the
    // decoded length so the run takes the success path.
    Recipe { func: "zlib.decompress_max", size: "b", args: &[("b", "zlib.compress(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!"), ("max_len", "{n} + 64")] },
    Recipe { func: "zlib.inflate_max", size: "b", args: &[("b", "zlib.deflate(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!"), ("max_len", "{n} + 64")] },
    Recipe { func: "zlib.gunzip_max", size: "b", args: &[("b", "zlib.gzip(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!"), ("max_len", "{n} + 64")] },
    // `io.write` is generic over its handle (`H: Write`) now, outside the
    // generator's type universe, so it has no recipe until the generator
    // builds handles; its last recipe wrote 4n bytes so every size was past
    // native stdout's 64 KiB BufWriter, in one regime.
    // zip / zip_with stop at the shorter list: against the generic 2-element
    // partner the result had 2 elements whatever n was, so the order measured
    // was the truncation's. The partner takes the sized one's length.
    Recipe { func: "list.zip", size: "xs", args: &[("ys", "{sized}")] },
    Recipe { func: "list.zip_with", size: "xs", args: &[("ys", "{sized}")] },
    // "No-op if it won't fit" / "clamped to fit": the generic 2 for every
    // offset copied an empty range (2..2) and read past a 2-byte source.
    // Distinct byte values, so the diamond shows the copy.
    Recipe {
        func: "bytes.copy_within",
        size: "b",
        args: &[("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256))"), ("src_start", "0"), ("src_end", "2"), ("dst", "2")],
    },
    Recipe { func: "bytes.copy_from", size: "b", args: &[("src_off", "0")] },
    // The parsers in a radix (Int's and the fixed widths that delegate to
    // it): n leading zeros then 0x7f, digits
    // of radix 16 whose value every width holds, so the parse succeeds and
    // walks n + 2 digits (the generic "aéaé…" was refused at its first
    // character; n significant digits would overflow the width).
    Recipe { func: "int.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int8.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int16.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int32.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int64.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint8.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint16.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint32.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint64.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    // A pop from a buffer of n bytes: the derived one-parameter domain did not
    // scale, so the probe had no size and popped an empty buffer (`none`).
    Recipe { func: "bytes.pop", size: "b", args: &[("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 251))")] },
    // A pattern the sized "aéaé…" matches whole; the generic pattern was
    // the sized string and the subject 2 characters, so it never matched.
    // regex: the subject is the size. A search's one hit is at the end (the
    // whole subject is scanned, and the hit is the success path); a full
    // match matches the whole subject; the many-match functions meet n
    // matches. A pattern is not a needle (SEARCH_PARAMS): the compilers get
    // n literal pairs, a pattern they accept.
    Recipe { func: "regex.new", size: "pattern", args: &[("pattern", "string.repeat(\"ab\", {n})")] },
    Recipe { func: "regex.compile", size: "pattern", args: &[("pattern", "string.repeat(\"ab\", {n})")] },
    Recipe { func: "regex.is_match", size: "s", args: &[("re", REGEX_TAIL), ("s", SUBJECT_TAIL)] },
    Recipe { func: "regex.find", size: "s", args: &[("re", REGEX_TAIL), ("s", SUBJECT_TAIL)] },
    Recipe { func: "regex.index_of", size: "s", args: &[("re", REGEX_TAIL), ("s", SUBJECT_TAIL)] },
    Recipe { func: "regex.captures", size: "s", args: &[("re", REGEX_TAIL), ("s", SUBJECT_TAIL)] },
    Recipe { func: "regex.is_full_match", size: "s", args: &[("re", "regex.new(\"(aé)*\")"), ("s", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "regex.find_all", size: "s", args: &[("re", REGEX_EACH), ("s", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "regex.captures_all", size: "s", args: &[("re", REGEX_EACH), ("s", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "regex.split", size: "s", args: &[("re", REGEX_EACH), ("s", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "regex.replace", size: "s", args: &[("re", REGEX_EACH), ("s", "string.repeat(\"aé\", {n})"), ("rep", "\"x\"")] },
    Recipe { func: "regex.replace_first", size: "s", args: &[("re", REGEX_TAIL), ("s", SUBJECT_TAIL), ("rep", "\"x\"")] },
    Recipe { func: "regex.replace_with", size: "s", args: &[("re", REGEX_EACH), ("s", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "regex.replace_first_with", size: "s", args: &[("re", REGEX_TAIL), ("s", SUBJECT_TAIL)] },
    // value paths: a lookup through a one-step path to the key the sized
    // object holds last (`k<100000000 + i>`), so the step scans the object
    // and hits.
    Recipe { func: "value.get_path", size: "v", args: &[("p", LAST_KEY_PATH)] },
    Recipe { func: "value.set_path", size: "v", args: &[("p", LAST_KEY_PATH)] },
    Recipe { func: "value.remove_path", size: "v", args: &[("p", LAST_KEY_PATH)] },
    // Decoders on input they accept: n + 1 decimal digits; a fixed UUID
    // text and 16 bytes; an address.
    Recipe { func: "bigint.parse", size: "s", args: &[("s", "\"1\" + string.repeat(\"7\", {n})")] },
    Recipe { func: "bigint.parse_radix", size: "s", args: &[("s", "\"1\" + string.repeat(\"f\", {n})"), ("radix", "16")] },
    Recipe { func: "uuid.parse", size: "", args: &[("s", "\"0190a6e2-7c3b-7d4e-8f00-123456789abc\"")] },
    Recipe { func: "uuid.from_bytes", size: "", args: &[("b", "bytes.from_list(list.range(0, 16) |> list.map((i) => i * 17 % 256))")] },
    Recipe { func: "net.parse_ip", size: "", args: &[("s", "\"2001:db8::ff00:42:8329\"")] },
    Recipe { func: "net.parse_range", size: "", args: &[("s", "\"2001:db8::/32\"")] },
    Recipe { func: "net.range_to_string", size: "", args: &[("r", "(match net.parse_range(\"2001:db8::/32\") { ok(r) => r, err(e) => panic(e) })")] },
    Recipe { func: "net.range_holds", size: "", args: &[("r", "(match net.parse_range(\"2001:db8::/32\") { ok(r) => r, err(e) => panic(e) })"), ("ip", "net.V6([8193, 3512, 0, 0, 0, 0, 0, 1])")] },
    Recipe { func: "net.canonical", size: "", args: &[("ip", "net.V6([0, 0, 0, 0, 0, 65535, 2561, 1])")] },
    // The header the sized message holds last (`k<100000000 + i>`), so the
    // lookup walks every header and hits.
    Recipe { func: "http.header", size: "m", args: &[("name", "\"k${900000000 + {n}}\"")] },
    Recipe { func: "http.header_values", size: "m", args: &[("name", "\"k${900000000 + {n}}\"")] },
];

/// n zeros then `7f`: valid in radix 16, 127 in every fixed width.
const RADIX_DIGITS: &str = "string.repeat(\"0\", {n}) + \"7f\"";
/// A pattern whose one match is the subject's tail ([`SUBJECT_TAIL`]).
const REGEX_TAIL: &str = "regex.new(\"a(b)\")";
const SUBJECT_TAIL: &str = "string.repeat(\"aé\", {n}) + \"ab\"";
/// A pattern matching every `é` of the sized subject.
const REGEX_EACH: &str = "regex.new(\"(é)\")";
/// The path to the sized Value's last key.
const LAST_KEY_PATH: &str = "value.key(value.root(), \"k${100000000 + {n} - 1}\")";

/// The shape recipe of `func` (`module.fn`), for the synthesis campaign's
/// in-domain leaves ([`recipe_leaf`]).
pub fn shape_recipe(func: &str) -> Option<&'static [(&'static str, &'static str)]> {
    SHAPE_RECIPES
        .iter()
        .find(|r| r.func == func)
        .map(|r| r.args)
}

/// Parameter `param`'s recipe operand at size `n`, when it is a plain
/// expression of n alone — the typed placeholders (`{sized}`, `{small}`, …)
/// need an inspection target's instantiation, so those parameters stay
/// generated.
pub fn recipe_leaf(args: &[(&str, &str)], param: &str, n: u64) -> Option<String> {
    let (_, e) = args.iter().find(|(p, _)| *p == param)?;
    let e = e.replace("{n}", &n.to_string());
    (!e.contains('{')).then_some(e)
}

/// A function whose in-domain input exists only inside a request handler
/// the router called: `http.param` answers `some` only for a request the
/// router bound path parameters into, and the binding (`http.__with_params`)
/// is private to the router. Every probe of the function runs inside the
/// handler of a one-route router, the routed request filling `param`; the
/// program calls the router once with a request to `target` (`{n}` the
/// size) and prints what the handler answered. The routing runs in the
/// probe and in its baseline alike, so its cost cancels out of the
/// difference: the timed calls are the function's own. A router that did
/// not route the request (any status but 200) stops the probe with
/// [`OFF_DOMAIN`].
#[derive(Debug)]
struct Routed {
    func: &'static str,
    /// The parameter the routed request fills.
    param: &'static str,
    /// The route's pattern.
    pattern: &'static str,
    /// The request target, `{n}` standing for the size.
    target: &'static str,
}

/// `{id}` bound to n percent-escaped `aé` (3n bytes decoded): param's cost
/// is the copy of the value it finds. One routing of a path of length L
/// costs O(L²) on both legs (the router's escape check walks the path's
/// characters with `list.drop`), outside the timed difference but inside
/// the run cap: the probe is run at a reduced `--n`.
const ROUTED: &[Routed] = &[Routed {
    func: "http.param",
    param: "req",
    pattern: "GET /p/{id}",
    target: "\"/p/\" + string.repeat(\"a%C3%A9\", {n})",
}];

/// The panic a probe program stops with when a call whose input is
/// in-domain (a [`SHAPE_RECIPES`] entry or a derived [`Domain`]) returned
/// `none` or `false`: it refused the input, and that run measured the
/// refusal (#3671). `src/inspect.rs` reads it off the run's stderr.
/// The panic a probe stops with when a host-decided result breaks a
/// declared property (ADR-0027 D3).
pub const BROKE: &str = "inspect: the result broke its declared property";

pub const OFF_DOMAIN: &str = "inspect: the probed call refused its in-domain input";

/// The panic a probe program stops with when the probed call returned `err`:
/// it took the error path, and a run that did is a failed run, never a
/// measurement (#3666). `src/inspect.rs` reads it off the run's stderr.
pub const ERR_PATH: &str = "inspect: the probed call returned err";

/// Functions that stop at the first `true` from their predicate: given a
/// predicate that is always `false`, so they visit every element.
const STOPS_ON_TRUE: &[&str] = &[
    "any",
    "find",
    "find_index",
    "position",
    "find_map",
    "index_where",
];

impl Target {
    /// `catalogue` is where a decoder's inverse is looked up ([`Domain`]).
    /// Every free type variable is Int; [`Self::new_filled`] picks another.
    #[cfg(test)]
    pub fn new(sig: &Signature, catalogue: &[Signature]) -> Result<Target, String> {
        Self::new_filled(sig, catalogue, GenType::Int)
    }

    /// The function with every free type variable bound to `fill`. A
    /// generic function is inspected at Int AND at a heap type (String):
    /// its heap-element path — refcounts, slot copies — is a different
    /// lowering from Int's, and an Int-only measurement never ran it
    /// (wasm `list.flat_map` over Strings allocated O(n²) bytes while its
    /// Int stamp was clean, 2026-10-16).
    pub fn new_filled(
        sig: &Signature,
        catalogue: &[Signature],
        fill: GenType,
    ) -> Result<Target, String> {
        let name = format!("{}.{}", sig.module, sig.func);
        let mut subst = sig.forced_bindings();
        let mut vars = Vec::new();
        for p in &sig.params {
            p.collect_vars(&mut vars);
        }
        sig.ret.collect_vars(&mut vars);
        // A bounded variable (`[B: Body]`) takes the fill when it conforms,
        // else its first conformer other than the heap fill String: the two
        // instantiations stay two different lowerings where the bound allows.
        for v in vars {
            // At the heap fill (String) a bound String does not meet takes the
            // next conformer the signature can hold (Float for `Numeric`; a
            // Set holds no Float, so `set.product` takes a sized Int): the second
            // pass must not repeat the first. A heap conformer (`BigInt`) is
            // not preferred: `list.product` of n BigInts grows a quadratic
            // number, past any probe's cap.
            let pick = match sig.bound_of(&v) {
                Some(allowed) if !allowed.contains(&fill) => {
                    let holds = |t: &GenType| {
                        // The other variables at the fill, as they will be.
                        let mut s2 = subst.clone();
                        for p in &sig.params {
                            let mut used = Vec::new();
                            p.collect_vars(&mut used);
                            for u in used {
                                s2.entry(u).or_insert_with(|| fill.clone());
                            }
                        }
                        s2.insert(v.clone(), t.clone());
                        sig.params
                            .iter()
                            .filter(|p| !matches!(p, SigType::Fn(..)))
                            .all(|p| {
                                let mut used = Vec::new();
                                p.collect_vars(&mut used);
                                !used.contains(&v) || p.instantiate(&s2).is_some()
                            })
                    };
                    let fits: Vec<&GenType> =
                        allowed.iter().filter(|t| **t != GenType::String && holds(t)).collect();
                    let first = fits.first().copied();
                    // A recipe spells its operands for one instantiation (io's
                    // handles): it keeps that one. Else a non-sized second.
                    let has_recipe = SHAPE_RECIPES
                        .iter()
                        .chain(effect_recipes::EFFECT_RECIPES)
                        .any(|r| r.func == format!("{}.{}", sig.module, sig.func));
                    // `XF_CONFORMER=<Type>`: measure a bounded variable at a
                    // second admissible conformer (a Read/Write handle other
                    // than the standard stream, HttpResponse for HttpMessage).
                    if let Some(t) = std::env::var("XF_CONFORMER")
                        .ok()
                        .and_then(|want| fits.iter().find(|t| t.render() == want).copied())
                    {
                        subst.entry(v).or_insert(t.clone());
                        continue;
                    }
                    let second = (fill == GenType::String && !has_recipe)
                        .then(|| {
                            let rest = fits.iter().skip(1);
                            rest.clone()
                                .find(|t| !matches!(t, GenType::Sized(_)))
                                .or_else(|| fits.get(1))
                                .copied()
                        })
                        .flatten();
                    second.or(first).or(allowed.first()).cloned().unwrap_or_else(|| fill.clone())
                }
                _ => fill.clone(),
            };
            subst.entry(v).or_insert(pick);
        }
        // A bodied effect fn's call is a `Result[T, String]` to the checker
        // (`Signature::lifted`): that is what the probe binds and wraps.
        let never = sig.ret == SigType::Never;
        let declared = match &sig.ret {
            SigType::Never => SigType::Unit,
            SigType::Result(..) => sig.ret.clone(),
            r if sig.lifted => SigType::Result(Box::new(r.clone()), Box::new(SigType::String)),
            r => r.clone(),
        };
        let ret = declared
            .instantiate(&subst)
            .ok_or_else(|| format!("{name}: return type has no value form"))?;
        let params: Vec<(String, SigType)> = sig
            .param_names
            .iter()
            .cloned()
            .zip(sig.params.iter().cloned())
            .collect();
        let concrete = |t: &SigType| t.instantiate(&subst);
        let alt = std::env::var("XF_CONFORMER").ok().and_then(|c| {
            effect_recipes::ALT_RECIPES
                .iter()
                .find(|(conf, r)| *conf == c && r.func == name)
                .map(|(_, r)| r)
        });
        let recipe = alt.or_else(|| {
            SHAPE_RECIPES
                .iter()
                .chain(effect_recipes::EFFECT_RECIPES)
                .find(|r| r.func == name)
        });
        let routed = ROUTED.iter().find(|r| r.func == name);
        let param_at = |p: &str| params.iter().position(|(n, _)| n == p);
        if let Some(r) = routed {
            if param_at(r.param)
                .is_none_or(|i| concrete(&params[i].1) != Some(GenType::Nominal("HttpRequest")))
            {
                return Err(format!(
                    "{name}: routed `{}` is not an HttpRequest parameter",
                    r.param
                ));
            }
            if recipe.is_none() {
                return Err(format!(
                    "{name}: a routed function needs a shape recipe (its in-domain input)"
                ));
            }
        }
        if let Some(r) = recipe {
            // A recipe naming a parameter the signature no longer has would
            // silently fall back to the generic values that violate it.
            if let Some((p, _)) = r.args.iter().find(|(p, _)| param_at(p).is_none()) {
                return Err(format!(
                    "{name}: shape recipe names `{p}`, which is not a parameter"
                ));
            }
            // An empty size: a sizeless function whose recipe only keeps
            // its operands in domain (an assert's passing argument).
            if !r.size.is_empty() && param_at(r.size).is_none() {
                return Err(format!(
                    "{name}: shape recipe's size `{}` is not a parameter",
                    r.size
                ));
            }
            if r.args
                .iter()
                .any(|(p, e)| *p == r.size && !e.contains("{n}") && !e.contains("{sized"))
            {
                return Err(format!(
                    "{name}: shape recipe's size `{}` does not take n",
                    r.size
                ));
            }
        }
        // Effect functions name things the sandbox holds; their domain is
        // the sandbox's, not a value the harness derives.
        let domain = match (recipe, params.as_slice()) {
            (None, [(_, p)]) if !sig.effect => concrete(p)
                .and_then(|x| Domain::derive(sig, &x, &ret, catalogue))
                .map(|d| (0, d)),
            _ => None,
        };
        let size_param = match (recipe, &domain) {
            (Some(r), _) => param_at(r.size),
            (None, Some((i, d))) => d.scales().then_some(*i),
            // A literal-only parameter is one fixed literal: it never scales.
            (None, None) => params
                .iter()
                .enumerate()
                .position(|(i, (_, t))| {
                    sig.literal_at(i).is_none() && concrete(t).as_ref().is_some_and(has_size)
                })
                .or_else(|| {
                    params.iter().position(|(n, t)| {
                        *t == SigType::Int && SIZE_LIKE_INT.contains(&n.as_str())
                    })
                }),
        };
        // A host-decided scalar rebound through its own call is a chain of
        // host choices; only a collection's length (its digest) is fixed.
        let rebind_param = params
            .iter()
            .position(|(_, t)| concrete(t).as_ref() == Some(&ret))
            .filter(|_| {
                sig.verdict.is_none()
                    || matches!(ret, GenType::List(_) | GenType::Set(_) | GenType::Map(_) | GenType::Coll(..))
            });
        let forced = sig.forced_bindings();
        let mut shown: Vec<String> = subst
            .iter()
            .filter(|(k, _)| !forced.contains_key(*k))
            .map(|(_, t)| t.render())
            .collect();
        shown.sort();
        shown.dedup();
        let generic = !shown.is_empty();
        // Every type variable pinned (a Map key is String): the one
        // instantiation there is IS the heap one, and its evidence says so.
        let pinned = if shown.is_empty() {
            let mut p: Vec<String> = subst.values().map(|t| t.render()).collect();
            p.sort();
            p.dedup();
            p.join(",")
        } else {
            String::new()
        };
        let literal = (0..params.len())
            .filter_map(|i| sig.literal_at(i).map(|l| (i, l)))
            .collect();
        Ok(Target {
            name,
            params,
            subst,
            ret,
            size_param,
            rebind_param,
            mut_param: sig.mut_param,
            recipe,
            routed,
            domain,
            generic,
            vars: shown.join(","),
            pinned,
            literal,
            effect: sig.effect,
            observe: sig.observed_through,
            verdict: sig.verdict,
            never,
        })
    }

    /// The exit code every probe of this target must end with: 0, or a
    /// `-> Never` function's code, its recipe's literal argument.
    /// Declared `effect fn`.
    pub fn is_effect(&self) -> bool {
        self.effect
    }

    pub fn expected_exit(&self) -> i32 {
        if !self.never {
            return 0;
        }
        (0..self.params.len())
            .find_map(|i| self.recipe_arg(i)?.trim().parse().ok())
            .unwrap_or(0)
    }

    /// A `-> Never` probe: the arguments bound, a line naming the exit to
    /// come (so what was printed before the call is compared, and must be
    /// flushed by it), then the call — `callee` with `bang` for a path that
    /// reaches it through a user effect fn.
    fn never_body(&self, label: &str, callee: &str, bang: &str, with_call: bool) -> String {
        let mut s = self.arg_lets(0, None, &[]);
        let names: Vec<String> = (0..self.params.len()).map(|i| format!("a{i}")).collect();
        let shown: Vec<String> = names.iter().map(|a| format!("${{{a}}}")).collect();
        let _ = writeln!(
            s,
            "  println(\"{label}{} {}\")",
            self.func(),
            shown.join(" ")
        );
        if with_call {
            let _ = writeln!(s, "  {callee}({}){bang}", names.join(", "));
        }
        s
    }

    /// The probes give this function an input inside its domain (a recipe
    /// or a derived [`Domain`]), so a `none` / `false` from it is a refusal
    /// the probe stops on ([`OFF_DOMAIN`]), not a result to measure.
    pub fn in_domain(&self) -> bool {
        self.recipe.is_some() || self.domain.is_some()
    }

    /// The recipe's expression for parameter `i`, if it names it.
    fn recipe_arg(&self, i: usize) -> Option<&'static str> {
        let pname = &self.params[i].0;
        self.recipe?
            .args
            .iter()
            .find(|(p, _)| p == pname)
            .map(|(_, e)| *e)
    }

    /// The derived in-domain argument for parameter `i`, if there is one.
    fn domain_arg(&self, i: usize) -> Option<&Domain> {
        self.domain
            .as_ref()
            .filter(|(at, _)| *at == i)
            .map(|(_, d)| d)
    }

    /// Parameter `i`'s recipe expression at size `n`, `{i}` read as `counter`.
    fn recipe_expr(&self, i: usize, n: u64, counter: &str) -> String {
        let e = self.recipe_arg(i).unwrap_or_default();
        let ty = self.ty(i);
        let sized_v = ty.as_ref().map(|g| sized(g, n)).unwrap_or_default();
        let elem_v = ty
            .as_ref()
            .and_then(elem_of)
            .map(|g| small(&g))
            .unwrap_or_default();
        let small_v = ty.as_ref().map(small).unwrap_or_default();
        let sized_elem_v = ty
            .as_ref()
            .and_then(elem_of)
            .map(|g| sized(&g, n))
            .unwrap_or_default();
        // `{sized_flat}`: as `{sized}`, but a String element's digits run
        // least significant first, so two elements' common prefix does not
        // lengthen as n shrinks — "s100000000" against "s1000xxxxx" compares
        // more bytes at n = 20000 than at 320000, a per-element drift a
        // byte-wise comparison shows as sublinear growth.
        let flat_v = match &ty {
            Some(GenType::List(e)) if **e == GenType::String => {
                format!(
                    "list.range(0, {n}) |> list.map((i) => string.reverse(\"${{100000000 + i}}\"))"
                )
            }
            _ => sized_v.clone(),
        };
        // `{sized_scattered}`: as `{sized}`, n distinct elements in no run of
        // consecutive numerals (`i * 7919 mod 1000003`), for an index keyed
        // on them: consecutive keys under a multiplicative hash cluster by n.
        let scattered_v = match &ty {
            Some(GenType::List(e)) if **e == GenType::Int => {
                format!("list.range(0, {n}) |> list.map((i) => i * 7919 % 1000003)")
            }
            Some(GenType::List(e)) if **e == GenType::String => {
                format!("list.range(0, {n}) |> list.map((i) => \"s${{i * 7919 % 1000003}}\")")
            }
            _ => sized_v.clone(),
        };
        // `{as_t}`: the conversion of an Int to the instantiated `T` (a
        // generic recipe's callback returns a T at Int and at String alike).
        let as_t = match self.subst.get("T").or_else(|| self.subst.get("A")) {
            Some(GenType::String) => "int.to_string",
            _ => "",
        };
        // `{seven}`: 7 in the instantiated type, in range of every fixed-width
        // target (a conversion's sized BigInt or Int is out of its range).
        let seven_v = match &ty {
            Some(GenType::Int) => "7".to_string(),
            Some(GenType::Float) => "7.0".to_string(),
            Some(g) => format!("{}.from(7)", g.render().to_lowercase()),
            None => "7".to_string(),
        };
        // `{one_elem}`: 1 in the element type, so a product over n of them
        // stays one limb at every size (n distinct BigInts multiply out to
        // a number of n log n bits, the probe's own growth, not the fold's).
        let one_elem_v = match ty.as_ref().and_then(elem_of) {
            Some(GenType::Int) | None => "1".to_string(),
            Some(GenType::Float) => "1.0".to_string(),
            Some(g) => format!("{}.from(1)", g.render().to_lowercase()),
        };
        e.replace("{sized_flat}", &flat_v)
            .replace("{one_elem}", &one_elem_v)
            .replace("{seven}", &seven_v)
            .replace("{sized_scattered}", &scattered_v)
            .replace("{sized}", &sized_v)
            .replace("{small_elem}", &elem_v)
            .replace("{sized_elem}", &sized_elem_v)
            .replace("{small}", &small_v)
            .replace("{as_t}", as_t)
            .replace("{n}", &n.to_string())
            .replace("{i}", counter)
    }

    /// Parameter `i` is built by an encoder whose bytes differ by leg
    /// (a decoder's input): its own digest would differ by leg too.
    fn leg_dependent_input(&self, i: usize) -> bool {
        self.recipe_arg(i).is_some_and(|e| {
            super::catalogue::LEG_DEPENDENT_ENCODERS
                .iter()
                .any(|(enc, _)| e.contains(&format!("{enc}(")))
        })
    }

    /// Parameter `i`'s recipe names the loop counter `{i}`: the direct
    /// program binds it inside the loop, every other program at `{i}` = 0.
    /// The O(1) statement that puts one element back into the in-domain
    /// `mut` size operand `x` after a call that took one out (an Option
    /// answer), or None for every other shape.
    fn refill(&self, i: usize) -> Option<String> {
        if Some(i) != self.mut_param || !self.in_domain() || !matches!(self.ret, GenType::Option(_)) {
            return None;
        }
        match self.ty(i)? {
            GenType::Bytes => Some("bytes.push(x, i % 251)".into()),
            GenType::String => Some("string.push(x, \"é\")".into()),
            GenType::List(e) => Some(format!("list.push(x, {})", elem(&e))),
            _ => None,
        }
    }

    fn per_step(&self, i: usize) -> bool {
        self.recipe_arg(i).is_some_and(|e| e.contains("{i}"))
    }

    /// Parameter `i` is the routed request ([`Routed`]).
    fn is_routed(&self, i: usize) -> bool {
        self.routed.is_some_and(|r| self.params[i].0 == r.param)
    }

    /// `body` (a `main` body, its value the handler's answer) inside the
    /// handler of the one-route router [`Routed`] declares, and the `main`
    /// that routes a size-`n` request to it and, with `print_body`, prints
    /// what it answered (the diamond's handler prints its own lines, and an
    /// extra empty one would break their three-way comparison).
    fn in_handler(&self, r: &Routed, body: &str, n: u64, print_body: bool) -> String {
        let inner: String = body
            .lines()
            .map(|l| {
                if l.is_empty() {
                    "\n".to_string()
                } else {
                    format!("  {l}\n")
                }
            })
            .collect();
        let target = r.target.replace("{n}", &n.to_string());
        format!(
            "effect fn main() -> Unit = {{\n  let h: HttpHandler = match http.router([http.route(\"{}\", (req) => {{\n{inner}  }})]) {{\n    ok(t) => t,\n    err(e) => panic(e),\n  }}\n  let res: HttpResponse = h(http.new_request(\"GET\", {target}, \"\", []))!\n  if http.status(res) == 200 then () else panic(\"{OFF_DOMAIN}: the router answered ${{http.status(res)}}\")\n{}}}\n",
            r.pattern,
            if print_body { "  println(http.body(res))\n" } else { "" }
        )
    }

    /// Parameter `i`'s value grows with n.
    fn scales(&self, i: usize) -> bool {
        Some(i) == self.size_param
            || self
                .recipe_arg(i)
                .is_some_and(|e| e.contains("{n}") || e.contains("{sized"))
            || self.domain_arg(i).is_some_and(Domain::scales)
    }

    fn ty(&self, i: usize) -> Option<GenType> {
        self.params[i].1.instantiate(&self.subst)
    }

    fn arg(&self, i: usize, n: u64) -> String {
        let (pname, t) = &self.params[i];
        // The routed request is the handler's own parameter.
        if self.is_routed(i) {
            return "req".into();
        }
        // A recipe spells its operands in the target's own instantiation:
        // `{sized}` is this parameter's sized value, `{small}` a small one,
        // `{small_elem}` a small element of it (a generic recipe holds at Int
        // and at String alike).
        if self.recipe_arg(i).is_some() {
            return self.recipe_expr(i, n, "0");
        }
        if let Some((_, lits)) = self.literal.iter().find(|(j, _)| *j == i) {
            return lits[0].to_string();
        }
        if let Some(d) = self.domain_arg(i) {
            return d.expr(n);
        }
        match t {
            SigType::Fn(ps, r) => self.lambda(ps, r),
            SigType::Int if Some(i) == self.size_param => n.to_string(),
            SigType::Int => small_int(pname).into(),
            _ if SEARCH_PARAMS.contains(&pname.as_str()) => self
                .ty(i)
                .map(|g| absent(&g))
                .unwrap_or_else(|| "()".into()),
            _ => match self.ty(i) {
                Some(g) if Some(i) == self.size_param => sized(&g, n),
                Some(g) => small(&g),
                None => "()".into(),
            },
        }
    }

    /// `(p0, ..) => body`: a parameter of the return type passes through,
    /// else a small value of it — the cheapest callback that keeps the types.
    ///
    /// The answer is never a constant the optimiser can see through: a
    /// callback that ignores its element (`(acc, x) => acc`, `(x) => true`)
    /// let LLVM fold the whole walk of `list.fold` / `list.drop_while` away on
    /// native, which then measured O(1) while wasm measured n. So the answer
    /// reads an element: `digest(x) >= 0` holds for every value the probes
    /// build (each digest is a length, a count, an element >= 0 or a 0/1), so
    /// the answer is the same as the constant's — a predicate still holds for
    /// every element (a search still never hits), a fold still keeps its
    /// accumulator — but only a load of each element can tell.
    fn lambda(&self, ps: &[SigType], r: &SigType) -> String {
        let names: Vec<String> = (0..ps.len()).map(|k| format!("p{k}")).collect();
        let want = r.instantiate(&self.subst);
        // `digest(p) >= 0` for a parameter whose digest is a plain read.
        let opaque = |skip: Option<usize>| -> Option<String> {
            ps.iter().enumerate().filter(|(k, _)| Some(*k) != skip).find_map(|(k, p)| {
                let g = p.instantiate(&self.subst)?;
                (!g.observe_calls_effect()).then(|| format!("{} >= 0", digest(&names[k], &g)))
            })
        };
        let pass = ps
            .iter()
            .position(|p| p.instantiate(&self.subst) == want);
        let body = match (pass, &want) {
            // The accumulator kept, unless an element says otherwise (none does).
            // The other branch is an element of the same type where there is
            // one: a constant there can equal the accumulator's start (fold's
            // init is `small` too), and `if c then acc else init` from init is
            // init again, foldable whatever c is.
            (Some(k), Some(g)) => match opaque(Some(k)) {
                Some(c) => {
                    let other = ps
                        .iter()
                        .enumerate()
                        .find(|(j, p)| *j != k && p.instantiate(&self.subst).as_ref() == Some(g))
                        .map_or_else(|| small(g), |(j, _)| names[j].clone());
                    format!("if {c} then {} else {other}", names[k])
                }
                None => names[k].clone(),
            },
            (Some(k), None) => names[k].clone(),
            // The worst case scans everything: a search that never hits,
            // a filter that is evaluated on every element.
            (None, Some(GenType::Bool)) => {
                let never = STOPS_ON_TRUE.contains(&self.func());
                match opaque(None) {
                    Some(c) if never => format!("not ({c})"),
                    Some(c) => c,
                    None if never => "false".into(),
                    None => "true".into(),
                }
            }
            (None, Some(g)) => small(g),
            (None, None) => "()".into(),
        };
        format!("({}) => {body}", names.join(", "))
    }

    /// Criterion 2, the plain call: `k` calls on one size-`n` input. With
    /// `with_call` false the same loop runs without the call, so the
    /// difference of the two timings is the calls' cost alone.
    pub fn direct_program(&self, n: u64, k: u64, with_call: bool) -> String {
        // A call that does not return runs once, last: there is no loop of
        // it to time (it is sizeless, so it is never timed).
        if self.never {
            let s = format!(
                "effect fn main() -> Unit = {{\n{}}}\n",
                self.never_body("", &self.name, "", with_call)
            );
            return format!("{}{s}", super::catalogue::imports_for(&s));
        }
        let mut s = String::from("effect fn main() -> Unit = {\n");
        s.push_str(&effect_recipes::prelude_for(&self.name, n).unwrap_or_default());
        // The input changes every iteration by an O(1) in-place step, run in
        // BOTH programs, so the call is never loop-invariant (a never-true
        // guard like `i < 0` was provable and hoisted through) and the step's
        // own cost cancels out of the difference. Alternating two inputs was
        // worse: native cloned the chosen list on every iteration (#3532).
        // A string has no O(1) in-place step, and `x = x` is not free on
        // every leg: it is bound once and left alone.
        let slot = self.size_param.map(|i| {
            let varies = !matches!(self.ty(i), Some(GenType::String))
                && !self.ty(i).is_some_and(|t| t.refuses_var())
                && !self.is_routed(i);
            let kw = if varies || Some(i) == self.mut_param || self.per_step(i) {
                "var"
            } else {
                "let"
            };
            let _ = writeln!(s, "  {kw} x: {} = {}", self.render_param(i), self.arg(i, n));
            (i, varies)
        });
        // Every other value argument is bound to a typed `let` first: a bare
        // `ok(2)` leaves its error type unconstrained (E025).
        let per_step: Vec<usize> = (0..self.params.len())
            .filter(|i| self.per_step(*i))
            .collect();
        s.push_str(&self.arg_lets(n, self.size_param, &per_step));
        let _ = writeln!(s, "  var acc = 0\n  var i = 0\n  while i < {k} {{");
        // A per-step operand is rebuilt every iteration in BOTH programs (its
        // cost cancels): one fixed key measures one probe path, and a hash
        // index's single path is that key's neighbourhood at this n, not the
        // order (map.get's String series moved ±15% between sizes).
        for &p in &per_step {
            let _ = writeln!(
                s,
                "    let a{p}: {} = {}",
                self.render_param(p),
                self.recipe_expr(p, n, "i")
            );
        }
        // A sized operand its recipe builds per step (a stream read to its
        // end, `{i}` in the recipe) is rebuilt every iteration in BOTH
        // programs, as a per-step operand is: bound once, the first call
        // consumed it and every later call read an ended stream.
        match slot {
            Some((i, _)) if self.per_step(i) => {
                let _ = writeln!(s, "    x = {}", self.recipe_expr(i, n, "i"));
            }
            Some((i, true)) => {
                let _ = writeln!(
                    s,
                    "    x = {}",
                    vary("x", &self.ty(i).unwrap_or(GenType::Int), n)
                );
            }
            _ => {}
        }
        if with_call {
            let _ = writeln!(
                s,
                "    let r: {} = {}",
                self.ret.render(),
                self.bound_call(slot.map(|(i, _)| i))
            );
            match self.verdict_digest("r", slot.map(|(i, _)| i), true) {
                // Its value differs per leg and run: the verdict is the digest.
                Some(d) => {
                    s.push_str(&outcome_guard("r", &self.ret, self.in_domain(), "    "));
                    let _ = writeln!(s, "    let held: Int = {d}\n    if held == 1 then () else panic(\"{BROKE}\")\n    acc = acc + held");
                }
                None => {
                    let _ = writeln!(s, "    acc = acc + {}", digest("r", &self.ret));
                    s.push_str(&outcome_guard("r", &self.ret, self.in_domain(), "    "));
                }
            }
        }
        // A call that takes one element out of its in-domain `mut` operand
        // (an Option answer: `none` only when empty) would empty it once the
        // calibrated k passed n — bytes.pop refused at k=16384, n=20000. One
        // element goes back after each call, so every call sees size n.
        if let Some(r) = slot.and_then(|(i, _)| self.refill(i)).filter(|_| with_call) {
            let _ = writeln!(s, "    {r}");
        }
        let _ = writeln!(s, "    acc = acc + 1\n    i = i + 1\n  }}");
        if let Some(i) = self.size_param.filter(|i| !self.leg_dependent_input(*i)) {
            let _ = writeln!(
                s,
                "  acc = acc + {}",
                digest("x", &self.ty(i).unwrap_or(GenType::Int))
            );
        }
        let s = match self.routed {
            Some(r) => self.in_handler(
                r,
                &format!(
                    "{}  http.response(200, \"${{acc}}\")\n",
                    &s["effect fn main() -> Unit = {\n".len()..]
                ),
                n,
                true,
            ),
            None => s + "  println(\"${acc}\")\n}\n",
        };
        format!(
            "{}{}{s}",
            self.stdin_header(n, k),
            super::catalogue::imports_for(&s)
        )
    }

    /// Criterion 2, the use-shapes: `k` steps that rebind the return-typed
    /// parameter, starting from size `n` — the var's own rebind in a loop,
    /// a self tail call and a fold callback. Each must cost what one step
    /// of the in-place form costs, not a copy of the value.
    pub fn rebind_programs(&self, n: u64, k: u64) -> Vec<(&'static str, String)> {
        let Some(p) = self.rebind_param else {
            return Vec::new();
        };
        let ty = self.ret.render();
        let init = if Some(p) == self.size_param
            || self.recipe_arg(p).is_some()
            || self.domain_arg(p).is_some()
        {
            self.arg(p, n)
        } else {
            sized(&self.ret, n)
        };
        // The other value arguments come from typed top-level fns, which the
        // tail shape's `go` can see as well as `main` (an inline `ok(2)`
        // leaves its error type unconstrained, E025). They are small, except
        // a recipe's operand that must keep its shape against the others.
        let mut consts = String::new();
        for i in
            (0..self.params.len()).filter(|i| *i != p && !self.is_fn(*i) && !self.is_literal(*i))
        {
            // A size operand of another type than `x` does not shape it: a
            // map `get_or` looks its default up in is built at size 1, not
            // rebuilt at n by every step (a matrix operand of `x`'s type
            // must still agree with it).
            let foreign_size = Some(i) == self.size_param && self.ty(i).as_ref() != Some(&self.ret);
            let shaped = self.recipe_arg(i).is_some() && self.scales(i) && !foreign_size;
            let m = if shaped { n } else { 1 };
            let _ = writeln!(
                consts,
                "fn a{i}() -> {} = {}\n",
                self.render_param(i),
                self.arg(i, m)
            );
        }
        let step = |v: &str| {
            let args: Vec<String> = (0..self.params.len())
                .map(|i| match i {
                    _ if i == p => v.to_string(),
                    _ if self.is_fn(i) || self.is_literal(i) => self.arg(i, 1),
                    _ => format!("a{i}()"),
                })
                .collect();
            format!("{}({})", self.name, args.join(", "))
        };
        let d = digest("x", &self.ret);
        // The value each shape ends with must be ok (and, from an in-domain
        // input, not `none` / `false`). Checked once, after the steps: a
        // check inside them would change what they time (the in-place
        // rebind). Every shape starts from an `ok` (`small` and the recipes
        // build no `err`), so a step that took the error path leaves an `err`
        // unless a later step turns it back into an `ok`.
        let end = format!(
            "{}  println(\"${{{d}}}\")\n",
            outcome_guard("x", &self.ret, self.in_domain(), "  ")
        );
        // A handler-holding value has no `var` form (E008), so no loop.
        let loop_ok = !self.ret.refuses_var();
        let programs = vec![
            (
                "loop",
                format!(
                    "effect fn main() -> Unit = {{\n  var x: {ty} = {init}\n  var i = 0\n  while i < {k} {{\n    x = {}\n    i = i + 1\n  }}\n{end}}}\n",
                    step("x")
                ),
            ),
            (
                "tail",
                // An effect step makes `go` an effect fn, whose own calls
                // are Results to the checker: each propagates.
                format!(
                    "{kw} go(x: {ty}, i: Int) -> {ty} = if i <= 0 then x else go({}, i - 1){bang}\n\neffect fn main() -> Unit = {{\n  let x0: {ty} = {init}\n  let x: {ty} = go(x0, {k}){bang}\n{end}}}\n",
                    step("x"),
                    kw = if self.effect { "effect fn" } else { "fn" },
                    bang = if self.effect { "!" } else { "" },
                ),
            ),
            (
                "fold",
                format!(
                    "effect fn main() -> Unit = {{\n  let x0: {ty} = {init}\n  let x: {ty} = list.range(0, {k}) |> list.fold(x0, (x, i) => {})\n{end}}}\n",
                    step("x")
                ),
            ),
        ];
        programs
            .into_iter()
            .filter(|(label, _)| loop_ok || *label != "loop")
            .map(|(label, src)| {
                let body = format!("{consts}{src}");
                (
                    label,
                    format!("{}{body}", super::catalogue::imports_for(&body)),
                )
            })
            .collect()
    }

    /// Criterion 5: `base` wraps the call, `left` and `right` each import
    /// `base` and wrap it again, and `main` imports both and also calls the
    /// function directly — three lines that must print the same value.
    pub fn diamond_project(&self, n: u64) -> Project {
        self.diamond_project_of(n, &["d", "l", "r"])
    }

    /// One project per path, for a call that consumes what a later path
    /// would read (`io.read_all` drains stdin): each path runs alone on the
    /// same input, and their outputs are compared.
    pub fn diamond_path_projects(&self, n: u64) -> Vec<Project> {
        ["d", "l", "r"]
            .iter()
            .map(|v| self.diamond_project_of(n, &[v]))
            .collect()
    }

    /// A call that consumes its whole input: its diamond runs each path alone.
    pub fn diamond_runs_paths_alone(&self) -> bool {
        // A call that does not return ends its path's program.
        // Every stdin reader consumes what the next path would read: each
        // path gets the same input of its own.
        self.never
            || matches!(
                self.name.as_str(),
                "io.read_all" | "io.read_to_end" | "io.read_exact" | "io.read" | "io.read_line"
            )
    }

    fn diamond_project_of(&self, n: u64, paths: &[&str]) -> Project {
        // A literal-only parameter is no wrapper's parameter: `base` writes
        // its literal into the call, and the paths never see it.
        let sig: Vec<String> = (0..self.params.len())
            .filter(|i| !self.is_literal(*i))
            .map(|i| {
                format!(
                    "{}a{i}: {}",
                    if Some(i) == self.mut_param {
                        "mut "
                    } else {
                        ""
                    },
                    self.render_param(i)
                )
            })
            .collect();
        let inner_args = |inner: &str| -> Vec<String> {
            (0..self.params.len())
                .filter_map(|i| match i {
                    _ if !self.is_literal(i) => Some(format!("a{i}")),
                    _ if inner == self.name => Some(self.arg(i, 0)),
                    _ => None,
                })
                .collect()
        };
        let ret = if self.never {
            "Never".to_string()
        } else {
            self.ret.render()
        };
        let kw = if self.effect { "effect fn" } else { "fn" };
        let wrap = |inner: &str, bang: &str| {
            format!(
                "pub {kw} call({}) -> {ret} = {inner}({}){bang}\n",
                sig.join(", "),
                inner_args(inner).join(", ")
            )
        };
        let mut main =
            String::from("import self.left\nimport self.right\n\neffect fn main() -> Unit = {\n");
        // A path that does not return is its program's last statement; it
        // reaches the call through user effect fns, whose call is a Result.
        if self.never {
            let all = [
                ("d", self.name.as_str(), ""),
                ("l", "left.call", "!"),
                ("r", "right.call", "!"),
            ];
            for (v, callee, bang) in all.into_iter().filter(|(v, _, _)| paths.contains(v)) {
                main.push_str(&self.never_body(&format!("{v} = "), callee, bang, true));
            }
            main.push_str("}\n");
            let main = format!("{}{main}", super::catalogue::imports_for(&main));
            let base = wrap(&self.name, "");
            let path = wrap("base.call", "!");
            let path = format!(
                "{}import self.base\n\n{path}",
                super::catalogue::imports_for(&path)
            );
            let files = vec![
                (
                    "app/almide.toml".to_string(),
                    super::harness_manifest("permissions"),
                ),
                (
                    "app/src/base.almd".to_string(),
                    format!("{}{base}", super::catalogue::imports_for(&base)),
                ),
                ("app/src/left.almd".to_string(), path.clone()),
                ("app/src/right.almd".to_string(), path),
                ("app/src/main.almd".to_string(), main),
            ];
            return Project {
                files,
                entry: "app/src/main.almd".to_string(),
            };
        }
        main.push_str(&effect_recipes::prelude_for(&self.name, n).unwrap_or_default());
        for i in (0..self.params.len())
            .filter(|i| Some(*i) != self.mut_param && !self.per_step(*i) && !self.is_literal(*i))
        {
            let _ = writeln!(
                main,
                "  let a{i}: {} = {}",
                self.render_param(i),
                self.arg(i, n)
            );
        }
        // Each path mutates its own var, so the three must agree on the
        // mutated value as well as on the return. A per-step operand is one
        // the call consumes (`fs.remove`'s file): each path builds its own.
        let path_args = |path: &str| -> String {
            (0..self.params.len())
                .filter_map(|i| match i {
                    _ if self.is_literal(i) => (path == "d").then(|| self.arg(i, n)),
                    _ if Some(i) == self.mut_param => Some(format!("{path}m")),
                    _ if self.per_step(i) => Some(format!("{path}a{i}")),
                    _ => Some(format!("a{i}")),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        // A path is a user `effect fn`, so its call is a Result to the
        // checker (`Signature::lifted`) where an intrinsic's need not be.
        let bang =
            if self.effect && !matches!(self.ret, GenType::Result(_) | GenType::ResultNom(..)) {
                "!"
            } else {
                ""
            };
        // Each path runs, is checked and prints before the next one runs, so
        // what a call writes itself (a child's inherited stdout) lands beside
        // its own value and the three thirds of the output compare.
        let all = [
            ("d", self.name.as_str()),
            ("l", "left.call"),
            ("r", "right.call"),
        ];
        for (k, (v, callee)) in all
            .into_iter()
            .enumerate()
            .filter(|(_, (v, _))| paths.contains(v))
        {
            if let Some(m) = self.mut_param {
                let _ = writeln!(
                    main,
                    "  var {v}m: {} = {}",
                    self.render_param(m),
                    self.arg(m, n)
                );
            }
            for i in (0..self.params.len()).filter(|i| self.per_step(*i)) {
                let _ = writeln!(
                    main,
                    "  let {v}a{i}: {} = {}",
                    self.render_param(i),
                    self.recipe_expr(i, n, &k.to_string())
                );
            }
            let bang = if v == "d" { "" } else { bang };
            let _ = writeln!(main, "  let {v}: {ret} = {callee}({}){bang}", path_args(v));
            // Three paths agreeing on an `err` agree on the error path.
            main.push_str(&outcome_guard(v, &self.ret, self.in_domain(), "  "));
            match self.observe {
                // Encoded bytes differ by leg by contract: compare what decodes.
                Some(dec) => {
                    let _ = writeln!(main, "  let {v}_o: {ret} = match {v} {{\n    ok(c) => {dec}(c),\n    err(e) => err(e),\n  }}");
                    let _ = writeln!(main, "  {}", render_print(&format!("{v}_o"), &self.ret));
                }
                None if self.verdict.is_some() && self.ret != GenType::Unit => {
                    let d = self
                        .verdict_digest_on(v, None, false, v)
                        .unwrap_or_default();
                    let _ = writeln!(
                        main,
                        "  let {v}_held: Int = {d}\n  println(\"{v} = ${{{v}_held}}\")"
                    );
                }
                None if self.ret != GenType::Unit => {
                    let _ = writeln!(main, "  {}", render_print(v, &self.ret));
                }
                // A Unit return has no string form (E089); its one value is
                // printed literally, so each path shows it returned.
                None => {
                    let _ = writeln!(main, "  println(\"{v} = ()\")");
                }
            }
            if let Some(m) = self.mut_param {
                let _ = writeln!(
                    main,
                    "  {}",
                    render_print(&format!("{v}m"), &self.ty(m).unwrap_or(GenType::Unit))
                );
            }
        }
        let main = match self.routed {
            Some(r) => {
                let (head, body) = main.split_at(main.find("effect fn main").unwrap_or(0));
                let body = &body["effect fn main() -> Unit = {\n".len()..];
                format!(
                    "{head}{}",
                    self.in_handler(r, &format!("{body}  http.response(200, \"\")\n"), n, false)
                )
            }
            None => main + "}\n",
        };
        let main = format!(
            "{}{}{main}",
            self.stdin_header(n, 3),
            super::catalogue::imports_for(&main)
        );
        let base = wrap(&self.name, "");
        // A path names the types in its signature, so it imports their
        // modules as well as `base`.
        let path = wrap("base.call", bang);
        let path = format!(
            "{}import self.base\n\n{path}",
            super::catalogue::imports_for(&path)
        );
        let files = vec![
            (
                "app/almide.toml".to_string(),
                super::harness_manifest("permissions"),
            ),
            (
                "app/src/base.almd".to_string(),
                format!("{}{base}", super::catalogue::imports_for(&base)),
            ),
            ("app/src/left.almd".to_string(), path.clone()),
            ("app/src/right.almd".to_string(), path),
            ("app/src/main.almd".to_string(), main),
        ];
        Project {
            files,
            entry: "app/src/main.almd".to_string(),
        }
    }

    /// 1 when `v` (this target's result) holds its declared properties, else
    /// 0, over the program's argument names (`x` in the size `slot`, `a<i>`
    /// elsewhere); None for a target whose value is compared as such.
    fn verdict_digest(&self, v: &str, slot: Option<usize>, cheap: bool) -> Option<String> {
        self.verdict_digest_on(v, slot, cheap, "")
    }

    /// [`Self::verdict_digest`] where a per-step operand is the diamond
    /// path's own (`<path>a<i>`, [`Self::diamond_project_of`]).
    fn verdict_digest_on(
        &self,
        v: &str,
        slot: Option<usize>,
        cheap: bool,
        path: &str,
    ) -> Option<String> {
        let verdict = self.verdict?;
        let names: Vec<(String, String)> = (0..self.params.len())
            .map(|i| {
                let e = match i {
                    _ if Some(i) == slot => "x".to_string(),
                    // The diamond path's own `var` (`<path>m`); the direct
                    // program binds the mutated operand as `a<i>`.
                    _ if Some(i) == self.mut_param && !path.is_empty() => format!("{path}m"),
                    _ if self.per_step(i) => format!("{path}a{i}"),
                    _ => format!("a{i}"),
                };
                (self.params[i].0.clone(), e)
            })
            .collect();
        let names: Vec<(&str, &str)> = names
            .iter()
            .map(|(p, e)| (p.as_str(), e.as_str()))
            .collect();
        let holds = super::verdicts::fill(verdict.property(cheap), &names);
        Some(match self.ret {
            GenType::Result(_) => {
                format!("(match {v} {{ ok(v) => if {holds} then 1 else 0, err(_) => 0 }})")
            }
            _ => format!("(match {v} {{ v => if {holds} then 1 else 0 }})"),
        })
    }

    /// The target reads stdin, sized per probe ([`Self::stdin_header`]).
    pub fn reads_stdin(&self) -> bool {
        effect_recipes::stdin_for(&self.name, 1, 1).is_some()
    }

    /// The stdin a reader's probe runs on (`effect_recipes::stdin_for`), as
    /// the header line the harness reads ([`crate::oracle::sandbox::World::for_program`]).
    fn stdin_header(&self, n: u64, k: u64) -> String {
        effect_recipes::stdin_for(&self.name, n, k)
            .map(|(len, lines)| format!("// inspect-stdin: {len} {lines}\n"))
            .unwrap_or_default()
    }

    /// `let a<i>: T = <arg>` for every value parameter other than `skip`
    /// (callbacks stay inline: they are not values a `let` can type here).
    fn arg_lets(&self, n: u64, skip: Option<usize>, later: &[usize]) -> String {
        let mut s = String::new();
        for i in (0..self.params.len()).filter(|i| {
            Some(*i) != skip && !self.is_fn(*i) && !self.is_literal(*i) && !later.contains(i)
        }) {
            let kw = if Some(i) == self.mut_param {
                "var"
            } else {
                "let"
            };
            let _ = writeln!(
                s,
                "  {kw} a{i}: {} = {}",
                self.render_param(i),
                self.arg(i, n)
            );
        }
        s
    }

    /// The call over the `let`-bound arguments of [`Self::arg_lets`], `x` in
    /// the `slot` position and callbacks inline.
    fn bound_call(&self, slot: Option<usize>) -> String {
        let args: Vec<String> = (0..self.params.len())
            .map(|i| match i {
                _ if Some(i) == slot => "x".to_string(),
                _ if self.is_fn(i) || self.is_literal(i) => self.arg(i, 0),
                _ => format!("a{i}"),
            })
            .collect();
        format!("{}({})", self.name, args.join(", "))
    }

    fn is_fn(&self, i: usize) -> bool {
        matches!(self.params[i].1, SigType::Fn(..))
    }

    /// Parameter `i` is literal-only (E117): inline at every call.
    fn is_literal(&self, i: usize) -> bool {
        self.literal.iter().any(|(j, _)| *j == i)
    }

    fn func(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or("")
    }

    /// The return value can be printed: an observable type, or a top-level
    /// `Bytes` (printed as its byte list, see [`render_print`]).
    pub fn ret_is_observable(&self) -> bool {
        self.ret.observe("v", 0).is_some()
    }

    fn render_param(&self, i: usize) -> String {
        render_sig(&self.params[i].1, &self.subst)
    }
}

fn render_sig(t: &SigType, subst: &HashMap<String, GenType>) -> String {
    match t {
        SigType::Fn(ps, r) => format!(
            "({}) -> {}",
            ps.iter()
                .map(|p| render_sig(p, subst))
                .collect::<Vec<_>>()
                .join(", "),
            render_sig(r, subst)
        ),
        other => other
            .instantiate(subst)
            .map(|g| g.render())
            .unwrap_or_else(|| "Unit".into()),
    }
}

fn small_int(param: &str) -> &'static str {
    match param {
        "i" | "j" | "index" | "start" | "lo" | "row" | "col" => "0",
        _ => "2",
    }
}

/// A small literal of `t`.
fn small(t: &GenType) -> String {
    match t {
        GenType::Int => "2".into(),
        GenType::Float => "1.5".into(),
        GenType::String => "\"aé\"".into(),
        GenType::Bool => "true".into(),
        GenType::Unit => "()".into(),
        GenType::List(e) => format!("[{}, {}]", small(e), small(e)),
        GenType::Option(e) => format!("some({})", small(e)),
        GenType::Result(e) | GenType::ResultNom(e, _) => format!("ok({})", small(e)),
        GenType::Tuple2(a, b) => format!("({}, {})", small(a), small(b)),
        GenType::Tuple3(a, b, c) => format!("({}, {}, {})", small(a), small(b), small(c)),
        GenType::Map(v) => format!("[\"k\": {}]", small(v)),
        GenType::Sized(name) => GenType::sized_literal(name, "2"),
        GenType::Bytes => "bytes.from_list([1, 2])".into(),
        GenType::Matrix => "matrix.from_lists([[1.5, 2.0], [0.5, 3.0]])".into(),
        GenType::Value => {
            "value.object([(\"a\", value.int(1)), (\"snake_case\", value.string(\"x\"))])".into()
        }
        GenType::Set(e) => format!("set.from_list([{}])", small(e)),
        GenType::Nominal(k) => nominal::get(k).map_or_else(|| "()".into(), |d| d.small.to_string()),
        GenType::Secret(e) => format!("secret.new({})", small(e)),
        GenType::Coll(k, e) => format!("{}.from_list([{}, {}])", coll_module(k), small(e), small(e)),
    }
}

/// The element type of a container (a Map's value).
fn elem_of(t: &GenType) -> Option<GenType> {
    match t {
        GenType::List(e)
        | GenType::Set(e)
        | GenType::Map(e)
        | GenType::Option(e)
        | GenType::Result(e)
        | GenType::Coll(_, e) => Some((**e).clone()),
        _ => None,
    }
}

/// A value of `t` no sized input holds (`elem` makes Ints >= 0, strings
/// `s<i>`): the miss that makes a search scan everything.
fn absent(t: &GenType) -> String {
    match t {
        GenType::Int => "-1".into(),
        GenType::String => "\"absent\"".into(),
        other => small(other),
    }
}

/// An element of `t` that varies with the loop index `i`.
fn elem(t: &GenType) -> String {
    match t {
        GenType::Int => "i".into(),
        GenType::Float => "float.from(i) * 0.5".into(),
        GenType::String => "\"s${100000000 + i}\"".into(),
        GenType::Bool => "i % 2 == 0".into(),
        GenType::List(e) => format!("[{}]", elem(e)),
        GenType::Option(e) => format!("some({})", elem(e)),
        GenType::Tuple2(a, b) => format!("({}, {})", elem(a), elem(b)),
        GenType::Tuple3(a, b, c) => format!("({}, {}, {})", elem(a), elem(b), elem(c)),
        GenType::Sized(name) => GenType::sized_literal(name, "i % 100"),
        GenType::Nominal("BigInt") => "bigint.from(i)".into(),
        GenType::Set(e) => format!("set.from_list([{}])", elem(e)),
        GenType::Secret(e) => format!("secret.new({})", elem(e)),
        GenType::Coll(k, e) => format!("{}.from_list([{}])", coll_module(k), elem(e)),
        other => small(other),
    }
}

/// A value of `t` whose size is `n`.
fn sized(t: &GenType, n: u64) -> String {
    match t {
        GenType::Int => n.to_string(),
        GenType::String => format!("string.repeat(\"aé\", {n})"),
        GenType::List(e) => format!("list.range(0, {n}) |> list.map((i) => {})", elem(e)),
        GenType::Map(v) => format!("list.range(0, {n}) |> list.fold(map.new(), (m, i) => map.set(m, \"k${{100000000 + i}}\", {}))", elem(v)),
        GenType::Bytes => format!("bytes.zeros({n})"),
        GenType::Matrix => format!("matrix.zeros({n}, 2)"),
        // An object of n keys: what `field` / `keys` / `pick` / `omit` /
        // `merge` and the case converters walk. Keys and values are fixed
        // width, so its stringified length is a·n + b (#3636).
        GenType::Value => format!("value.object(list.range(0, {n}) |> list.map((i) => (\"k${{100000000 + i}}\", value.int(100000000 + i))))"),
        GenType::Set(e) => format!("list.range(0, {n}) |> list.map((i) => {}) |> set.from_list", elem(e)),
        GenType::Nominal(k) => nominal::get(k).map_or_else(|| "()".into(), |d| nominal::fill(d.sized, "", n)),
        // The size of what it holds.
        GenType::Secret(e) => format!("secret.new({})", sized(e, n)),
        // n elements, through the collection's own builder.
        GenType::Coll(k, e) => format!(
            "{}.from_list(list.range(0, {n}) |> list.map((i) => {}))",
            coll_module(k),
            elem(e)
        ),
        other => small(other),
    }
}

/// An O(1) in-place change of the size-`n` value `v` that depends on the
/// loop index `i` and keeps its size.
fn vary(v: &str, t: &GenType, n: u64) -> String {
    match t {
        GenType::Int => format!("{n} + i % 2"),
        GenType::List(e) => format!("list.set({v}, 0, {})", elem(e)),
        GenType::Map(e) => format!("map.set({v}, \"k0\", {})", elem(e)),
        // A string has no O(1) in-place edit; the same value is rebound.
        _ => v.to_string(),
    }
}

/// The statement that stops the program when `v` (of type `t`) is a
/// refusal: an `err` always ([`ERR_PATH`]); with the input `in_domain`, a
/// `none` or a `false` as well ([`OFF_DOMAIN`]). Without an in-domain
/// input a `none` / `false` is a legitimate answer — a search's miss is its
/// worst case ([`SEARCH_PARAMS`]) — so nothing is checked. The error slot is
/// pinned to String (see the module doc), so `e` interpolates; a nominal
/// error is shown through the nominal's own readers.
fn outcome_guard(v: &str, t: &GenType, in_domain: bool, indent: &str) -> String {
    match t {
        GenType::Result(_) => {
            format!("{indent}match {v} {{\n{indent}  ok(_) => (),\n{indent}  err(e) => panic(\"{ERR_PATH}: ${{e}}\"),\n{indent}}}\n")
        }
        GenType::ResultNom(_, k) => {
            let (seen, shown) = match nominal::get(k).filter(|d| !d.observe_calls_effect) {
                Some(d) => ((d.observed)().render(), nominal::fill(d.observe, "e", 0)),
                None => ("String".to_string(), "\"\"".to_string()),
            };
            format!(
                "{indent}match {v} {{\n{indent}  ok(_) => (),\n{indent}  err(e) => {{\n{indent}    let eo: {seen} = {shown}\n{indent}    panic(\"{ERR_PATH}: ${{eo}}\")\n{indent}  }},\n{indent}}}\n"
            )
        }
        GenType::Option(_) if in_domain => {
            format!("{indent}match {v} {{\n{indent}  some(_) => (),\n{indent}  none => panic(\"{OFF_DOMAIN}: none\"),\n{indent}}}\n")
        }
        GenType::Bool if in_domain => {
            format!("{indent}if {v} then () else panic(\"{OFF_DOMAIN}: false\")\n")
        }
        _ => String::new(),
    }
}

/// An Int that depends on the whole of `v`, so no call is dead.
fn digest(v: &str, t: &GenType) -> String {
    match t {
        GenType::Int => v.into(),
        GenType::Float => format!("(if {v} > 0.0 then 1 else 0)"),
        GenType::String => format!("string.len({v})"),
        GenType::Bool => format!("(if {v} then 1 else 0)"),
        GenType::Unit => "0".into(),
        GenType::List(_) => format!("list.len({v})"),
        GenType::Map(_) => format!("map.len({v})"),
        GenType::Option(_) => format!("(if option.is_some({v}) then 1 else 0)"),
        GenType::Result(e) if matches!(&**e, GenType::Nominal(k) if nominal::get(k).is_some_and(|d| d.in_flight)) =>
        {
            format!(
                "(match {v} {{ ok(fv) => {}, err(_) => 0 }})",
                digest("fv", e)
            )
        }
        GenType::Result(_) | GenType::ResultNom(..) => {
            format!("(if result.is_ok({v}) then 1 else 0)")
        }
        GenType::Tuple2(..) => "1".into(),
        // A triple is the Qwen3 layers' (h, k, v): the first element's digest keeps the call live.
        GenType::Tuple3(a, ..) => digest(&format!("{v}.0"), a),
        GenType::Sized(name) if name.starts_with("Float") => {
            format!("(if float.from({v}) > 0.0 then 1 else 0)")
        }
        GenType::Sized(_) => format!("int.from_wrapping({v})"),
        GenType::Bytes => format!("bytes.len({v})"),
        GenType::Matrix => format!("matrix.rows({v})"),
        GenType::Value => format!("string.len(json.stringify({v}))"),
        GenType::Set(_) => format!("set.len({v})"),
        GenType::Nominal(k) => {
            nominal::get(k).map_or_else(|| "1".into(), |d| nominal::fill(d.digest, v, 0))
        }
        // What it holds, read through the one way out.
        GenType::Secret(e) => digest(&format!("secret.reveal({v})"), e),
        GenType::Coll(k, _) => format!("{}.len({v})", coll_module(k)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The catalogued function `name`, instantiated (for tests elsewhere too).
    pub(crate) fn target(name: &str) -> Target {
        let catalogue = crate::generator::catalogue::build();
        let sig = catalogue
            .iter()
            .find(|s| format!("{}.{}", s.module, s.func) == name)
            .unwrap_or_else(|| panic!("{name} not catalogued"));
        Target::new(sig, &catalogue).expect("target")
    }

    /// `[B: Body]` is inspected at Bytes (the Int fill does not conform) and
    /// at String, each labelled with what B was.
    #[test]
    fn a_bounded_variable_is_inspected_at_its_conformers() {
        let catalogue = crate::generator::catalogue::build();
        let sig = catalogue
            .iter()
            .find(|s| s.module == "http" && s.func == "response")
            .expect("http.response");
        let int = Target::new_filled(sig, &catalogue, GenType::Int).expect("int target");
        let heap = Target::new_filled(sig, &catalogue, GenType::String).expect("heap target");
        assert!(int.generic && heap.generic);
        assert_eq!((int.vars.as_str(), heap.vars.as_str()), ("Bytes", "String"));
        assert!(
            int.direct_program(4, 1, true).contains("x: Bytes = "),
            "{}",
            int.direct_program(4, 1, true)
        );
        assert_eq!(target("list.map").vars, "Int");
    }

    /// A literal-only parameter (E117) is written inline at every call, and
    /// is no parameter of the diamond's wrappers.
    #[test]
    fn a_literal_only_parameter_is_written_inline() {
        let t = target("http.typed");
        assert_eq!(t.size_param, Some(1), "the body scales, never the literal");
        let direct = t.direct_program(4, 1, true);
        assert!(direct.contains("http.typed(\"text/csv\", x)"), "{direct}");
        assert!(!direct.contains("let a0"), "{direct}");
        let project = t.diamond_project(4);
        let file = |p: &str| {
            project
                .files
                .iter()
                .find(|(f, _)| f == p)
                .map(|(_, s)| s.clone())
                .unwrap()
        };
        assert!(
            file("app/src/base.almd")
                .contains("pub fn call(a1: Bytes) -> TypedBody = http.typed(\"text/csv\", a1)"),
            "{}",
            file("app/src/base.almd")
        );
        assert!(
            file("app/src/left.almd")
                .contains("pub fn call(a1: Bytes) -> TypedBody = base.call(a1)"),
            "{}",
            file("app/src/left.almd")
        );
        let main = file("app/src/main.almd");
        assert!(
            main.contains("http.typed(\"text/csv\", a1)")
                && main.contains("left.call(a1)")
                && !main.contains("let a0"),
            "{main}"
        );
    }

    /// Every catalogued function the probes give an in-domain input.
    pub(crate) fn in_domain_targets() -> Vec<Target> {
        let catalogue = crate::generator::catalogue::build();
        catalogue
            .iter()
            .filter_map(|s| Target::new(s, &catalogue).ok())
            .filter(Target::in_domain)
            .collect()
    }

    /// #3636: the sized Value's stringified length must be a·n + b. With
    /// `value.int(i)` the digit width grew across the sweep (crossing 99999
    /// between 20k and 320k), so json.stringify /
    /// value.omit fit n at 2.9–3.8% rms against a declared n.
    #[test]
    fn the_sized_value_holds_fixed_width_ints() {
        let s = sized(&GenType::Value, 1000);
        assert!(s.contains("value.int(100000000 + i)"), "{s}");
        assert!(!s.contains("value.int(i)"), "{s}");
    }

    /// #3666: the decoders' sized String was `string.repeat("aé", n)`, which
    /// none of them accepts, so every shape timed the early-error exit (flat,
    /// ×1.0 per doubling). Each gets valid input of size n — encoded bytes,
    /// 2n hex digits, a JSON array of n fixed-width ints — in the plain call
    /// and the diamond alike.
    #[test]
    fn decoders_are_sized_with_input_they_accept() {
        for (name, want) in [
            ("base64.decode", "base64.encode(bytes.from_list(list.range(0, 1000) |> list.map((i) => i % 256)))"),
            ("base64.decode_url", "base64.encode_url(bytes.from_list(list.range(0, 1000) |> list.map((i) => i % 256)))"),
            ("hex.decode", "hex.encode(bytes.from_list(list.range(0, 1000) |> list.map((i) => i % 256)))"),
            ("json.parse", "\"[\" + (list.range(0, 1000) |> list.map((i) => int.to_string(100000000 + i)) |> list.join(\",\")) + \"]\""),
        ] {
            let t = target(name);
            let direct = t.direct_program(1000, 4, true);
            assert!(direct.contains(&format!("  let x: String = {want}\n")), "{name}: {direct}");
            assert!(!direct.contains("string.repeat"), "{name}: {direct}");
            let project = t.diamond_project(1000);
            let main = &project.files.iter().find(|(p, _)| p.ends_with("main.almd")).unwrap().1;
            assert!(main.contains(&format!("  let a0: String = {want}\n")), "{name}: {main}");
        }
    }

    /// #3666: a call that returns `err` took the error path, and its cost is
    /// not the function's. Every program of a Result-returning function stops
    /// with [`ERR_PATH`] on an `err` — the plain call on every result, each
    /// rebind shape on its final value, the diamond on all three paths — so a
    /// run that measured the error path fails instead of being timed. The
    /// check comes from the return type, not from a list of names.
    #[test]
    fn a_result_returning_call_stops_on_err_in_every_program() {
        let stop = format!("err(e) => panic(\"{ERR_PATH}: ${{e}}\")");
        let guard = |v: &str| (format!("match {v} {{"), stop.clone());
        let has = |src: &str, v: &str| {
            let (head, arm) = guard(v);
            src.lines()
                .map(str::trim)
                .collect::<Vec<_>>()
                .windows(3)
                .any(|w| w[0] == head && w[1] == "ok(_) => ()," && w[2] == format!("{arm},"))
        };
        let t = target("base64.decode");
        let direct = t.direct_program(1000, 4, true);
        assert!(has(&direct, "r"), "{direct}");
        // The baseline (no call) has no result to check.
        assert!(!t.direct_program(1000, 4, false).contains(ERR_PATH));
        let project = t.diamond_project(64);
        let main = &project
            .files
            .iter()
            .find(|(p, _)| p.ends_with("main.almd"))
            .unwrap()
            .1;
        for v in ["d", "l", "r"] {
            assert!(has(main, v), "{v}: {main}");
        }
        // A rebind shape checks the value it ends with.
        let t = target("result.map");
        for (shape, src) in t.rebind_programs(1000, 4) {
            assert!(has(&src, "x"), "{shape}: {src}");
        }
        // A function whose return is not a Result has nothing to check.
        let t = target("list.map");
        assert!(!t.direct_program(1000, 4, true).contains(ERR_PATH));
        assert!(t
            .rebind_programs(1000, 4)
            .iter()
            .all(|(_, s)| !s.contains(ERR_PATH)));
    }

    /// #3671: a decoder is given what its module's own producer of its input
    /// makes — the inverse it declares by type — instead of the generic
    /// value it refuses: `int.parse` / `float.parse` got
    /// "aéaé…" and returned `err`; `value.as_*` got an object. A numeral
    /// scales by leading zeros; a payload with a size is sized.
    #[test]
    fn a_decoder_gets_what_its_module_encodes() {
        for (name, want) in [
            ("int.parse", "string.repeat(\"0\", 1000) + int.to_string(2)"),
            (
                "float.parse",
                "string.repeat(\"0\", 1000) + float.to_string(1.5)",
            ),
            (
                "value.as_string",
                "value.string(string.repeat(\"aé\", 1000))",
            ),
            (
                "value.as_array",
                "value.array(list.range(0, 1000) |> list.map((i) => ",
            ),
            (
                "url.decode_component",
                "url.encode_component(string.repeat(\"aé\", 1000))",
            ),
        ] {
            let t = target(name);
            assert!(t.in_domain() && t.size_param == Some(0), "{name}");
            let direct = t.direct_program(1000, 4, true);
            assert!(
                direct.contains(&format!(" x: {} = {want}", t.render_param(0))),
                "{name}: {direct}"
            );
            let project = t.diamond_project(64);
            let main = &project
                .files
                .iter()
                .find(|(p, _)| p.ends_with("main.almd"))
                .unwrap()
                .1;
            assert!(
                main.contains(&format!(
                    "  let a0: {} = {}",
                    t.render_param(0),
                    want.replace("1000", "64")
                )),
                "{name}: {main}"
            );
        }
        // A payload with no size: a constant input, not a size.
        for (name, want) in [
            ("value.as_float", "value.float(1.5)"),
            ("value.as_int", "value.int(2)"),
            ("value.as_bool", "value.bool(true)"),
        ] {
            let t = target(name);
            assert!(t.in_domain() && t.size_param.is_none(), "{name}");
            assert!(
                t.direct_program(1000, 4, true)
                    .contains(&format!("  let a0: Value = {want}\n")),
                "{name}"
            );
        }
    }

    /// #3671: a function whose input is in-domain (a recipe or a derived
    /// domain) stops every probe on a `none` or `false`, as a Result-typed
    /// one stops on `err`: a run that measured the refusal fails instead of
    /// being counted. Without an in-domain input a `none` / `false` stays a
    /// result — a search's miss is its worst case.
    #[test]
    fn an_in_domain_input_stops_every_probe_on_none_or_false() {
        let none = format!("none => panic(\"{OFF_DOMAIN}: none\")");
        let t = target("string.byte_slice");
        assert!(t.direct_program(1000, 4, true).contains(&none));
        let project = t.diamond_project(64);
        let main = &project
            .files
            .iter()
            .find(|(p, _)| p.ends_with("main.almd"))
            .unwrap()
            .1;
        assert_eq!(main.matches(&none).count(), 3, "{main}");
        let falsy = format!("if r then () else panic(\"{OFF_DOMAIN}: false\")");
        assert!(target("string.is_digit")
            .direct_program(1000, 4, true)
            .contains(&falsy));
        // A search over generic values: its miss is the measurement.
        for name in ["list.find", "list.contains", "string.is_empty"] {
            let t = target(name);
            assert!(!t.in_domain(), "{name}");
            assert!(
                !t.direct_program(1000, 4, true).contains(OFF_DOMAIN),
                "{name}"
            );
        }
    }

    /// The functions whose stamps were voided because the probe measured a
    /// refusal (#3671, and value.as_float / as_string after it), and the
    /// not-stampable ones whose probe refused or truncated its input, all
    /// get an in-domain input now — by recipe or by derivation. A change
    /// that drops one back to the generic values fails here.
    #[test]
    fn every_function_found_measuring_a_refusal_gets_an_in_domain_input() {
        let covered: std::collections::BTreeSet<String> =
            in_domain_targets().into_iter().map(|t| t.name).collect();
        for name in [
            // voided by #3671
            "int.parse",
            "float.parse",
            "string.byte_slice",
            "string.is_digit",
            "string.is_whitespace",
            "string.is_upper",
            // voided after it
            "value.as_float",
            "value.as_string",
            // not stampable, the probe refused or truncated its input
            "value.as_array",
            "value.as_bool",
            "value.as_int",
            "value.get",
            "value.get_int",
            "map.remove",
            "bytes.copy_within",
            "bytes.copy_from",
            // outside the model until a probe could run inside a routed handler
            "http.param",
        ] {
            assert!(covered.contains(name), "{name} has no in-domain input");
        }
    }

    /// Every in-domain probe takes the success path when it runs: the plain
    /// call of every function [`in_domain_targets`] holds, at n = 64, built
    /// and run natively by the workspace `almide`, exits 0 — the in-domain
    /// guards turn an `err`, `none` or `false` into a failed exit, so a
    /// recipe or a derivation that drifted to the refusal fails here. A
    /// no-op without a built `almide` (as `composition_programs_pass_almide_check`);
    /// fuzz-nightly builds one and runs it.
    #[test]
    fn every_in_domain_probe_takes_the_success_path() {
        let bin =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release/almide");
        if !bin.exists() {
            eprintln!("skipping: no workspace almide binary");
            return;
        }
        let dir = std::env::temp_dir().join(format!("xtarget-in-domain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut failed = Vec::new();
        let targets = in_domain_targets();
        assert!(!targets.is_empty());
        for t in &targets {
            let file = dir.join(format!("{}.almd", t.name.replace('.', "_")));
            let src = t.direct_program(64, 1, true);
            std::fs::write(&file, &src).unwrap();
            // In the fixed world the harness runs it in (ADR-0027 D2), with
            // the stdin its `inspect-stdin` header asks for.
            let world = crate::oracle::sandbox::World::for_program(&dir, &src).expect("sandbox");
            let mut cmd = std::process::Command::new(&bin);
            cmd.arg("run")
                .arg(&file)
                .arg("--")
                .args(crate::oracle::sandbox::ARGS);
            world.enter(&mut cmd);
            let out = cmd.output().expect("spawn almide");
            // A `-> Never` probe ends with its call's exit code.
            if out.status.code() != Some(t.expected_exit()) {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let why = stderr
                    .lines()
                    .find(|l| l.contains("inspect:") || l.contains("error"))
                    .unwrap_or("")
                    .to_string();
                failed.push(format!("{}: exit {:?} {why}", t.name, out.status.code()));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            failed.is_empty(),
            "in-domain probes that did not take the success path:\n{}",
            failed.join("\n")
        );
    }

    /// `http.param` answers `some` only for a request the router bound path
    /// parameters into: every probe runs inside the handler of a one-route
    /// router, the routed request filling `req`, and the size is the bound
    /// value's. The plain call and its baseline both route (the routing
    /// cancels out of their difference); a router that answered anything but
    /// 200 stops the probe as off-domain.
    #[test]
    fn param_is_probed_inside_a_routed_handler() {
        let t = target("http.param");
        assert!(t.in_domain() && t.size_param == Some(0));
        for with_call in [true, false] {
            let direct = t.direct_program(1000, 4, with_call);
            assert!(direct.contains("  let h: HttpHandler = match http.router([http.route(\"GET /p/{id}\", (req) => {\n    let x: HttpRequest = req\n    let a1: String = \"id\"\n"), "{direct}");
            assert!(direct.contains("h(http.new_request(\"GET\", \"/p/\" + string.repeat(\"a%C3%A9\", 1000), \"\", []))!"), "{direct}");
            assert!(direct.contains(&format!("if http.status(res) == 200 then () else panic(\"{OFF_DOMAIN}: the router answered")), "{direct}");
            assert!(
                direct.contains("    http.response(200, \"${acc}\")\n  })]) {"),
                "{direct}"
            );
            assert_eq!(
                direct.contains("let r: Option[String] = http.param(x, a1)"),
                with_call,
                "{direct}"
            );
        }
        let project = t.diamond_project(64);
        let main = &project
            .files
            .iter()
            .find(|(p, _)| p.ends_with("main.almd"))
            .unwrap()
            .1;
        assert!(main.starts_with("import http\nimport self.left\nimport self.right\n\neffect fn main() -> Unit = {\n  let h: HttpHandler = "), "{main}");
        assert!(
            main.contains("    let a0: HttpRequest = req\n")
                && main.contains("    let l: Option[String] = left.call(a0, a1)\n"),
            "{main}"
        );
        assert_eq!(
            main.matches(&format!("none => panic(\"{OFF_DOMAIN}: none\")"))
                .count(),
            3,
            "{main}"
        );
        assert!(
            !main.contains("println(http.body(res))"),
            "the diamond prints only its three lines: {main}"
        );
    }

    /// A recipe that drifted from its function's signature is an error, not
    /// a silent fall-back to the shapes that function refuses.
    #[test]
    fn every_shape_recipe_names_a_catalogued_function_and_its_parameters() {
        for r in SHAPE_RECIPES
            .iter()
            .chain(super::effect_recipes::EFFECT_RECIPES)
        {
            let t = target(r.func);
            assert!(
                t.recipe.is_some() && (r.size.is_empty() || t.size_param.is_some()),
                "{}",
                r.func
            );
        }
    }

    /// An in-domain call that takes one element out of its `mut` operand gets
    /// one back after each call, so a k past n never empties it; a mutator
    /// that answers Unit gets nothing extra.
    #[test]
    fn a_taking_mut_call_puts_one_element_back_each_step() {
        let direct = target("bytes.pop").direct_program(1000, 4, true);
        assert!(
            direct.contains("bytes.pop(x)") && direct.contains("    bytes.push(x, i % 251)\n"),
            "{direct}"
        );
        assert!(!target("bytes.pop").direct_program(1000, 4, false).contains("bytes.push(x"));
        assert!(!target("bytes.push").direct_program(1000, 4, true).contains("bytes.push(x, i % 251)"));
    }

    /// A `mut`-parameter mutator: its sized input is a `var` the loop calls
    /// it on, and each diamond path mutates its own `var` and prints it.
    #[test]
    fn a_mutator_is_called_on_a_var_and_each_diamond_path_prints_its_own_copy() {
        let t = target("bytes.push");
        let direct = t.direct_program(1000, 4, true);
        assert!(
            direct.contains("  var x: Bytes = bytes.zeros(1000)"),
            "{direct}"
        );
        assert!(direct.contains("let r: Unit = bytes.push(x, "), "{direct}");
        let project = t.diamond_project(1000);
        let file = |suffix: &str| {
            project
                .files
                .iter()
                .find(|(p, _)| p.ends_with(suffix))
                .map(|(_, s)| s.clone())
                .unwrap()
        };
        assert!(
            file("base.almd")
                .contains("pub fn call(mut a0: Bytes, a1: Int) -> Unit = bytes.push(a0, a1)"),
            "{}",
            file("base.almd")
        );
        let main = file("main.almd");
        for v in ["d", "l", "r"] {
            assert!(
                main.contains(&format!("  var {v}m: Bytes = bytes.zeros(1000)")),
                "{main}"
            );
            assert!(main.contains(&format!("let {v}m_o: List[Int] = bytes.to_list({v}m)\n  println(\"{v}m = ${{{v}m_o}}\")")), "{main}");
        }
        assert!(
            main.contains("println(\"d = ()\")"),
            "a Unit return prints its one value, not its string form (E089): {main}"
        );
        if let Ok(dir) = std::env::var("XF_DUMP") {
            std::fs::write(format!("{dir}/direct.almd"), &direct).unwrap();
            for (p, s) in &project.files {
                let path = std::path::Path::new(&dir).join(p);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, s).unwrap();
            }
        }
    }
}
