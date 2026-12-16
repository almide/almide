/// What every signed message starts with, so a signature over a review record
/// cannot be taken for a signature over anything else.
pub const PREFIX: &str = "almide-review-record-v1\n";

/// The two floors of a review record (ADR-0046 D3), as a record, a signature
/// and a `[[trust.signer]]` name them.
pub const FLOORS: [&str; 2] = ["contained", "no_malice"];

const SCHEME: &str = "ed25519:";

/// The bytes a `[[signature]]` signs: [`PREFIX`], then the JSON of
/// `{"floors": [...], "record": {...}}` with no whitespace, object keys sorted
/// by code point, strings escaped as JSON escapes them (`\"`, `\\`, `\b`,
/// `\f`, `\n`, `\r`, `\t`, any other control character as `\u00xx`, every
/// other character as itself in UTF-8), integers in decimal. `record` is the
/// record's TOML table without its `signature` key; `floors` is the
/// signature's floors, sorted, each once. A float or a date in the record is
/// refused: a record holds none.
pub fn message(record: &toml::Table, floors: &[String]) -> Result<Vec<u8>, String> {
    let mut floors: Vec<&str> = floors.iter().map(String::as_str).collect();
    floors.sort_unstable();
    floors.dedup();
    let mut out = String::from(PREFIX);
    out.push_str("{\"floors\":[");
    for (i, f) in floors.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        json_string(f, &mut out);
    }
    out.push_str("],\"record\":");
    json_object(record.iter().filter(|(k, _)| k.as_str() != "signature"), &mut out)?;
    out.push('}');
    Ok(out.into_bytes())
}

/// [`message`] of a record written as TOML text.
pub fn message_of_text(record: &str, floors: &[String]) -> Result<Vec<u8>, String> {
    let table: toml::Table = record.parse().map_err(|e| format!("the record is not TOML: {e}"))?;
    message(&table, floors)
}

fn json_object<'v>(entries: impl Iterator<Item = (&'v String, &'v toml::Value)>, out: &mut String) -> Result<(), String> {
    let mut entries: Vec<(&String, &toml::Value)> = entries.collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    out.push('{');
    for (i, (k, v)) in entries.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        json_string(k, out);
        out.push(':');
        json_value(v, out)?;
    }
    out.push('}');
    Ok(())
}

fn json_value(v: &toml::Value, out: &mut String) -> Result<(), String> {
    match v {
        toml::Value::String(s) => json_string(s, out),
        toml::Value::Integer(n) => out.push_str(&n.to_string()),
        toml::Value::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
        toml::Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_value(item, out)?;
            }
            out.push(']');
        }
        toml::Value::Table(t) => json_object(t.iter(), out)?,
        toml::Value::Float(_) | toml::Value::Datetime(_) => {
            return Err("the record holds a float or a date, which a review record has none of".to_string());
        }
    }
    Ok(())
}

fn json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    if text.len() % 4 != 0 {
        return None;
    }
    let mut bits: Vec<u8> = Vec::new();
    let body = text.trim_end_matches('=');
    if text.len() - body.len() > 2 {
        return None;
    }
    for c in body.bytes() {
        bits.push(ALPHABET.iter().position(|a| *a == c)? as u8);
    }
    let mut out = Vec::new();
    for group in bits.chunks(4) {
        let n = group.iter().enumerate().fold(0u32, |n, (i, v)| n | (u32::from(*v) << (18 - 6 * i)));
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..group.len() - 1]);
    }
    (base64(&out) == text).then_some(out)
}

fn decoded(text: &str, len: usize, what: &str) -> Result<Vec<u8>, String> {
    let shape = || format!("{what} `{text}` is not `{SCHEME}` and the base64 of {len} bytes");
    let b64 = text.strip_prefix(SCHEME).ok_or_else(shape)?;
    unbase64(b64).filter(|b| b.len() == len).ok_or_else(shape)
}

/// A public key as `ed25519:<base64 of its 32 bytes>`.
pub fn public_key(text: &str) -> Result<Vec<u8>, String> {
    decoded(text, 32, "the key")
}

/// A signature as `ed25519:<base64 of its 64 bytes>`.
pub fn signature(text: &str) -> Result<Vec<u8>, String> {
    decoded(text, 64, "the signature")
}

/// Does `sig` sign `message` under `key` (raw ed25519, RFC 8032)?
#[cfg(any(unix, windows))]
pub fn verifies(key: &[u8], message: &[u8], sig: &[u8]) -> Result<bool, String> {
    Ok(ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(message, sig).is_ok())
}

/// Does `sig` sign `message` under `key`? This build has no ed25519
/// verifier, so a signature is never taken as verified.
#[cfg(not(any(unix, windows)))]
pub fn verifies(_key: &[u8], _message: &[u8], _sig: &[u8]) -> Result<bool, String> {
    Err("this build of almide cannot verify an ed25519 signature".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &str = "unit = \"native\"\nnative_tree = \"h1:3ZL/+3CNc1KfLm+7rKJehzNlsm43T0Ki4xR7Sb1+WAs=\"\nnative_lock = \"sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n\n[[fn]]\nfile = \"fixed.almd\"\nname = \"now_ms\"\ndecl = \"sha256:1e4d5fe6d26ad1fdbf17760381766aebfa1d9fd5ff12a2df47d153e013046669\"\n\n[[unsafe]]\nfile = \"native/host.rs\"\nline = 6\nkind = \"unsafe\"\nwhy = \"tab\\there, \\\"quoted\\\", \\u0001 and caf\u{e9}\"\n\n[floors]\nno_malice = true\ncontained = true\n\n[[signature]]\nkey = \"ignored\"\nsig = \"ignored\"\nfloors = [\"no_malice\"]\n";

    const KEY: &str = "ed25519:TqURdkTzmbrFlnVMaLIYKkB9nXyKwRXihs8gYM4rmvI=";

    const SIG: &str = "ed25519:qufARbtm6J24VRcosIvXZLF6q6DapeUTF1EUQm1c2Xu7LKfikJgL+Wd3RqYTKhraewY4O0USWsN30z6mLMRcCQ==";

    #[test]
    fn the_message_is_the_prefix_and_the_sorted_json_without_the_signatures() {
        let floors = vec!["no_malice".to_string(), "contained".to_string(), "no_malice".to_string()];
        let text = String::from_utf8(message_of_text(RECORD, &floors).unwrap()).unwrap();
        let expected = concat!(
            "almide-review-record-v1\n",
            "{\"floors\":[\"contained\",\"no_malice\"],\"record\":{",
            "\"floors\":{\"contained\":true,\"no_malice\":true},",
            "\"fn\":[{\"decl\":\"sha256:1e4d5fe6d26ad1fdbf17760381766aebfa1d9fd5ff12a2df47d153e013046669\",\"file\":\"fixed.almd\",\"name\":\"now_ms\"}],",
            "\"native_lock\":\"sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\",",
            "\"native_tree\":\"h1:3ZL/+3CNc1KfLm+7rKJehzNlsm43T0Ki4xR7Sb1+WAs=\",",
            "\"unit\":\"native\",",
            "\"unsafe\":[{\"file\":\"native/host.rs\",\"kind\":\"unsafe\",\"line\":6,\"why\":\"tab\\there, \\\"quoted\\\", \\u0001 and caf\u{e9}\"}]}}"
        );
        assert_eq!(text, expected);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_signature_made_by_openssl_verifies_and_a_changed_record_does_not() {
        let floors = vec!["contained".to_string(), "no_malice".to_string()];
        let key = public_key(KEY).unwrap();
        let sig = signature(SIG).unwrap();
        assert!(verifies(&key, &message_of_text(RECORD, &floors).unwrap(), &sig).unwrap());
        let changed = RECORD.replace("line = 6", "line = 7");
        assert!(!verifies(&key, &message_of_text(&changed, &floors).unwrap(), &sig).unwrap());
        assert!(!verifies(&key, &message_of_text(RECORD, &floors[..1]).unwrap(), &sig).unwrap());
    }

    #[test]
    fn base64_round_trips_and_refuses_what_is_not_canonical() {
        for n in 0..70 {
            let bytes: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(unbase64(&base64(&bytes)), Some(bytes));
        }
        assert_eq!(unbase64("AB=="), None);
        assert_eq!(unbase64("AAA"), None);
        assert_eq!(unbase64("A==="), None);
        assert!(public_key("ed25519:AAAA").is_err());
        assert!(public_key(&KEY.replace("ed25519:", "rsa:")).is_err());
        assert_eq!(public_key(KEY).unwrap().len(), 32);
    }

    #[test]
    fn a_float_in_the_record_is_refused() {
        assert!(message_of_text("x = 1.5\n", &[]).is_err());
    }
}
