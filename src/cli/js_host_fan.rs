use super::*;
use almide_wasm::host_exports::FAN_MODULE;

pub(super) const JS_FAN_RUNTIME: &str = include_str!("js_host_fan.js");

enum Proto<'a> {
    Start(&'a str),
    Wait,
    Take(&'a str),
}

fn proto(name: &str) -> Option<Proto<'_>> {
    if name == "wait" {
        return Some(Proto::Wait);
    }
    if let Some(h) = name.strip_prefix("start:") {
        return Some(Proto::Start(h));
    }
    name.strip_prefix("take:").map(Proto::Take)
}

fn async_extern<'s>(surface: &'s HostSurface, hook: &str) -> Option<&'s HostExtern> {
    surface.externs.iter().find(|e| e.module == "js" && e.import == hook && surface.async_imports.iter().any(|n| n == hook))
}

pub(super) fn serves(module: &str, name: &str, surface: &HostSurface) -> bool {
    module == FAN_MODULE
        && match proto(name) {
            Some(Proto::Wait) => true,
            Some(Proto::Start(h) | Proto::Take(h)) => async_extern(surface, h).is_some(),
            None => false,
        }
}

pub(super) fn import_js(name: &str, sig: &WasmSig, surface: &HostSurface, import_rets: &ImportRets) -> Result<String, String> {
    let unknown = || format!("error: --host js has no fan protocol import `{}.{name}` (#3383)", FAN_MODULE);
    let (hook, start) = match proto(name).ok_or_else(unknown)? {
        Proto::Wait => return Ok("  fanImports[\"wait\"] = new WebAssembly.Suspending(fanWait);\n".to_string()),
        Proto::Start(h) => (h, true),
        Proto::Take(h) => (h, false),
    };
    let e = async_extern(surface, hook).ok_or_else(unknown)?;
    if start {
        let args: Vec<String> = (0..sig.params.len()).map(|i| format!("a{i}")).collect();
        let mut conv = Vec::new();
        for (i, (_, ty)) in e.sig.params.iter().enumerate() {
            let m = marshal_of(ty).expect("checked by check_marshallable");
            let v = *sig.params.get(i).ok_or_else(unknown)?;
            conv.push(from_wasm(m, v, &args[i], hook, false));
        }
        return Ok(format!("  fanImports[\"{name}\"] = ({}) => fanStart(() => hook(\"js\", \"{hook}\")({}));\n", args.join(", "), conv.join(", ")));
    }
    let recorded = import_rets.get(&("js".to_string(), hook.to_string()));
    let body = super::imports::hook_body(e, "fanTake(s)", false, sig.results.first(), recorded)?;
    Ok(format!("  fanImports[\"{name}\"] = (s) => {{ {body} }};\n"))
}

pub(super) fn object_js(fan_js: &str, surface: &HostSurface) -> Result<String, String> {
    if let Some(e) = surface.externs.iter().find(|e| e.module == FAN_MODULE) {
        return Err(format!(
            "error: --host js reserves the import module \"{}\" for the fan overlap protocol (#3383), but `{}` declares @extern(wasm, \"{}\", \"{}\")\n  hint: bind the hook under another module name, such as \"js\"",
            FAN_MODULE,
            e.sig.name,
            e.module,
            e.import
        ));
    }
    if fan_js.is_empty() {
        return Ok(String::new());
    }
    Ok(format!("  const fanImports = {{}};\n{fan_js}  obj[\"{}\"] = fanImports;\n", FAN_MODULE))
}
