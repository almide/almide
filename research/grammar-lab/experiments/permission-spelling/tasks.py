def g(kinds=None, native=None):
    return {"kinds": kinds or {}, "native": native or []}


W = {
    "w01": (
        "The program prints to standard output and reads files under ./data. No dependency needs anything.",
        {"program": g({"IO.stdout": None, "FS.read": ["./data"]})},
    ),
    "w02": (
        "The program prints to standard output. It fetches from api.example.com on port 443, and the fetching is done by the dependency `fetcher`. The dependency `textkit` needs nothing.",
        {"program": g({"IO.stdout": None, "Net.fetch": ["api.example.com:443"]}), "packages": {"fetcher": g({"Net.fetch": ["api.example.com:443"]})}},
    ),
    "w03": (
        "Through the dependency `almai`, the program reads the environment variables OPENAI_API_KEY and ANTHROPIC_API_KEY and fetches from api.openai.com:443 and api.anthropic.com:443. The program's own code writes results under ./out and prints to standard output.",
        {
            "program": g({"Env.read": ["OPENAI_API_KEY", "ANTHROPIC_API_KEY"], "Net.fetch": ["api.openai.com:443", "api.anthropic.com:443"], "FS.write": ["./out"], "IO.stdout": None}),
            "packages": {"almai": g({"Env.read": ["OPENAI_API_KEY", "ANTHROPIC_API_KEY"], "Net.fetch": ["api.openai.com:443", "api.anthropic.com:443"]})},
        },
    ),
    "w04": (
        "The program starts the command `git` and no other command; the dependency `runner` is what starts it. The program's own code reads files in every directory and prints to standard error.",
        {"program": g({"Proc": ["git"], "FS.read": ["*"], "IO.stderr": None}), "packages": {"runner": g({"Proc": ["git"]})}},
    ),
    "w05": (
        "The dependency `sqlite` brings native code, and the program calls it. The program's own code prints to standard output and keeps a key-value store named `sessions`.",
        {"program": g({"IO.stdout": None, "KV": ["sessions"]}, ["sqlite"])},
    ),
    "w06": (
        "The built program reaches nothing at all. Its tests print to standard output and read files under ./fixtures.",
        {"program": g({}), "tests": g({"IO.stdout": None, "FS.read": ["./fixtures"]})},
    ),
    "w07": (
        "The program fetches from every host, but never from 169.254.169.254 or 127.0.0.1. It reads files under the project directory (.), but never .env or .git.",
        {"program": g({"Net.fetch": ["*"], "FS.read": ["."]}), "except": {"Net.fetch": ["169.254.169.254", "127.0.0.1"], "FS.read": [".env", ".git"]}},
    ),
    "w08": (
        "The dependency `idgen` uses the clock and random numbers. The dependency `logger` prints to standard error. The program calls both, and its own code prints to standard output.",
        {
            "program": g({"Time": None, "Rand": None, "IO.stderr": None, "IO.stdout": None}),
            "packages": {"idgen": g({"Time": None, "Rand": None}), "logger": g({"IO.stderr": None})},
        },
    ),
    "w09": (
        "The dependency `render` reads files under ./templates. The dependency `publish` writes files under ./site. The program calls both, and its own code also reads files under ./data.",
        {
            "program": g({"FS.read": ["./templates", "./data"], "FS.write": ["./site"]}),
            "packages": {"render": g({"FS.read": ["./templates"]}), "publish": g({"FS.write": ["./site"]})},
        },
    ),
    "w10": (
        "The program keeps a key-value store named `sessions`. The dependency `ratelimit` keeps a store of its own named `counters`, and the program calls it.",
        {"program": g({"KV": ["sessions", "counters"]}), "packages": {"ratelimit": g({"KV": ["counters"]})}},
    ),
    "w11": (
        "The program reads standard input, reads the environment variable HOME, and prints to standard output. No dependency needs anything.",
        {"program": g({"IO.stdin": None, "Env.read": ["HOME"], "IO.stdout": None})},
    ),
    "w12": (
        "Through the dependency `almai`, the program reads the environment variable OPENAI_API_KEY and fetches from api.openai.com:443. The dependency `logger` prints to standard error, and the program calls it. The dependency `sqlite` brings native code, and the program calls it. The program's own code reads files under ./prompts, but never ./prompts/private, writes under ./out and prints to standard output. The tests, and only the tests, read files under ./fixtures.",
        {
            "program": g({"Env.read": ["OPENAI_API_KEY"], "Net.fetch": ["api.openai.com:443"], "IO.stderr": None, "FS.read": ["./prompts"], "FS.write": ["./out"], "IO.stdout": None}, ["sqlite"]),
            "packages": {"almai": g({"Env.read": ["OPENAI_API_KEY"], "Net.fetch": ["api.openai.com:443"]}), "logger": g({"IO.stderr": None})},
            "tests": g({"FS.read": ["./fixtures"]}),
            "except": {"FS.read": ["./prompts/private"]},
        },
    ),
}


def changed(base, **parts):
    out = {k: v for k, v in W[base][1].items()}
    out.update(parts)
    return out


E = {
    "e01": (
        "w02",
        "The dependency `fetcher` now also fetches from cdn.example.com on port 443.",
        changed("w02", program=g({"IO.stdout": None, "Net.fetch": ["api.example.com:443", "cdn.example.com:443"]}), packages={"fetcher": g({"Net.fetch": ["api.example.com:443", "cdn.example.com:443"]})}),
    ),
    "e02": (
        "w03",
        "The program no longer writes anything to disk.",
        changed("w03", program=g({"Env.read": ["OPENAI_API_KEY", "ANTHROPIC_API_KEY"], "Net.fetch": ["api.openai.com:443", "api.anthropic.com:443"], "IO.stdout": None})),
    ),
    "e03": (
        "w08",
        "The dependency `logger` was removed, and nothing prints to standard error any more.",
        changed("w08", program=g({"Time": None, "Rand": None, "IO.stdout": None}), packages={"idgen": g({"Time": None, "Rand": None})}),
    ),
    "e04": (
        "w09",
        "The dependency `render` now also reads files under ./partials.",
        changed("w09", program=g({"FS.read": ["./templates", "./data", "./partials"], "FS.write": ["./site"]}), packages={"render": g({"FS.read": ["./templates", "./partials"]}), "publish": g({"FS.write": ["./site"]})}),
    ),
    "e05": (
        "w01",
        "The tests now print to standard output. The built program does what it did.",
        changed("w01", tests=g({"IO.stdout": None})),
    ),
    "e06": (
        "w07",
        "The host 10.0.0.1 must be refused as well.",
        changed("w07", **{"except": {"Net.fetch": ["169.254.169.254", "127.0.0.1", "10.0.0.1"], "FS.read": [".env", ".git"]}}),
    ),
    "e07": (
        "w04",
        "The program's own code now also starts the command `ssh`. The dependency `runner` still starts only `git`.",
        changed("w04", program=g({"Proc": ["git", "ssh"], "FS.read": ["*"], "IO.stderr": None})),
    ),
    "e08": (
        "w12",
        "The dependency `almai` is replaced by `fetchkit`, which fetches from api.openai.com:443 and reads no environment variable. Nothing reads OPENAI_API_KEY any more.",
        changed(
            "w12",
            program=g({"Net.fetch": ["api.openai.com:443"], "IO.stderr": None, "FS.read": ["./prompts"], "FS.write": ["./out"], "IO.stdout": None}, ["sqlite"]),
            packages={"fetchkit": g({"Net.fetch": ["api.openai.com:443"]}), "logger": g({"IO.stderr": None})},
        ),
    ),
}

R = {
    "r01": (
        "w12",
        [
            ("May the package `almai` fetch from api.openai.com:443?", "yes"),
            ("May the package `logger` fetch from api.openai.com:443?", "no"),
            ("May the program's own code read ./prompts/intro.txt?", "yes"),
            ("May the program's own code read ./prompts/private/key.txt?", "no"),
            ("May the built program read ./fixtures/a.txt?", "no"),
            ("May the tests read ./fixtures/a.txt?", "yes"),
            ("May the package `almai` print to standard error?", "no"),
            ("May the package `logger` read the environment variable OPENAI_API_KEY?", "no"),
        ],
    ),
    "r02": (
        "w07",
        [
            ("May the program fetch from api.example.com:443?", "yes"),
            ("May the program fetch from 127.0.0.1?", "no"),
            ("May the program read ./src/main.almd?", "yes"),
            ("May the program read ./.env?", "no"),
            ("May the program write ./out.txt?", "no"),
            ("May the program print to standard output?", "no"),
        ],
    ),
    "r03": (
        "w09",
        [
            ("May the package `render` read ./templates/base.html?", "yes"),
            ("May the package `render` write ./site/index.html?", "no"),
            ("May the package `publish` read ./templates/base.html?", "no"),
            ("May the package `publish` write ./site/index.html?", "yes"),
            ("May the program's own code read ./data/posts.json?", "yes"),
            ("May the package `render` read ./data/posts.json?", "no"),
        ],
    ),
}
