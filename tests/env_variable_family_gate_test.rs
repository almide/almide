fn env_source() -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib/env.almd");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

const CELLS: &[&str] = &[
    "effect fn get(name: String) -> String?",
    "effect fn vars() -> Map[String, String]",
    "effect fn set(name: String, value: String) -> Result[Unit, String]",
    "effect fn remove(name: String) -> Result[Unit, String]",
];

const INTENTIONALLY_OMITTED: &[&str] = &["var", "environ", "unset", "delete", "put", "get_env", "set_var", "remove_var"];

fn family_problems(src: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for cell in CELLS {
        if !src.lines().any(|l| l.starts_with(cell)) {
            problems.push(format!("cell missing: {cell}"));
        }
    }
    for line in src.lines() {
        let Some(rest) = line.strip_prefix("effect fn ").or_else(|| line.strip_prefix("fn ")) else { continue };
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if INTENTIONALLY_OMITTED.contains(&name.as_str()) {
            problems.push(format!("`env.{name}` is another spelling of a family role (R-env-02, R-L0-01)"));
        }
    }
    problems
}

#[test]
fn the_env_variable_family_is_get_vars_set_remove() {
    let problems = family_problems(&env_source());
    assert!(
        problems.is_empty(),
        "R-env-02: the environment-variable family is {{get, vars, set, remove}} (update the rule in \
         docs/roadmap/stdlib-redesign/L2-env.md and this gate in the same PR):\n{}",
        problems.join("\n")
    );
}

#[test]
fn control_the_gate_fails_when_a_cell_is_dropped_or_respelled() {
    let src = env_source();
    let dropped = src.replace("effect fn remove(", "effect fn removed_cell(");
    assert!(
        family_problems(&dropped).iter().any(|p| p.contains("fn remove(")),
        "control: dropping a cell must fail the gate"
    );
    let unit_remove = src.replace(
        "effect fn remove(name: String) -> Result[Unit, String]",
        "effect fn remove(name: String) -> Unit",
    );
    assert!(!family_problems(&unit_remove).is_empty(), "control: a changed signature must fail the gate");
    let respelled = format!("{src}\neffect fn unset(name: String) -> Unit = _\n");
    assert!(
        family_problems(&respelled).iter().any(|p| p.contains("env.unset")),
        "control: another spelling of a role must fail the gate"
    );
}
