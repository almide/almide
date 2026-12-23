#[path = "support/novel.rs"]
mod novel;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(tag: &str, manifest: &str, media: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-media-self-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).expect("mkdir");
    std::fs::write(dir.join("almide.toml"), format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{manifest}\n\n[permissions]\nallow = [\"IO.stdout\"]\n")).expect("write");
    std::fs::write(
        dir.join("src/main.almd"),
        format!(
            "import http\n\nfn main() -> Unit = {{\n  let r = http.response(200, http.typed(\"{media}\", bytes.from_string(\"x\")))\n  println(http.header(r, \"Content-Type\") ?? \"none\")\n}}\n"
        ),
    )
    .expect("write");
    dir
}

fn almide(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).current_dir(dir).args(args).output().expect("spawn almide")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_listed_type_needs_no_grant() {
    let dir = project("listed", "", "image/png");
    let out = almide(&dir, &["run", "src/main.almd"]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "image/png");
}

#[test]
fn novel_an_unlisted_type_is_refused_until_the_application_grants_it() {
    let fresh = format!("application/vnd.{}+json", novel::ident("novel"));
    let other = format!("application/{}", novel::ident("other"));
    let dir = project("refused", "", &fresh);
    let out = almide(&dir, &["check", "src/main.almd"]);
    assert!(!out.status.success(), "an unlisted type was admitted:\n{}", text(&out));
    assert!(text(&out).contains("E117"), "{}", text(&out));
    assert!(text(&out).contains("\"self\""), "the refusal names the grant: {}", text(&out));

    let grant = format!("\n[trust]\nmedia = {{ \"self\" = [\"{fresh}\"] }}\n");
    let dir = project("granted", &grant, &fresh);
    for route in [&["check", "src/main.almd"][..], &["run", "src/main.almd"][..]] {
        let out = almide(&dir, route);
        assert!(out.status.success(), "{route:?} refused a granted type:\n{}", text(&out));
    }
    let out = almide(&dir, &["run", "src/main.almd"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), fresh);

    let dir = project("other", &grant, &other);
    let out = almide(&dir, &["check", "src/main.almd"]);
    assert!(!out.status.success() && text(&out).contains("E117"), "{}", text(&out));
}

#[test]
fn a_self_grant_cannot_name_a_type_only_its_owner_serves() {
    for t in ["text/html", "application/xhtml+xml", "not-a-type"] {
        let dir = project("owner", &format!("\n[trust]\nmedia = {{ \"self\" = [\"{t}\"] }}\n"), "text/plain");
        let out = almide(&dir, &["check", "src/main.almd"]);
        assert!(!out.status.success(), "a self grant of {t} was accepted:\n{}", text(&out));
        assert!(text(&out).contains("E118") && text(&out).contains(t), "{t}: {}", text(&out));
    }
}

#[test]
fn a_script_type_is_admitted_only_by_its_exact_self_grant() {
    for t in ["text/javascript", "image/svg+xml", "application/rss+xml"] {
        let dir = project("script-none", "", t);
        let out = almide(&dir, &["check", "src/main.almd"]);
        assert!(!out.status.success() && text(&out).contains("E117"), "{t} admitted without a grant:\n{}", text(&out));
        assert!(text(&out).contains(&format!("\"self\" = [\"{t}\"]")), "the refusal names the exact grant: {}", text(&out));

        let dir = project("script-other", "\n[trust]\nmedia = { \"self\" = [\"text/ecmascript\"] }\n", t);
        let out = almide(&dir, &["check", "src/main.almd"]);
        assert!(!out.status.success() && text(&out).contains("E117"), "{t} admitted by another type's grant:\n{}", text(&out));

        let dir = project("script-exact", &format!("\n[trust]\nmedia = {{ \"self\" = [\"{t}\"] }}\n"), t);
        let out = almide(&dir, &["run", "src/main.almd"]);
        assert!(out.status.success(), "{t} refused under its exact grant:\n{}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), t);
    }
}

const COMPUTED: &str = r#"import env
import http

effect fn main() -> Unit = {
  let kind = list.first(env.args()) ?? "none"
  let r = http.response(200, http.typed(kind, bytes.from_string("x")))
  println(http.header(r, "Content-Type") ?? "none")
}
"#;

fn computed(tag: &str, grant: &str) -> PathBuf {
    let dir = project(tag, grant, "text/plain");
    std::fs::write(dir.join("src/main.almd"), COMPUTED).expect("write");
    let manifest = std::fs::read_to_string(dir.join("almide.toml")).expect("read").replace("[\"IO.stdout\"]", "[\"IO.stdout\", \"Env.read\"]\nenv = [\"*\"]");
    std::fs::write(dir.join("almide.toml"), manifest).expect("write");
    dir
}

const ANY: &str = "\n[trust]\nmedia = { \"self\" = [\"*/*\"] }\n";

#[test]
fn a_type_chosen_at_run_time_is_served_as_itself_only_under_the_grant_of_any_type() {
    for grant in ["", "\n[trust]\nmedia = { \"self\" = [\"image/svg+xml\"] }\n"] {
        let out = almide(&computed("computed-refused", grant), &["check", "src/main.almd"]);
        assert!(!out.status.success() && text(&out).contains("E117"), "{grant}: {}", text(&out));
    }
    let dir = computed("computed-any", ANY);
    for route in [&["run", "src/main.almd", "--"][..], &["run", "src/main.almd", "--target", "wasm", "--"][..]] {
        for t in ["application/xml", "image/svg+xml", "text/event-stream", "text/javascript", "application/problem+json", "text/plain; charset=iso-8859-1", "text/html"] {
            let out = almide(&dir, &[route, &[t]].concat());
            assert!(out.status.success(), "{route:?} {t}: {}", text(&out));
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), t, "{route:?}");
        }
    }
    let out = almide(&dir, &["deps"]);
    assert!(text(&out).contains("this application: */*"), "the grant is audited: {}", text(&out));
}

#[test]
fn a_dependency_does_not_grant_itself_any_type() {
    let dir = project("dep-any", "\n[dependencies]\nkit = { path = \"kit\" }\n", "text/plain");
    std::fs::create_dir_all(dir.join("kit/src")).expect("mkdir");
    std::fs::write(dir.join("kit/almide.toml"), format!("[package]\nname = \"kit\"\nversion = \"0.1.0\"\n{ANY}")).expect("write");
    std::fs::write(dir.join("kit/src/mod.almd"), "import http\n\nfn page(kind: String) -> HttpResponse = http.response(200, http.typed(kind, bytes.from_string(\"x\")))\n").expect("write");
    std::fs::write(dir.join("src/main.almd"), "import http\nimport kit\n\nfn main() -> Unit = println(http.header(kit.page(\"text/html\"), \"Content-Type\") ?? \"none\")\n").expect("write");
    let out = almide(&dir, &["check", "src/main.almd"]);
    assert!(!out.status.success() && text(&out).contains("E117"), "a package's own grant reached the application:\n{}", text(&out));
}

#[test]
fn a_self_grant_pattern_over_a_script_type_is_refused() {
    for t in ["*/*+xml", "text/*", "application/*"] {
        let dir = project("script-pattern", &format!("\n[trust]\nmedia = {{ \"self\" = [\"{t}\"] }}\n"), "text/plain");
        let out = almide(&dir, &["check", "src/main.almd"]);
        assert!(!out.status.success(), "a self grant of the pattern {t} was accepted:\n{}", text(&out));
        assert!(text(&out).contains("E118") && text(&out).contains(t), "{t}: {}", text(&out));
    }
}

#[test]
fn a_dependency_does_not_grant_itself_a_script_type() {
    let grant = "\n[trust]\nmedia = { \"self\" = [\"text/javascript\"] }\n";
    let served = "import http\n\nfn page() -> HttpResponse = http.response(200, http.typed(\"text/javascript\", bytes.from_string(\"x\")))\n";
    let package = |dir: &Path, name: &str, rest: &str, files: &[(&str, &str)]| {
        std::fs::create_dir_all(dir.join("src/deep")).expect("mkdir");
        std::fs::write(dir.join("almide.toml"), format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{rest}")).expect("write");
        for (file, text) in files {
            std::fs::write(dir.join("src").join(file), text).expect("write");
        }
    };
    let app = |import: &str, call: &str| format!("import http\nimport {import}\n\nfn main() -> Unit = println(http.header({call}, \"Content-Type\") ?? \"none\")\n");
    let needs = "\n[dependencies]\nkit = { path = \"kit\" }\n";

    let dir = project("dep-root", needs, "text/plain");
    package(&dir.join("kit"), "kit", grant, &[("mod.almd", served), ("page.almd", served)]);
    for (import, call) in [("kit", "kit.page()"), ("kit.page", "page.page()")] {
        std::fs::write(dir.join("src/main.almd"), app(import, call)).expect("write");
        for route in [&["check", "src/main.almd"][..], &["run", "src/main.almd"], &["check", "src/main.almd", "--target", "wasm"]] {
            let out = almide(&dir, route);
            assert!(!out.status.success() && text(&out).contains("E117"), "{import} {route:?}: a package's own grant reached the application:\n{}", text(&out));
        }
    }

    let dir = project("dep-transitive", needs, "text/plain");
    package(&dir.join("kit"), "kit", "\n[dependencies]\ninner = { path = \"../inner\" }\n", &[("mod.almd", "import http\nimport inner\n\nfn page() -> HttpResponse = inner.page()\n")]);
    package(&dir.join("inner"), "inner", grant, &[("mod.almd", served)]);
    std::fs::write(dir.join("src/main.almd"), app("kit", "kit.page()")).expect("write");
    let out = almide(&dir, &["check", "src/main.almd"]);
    assert!(!out.status.success() && text(&out).contains("E117"), "a transitive package's own grant reached the application:\n{}", text(&out));

    let dir = project("own-modules", grant, "text/plain");
    package(&dir, "app", &format!("{grant}\n[permissions]\nallow = [\"IO.stdout\"]\n"), &[("pages.almd", served), ("deep/pages.almd", served)]);
    for (import, call) in [("self.pages", "pages.page()"), ("self.deep.pages", "pages.page()")] {
        std::fs::write(dir.join("src/main.almd"), app(import, call)).expect("write");
        let out = almide(&dir, &["run", "src/main.almd"]);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "text/javascript", "{import}: {}", text(&out));
    }
}
