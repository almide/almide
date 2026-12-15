use crate::review_signature::FLOORS;

/// The trust policy almide starts from. A project's `[trust]` adds to it,
/// replaces its `sdk_debt`, and with `default_signers = false` drops its
/// signers.
pub const DEFAULT_POLICY: &str = include_str!("default_trust.toml");

const SDK_TRUST_DEBT: &str = include_str!("../proofs/sdk-trust-debt.tsv");

const SIGNER_KEYS: &[&str] = &["key", "floors"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Debt {
    Accept,
    Refuse,
}

/// One `[[trust.signer]]`: an ed25519 public key and the floors the user
/// trusts it to vouch for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub key: String,
    pub floors: Vec<String>,
}

/// The policy as a manifest writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub signers: Vec<Signer>,
    pub sdk_debt: Option<Debt>,
    pub default_signers: bool,
}

impl Default for Written {
    fn default() -> Written {
        Written { signers: Vec::new(), sdk_debt: None, default_signers: true }
    }
}

/// A valid `[[signature]]` of a review record: the key and the floors it
/// signed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    pub key: String,
    pub floors: Vec<String>,
}

/// Read the policy keys of a `[trust]` table (or of the default policy's
/// whole file). `Err` is the key at fault and what is wrong with it.
pub fn read(table: &toml::Table, defaults: bool) -> Result<Written, (String, String)> {
    let mut out = Written::default();
    if let Some(v) = table.get("default_signers") {
        if defaults {
            return Err(("default_signers".into(), "the default policy cannot name `default_signers`".into()));
        }
        out.default_signers = v.as_bool().ok_or_else(|| ("default_signers".to_string(), "[trust].default_signers is true or false".to_string()))?;
    }
    if let Some(v) = table.get("sdk_debt") {
        out.sdk_debt = Some(match v.as_str() {
            Some("accept") => Debt::Accept,
            Some("refuse") => Debt::Refuse,
            _ => {
                return Err((
                    "sdk_debt".into(),
                    "[trust].sdk_debt is \"accept\" or \"refuse\": whether `--profile critical` admits the standard SDK's native code that is trusted on debt (proofs/sdk-trust-debt.tsv)".into(),
                ));
            }
        });
    }
    if let Some(v) = table.get("signer") {
        let shape = || {
            (
                "signer".to_string(),
                "[[trust.signer]] is a list of tables, each `key = \"ed25519:<base64>\"` and `floors = [\"no_malice\", \"contained\"]`".to_string(),
            )
        };
        for entry in v.as_array().ok_or_else(shape)? {
            let entry = entry.as_table().ok_or_else(shape)?;
            if let Some(k) = entry.keys().find(|k| !SIGNER_KEYS.contains(&k.as_str())) {
                return Err(("signer".into(), format!("a [[trust.signer]] has the key `{k}`; it has `key` and `floors`")));
            }
            let key = entry.get("key").and_then(toml::Value::as_str).ok_or_else(shape)?;
            crate::review_signature::public_key(key).map_err(|e| ("signer".to_string(), format!("a [[trust.signer]]: {e}")))?;
            let floors: Vec<String> = entry
                .get("floors")
                .and_then(toml::Value::as_array)
                .ok_or_else(shape)?
                .iter()
                .map(|f| f.as_str().map(str::to_string).ok_or_else(shape))
                .collect::<Result<_, _>>()?;
            if floors.is_empty() || floors.iter().any(|f| !FLOORS.contains(&f.as_str())) {
                return Err((
                    "signer".into(),
                    format!("the [[trust.signer]] {key} names floors {floors:?}; a signer is trusted for `no_malice`, `contained` or both"),
                ));
            }
            out.signers.push(Signer { key: key.to_string(), floors });
        }
    }
    Ok(out)
}

/// The policy a build holds review records to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub signers: Vec<Signer>,
    pub sdk_debt: Debt,
}

impl Policy {
    /// `written` over the default policy.
    pub fn of(written: &Written) -> Policy {
        let table: toml::Table = DEFAULT_POLICY.parse().unwrap_or_default();
        let defaults = read(&table, true).unwrap_or_default();
        let mut signers = written.signers.clone();
        if written.default_signers {
            signers.extend(defaults.signers);
        }
        Policy { signers, sdk_debt: written.sdk_debt.or(defaults.sdk_debt).unwrap_or(Debt::Accept) }
    }

    /// The SDK modules whose native code `--profile critical` refuses: those
    /// with a row in proofs/sdk-trust-debt.tsv, when the policy refuses debt.
    pub fn refused_debt(&self) -> Vec<String> {
        if self.sdk_debt == Debt::Accept {
            return Vec::new();
        }
        Self::debt_modules()
    }

    /// The SDK modules with a row in proofs/sdk-trust-debt.tsv: their native
    /// code is trusted without a record whatever the policy says of it.
    pub fn debt_modules() -> Vec<String> {
        let mut modules: Vec<String> = SDK_TRUST_DEBT
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("id\t"))
            .filter_map(|l| l.split('\t').nth(1))
            .filter(|m| !m.is_empty())
            .map(str::to_string)
            .collect();
        modules.sort();
        modules.dedup();
        modules
    }

    /// Is a record with these valid signatures vouched for on both floors by
    /// keys the policy trusts for them? `Err` says why not and what a user
    /// can write.
    pub fn vouch(&self, signed: &[Signed]) -> Result<(), crate::ir::native_review::Distrust> {
        self.vouch_for(signed, crate::review::RECORD_FILE)
    }

    /// [`Policy::vouch`] for the record at `record`, which the fix names.
    pub fn vouch_for(&self, signed: &[Signed], record: &str) -> Result<(), crate::ir::native_review::Distrust> {
        let mut vouched: Vec<&str> = Vec::new();
        for s in signed {
            for p in self.signers.iter().filter(|p| p.key == s.key) {
                vouched.extend(s.floors.iter().filter(|f| p.floors.contains(f)).map(String::as_str));
            }
        }
        let missing: Vec<&str> = FLOORS.iter().copied().filter(|f| !vouched.contains(f)).collect();
        if missing.is_empty() {
            return Ok(());
        }
        let wanted = missing.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
        let why = if signed.is_empty() {
            "its review record carries no [[signature]] that verifies".to_string()
        } else {
            let keys: Vec<String> = signed.iter().map(|s| format!("{} (signed for {})", s.key, s.floors.join(", "))).collect();
            format!("no key your policy trusts vouches for {}; the record is signed by {}", missing.join(" and "), keys.join("; "))
        };
        let mut fix = String::new();
        if signed.is_empty() {
            fix.push_str(&format!("# sign {record} once it is reviewed (scripts/sign-review-record.py), append the\n"));
            fix.push_str("# [[signature]] row it prints, then name the key in almide.toml:\n");
            fix.push_str(&format!("[[trust.signer]]\nkey = \"ed25519:<the public key>\"\nfloors = [{wanted}]\n"));
        } else {
            fix.push_str("# in almide.toml, only for a key you trust to vouch for these floors:\n");
            for s in signed {
                let floors: Vec<String> = s.floors.iter().filter(|f| missing.contains(&f.as_str())).map(|f| format!("{f:?}")).collect();
                if !floors.is_empty() {
                    fix.push_str(&format!("[[trust.signer]]\nkey = {:?}\nfloors = [{}]\n", s.key, floors.join(", ")));
                }
            }
            fix.push_str(&format!("# or have a key you trust sign {record} for {wanted} (scripts/sign-review-record.py)\n"));
        }
        Err(crate::ir::native_review::Distrust { why, fix })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer(key: &str, floors: &[&str]) -> Signer {
        Signer { key: key.into(), floors: floors.iter().map(|f| f.to_string()).collect() }
    }

    fn signed(key: &str, floors: &[&str]) -> Signed {
        Signed { key: key.into(), floors: floors.iter().map(|f| f.to_string()).collect() }
    }

    #[test]
    fn the_default_policy_reads_and_accepts_debt() {
        let table: toml::Table = DEFAULT_POLICY.parse().expect("the default policy is TOML");
        assert!(read(&table, true).is_ok());
        let policy = Policy::of(&Written::default());
        assert_eq!(policy.sdk_debt, Debt::Accept);
        assert!(policy.refused_debt().is_empty());
    }

    #[test]
    fn a_refused_debt_names_the_modules_of_the_debt_list() {
        let policy = Policy::of(&Written { sdk_debt: Some(Debt::Refuse), ..Written::default() });
        let modules = policy.refused_debt();
        assert!(modules.contains(&"fs".to_string()) && modules.contains(&"http".to_string()), "{modules:?}");
        assert!(!modules.contains(&"string".to_string()) && !modules.contains(&"module".to_string()), "{modules:?}");
    }

    #[test]
    fn both_floors_are_vouched_by_trusted_keys_or_the_record_is_not_trusted() {
        let policy = Policy { signers: vec![signer("ed25519:A", &["no_malice"]), signer("ed25519:B", &["contained", "no_malice"])], sdk_debt: Debt::Accept };
        assert!(policy.vouch(&[signed("ed25519:B", &["contained", "no_malice"])]).is_ok());
        assert!(policy.vouch(&[signed("ed25519:A", &["no_malice"]), signed("ed25519:B", &["contained"])]).is_ok());
        let partial = policy.vouch(&[signed("ed25519:A", &["contained", "no_malice"])]).unwrap_err();
        assert!(partial.why.contains("vouches for contained"), "{partial:?}");
        assert!(partial.fix.contains("key = \"ed25519:A\"\nfloors = [\"contained\"]"), "{partial:?}");
        let stranger = policy.vouch(&[signed("ed25519:C", &["contained", "no_malice"])]).unwrap_err();
        assert!(stranger.why.contains("signed by ed25519:C"), "{stranger:?}");
        let none = policy.vouch(&[]).unwrap_err();
        assert!(none.why.contains("no [[signature]]") && none.fix.contains("[[trust.signer]]"), "{none:?}");
    }

    #[test]
    fn a_written_policy_is_read_strictly() {
        let read_text = |t: &str| read(&t.parse::<toml::Table>().unwrap(), false);
        let key = "ed25519:TqURdkTzmbrFlnVMaLIYKkB9nXyKwRXihs8gYM4rmvI=";
        let ok = read_text(&format!("sdk_debt = \"refuse\"\ndefault_signers = false\n[[signer]]\nkey = \"{key}\"\nfloors = [\"no_malice\"]\n")).unwrap();
        assert_eq!(ok.sdk_debt, Some(Debt::Refuse));
        assert!(!ok.default_signers);
        assert_eq!(ok.signers, vec![signer(key, &["no_malice"])]);
        assert!(read_text("sdk_debt = \"maybe\"\n").is_err());
        assert!(read_text(&format!("[[signer]]\nkey = \"{key}\"\nfloors = []\n")).is_err());
        assert!(read_text(&format!("[[signer]]\nkey = \"{key}\"\nfloors = [\"safe\"]\n")).is_err());
        assert!(read_text("[[signer]]\nkey = \"ed25519:AAAA\"\nfloors = [\"contained\"]\n").is_err());
        assert!(read_text(&format!("[[signer]]\nkey = \"{key}\"\nfloors = [\"contained\"]\nwho = \"me\"\n")).is_err());
        assert!(read(&"default_signers = false\n".parse::<toml::Table>().unwrap(), true).is_err());
    }
}
