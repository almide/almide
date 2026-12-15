use super::Recipe;

macro_rules! file_of_n_lines {
    () => {
        "{ fs.write_text(\"in.txt\", string.repeat(\"aé\\n\", {n}))!\n  \"in.txt\" }"
    };
}

macro_rules! dir_of_n_files {
    () => {
        "{ fs.mkdir_p(\"d\")!\n  for j in list.range(0, {n} / 10 + 3) { fs.write_text(\"d/f${100000 + j}\", \"x\")! }\n  \"d\" }"
    };
}

macro_rules! fresh_file {
    ($stem:literal) => {
        concat!(
            "{ fs.write_text(\"",
            $stem,
            "${{i}}.txt\", \"x\")!\n  \"",
            $stem,
            "${{i}}.txt\" }"
        )
    };
}

const FILE_N: &[(&str, &str)] = &[("path", file_of_n_lines!())];

pub(super) const EFFECT_RECIPES: &[Recipe] = &[
    Recipe { func: "fs.read_text", size: "path", args: FILE_N },
    Recipe { func: "fs.read_text_if_exists", size: "path", args: FILE_N },
    Recipe { func: "fs.read_lines", size: "path", args: FILE_N },
    Recipe { func: "fs.read_lines_if_exists", size: "path", args: FILE_N },
    Recipe { func: "fs.read_bytes", size: "path", args: FILE_N },
    Recipe { func: "fs.read_bytes_if_exists", size: "path", args: FILE_N },
    Recipe { func: "fs.fold_lines", size: "path", args: FILE_N },
    Recipe { func: "fs.fold_lines_chunked", size: "path", args: &[("path", file_of_n_lines!()), ("workers", "2")] },
    Recipe { func: "fs.fold_lines_range", size: "path", args: &[("path", file_of_n_lines!()), ("start", "0"), ("end", "{n}")] },
    Recipe { func: "fs.for_each_line", size: "path", args: FILE_N },
    Recipe { func: "fs.copy", size: "src", args: &[("src", file_of_n_lines!()), ("dst", "\"copy.txt\"")] },
    Recipe { func: "fs.exists", size: "path", args: FILE_N },
    Recipe { func: "fs.is_file", size: "path", args: FILE_N },
    Recipe { func: "fs.is_symlink", size: "", args: &[("path", "(env.get(\"XF_SANDBOX\") ?? \".\") + \"/link.txt\"")] },
    Recipe { func: "fs.is_dir", size: "path", args: &[("path", dir_of_n_files!())] },
    Recipe { func: "fs.list_dir", size: "path", args: &[("path", dir_of_n_files!())] },
    Recipe { func: "fs.walk", size: "dir", args: &[("dir", dir_of_n_files!())] },
    Recipe { func: "fs.glob", size: "pattern", args: &[("pattern", concat!("{ let d = ", dir_of_n_files!(), "\n  d + \"/*\" }"))] },
    Recipe { func: "fs.write_text", size: "content", args: &[("path", "\"out.txt\""), ("content", "string.repeat(\"aé\\n\", {n})")] },
    Recipe { func: "fs.append_text", size: "content", args: &[("path", "\"out.txt\""), ("content", "string.repeat(\"aé\\n\", {n} * 4096 / 5000)")] },
    Recipe { func: "fs.append_text_synced", size: "content", args: &[("path", "\"out.txt\""), ("content", "string.repeat(\"aé\\n\", {n} * 4096 / 5000)")] },
    Recipe {
        func: "fs.append_bytes",
        size: "data",
        args: &[("path", "\"out.bin\""), ("data", "bytes.from_list(list.range(0, {n} * 4096 / 5000) |> list.map((i) => i % 256))")],
    },
    Recipe {
        func: "fs.write_bytes",
        size: "data",
        args: &[("path", "\"out.bin\""), ("data", "bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 256))")],
    },
    Recipe { func: "fs.mkdir_p", size: "", args: &[("path", "\"m/a/b\"")] },
    Recipe { func: "fs.remove", size: "", args: &[("path", fresh_file!("r"))] },
    Recipe { func: "fs.rename", size: "", args: &[("src", fresh_file!("s")), ("dst", "\"moved.txt\"")] },
    Recipe {
        func: "fs.remove_all",
        size: "",
        args: &[("path", "{ fs.mkdir_p(\"t${{i}}/a\")!\n  fs.write_text(\"t${{i}}/a/f\", \"x\")!\n  \"t${{i}}\" }")],
    },
    Recipe { func: "args.has_flag", size: "", args: &[("name", "\"flag\"")] },
    Recipe { func: "args.option", size: "", args: &[("name", "\"opt\"")] },
    Recipe { func: "args.positional", size: "", args: &[("options", "[]")] },
    Recipe { func: "env.get", size: "", args: &[("name", "\"XF_GREETING\"")] },
    Recipe { func: "env.set", size: "value", args: &[("name", "\"XF_SET\""), ("value", "string.repeat(\"aé\", {n})")] },
    Recipe {
        func: "env.secret",
        size: "name",
        args: &[("name", "{ env.set(\"XF_S\" + string.repeat(\"A\", {n}), \"s3cr3t\")!\n  \"XF_S\" + string.repeat(\"A\", {n}) }")],
    },
    Recipe { func: "io.print", size: "s", args: &[("s", "string.repeat(\"aé\", 4 * {n})")] },
    Recipe { func: "random.int", size: "", args: &[("min", "0"), ("max", "9")] },
    Recipe { func: "random.choice", size: "xs", args: &[("xs", "{sized}")] },
    Recipe { func: "random.shuffle", size: "xs", args: &[("xs", "{sized}")] },
    Recipe { func: "fs.stat", size: "path", args: FILE_N },
    Recipe { func: "fs.create_temp_file", size: "", args: &[("prefix", "\"p\"")] },
    Recipe { func: "fs.create_temp_dir", size: "", args: &[("prefix", "\"p\"")] },
    Recipe { func: "env.sleep_ms", size: "", args: &[("ms", "0")] },
    Recipe { func: "process.exec", size: "args", args: &[("cmd", ECHO), ("args", ECHO_ARGS_WIDE)] },
    Recipe {
        func: "process.kill",
        size: "",
        args: &[
            (
                "pid",
                "match process.start(process.ProcessCommand { cmd: \"/bin/sleep\", args: [\"${{i} * 0 + 5}\"] }) { ok(c) => process.child_pid(c) ?? 2147483000, err(_) => 2147483000 }",
            ),
            ("signal", "15"),
        ],
    },
    Recipe { func: "process.exit", size: "", args: &[("code", "3")] },
    Recipe { func: "process.run", size: "c", args: &[("c", "process.ProcessCommand { cmd: \"/usr/bin/true\", args: list.range(0, {n} / 5) |> list.map((i) => \"aé\") }")] },
    Recipe { func: "process.wait", size: "c", args: &[("c", FRESH_ECHO_CHILD)] },
    Recipe { func: "process.read_new_stdout", size: "c", args: &[("c", FRESH_ECHO_CHILD)] },
    Recipe { func: "process.read_new_stderr", size: "c", args: &[("c", FRESH_ECHO_CHILD)] },
    Recipe { func: "process.poll", size: "c", args: &[("c", FRESH_ECHO_CHILD)] },
    Recipe {
        func: "process.stop",
        size: "",
        args: &[
            ("c", "match process.start(process.ProcessCommand { cmd: \"/bin/sleep\", args: [\"${{i} * 0 + 5}\"] }) { ok(c) => c, err(e) => panic(e) }"),
            ("grace_ms", "0"),
        ],
    },
    Recipe { func: "fs.open_root", size: "", args: &[("dir", "\".\"")] },
    Recipe { func: "fs.root_read_text", size: "path", args: &[("root", ROOT), ("path", file_of_n_lines!())] },
    Recipe { func: "fs.root_read_bytes", size: "path", args: &[("root", ROOT), ("path", file_of_n_lines!())] },
    Recipe { func: "fs.root_exists", size: "path", args: &[("root", ROOT), ("path", file_of_n_lines!())] },
    Recipe { func: "fs.root_list_dir", size: "path", args: &[("root", ROOT), ("path", dir_of_n_files!())] },
    Recipe { func: "fs.root_write_text", size: "content", args: &[("root", ROOT), ("path", "\"out.txt\""), ("content", "string.repeat(\"aé\\n\", {n})")] },
    Recipe { func: "fs.root_remove", size: "", args: &[("root", ROOT), ("path", fresh_file!("r"))] },
    Recipe { func: "io.read", size: "max", args: &[("h", STDIN), ("max", "{n}")] },
    Recipe { func: "io.read_exact", size: "n", args: &[("h", STDIN), ("n", "{n}")] },
    Recipe { func: "io.read_to_end", size: "h", args: &[("h", "{ let _input_line = {n}\n  io.stdin()! }")] },
    Recipe { func: "io.write", size: "data", args: &[("h", "io.stdout()!"), ("data", "bytes.from_string(string.repeat(\"aé\", 4 * {n}))")] },
    Recipe { func: "io.close", size: "", args: &[("h", "{ let _step = {i}\n  net.tcp_connect(\"127.0.0.1\", int.parse(env.get(\"XF_TCP_PORT\") ?? \"0\") ?? 0)! }")] },
    Recipe { func: "net.tcp_connect", size: "", args: &[("host", "\"127.0.0.1\""), ("port", TCP_PORT)] },
    Recipe { func: "net.tcp_listen", size: "", args: &[("host", "\"127.0.0.1\""), ("port", "0")] },
    Recipe {
        func: "net.tcp_accept",
        size: "",
        args: &[(
            "listener",
            "{ let tl = net.tcp_listen(\"127.0.0.1\", 0 * {i})!\n  let _tc: Result[TcpStream, String] = net.tcp_connect(\"127.0.0.1\", net.tcp_local_port(tl)!)\n  tl }",
        )],
    },
    Recipe { func: "net.tcp_is_open", size: "", args: &[("stream", ECHO_STREAM)] },
    Recipe { func: "net.tcp_set_timeout", size: "", args: &[("stream", ECHO_STREAM), ("timeout_ms", "1000")] },
    Recipe { func: "net.tcp_available", size: "", args: &[("stream", ECHO_STREAM)] },
    Recipe { func: "net.tcp_local_port", size: "", args: &[("listener", "net.tcp_listen(\"127.0.0.1\", 0)!")] },
    Recipe {
        func: "net.tcp_read_timeout",
        size: "len",
        args: &[("stream", "net.tcp_connect(\"127.0.0.1\", int.parse(env.get(\"XF_SOURCE_PORT\") ?? \"0\") ?? 0)!"), ("len", "{n}"), ("timeout_ms", "5000")],
    },
    Recipe { func: "net.udp_bind", size: "", args: &[("host", "\"127.0.0.1\""), ("port", "0")] },
    Recipe { func: "net.udp_local_port", size: "", args: &[("sock", "net.udp_bind(\"127.0.0.1\", 0)!")] },
    Recipe {
        func: "net.udp_send_to",
        size: "data",
        args: &[("sock", "net.udp_bind(\"127.0.0.1\", 0)!"), ("data", "bytes.zeros({n} / 8)"), ("host", "\"127.0.0.1\""), ("port", TCP_PORT)],
    },
    Recipe {
        func: "net.udp_recv_from",
        size: "max",
        args: &[
            (
                "sock",
                "{ let us = net.udp_bind(\"127.0.0.1\", 0 * {i})!\n  net.udp_send_to(us, bytes.zeros({n} / 8), \"127.0.0.1\", net.udp_local_port(us)!)!\n  us }",
            ),
            ("max", "{n}"),
        ],
    },
    Recipe { func: "net.lookup_host", size: "", args: &[("host", "\"127.0.0.1\"")] },
    Recipe { func: "unix.connect", size: "", args: &[("path", UNIX_SINK)] },
    Recipe { func: "unix.listen", size: "", args: &[("path", "{ let _ = fs.remove(\"l${{i}}.sock\")\n  \"l${{i}}.sock\" }")] },
    Recipe {
        func: "unix.accept",
        size: "",
        args: &[("listener", "{ let _ = fs.remove(\"a${{i}}.sock\")\n  let ul = unix.listen(\"a${{i}}.sock\")!\n  let _uc: Result[Fd, String] = unix.connect(\"a${{i}}.sock\")\n  ul }")],
    },
    Recipe {
        func: "unix.write_fds",
        size: "data",
        args: &[("sock", concat!("unix.connect(", "(env.get(\"XF_UNIX_SINK\") ?? \"\")", ")!")), ("data", SIZED_BYTES), ("fds", "[]")],
    },
    Recipe {
        func: "unix.take_fds",
        size: "",
        args: &[(
            "sock",
            "{ let _ = fs.remove(\"t${{i}}.sock\")\n  let ul = unix.listen(\"t${{i}}.sock\")!\n  let uc = unix.connect(\"t${{i}}.sock\")!\n  let us = unix.accept(ul)!\n  unix.write_fds(uc, bytes.from_string(\"hello world\"), [unix.shm_create(8)!])!\n  io.close(uc)!\n  io.close(ul)!\n  us }",
        )],
    },
    Recipe {
        func: "unix.select",
        size: "",
        args: &[(
            "xs",
            "{ let _ = fs.remove(\"s${{i}}.sock\")\n  let ul = unix.listen(\"s${{i}}.sock\")!\n  let uc = unix.connect(\"s${{i}}.sock\")!\n  let us = unix.accept(ul)!\n  unix.write_fds(uc, bytes.from_string(\"hello world\"), [])!\n  [us] }",
        ), ("timeout_ms", "1000")],
    },
    Recipe { func: "unix.shm_create", size: "size", args: &[("size", "{n}")] },
    Recipe { func: "unix.shm_resize", size: "size", args: &[("fd", "unix.shm_create(8)!"), ("size", "{n}")] },
    Recipe { func: "unix.shm_write", size: "data", args: &[("fd", "unix.shm_create({n})!"), ("offset", "0"), ("data", SIZED_BYTES)] },
    Recipe {
        func: "unix.shm_read",
        size: "len",
        args: &[("fd", "{ let sf = unix.shm_create({n})!\n  unix.shm_write(sf, 0, bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 251)))!\n  sf }"), ("offset", "0"), ("len", "{n}")],
    },
    Recipe { func: "http.get", size: "url", args: &[("url", BYTES_URL)] },
    Recipe { func: "http.get_response", size: "url", args: &[("url", BYTES_URL)] },
    Recipe { func: "http.request", size: "body", args: &[("method", "\"POST\""), ("url", ECHO_URL), ("body", BODY), ("headers", "[(\"x-k\", \"v\")]")] },
    Recipe { func: "http.send", size: "req", args: &[("req", ECHO_REQUEST)] },
    Recipe { func: "http.start", size: "req", args: &[("req", ECHO_REQUEST), ("limits", NO_LIMITS)] },
    Recipe { func: "http.poll", size: "c", args: &[("c", ENDED_CALL)] },
    Recipe { func: "http.read_new", size: "c", args: &[("c", FRESH_ENDED_CALL)] },
    Recipe { func: "http.wait", size: "c", args: &[("c", CALL)] },
    Recipe { func: "http.cancel", size: "", args: &[("c", FRESH_CALL)] },
];

pub(super) const ALT_RECIPES: &[(&str, Recipe)] = &[
    ("Fd", Recipe { func: "io.write", size: "data", args: &[("h", "unix.connect(env.get(\"XF_UNIX_SINK\") ?? \"\")!"), ("data", "bytes.from_string(string.repeat(\"aé\", 4 * {n}))")] }),
    ("Fd", Recipe { func: "io.close", size: "", args: &[("h", "{ let _step = {i}\n  unix.shm_create(8)! }")] }),
    ("Fd", Recipe { func: "io.read_to_end", size: "h", args: &[("h", "{ let _step = {i}\n  let s = unix.connect(env.get(\"XF_UNIX_SOURCE\") ?? \"\")!\n  io.write(s, bytes.from_string(int.to_string({n}) + \"\\n\"))!\n  s }")] }),
    ("Fd", Recipe { func: "io.read_exact", size: "n", args: &[("h", "{ let _step = {i}\n  let s = unix.connect(env.get(\"XF_UNIX_SOURCE\") ?? \"\")!\n  io.write(s, bytes.from_string(int.to_string(2 * {n} + 16) + \"\\n\"))!\n  s }"), ("n", "{n}")] }),
    ("Fd", Recipe { func: "io.read", size: "max", args: &[("h", "{ let _step = {i}\n  let _ = fs.remove(\"r${{i}}.sock\")\n  let l = unix.listen(\"r${{i}}.sock\")!\n  let c = unix.connect(\"r${{i}}.sock\")!\n  let s = unix.accept(l)!\n  io.write(c, bytes.from_string(string.repeat(\"a\", {n})))!\n  s }"), ("max", "{n}")] }),
];

pub(super) fn prelude_for(_func: &str, _n: u64) -> Option<String> {
    None
}

pub(super) fn stdin_for(func: &str, n: u64, k: u64) -> Option<(u64, u64)> {
    match func {
        "io.read_line" | "io.read_all" | "io.read" | "io.read_exact" | "io.read_to_end" => {
            Some((n, k))
        }
        _ => None,
    }
}

/// A call that holds a socket (or a short-lived port) per call stops at this
/// k: a probe runs 2k calls, and an fd per call past the soft limit (1024)
/// or a TIME_WAIT per call past the ephemeral range is an err, not a cost.
/// `effect` is the declaration's: a plain `fn` does no I/O per call, so a
/// module-wide cap below never applies to it.
pub fn max_k(func: &str, effect: bool) -> Option<u64> {
    match func.split_once('.') {
        Some(("net", f))
            if matches!(
                f,
                "tcp_connect" | "tcp_listen" | "tcp_accept" | "tcp_close" | "tcp_close_listener"
            ) =>
        {
            Some(64)
        }
        Some(("net", f))
            if matches!(f, "tcp_read_timeout" | "udp_bind" | "udp_local_port" | "udp_send_to" | "udp_recv_from") =>
        {
            Some(64)
        }
        Some(("unix", f))
            if matches!(
                f,
                "connect" | "listen" | "accept" | "take_fds" | "shm_create" | "shm_resize" | "shm_write" | "select"
            ) =>
        {
            Some(64)
        }
        Some(("io", "close")) => Some(64),
        Some(("io", "read" | "read_to_end" | "read_exact")) => Some(64),
        Some(("process", f))
            if matches!(f, "start" | "wait" | "poll" | "stop" | "read_new_stdout" | "read_new_stderr" | "child_pid") =>
        {
            Some(64)
        }
        Some(("fs", "open_root")) => Some(64),
        Some(("unix", "shm_read")) => Some(256),
        Some(("unix", "write_fds")) => Some(256),
        Some(("http", _)) if effect => Some(256),
        Some(("fs", "append_text" | "append_bytes" | "append_text_synced" | "append_text_private")) => Some(256),
        _ => None,
    }
}

const ROOT: &str = "fs.open_root(\".\")!";
const STDIN: &str = "io.stdin()!";
const TCP_PORT: &str = "int.parse(env.get(\"XF_TCP_PORT\") ?? \"0\") ?? 0";
const UNIX_SINK: &str = "env.get(\"XF_UNIX_SINK\") ?? \"\"";
const ECHO_STREAM: &str = "{ let ts = net.tcp_connect(\"127.0.0.1\", int.parse(env.get(\"XF_TCP_PORT\") ?? \"0\") ?? 0)!\n  io.write(ts, bytes.from_string(\"hello world\"))!\n  ts }";
const FRESH_ECHO_CHILD: &str = "match process.start(process.ProcessCommand { cmd: \"/bin/echo\", args: list.range(0, {n} / 5 + {i} * 0) |> list.map((i) => \"aé\") }) { ok(c) => c, err(e) => panic(e) }";

const SIZED_BYTES: &str ="bytes.from_list(list.range(0, {n}) |> list.map((i) => i % 251))";
const BYTES_URL: &str = "\"http://\" + (env.get(\"XF_HTTP\") ?? \"\") + \"/bytes/{n}\"";
const ECHO_URL: &str = "\"http://\" + (env.get(\"XF_HTTP\") ?? \"\") + \"/echo\"";
const BODY: &str = "string.repeat(\"a\", {n})";
const ECHO_REQUEST: &str = "http.new_request(\"POST\", \"http://\" + (env.get(\"XF_HTTP\") ?? \"\") + \"/echo\", string.repeat(\"a\", {n}), [(\"x-k\", \"v\")])";
const NO_LIMITS: &str = "{ total_ms: 0, idle_ms: 0 }";

macro_rules! call_of {
    ($path:literal, $headers:literal) => {
        concat!(
            "match http.start(http.new_request(\"GET\", \"http://\" + (env.get(\"XF_HTTP\") ?? \"\") + \"",
            $path,
            "\", \"\", ",
            $headers,
            "), { total_ms: 0, idle_ms: 0 }) { ok(hc) => hc, err(he) => panic(he) }"
        )
    };
}

const CALL: &str = call_of!("/bytes/{n}", "[]");
const ENDED_CALL: &str = concat!(
    "{ let hc = ",
    call_of!("/bytes/{n}", "[]"),
    "\n  let _w: Result[HttpResponse, String] = http.wait(hc)\n  hc }"
);
const FRESH_ENDED_CALL: &str = concat!(
    "{ let hc = ",
    call_of!("/bytes/{n}", "[(\"x-step\", \"${{i}}\")]"),
    "\n  let _w: Result[HttpResponse, String] = http.wait(hc)\n  hc }"
);
const FRESH_CALL: &str = call_of!("/bytes/16", "[(\"x-step\", \"${{i}}\")]");

const ECHO: &str = "\"/bin/echo\"";
const ECHO_ARGS_WIDE: &str = "list.range(0, {n} / 5) |> list.map((i) => \"aé\")";
