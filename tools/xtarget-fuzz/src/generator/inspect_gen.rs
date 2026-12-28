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

#[derive(Debug, Clone, PartialEq)]
enum Domain {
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

    fn scales(&self) -> bool {
        matches!(self, Domain::Inverse { numeral: true, .. })
            || matches!(self, Domain::Inverse { payload, .. } if has_size(payload))
    }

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

fn has_size(t: &GenType) -> bool {
    matches!(
        t,
        GenType::List(_)
            | GenType::Map(_)
            | GenType::Set(_)
            | GenType::String
            | GenType::Bytes
            | GenType::Buf
            | GenType::Matrix
            | GenType::Value
            | GenType::Nominal(_)
            | GenType::Coll(..)
    )
}

const SIZE_LIKE_INT: &[&str] = &["n", "count", "times", "len", "size", "end", "width"];

const SEARCH_PARAMS: &[&str] = &[
    "x", "value", "elem", "item", "needle", "target", "sub", "pattern", "from",
];

#[derive(Debug)]
struct Recipe {
    func: &'static str,
    size: &'static str,
    args: &'static [(&'static str, &'static str)],
}

const SCATTERED_MAP: &str = "list.range(0, {n}) |> list.fold(map.new(), (m, i) => map.set(m, \"k${i * 7919 % 1000003}\", {small_elem}))";
const SCATTERED_KEY: &str = "\"k${{i} * 7919 % {n} * 7919 % 1000003}\"";

const CODEC_BYTES: &str = "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))";

pub mod effect_recipes;

const SHAPE_RECIPES: &[Recipe] = &[
    Recipe { func: "matrix.zip_with", size: "a", args: &[("b", "matrix.zeros({n}, 2)")] },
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
    Recipe { func: "hash.hmac_sha256", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))")] },
    Recipe { func: "hash.is_valid_hmac_sha256", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))"), ("tag", "hash.hmac_sha256(secret.new(bytes.from_string(\"key\")), bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))")] },
    Recipe { func: "hash.hmac_sha512", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))")] },
    Recipe { func: "hash.is_valid_hmac_sha512", size: "b", args: &[("key", "secret.new(bytes.from_string(\"key\"))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))"), ("tag", "hash.hmac_sha512(secret.new(bytes.from_string(\"key\")), bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))")] },
    Recipe { func: "bytes.is_equal_constant_time", size: "a", args: &[("a", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))"), ("b", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251))")] },
    Recipe { func: "string.is_equal_constant_time", size: "a", args: &[("a", "string.repeat(\"aé\", {n})"), ("b", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "base64.decode", size: "s", args: &[("s", "base64.encode(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256)))")] },
    Recipe {
        func: "base64.decode_url",
        size: "s",
        args: &[("s", "base64.encode_url(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256)))")],
    },
    Recipe { func: "hex.decode", size: "s", args: &[("s", "hex.encode(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256)))")] },
    Recipe {
        func: "toml.parse",
        size: "text",
        args: &[("text", "list.range(0, {n}) |> list.map((i) => \"k\" + int.to_string(100000000 + i) + \" = \" + int.to_string(100000000 + i)) |> list.join(\"\\n\")")],
    },
    Recipe {
        func: "wasm.surface",
        size: "b",
        args: &[(
            "b",
            "((leb) => bytes.from_list([0, 97, 115, 109, 1, 0, 0, 0, 7] + leb(13 * {n} + 5) + leb({n}) + (list.range(0, {n}) |> list.flat_map((i) => [10] + bytes.to_list(bytes.from_string(\"e\" + int.to_string(100000000 + i))) + [2, 0])) + (list.range(0, {n}) |> list.flat_map((i) => [0, 3, 1, 120, i % 256]))))((x: Int) => [x % 128 + 128, x / 128 % 128 + 128, x / 16384 % 128 + 128, x / 2097152 % 128 + 128, x / 268435456])",
        )],
    },
    Recipe {
        func: "json.parse",
        size: "text",
        args: &[("text", "\"[\" + (list.range(0, {n}) |> list.map((i) => int.to_string(100000000 + i)) |> list.join(\",\")) + \"]\"")],
    },
    Recipe { func: "string.is_digit", size: "s", args: &[("s", "string.repeat(\"0123456789\", {n})")] },
    Recipe { func: "string.is_whitespace", size: "s", args: &[("s", "string.repeat(\" \\t\", {n})")] },
    Recipe { func: "string.is_upper", size: "s", args: &[("s", "string.repeat(\"AÉ\", {n})")] },
    Recipe { func: "string.byte_slice", size: "s", args: &[("s", "string.repeat(\"aé\", {n})"), ("start", "0"), ("end", "3")] },
    Recipe { func: "value.get", size: "v", args: &[("key", "\"k${100000000 + {n} - 1}\"")] },
    Recipe { func: "value.get_int", size: "v", args: &[("key", "\"k${100000000 + {n} - 1}\"")] },
    Recipe {
        func: "http.router",
        size: "xs",
        args: &[(
            "xs",
            "list.range(0, {n}) |> list.map((i) => http.route(\"GET /r${100000000 + i}/{id}\", (req) => http.response(200, http.param(req, \"id\") ?? \"-\")))",
        )],
    },
    Recipe { func: "http.param", size: "req", args: &[("name", "\"id\"")] },
    Recipe { func: "html.attr", size: "value", args: &[("name", "\"title\""), ("value", "string.repeat(\"aé\", {n})")] },
    Recipe {
        func: "html.url_attr",
        size: "url",
        args: &[("name", "\"href\""), ("url", "\"https://example.com/\" + string.repeat(\"aé\", {n})")],
    },
    Recipe { func: "http.wrap", size: "middleware", args: &[("middleware", "list.range(0, {n}) |> list.map((i) => (next) => next)")] },
    Recipe { func: "datetime.format", size: "pattern", args: &[("pattern", "string.repeat(\"%Y-%m-%d %H:%M:%S|\", {n})")] },
    Recipe {
        func: "map.remove",
        size: "m",
        args: &[("m", "map.set({sized}, \"k0\", {small_elem})"), ("key", "\"k0\"")],
    },
    Recipe { func: "testing.assert_gt", size: "a", args: &[("a", "{sized}"), ("b", "{small}")] },
    Recipe { func: "testing.assert_lt", size: "b", args: &[("a", "{small}"), ("b", "{sized}")] },
    Recipe { func: "testing.assert_approx", size: "a", args: &[("a", "float.from({n})"), ("b", "float.from({n})"), ("tolerance", "0.5")] },
    Recipe { func: "testing.assert_contains", size: "haystack", args: &[("haystack", "string.repeat(\"a\", {n}) + \"b\""), ("needle", "\"b\"")] },
    Recipe { func: "testing.assert_snapshot", size: "actual", args: &[("actual", "string.repeat(\"aé\", {n})"), ("expected", "string.repeat(\"aé\", {n})")] },
    Recipe { func: "testing.assert_some", size: "o", args: &[("o", "some({sized_elem})")] },
    Recipe { func: "testing.assert_ok", size: "r", args: &[("r", "ok({sized_elem})")] },
    Recipe { func: "testing.assert_none", size: "", args: &[("o", "none")] },
    Recipe { func: "testing.assert_err", size: "", args: &[("r", "err(\"e\")")] },
    Recipe { func: "set.from_list", size: "xs", args: &[("xs", "{sized_scattered}")] },
    Recipe { func: "list.unique", size: "xs", args: &[("xs", "{sized_scattered}")] },
    Recipe { func: "list.min", size: "xs", args: &[("xs", "{sized_flat}")] },
    Recipe { func: "map.get", size: "m", args: &[("m", SCATTERED_MAP), ("key", SCATTERED_KEY)] },
    Recipe { func: "map.contains", size: "m", args: &[("m", SCATTERED_MAP), ("key", SCATTERED_KEY)] },
    Recipe {
        func: "map.set",
        size: "m",
        args: &[("m", SCATTERED_MAP), ("key", SCATTERED_KEY), ("value", "{small}")],
    },
    Recipe { func: "list.repeat", size: "n", args: &[("n", "{n}")] },
    Recipe { func: "list.iterate", size: "n", args: &[("n", "{n}")] },
    Recipe { func: "zlib.compress", size: "b", args: &[("b", CODEC_BYTES)] },
    Recipe { func: "zlib.compress_level", size: "b", args: &[("b", CODEC_BYTES), ("level", "6")] },
    Recipe { func: "zlib.deflate", size: "b", args: &[("b", CODEC_BYTES)] },
    Recipe { func: "zlib.deflate_level", size: "b", args: &[("b", CODEC_BYTES), ("level", "6")] },
    Recipe { func: "zlib.gzip", size: "b", args: &[("b", CODEC_BYTES)] },
    Recipe { func: "zlib.decompress", size: "b", args: &[("b", "zlib.compress(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!")] },
    Recipe { func: "zlib.inflate", size: "b", args: &[("b", "zlib.deflate(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!")] },
    Recipe { func: "zlib.gunzip", size: "b", args: &[("b", "zlib.gzip(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!")] },
    Recipe { func: "zlib.decompress_max", size: "b", args: &[("b", "zlib.compress(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!"), ("max_len", "{n} + 64")] },
    Recipe { func: "zlib.inflate_max", size: "b", args: &[("b", "zlib.deflate(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!"), ("max_len", "{n} + 64")] },
    Recipe { func: "zlib.gunzip_max", size: "b", args: &[("b", "zlib.gzip(bytes.from_list(list.range(0, {n}) |> list.map((i) => i * 7919 % 251)))!"), ("max_len", "{n} + 64")] },
    Recipe { func: "list.zip", size: "xs", args: &[("ys", "{sized}")] },
    Recipe { func: "list.zip_with", size: "xs", args: &[("ys", "{sized}")] },
    Recipe {
        func: "bytes.copy_within",
        size: "b",
        args: &[("b", "bytes.thaw(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256)))"), ("src_start", "0"), ("src_end", "2"), ("dst", "2")],
    },
    Recipe { func: "bytes.copy_from", size: "b", args: &[("src_off", "0")] },
    Recipe { func: "int.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int8.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int16.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int32.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "int64.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint8.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint16.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint32.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "uint64.parse_radix", size: "s", args: &[("s", RADIX_DIGITS), ("radix", "16")] },
    Recipe { func: "bytes.pop", size: "b", args: &[("b", "bytes.thaw(bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 251)))")] },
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
    Recipe { func: "value.get_path", size: "v", args: &[("p", LAST_KEY_PATH)] },
    Recipe { func: "value.set_path", size: "v", args: &[("p", LAST_KEY_PATH)] },
    Recipe { func: "value.remove_path", size: "v", args: &[("p", LAST_KEY_PATH)] },
    Recipe { func: "bigint.parse", size: "s", args: &[("s", "\"1\" + string.repeat(\"7\", {n})")] },
    Recipe { func: "bigint.parse_radix", size: "s", args: &[("s", "\"1\" + string.repeat(\"f\", {n})"), ("radix", "16")] },
    Recipe { func: "uuid.parse", size: "", args: &[("s", "\"0190a6e2-7c3b-7d4e-8f00-123456789abc\"")] },
    Recipe { func: "uuid.from_bytes", size: "", args: &[("b", "bytes.from_list(list.range(0, 16) |> list.map((i) => i * 17 % 256))")] },
    Recipe { func: "net.parse_ip", size: "", args: &[("s", "\"2001:db8::ff00:42:8329\"")] },
    Recipe { func: "net.parse_range", size: "", args: &[("s", "\"2001:db8::/32\"")] },
    Recipe { func: "net.range_to_string", size: "", args: &[("r", "(match net.parse_range(\"2001:db8::/32\") { ok(r) => r, err(e) => panic(e) })")] },
    Recipe { func: "net.range_holds", size: "", args: &[("r", "(match net.parse_range(\"2001:db8::/32\") { ok(r) => r, err(e) => panic(e) })"), ("ip", "net.V6([8193, 3512, 0, 0, 0, 0, 0, 1])")] },
    Recipe { func: "net.canonical", size: "", args: &[("ip", "net.V6([0, 0, 0, 0, 0, 65535, 2561, 1])")] },
    Recipe { func: "http.header", size: "m", args: &[("name", "\"k${900000000 + {n}}\"")] },
    Recipe { func: "http.header_values", size: "m", args: &[("name", "\"k${900000000 + {n}}\"")] },
];

const RADIX_DIGITS: &str = "string.repeat(\"0\", {n}) + \"7f\"";
const REGEX_TAIL: &str = "regex.new(\"a(b)\")";
const SUBJECT_TAIL: &str = "string.repeat(\"aé\", {n}) + \"ab\"";
const REGEX_EACH: &str = "regex.new(\"(é)\")";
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

#[derive(Debug)]
struct Routed {
    func: &'static str,
    param: &'static str,
    pattern: &'static str,
    target: &'static str,
}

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
        if sig.takes_buf {
            return Err(format!(
                "{name}: takes its Buf, and the probes call it again on one input"
            ));
        }
        let mut subst = sig.forced_bindings();
        let mut vars = Vec::new();
        for p in &sig.params {
            p.collect_vars(&mut vars);
        }
        sig.ret.collect_vars(&mut vars);
        for v in vars {
            let pick = match sig.bound_of(&v) {
                Some(allowed) if !allowed.contains(&fill) => {
                    let holds = |t: &GenType| {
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
                    let has_recipe = SHAPE_RECIPES
                        .iter()
                        .chain(effect_recipes::EFFECT_RECIPES)
                        .any(|r| r.func == format!("{}.{}", sig.module, sig.func));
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
            if let Some((p, _)) = r.args.iter().find(|(p, _)| param_at(p).is_none()) {
                return Err(format!(
                    "{name}: shape recipe names `{p}`, which is not a parameter"
                ));
            }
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
        let domain = match (recipe, params.as_slice()) {
            (None, [(_, p)]) if !sig.effect => concrete(p)
                .and_then(|x| Domain::derive(sig, &x, &ret, catalogue))
                .map(|d| (0, d)),
            _ => None,
        };
        let size_param = match (recipe, &domain) {
            (Some(r), _) => param_at(r.size),
            (None, Some((i, d))) => d.scales().then_some(*i),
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
        let rebind_param = params
            .iter()
            .position(|(_, t)| concrete(t).as_ref() == Some(&ret))
            .filter(|_| ret != GenType::Buf)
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

    fn recipe_arg(&self, i: usize) -> Option<&'static str> {
        let pname = &self.params[i].0;
        self.recipe?
            .args
            .iter()
            .find(|(p, _)| p == pname)
            .map(|(_, e)| *e)
    }

    fn domain_arg(&self, i: usize) -> Option<&Domain> {
        self.domain
            .as_ref()
            .filter(|(at, _)| *at == i)
            .map(|(_, d)| d)
    }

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
        let flat_v = match &ty {
            Some(GenType::List(e)) if **e == GenType::String => {
                format!(
                    "list.range(0, {n}) |> list.map((i) => string.reverse(\"${{100000000 + i}}\"))"
                )
            }
            _ => sized_v.clone(),
        };
        let scattered_v = match &ty {
            Some(GenType::List(e)) if **e == GenType::Int => {
                format!("list.range(0, {n}) |> list.map((i) => i * 7919 % 1000003)")
            }
            Some(GenType::List(e)) if **e == GenType::String => {
                format!("list.range(0, {n}) |> list.map((i) => \"s${{i * 7919 % 1000003}}\")")
            }
            _ => sized_v.clone(),
        };
        let as_t = match self.subst.get("T").or_else(|| self.subst.get("A")) {
            Some(GenType::String) => "int.to_string",
            _ => "",
        };
        let seven_v = match &ty {
            Some(GenType::Int) => "7".to_string(),
            Some(GenType::Float) => "7.0".to_string(),
            Some(g) => format!("{}.from(7)", g.render().to_lowercase()),
            None => "7".to_string(),
        };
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

    fn leg_dependent_input(&self, i: usize) -> bool {
        self.recipe_arg(i).is_some_and(|e| {
            super::catalogue::LEG_DEPENDENT_ENCODERS
                .iter()
                .any(|(enc, _)| e.contains(&format!("{enc}(")))
        })
    }

    fn refill(&self, i: usize) -> Option<String> {
        if Some(i) != self.mut_param || !self.in_domain() || !matches!(self.ret, GenType::Option(_)) {
            return None;
        }
        match self.ty(i)? {
            GenType::Buf => Some("bytes.push(x, i % 251)".into()),
            GenType::String => Some("string.push(x, \"é\")".into()),
            GenType::List(e) => Some(format!("list.push(x, {})", elem(&e))),
            _ => None,
        }
    }

    fn per_step(&self, i: usize) -> bool {
        self.recipe_arg(i).is_some_and(|e| e.contains("{i}"))
    }

    fn is_routed(&self, i: usize) -> bool {
        self.routed.is_some_and(|r| self.params[i].0 == r.param)
    }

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
        if self.is_routed(i) {
            return "req".into();
        }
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

    fn lambda(&self, ps: &[SigType], r: &SigType) -> String {
        let names: Vec<String> = (0..ps.len()).map(|k| format!("p{k}")).collect();
        let want = r.instantiate(&self.subst);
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
        if self.never {
            let s = format!(
                "effect fn main() -> Unit = {{\n{}}}\n",
                self.never_body("", &self.name, "", with_call)
            );
            return format!("{}{s}", super::catalogue::imports_for(&s));
        }
        let mut s = String::from("effect fn main() -> Unit = {\n");
        s.push_str(&effect_recipes::prelude_for(&self.name, n).unwrap_or_default());
        let slot = self.size_param.map(|i| {
            let varies = !matches!(self.ty(i), Some(GenType::String | GenType::Buf))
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
        let per_step: Vec<usize> = (0..self.params.len())
            .filter(|i| self.per_step(*i))
            .collect();
        s.push_str(&self.arg_lets(n, self.size_param, &per_step));
        let _ = writeln!(s, "  var acc = 0\n  var i = 0\n  while i < {k} {{");
        for &p in &per_step {
            let _ = writeln!(
                s,
                "    let a{p}: {} = {}",
                self.render_param(p),
                self.recipe_expr(p, n, "i")
            );
        }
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
        let mut consts = String::new();
        for i in
            (0..self.params.len()).filter(|i| *i != p && !self.is_fn(*i) && !self.is_literal(*i))
        {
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
        let end = format!(
            "{}  println(\"${{{d}}}\")\n",
            outcome_guard("x", &self.ret, self.in_domain(), "  ")
        );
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
        self.never
            || matches!(
                self.name.as_str(),
                "io.read_all" | "io.read_to_end" | "io.read_exact" | "io.read" | "io.read_line"
            )
    }

    fn diamond_project_of(&self, n: u64, paths: &[&str]) -> Project {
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
        let bang =
            if self.effect && !matches!(self.ret, GenType::Result(_) | GenType::ResultNom(..)) {
                "!"
            } else {
                ""
            };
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
            main.push_str(&outcome_guard(v, &self.ret, self.in_domain(), "  "));
            match self.observe {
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

    fn verdict_digest(&self, v: &str, slot: Option<usize>, cheap: bool) -> Option<String> {
        self.verdict_digest_on(v, slot, cheap, "")
    }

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

    fn stdin_header(&self, n: u64, k: u64) -> String {
        effect_recipes::stdin_for(&self.name, n, k)
            .map(|(len, lines)| format!("// inspect-stdin: {len} {lines}\n"))
            .unwrap_or_default()
    }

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
        GenType::Buf => "bytes.thaw(bytes.from_list([1, 2]))".into(),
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

fn absent(t: &GenType) -> String {
    match t {
        GenType::Int => "-1".into(),
        GenType::String => "\"absent\"".into(),
        other => small(other),
    }
}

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

fn sized(t: &GenType, n: u64) -> String {
    match t {
        GenType::Int => n.to_string(),
        GenType::String => format!("string.repeat(\"aé\", {n})"),
        GenType::List(e) => format!("list.range(0, {n}) |> list.map((i) => {})", elem(e)),
        GenType::Map(v) => format!("list.range(0, {n}) |> list.fold(map.new(), (m, i) => map.set(m, \"k${{100000000 + i}}\", {}))", elem(v)),
        GenType::Bytes => format!("bytes.zeros({n})"),
        GenType::Buf => format!("bytes.buf({n})"),
        GenType::Matrix => format!("matrix.zeros({n}, 2)"),
        GenType::Value => format!("value.object(list.range(0, {n}) |> list.map((i) => (\"k${{100000000 + i}}\", value.int(100000000 + i))))"),
        GenType::Set(e) => format!("list.range(0, {n}) |> list.map((i) => {}) |> set.from_list", elem(e)),
        GenType::Nominal(k) => nominal::get(k).map_or_else(|| "()".into(), |d| nominal::fill(d.sized, "", n)),
        GenType::Secret(e) => format!("secret.new({})", sized(e, n)),
        GenType::Coll(k, e) => format!(
            "{}.from_list(list.range(0, {n}) |> list.map((i) => {}))",
            coll_module(k),
            elem(e)
        ),
        other => small(other),
    }
}

fn vary(v: &str, t: &GenType, n: u64) -> String {
    match t {
        GenType::Int => format!("{n} + i % 2"),
        GenType::List(e) => format!("list.set({v}, 0, {})", elem(e)),
        GenType::Map(e) => format!("map.set({v}, \"k0\", {})", elem(e)),
        _ => v.to_string(),
    }
}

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
        GenType::Tuple3(a, ..) => digest(&format!("{v}.0"), a),
        GenType::Sized(name) if name.starts_with("Float") => {
            format!("(if float.from({v}) > 0.0 then 1 else 0)")
        }
        GenType::Sized(_) => format!("int.from_wrapping({v})"),
        GenType::Bytes | GenType::Buf => format!("bytes.len({v})"),
        GenType::Matrix => format!("matrix.rows({v})"),
        GenType::Value => format!("string.len(json.stringify({v}))"),
        GenType::Set(_) => format!("set.len({v})"),
        GenType::Nominal(k) => {
            nominal::get(k).map_or_else(|| "1".into(), |d| nominal::fill(d.digest, v, 0))
        }
        GenType::Secret(e) => digest(&format!("secret.reveal({v})"), e),
        GenType::Coll(k, _) => format!("{}.len({v})", coll_module(k)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn target(name: &str) -> Target {
        let catalogue = crate::generator::catalogue::build();
        let sig = catalogue
            .iter()
            .find(|s| format!("{}.{}", s.module, s.func) == name)
            .unwrap_or_else(|| panic!("{name} not catalogued"));
        Target::new(sig, &catalogue).expect("target")
    }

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

    pub(crate) fn in_domain_targets() -> Vec<Target> {
        let catalogue = crate::generator::catalogue::build();
        catalogue
            .iter()
            .filter_map(|s| Target::new(s, &catalogue).ok())
            .filter(Target::in_domain)
            .collect()
    }

    #[test]
    fn the_sized_value_holds_fixed_width_ints() {
        let s = sized(&GenType::Value, 1000);
        assert!(s.contains("value.int(100000000 + i)"), "{s}");
        assert!(!s.contains("value.int(i)"), "{s}");
    }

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
        let t = target("result.map");
        for (shape, src) in t.rebind_programs(1000, 4) {
            assert!(has(&src, "x"), "{shape}: {src}");
        }
        let t = target("list.map");
        assert!(!t.direct_program(1000, 4, true).contains(ERR_PATH));
        assert!(t
            .rebind_programs(1000, 4)
            .iter()
            .all(|(_, s)| !s.contains(ERR_PATH)));
    }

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
        for name in ["list.find", "list.contains", "string.is_empty"] {
            let t = target(name);
            assert!(!t.in_domain(), "{name}");
            assert!(
                !t.direct_program(1000, 4, true).contains(OFF_DOMAIN),
                "{name}"
            );
        }
    }

    #[test]
    fn every_function_found_measuring_a_refusal_gets_an_in_domain_input() {
        let covered: std::collections::BTreeSet<String> =
            in_domain_targets().into_iter().map(|t| t.name).collect();
        for name in [
            "int.parse",
            "float.parse",
            "string.byte_slice",
            "string.is_digit",
            "string.is_whitespace",
            "string.is_upper",
            "value.as_float",
            "value.as_string",
            "value.as_array",
            "value.as_bool",
            "value.as_int",
            "value.get",
            "value.get_int",
            "map.remove",
            "bytes.copy_within",
            "bytes.copy_from",
            "http.param",
        ] {
            assert!(covered.contains(name), "{name} has no in-domain input");
        }
    }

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
            let world = crate::oracle::sandbox::World::for_program(&dir, &src).expect("sandbox");
            let mut cmd = std::process::Command::new(&bin);
            cmd.arg("run")
                .arg(&file)
                .arg("--")
                .args(crate::oracle::sandbox::ARGS);
            world.enter(&mut cmd);
            let out = cmd.output().expect("spawn almide");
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

    #[test]
    fn a_mutator_is_called_on_a_var_and_each_diamond_path_prints_its_own_copy() {
        let t = target("bytes.push");
        let direct = t.direct_program(1000, 4, true);
        assert!(
            direct.contains("  var x: Buf = bytes.buf(1000)"),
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
                .contains("pub fn call(mut a0: Buf, a1: Int) -> Unit = bytes.push(a0, a1)"),
            "{}",
            file("base.almd")
        );
        let main = file("main.almd");
        for v in ["d", "l", "r"] {
            assert!(
                main.contains(&format!("  var {v}m: Buf = bytes.buf(1000)")),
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
