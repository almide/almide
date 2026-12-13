use almide_frontend::bundled_sigs;
use almide_lang::types::FnSig;

const VERBS: &[&str] = &["start", "poll", "read_new", "wait", "cancel"];
const ONE_SHOT: &[&str] = &["get", "request", "get_response", "send"];

fn sig(name: &str) -> FnSig {
    bundled_sigs::lookup("http", name).unwrap_or_else(|| panic!("family cell missing: http.{name}"))
}

fn params(s: &FnSig) -> Vec<(String, String)> {
    s.params.iter().map(|(n, t)| (n.to_string(), t.display())).collect()
}

type VerbShape = (&'static str, &'static [(&'static str, &'static str)], &'static str);

#[test]
fn the_handle_has_exactly_its_five_verbs() {
    let expected: &[VerbShape] = &[
        ("poll", &[("c", "HttpCall")], "Option[Result[HttpResponse, String]]"),
        ("read_new", &[("c", "HttpCall")], "String"),
        ("wait", &[("c", "HttpCall")], "Result[HttpResponse, String]"),
        ("cancel", &[("c", "HttpCall")], "Unit"),
    ];
    for (name, ps, ret) in expected {
        let s = sig(name);
        let want: Vec<(String, String)> = ps.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
        assert_eq!(params(&s), want, "http.{name} parameters");
        assert_eq!(s.ret.display(), *ret, "http.{name} return");
        assert!(s.is_effect, "http.{name} touches a live connection — effect fn");
    }
    let start = sig("start");
    assert_eq!(start.ret.display(), "Result[HttpCall, String]");
    assert!(start.is_effect);

    let takers: Vec<&str> = bundled_sigs::module_fn_names("http")
        .into_iter()
        .filter(|f| !f.starts_with("__"))
        .filter(|f| sig(f).params.iter().any(|(_, t)| t.display() == "HttpCall"))
        .collect();
    let mut want: Vec<&str> = VERBS.iter().copied().filter(|v| *v != "start").collect();
    want.sort_unstable();
    assert_eq!(takers, want, "an HttpCall-taking fn outside the five verbs — update the family rule and this gate together");
}

#[test]
fn start_is_send_plus_limits_and_wait_answers_like_it() {
    let send = sig("send");
    let mut want = params(&send);
    want.push(("limits".to_string(), "HttpLimits".to_string()));
    assert_eq!(params(&sig("start")), want, "http.start = send's parameters + limits");
    assert_eq!(sig("wait").ret, send.ret, "http.wait answers the send record");
}

const WITH_LIMITS: &[&str] = &["serve_with_limits"];

#[test]
fn no_client_has_a_with_limits_twin() {
    let twins: Vec<&str> = bundled_sigs::module_fn_names("http")
        .into_iter()
        .filter(|f| f.ends_with("_with_limits"))
        .collect();
    assert_eq!(twins, WITH_LIMITS, "a client _with_limits fn is outside the family rule — start + wait is the limited form");
    for one_shot in ONE_SHOT {
        assert!(sig(one_shot).params.iter().all(|(n, _)| n.as_str() != "limits"), "http.{one_shot} takes no limits");
    }
    for gone in ["request_stream", "request_stream_with_limits"] {
        assert!(bundled_sigs::lookup("http", gone).is_none(), "http.{gone} is outside the family rule");
    }
}

#[test]
fn serve_with_limits_is_serve_plus_limits() {
    let serve = sig("serve");
    let with = sig("serve_with_limits");
    let mut want = params(&serve);
    want.push(("limits".to_string(), "ServeLimits".to_string()));
    assert_eq!(params(&with), want, "http.serve_with_limits = serve's parameters + limits");
    assert_eq!(with.ret, serve.ret, "both serve forms answer the same type");
    assert_eq!(with.is_effect, serve.is_effect);
    let limits = sig("serve_limits");
    assert!(limits.params.is_empty() && !limits.is_effect, "http.serve_limits() is a pure default");
    assert_eq!(limits.ret.display(), "ServeLimits");
}
