//! What the host decides is compared as a verdict, not as a value
//! (ADR-0027 D3). A function whose result the host chooses (an entropy
//! draw, a clock, a pid, a temp name) cannot agree byte for byte across
//! legs or runs, so neither the generator nor the inspection probes ever
//! print it. Each call is checked against the properties its declaration
//! promises (`holds`), then stands for a fixed value of the same type
//! (`canon`): a leg whose result breaks a property panics, the other does
//! not, and the campaign sees a divergence; a leg whose result holds goes on
//! with the same value as every other leg.
//!
//! The templates name the call's parameters `{param}` and its value `v`
//! (the ok payload of a Result-returning effect call). This table is the one
//! place a function is classified as host-decided: the catalogue admits it
//! (past the effect-module filter and the nondeterminism denylist) only
//! here, at weight 0 so only a focused campaign draws it.

/// One host-decided function.
#[derive(Debug)]
pub struct Verdict {
    pub func: &'static str,
    /// A Bool over `v` and the parameters: the promised properties.
    pub holds: &'static str,
    /// An expression of the result's type over the parameters: what the
    /// rest of the program sees.
    pub canon: &'static str,
    /// Generated arguments brought into the function's domain before the
    /// call (`sleep_ms` hangs on a negative ms, by declaration).
    pub domain: &'static [(&'static str, &'static str)],
}

/// 2026-01-01T00:00:00Z: no clock that reads earlier than this is right.
macro_rules! epoch_floor_s {
    () => {
        "1767225600"
    };
}

pub const VERDICTS: &[Verdict] = &[
    Verdict { func: "random.int", holds: "if {max} <= {min} then v == {min} else v >= {min} and v <= {max}", canon: "{min}", domain: &[] },
    Verdict { func: "random.float", holds: "v >= 0.0 and v < 1.0", canon: "0.0", domain: &[] },
    Verdict {
        func: "random.choice",
        holds: "match v { some(e) => list.contains({xs}, e), none => list.is_empty({xs}) }",
        canon: "list.first({xs})",
        domain: &[],
    },
    // A permutation: as long, and holding every element as often.
    Verdict {
        func: "random.shuffle",
        holds: "list.len(v) == list.len({xs}) and list.all({xs}, (e) => list.count(v, (f) => f == e) == list.count({xs}, (f) => f == e))",
        canon: "{xs}",
        domain: &[],
    },
    Verdict { func: "datetime.now", holds: concat!("v >= ", epoch_floor_s!()), canon: "0", domain: &[] },
    Verdict { func: "datetime.now_ms", holds: concat!("v >= ", epoch_floor_s!(), "000"), canon: "0", domain: &[] },
    Verdict { func: "datetime.monotonic_ns", holds: "v >= 0", canon: "0", domain: &[] },
    Verdict { func: "fs.stat", holds: concat!("v.modified >= ", epoch_floor_s!()), canon: "v", domain: &[] },
    Verdict { func: "process.pid", holds: "v > 0", canon: "1", domain: &[] },
    Verdict { func: "env.os", holds: "list.contains([\"macos\", \"linux\", \"windows\", \"wasi\", \"unknown\"], v)", canon: "\"os\"", domain: &[] },
    Verdict { func: "env.cwd", holds: "string.len(v) > 0", canon: "\".\"", domain: &[] },
    Verdict { func: "fs.temp_dir", holds: "string.len(v) > 0", canon: "\"tmp\"", domain: &[] },
    Verdict { func: "fs.create_temp_file", holds: "string.contains(v, {prefix})", canon: "{prefix}", domain: &[] },
    Verdict { func: "fs.create_temp_dir", holds: "string.contains(v, {prefix})", canon: "{prefix}", domain: &[] },
    // Unit results: nothing to check but that the call returns, with a
    // short, non-negative wait.
    Verdict { func: "env.sleep_ms", holds: "true", canon: "()", domain: &[("ms", "int.abs({ms}) % 5")] },
    // A signal reaches only a child of this program's own: a generated pid
    // could name any process on the host. Past every pid_max, the fallback
    // fails with ESRCH.
    Verdict {
        func: "process.kill",
        holds: "true",
        canon: "()",
        domain: &[
            (
                "pid",
                "match process.start(process.ProcessCommand { cmd: \"/bin/sleep\", args: [\"1\"] }) { ok(c) => process.child_pid(c) ?? 2147483000, err(_) => 2147483000 }",
            ),
            ("signal", "int.abs({signal}) % 2 * 6 + 9"),
        ],
    },
    // Entropy: n bytes, each a byte.
    Verdict {
        func: "random.bytes",
        holds: "bytes.len(v) == {n} and list.all(bytes.to_list(v), (x) => x >= 0 and x <= 255)",
        canon: "bytes.zeros({n})",
        domain: &[("n", "int.abs({n}) % 64")],
    },
    // A random UUID: the canonical text of version 4 / 7, RFC 4122 variant.
    Verdict {
        func: "uuid.v4",
        holds: "string.len(uuid.to_string(v)) == 36 and string.slice(uuid.to_string(v), 14, 15) == \"4\" and list.contains([\"8\", \"9\", \"a\", \"b\"], string.slice(uuid.to_string(v), 19, 20))",
        canon: "(match uuid.parse(\"00000000-0000-4000-8000-000000000000\") { ok(cu) => cu, err(e) => panic(e) })",
        domain: &[],
    },
    Verdict {
        func: "uuid.v7",
        holds: "string.len(uuid.to_string(v)) == 36 and string.slice(uuid.to_string(v), 14, 15) == \"7\" and list.contains([\"8\", \"9\", \"a\", \"b\"], string.slice(uuid.to_string(v), 19, 20))",
        canon: "(match uuid.parse(\"00000000-0000-7000-8000-000000000000\") { ok(cu) => cu, err(e) => panic(e) })",
        domain: &[],
    },
    // How many bytes one read hands back is the host's (a pipe or a socket
    // answers what has arrived): at most what was asked for.
    Verdict { func: "io.read", holds: "bytes.len(v) <= {max}", canon: "bytes.new()", domain: &[("max", "int.abs({max}) % 4096 + 1")] },
    Verdict {
        func: "net.tcp_read_timeout",
        holds: "bytes.len(v) <= {len}",
        canon: "bytes.new()",
        domain: &[("len", "int.abs({len}) % 64 + 1"), ("timeout_ms", "int.abs({timeout_ms}) % 500 + 200")],
    },
    Verdict { func: "net.tcp_available", holds: "v >= 0", canon: "0", domain: &[] },
    // Ephemeral ports and pids are the host's.
    Verdict { func: "net.tcp_local_port", holds: "v > 0 and v < 65536", canon: "1", domain: &[] },
    Verdict { func: "net.udp_local_port", holds: "v > 0 and v < 65536", canon: "1", domain: &[] },
    Verdict { func: "process.child_pid", holds: "v > 0", canon: "1", domain: &[] },
    // Its ok payload is the child's pid (#5171: a campaign printed it and read
    // two runs' pids as a divergence).
    Verdict { func: "process.spawn_detached", holds: "v > 0", canon: "1", domain: &[] },
    // Whether a child has ended when `poll` looks is the host's timing:
    // `none`, or its outcome. The program goes on with the outcome `wait`
    // answers, which no earlier poll changes.
    Verdict {
        func: "process.poll",
        holds: "true",
        canon: "some(match process.wait({c}) { ok(pw) => ok(pw), err(pe) => err(pe) })",
        domain: &[],
    },
    // How much of a child's output has arrived is the host's timing.
    Verdict { func: "process.read_new_stdout", holds: "string.len(v) >= 0", canon: "\"\"", domain: &[] },
    Verdict { func: "process.read_new_stderr", holds: "string.len(v) >= 0", canon: "\"\"", domain: &[] },
    // An http call handle (#2631) against the loopback fixture. Whether the
    // exchange has ended when `poll` looks is the network's timing: `none`,
    // or the very result `wait` answers (an ended call's outcome never
    // changes). The program goes on with that result.
    Verdict {
        func: "http.poll",
        // A call's Result is consumed by its ok / err arms (an operand or a
        // bare match subject is E041).
        holds: "match v { none => true, some(pr) => match http.wait({c}) { ok(wr) => pr == ok(wr), err(we) => pr == err(we) } }",
        canon: "some(match http.wait({c}) { ok(wr) => ok(wr), err(we) => err(we) })",
        domain: &[],
    },
    // How much of the body has arrived is the network's timing: what one
    // read hands back is a run of the body `wait` answers (no read takes
    // from the response).
    Verdict {
        func: "http.read_new",
        holds: "match http.wait({c}) { ok(wr) => string.contains(http.body(wr), v), err(_) => false }",
        canon: "\"\"",
        domain: &[],
    },
    // Whether a call has already ended when it is cancelled is the
    // network's timing, so a cancel reaches only a call of its own: a call
    // the program goes on reading would end ok on one run and as
    // "request cancelled" on another.
    Verdict { func: "http.cancel", holds: "true", canon: "()", domain: &[("c", HTTP_CALL_OF_ITS_OWN)] },
];

/// A fresh call to the fixture, for a call that would disturb a shared one.
const HTTP_CALL_OF_ITS_OWN: &str = "match http.start(http.new_request(\"GET\", \"http://\" + (env.get(\"XF_HTTP\") ?? \"\") + \"/bytes/16\", \"\", []), { total_ms: 0, idle_ms: 0 }) { ok(hc) => hc, err(he) => panic(he) }";

/// The O(1) form of a property checked inside a timed loop, where the full
/// check's own cost (a membership scan, a per-element count) would be
/// measured as the call's: the full form still runs on every diamond path
/// and in every generated program.
const PROBES: &[(&str, &str)] = &[
    (
        "random.choice",
        "match v { some(_) => not list.is_empty({xs}), none => list.is_empty({xs}) }",
    ),
    ("random.shuffle", "list.len(v) == list.len({xs})"),
    // The probe's call has ended before the loop (its recipe waits), so
    // poll answers it; comparing that answer with `wait`'s would time a
    // second copy of the body as poll's.
    ("http.poll", "option.is_some(v)"),
];

impl Verdict {
    /// [`Self::holds`], or its O(1) form when `cheap` and the table has one.
    pub fn property(&self, cheap: bool) -> &'static str {
        PROBES
            .iter()
            .find(|(f, _)| cheap && *f == self.func)
            .map_or(self.holds, |(_, p)| *p)
    }
}

/// The verdict for `module.func`, if the host decides its result.
pub fn verdict_for(module: &str, func: &str) -> Option<&'static Verdict> {
    VERDICTS
        .iter()
        .find(|v| v.func.split_once('.') == Some((module, func)))
}

/// `tmpl` with each `{param}` replaced by the expression bound to it.
pub fn fill(tmpl: &str, params: &[(&str, &str)]) -> String {
    params.iter().fold(tmpl.to_string(), |s, (p, e)| {
        s.replace(&format!("{{{p}}}"), e)
    })
}
