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
    Verdict { func: "env.sleep_ms", holds: "true", canon: "()", domain: &[("ms", "int.abs({ms}) % 5")] },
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
    Verdict {
        func: "random.bytes",
        holds: "bytes.len(v) == {n} and list.all(bytes.to_list(v), (x) => x >= 0 and x <= 255)",
        canon: "bytes.zeros({n})",
        domain: &[("n", "int.abs({n}) % 64")],
    },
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
    Verdict { func: "io.read", holds: "bytes.len(v) <= {max}", canon: "bytes.new()", domain: &[("max", "int.abs({max}) % 4096 + 1")] },
    Verdict {
        func: "net.tcp_read_timeout",
        holds: "bytes.len(v) <= {len}",
        canon: "bytes.new()",
        domain: &[("len", "int.abs({len}) % 64 + 1"), ("timeout_ms", "int.abs({timeout_ms}) % 500 + 200")],
    },
    Verdict { func: "net.tcp_available", holds: "v >= 0", canon: "0", domain: &[] },
    Verdict { func: "net.tcp_local_port", holds: "v > 0 and v < 65536", canon: "1", domain: &[] },
    Verdict { func: "net.udp_local_port", holds: "v > 0 and v < 65536", canon: "1", domain: &[] },
    Verdict { func: "process.child_pid", holds: "v > 0", canon: "1", domain: &[] },
    Verdict { func: "process.spawn_detached", holds: "v > 0", canon: "1", domain: &[] },
    Verdict {
        func: "process.poll",
        holds: "true",
        canon: "some(match process.wait({c}) { ok(pw) => ok(pw), err(pe) => err(pe) })",
        domain: &[],
    },
    Verdict { func: "process.read_new_stdout", holds: "string.len(v) >= 0", canon: "\"\"", domain: &[] },
    Verdict { func: "process.read_new_stderr", holds: "string.len(v) >= 0", canon: "\"\"", domain: &[] },
    Verdict {
        func: "http.poll",
        holds: "match v { none => true, some(pr) => match http.wait({c}) { ok(wr) => pr == ok(wr), err(we) => pr == err(we) } }",
        canon: "some(match http.wait({c}) { ok(wr) => ok(wr), err(we) => err(we) })",
        domain: &[],
    },
    Verdict {
        func: "http.read_new",
        holds: "match http.wait({c}) { ok(wr) => string.contains(http.body(wr), v), err(_) => false }",
        canon: "\"\"",
        domain: &[],
    },
    Verdict { func: "http.cancel", holds: "true", canon: "()", domain: &[("c", HTTP_CALL_OF_ITS_OWN)] },
];

const HTTP_CALL_OF_ITS_OWN: &str = "match http.start(http.new_request(\"GET\", \"http://\" + (env.get(\"XF_HTTP\") ?? \"\") + \"/bytes/16\", \"\", []), { total_ms: 0, idle_ms: 0 }) { ok(hc) => hc, err(he) => panic(he) }";

const PROBES: &[(&str, &str)] = &[
    (
        "random.choice",
        "match v { some(_) => not list.is_empty({xs}), none => list.is_empty({xs}) }",
    ),
    ("random.shuffle", "list.len(v) == list.len({xs})"),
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
