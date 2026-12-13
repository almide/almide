pub(crate) fn slice_twin(symbol: &str) -> Option<(String, bool, Vec<bool>, Vec<&'static str>)> {
    let rt = runtime_index();
    let plain = |t: &String| squash(&without_lifetimes(t));
    let (body_params, body_ret) = rust_signature(signature_text(rt, symbol)?)?;
    let twin = format!("{symbol}_ref");
    let (twin_params, twin_ret) = rust_signature(signature_text(rt, &twin)?)?;
    let pair = match (plain(&body_ret).as_str(), plain(&twin_ret).as_str()) {
        ("Option<AlmideString>", "Option<&str>") => false,
        ("Option<(AlmideString,AlmideString)>", "Option<(&str,&str)>") => true,
        _ => return None,
    };
    let strs = |ps: &[String]| ps.iter().all(|p| plain(p) == "&str");
    let from: Vec<bool> = twin_params.iter().map(|p| p.contains('\'')).collect();
    let paired = body_params.len() == twin_params.len() && strs(&body_params) && strs(&twin_params) && from.contains(&true);
    paired.then(|| Some((twin.clone(), pair, from, closure(&twin, rt).ok()?)))?
}

pub(crate) fn view_twin(symbol: &str) -> Option<(String, Vec<bool>, Vec<&'static str>)> {
    let rt = runtime_index();
    let plain = |t: &String| squash(&without_lifetimes(t));
    let (body_params, body_ret) = rust_signature(signature_text(rt, symbol)?)?;
    let twin = format!("{symbol}_ref");
    let (twin_params, twin_ret) = rust_signature(signature_text(rt, &twin)?)?;
    if plain(&body_ret) != "AlmideString" || plain(&twin_ret) != "&str" {
        return None;
    }
    let strs = |ps: &[String]| ps.iter().all(|p| plain(p) == "&str");
    let from: Vec<bool> = twin_params.iter().map(|p| p.contains('\'')).collect();
    let paired = body_params.len() == twin_params.len() && strs(&body_params) && strs(&twin_params) && from.contains(&true);
    paired.then(|| Some((twin.clone(), from, closure(&twin, rt).ok()?)))?
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StreamItem {
    Str,
    Int,
}

pub(crate) fn stream_twin(symbol: &str) -> Option<(String, StreamItem)> {
    let rt = runtime_index();
    let plain = |t: &String| squash(&without_lifetimes(t));
    let (body_params, body_ret) = rust_signature(signature_text(rt, symbol)?)?;
    let twin = format!("{symbol}_iter");
    let (twin_params, twin_ret) = rust_signature(signature_text(rt, &twin)?)?;
    let item = match (plain(&body_ret).as_str(), plain(&twin_ret).as_str()) {
        ("AlmideList<AlmideString>", "implIterator<Item=&str>+") => StreamItem::Str,
        ("AlmideList<i64>", "implIterator<Item=i64>+") => StreamItem::Int,
        _ => return None,
    };
    let same = body_params.len() == twin_params.len() && body_params.iter().zip(&twin_params).all(|(a, b)| plain(a) == plain(b));
    same.then_some((twin, item))
}

type Twin = Option<(String, Vec<&'static str>)>;

pub(crate) fn in_place_twin(symbol: &str) -> Twin {
    let rt = runtime_index();
    let (body_params, body_ret) = rust_signature(signature_text(rt, symbol)?)?;
    let twin = format!("{symbol}_mut");
    let (twin_params, twin_ret) = rust_signature(signature_text(rt, &twin)?)?;
    let plain = |t: &String| {
        let t = squash(t);
        match t.strip_prefix("std::rc::Rc<dyn").and_then(|f| f.strip_suffix('>')) {
            Some(f) => f.to_string(),
            None => t.strip_prefix("impl").map(str::to_string).unwrap_or(t),
        }
    };
    let (taken, rest) = body_params.split_first()?;
    let (edited, twin_rest) = twin_params.split_first()?;
    let paired = squash(edited) == format!("&mut{}", squash(taken))
        && squash(&body_ret) == squash(taken)
        && twin_ret.is_empty()
        && rest.len() == twin_rest.len()
        && rest.iter().zip(twin_rest).all(|(a, b)| plain(a) == plain(b));
    paired.then(|| Some((twin.clone(), closure(&twin, rt).ok()?)))?
}

pub(crate) fn shared_key_twin(twin: &str) -> Twin {
    let rt = runtime_index();
    let (params, ret) = rust_signature(signature_text(rt, twin)?)?;
    let keyed = format!("{twin}_by_ref");
    let (keyed_params, keyed_ret) = rust_signature(signature_text(rt, &keyed)?)?;
    let same = |(at, (a, b)): (usize, (&String, &String))| if at == 1 { squash(b) == format!("&{}", squash(a)) } else { squash(a) == squash(b) };
    let paired = ret.is_empty() && keyed_ret.is_empty() && params.len() >= 2 && params.len() == keyed_params.len()
        && params.iter().zip(&keyed_params).enumerate().all(same);
    paired.then(|| Some((keyed.clone(), closure(&keyed, rt).ok()?)))?
}

pub(crate) fn str_key_twin(symbol: &str) -> Twin {
    let rt = runtime_index();
    let body = signature_text(rt, symbol)?;
    let (params, ret) = rust_signature(body)?;
    let keyed = format!("{symbol}_str");
    let (keyed_params, keyed_ret) = rust_signature(signature_text(rt, &keyed)?)?;
    let k = squash(params.get(1)?);
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let generics = squash(body.split_once('(')?.0);
    let declared = generics.split(['<', ',']).skip(1).any(|g| g.split([':', '>']).next() == Some(k.as_str()));
    if k.is_empty() || !k.chars().all(ident) || !declared {
        return None;
    }
    let as_str_key = |t: &String| {
        let t = squash(t);
        let mut out = String::new();
        let mut rest = t.as_str();
        while let Some(at) = rest.find(k.as_str()) {
            let whole = !rest[..at].chars().next_back().is_some_and(ident) && !rest[at + k.len()..].chars().next().is_some_and(ident);
            out.push_str(&rest[..at]);
            out.push_str(if whole { "AlmideString" } else { k.as_str() });
            rest = &rest[at + k.len()..];
        }
        out.push_str(rest);
        out
    };
    let paired_types = |a: &String, b: &String| as_str_key(a) == squash(b);
    let paired = params.len() == keyed_params.len()
        && squash(&keyed_params[1]) == "&str"
        && paired_types(&ret, &keyed_ret)
        && params.iter().zip(&keyed_params).enumerate().all(|(at, (a, b))| at == 1 || paired_types(a, b));
    paired.then(|| Some((keyed.clone(), closure(&keyed, rt).ok()?)))?
}

pub(crate) fn refill_twin(symbol: &str) -> Twin {
    static CACHE: OnceLock<Mutex<HashMap<String, Twin>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(symbol) {
        return hit.clone();
    }
    let made = (|| {
        let rt = runtime_index();
        let (body_params, body_ret) = rust_signature(signature_text(rt, symbol)?)?;
        let twin = format!("{symbol}_into");
        let (twin_params, twin_ret) = rust_signature(signature_text(rt, &twin)?)?;
        let (place, rest) = twin_params.split_first()?;
        let paired = !body_ret.is_empty()
            && squash(place) == format!("&mut{}", squash(&body_ret))
            && twin_ret.is_empty()
            && rest.len() == body_params.len()
            && rest.iter().zip(&body_params).all(|(a, b)| squash(a) == squash(b));
        paired.then(|| Some((twin.clone(), closure(&twin, rt).ok()?)))?
    })();
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(symbol.to_string(), made.clone());
    made
}

pub(crate) fn str_lent_twin(symbol: &str) -> Option<(String, &'static str, Vec<&'static str>)> {
    type Lent = Option<(String, &'static str, Vec<&'static str>)>;
    static CACHE: OnceLock<Mutex<HashMap<String, Lent>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(symbol) {
        return hit.clone();
    }
    let made = (|| {
        const COPY: &str = "AlmideString::from(";
        let rt = runtime_index();
        let text = signature_text(rt, symbol)?;
        let head = format!("fn {symbol}");
        let at = text.find(&head)?;
        let open = at + text[at..].find('{')?;
        let (sig, count) = callback_strs_lent(&text[at + head.len()..open]);
        let body = &text[open..];
        if count != 1 || body.matches(COPY).count() != 1 {
            return None;
        }
        let from = body.find(COPY)? + COPY.len();
        let p = &body[from..from + body[from..].find(')')?];
        let ident = !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ident || !squash(body).contains(&format!("{p}:&str")) {
            return None;
        }
        let twin = format!("{symbol}_str_lent");
        let lent = format!("{}fn {twin}{sig}{}", &text[..at], body.replacen(&format!("{COPY}{p})"), p, 1));
        let items = if almide_codegen::generated::runtime_fn_modes::crosses_threads(symbol) {
            runtime_body_with_fan(symbol).ok()?.2
        } else {
            closure(symbol, rt).ok()?
        };
        Some((twin, &*Box::leak(lent.into_boxed_str()), items))
    })();
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(symbol.to_string(), made.clone());
    made
}

pub(crate) fn callback_strs_lent(sig: &str) -> (String, usize) {
    const WORD: &str = "AlmideString";
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (mut out, mut count, mut rest) = (String::new(), 0, sig);
    while let Some(at) = rest.find("Fn(") {
        let before = &rest[..at];
        let whole = !before.chars().next_back().is_some_and(ident) || before.ends_with("dyn") || before.ends_with("impl");
        out.push_str(&rest[..at + 3]);
        rest = &rest[at + 3..];
        if !whole { continue; }
        let mut depth = 1i32;
        let close = rest.char_indices().find_map(|(k, c)| {
            match c { '(' => depth += 1, ')' => depth -= 1, _ => {} }
            (depth == 0).then_some(k)
        }).unwrap_or(rest.len());
        let mut args = &rest[..close];
        while let Some(w) = args.find(WORD) {
            let alone = !args[..w].chars().next_back().is_some_and(ident) && !args[w + WORD.len()..].chars().next().is_some_and(ident);
            out.push_str(&args[..w]);
            out.push_str(if alone { "&str" } else { WORD });
            count += usize::from(alone);
            args = &args[w + WORD.len()..];
        }
        out.push_str(args);
        rest = &rest[close..];
    }
    out.push_str(rest);
    (out, count)
}
