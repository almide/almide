use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub type Hash = [u8; 32];

pub const TILE_HEIGHT: u32 = 8;
const TILE_WIDTH: u64 = 1 << TILE_HEIGHT;
const MAX_SIGNATURES: usize = 100;
const ALG_ED25519: u8 = 1;
const ALG_ML_DSA_44: u8 = 6;
const ML_DSA_44_KEY: usize = 1312;
const ML_DSA_44_SIGNATURE: usize = 2420;

pub fn record_hash(data: &[u8]) -> Hash {
    let mut h = Sha256::new();
    h.update([0x00]);
    h.update(data);
    h.finalize().into()
}

pub fn node_hash(left: &Hash, right: &Hash) -> Hash {
    let mut h = Sha256::new();
    h.update([0x01]);
    h.update(left);
    h.update(right);
    h.finalize().into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tree {
    pub size: u64,
    pub hash: Hash,
}

pub fn parse_tree(text: &str, origin: &str) -> Result<Tree, String> {
    let mut lines = text.split('\n');
    let (Some(first), Some(size), Some(hash), Some(_)) = (lines.next(), lines.next(), lines.next(), lines.next()) else {
        return Err("the tree head has fewer than three lines".into());
    };
    if first != origin {
        return Err(format!("the tree head names `{first}`, not `{origin}`"));
    }
    let size = parse_decimal(size).ok_or_else(|| format!("the tree size `{size}` is not a canonical decimal number"))?;
    let hash = parse_hash(hash).ok_or_else(|| format!("the tree hash `{hash}` is not 32 bytes of base64"))?;
    Ok(Tree { size, hash })
}

fn parse_decimal(s: &str) -> Option<u64> {
    let n: u64 = s.parse().ok()?;
    (n.to_string() == s).then_some(n)
}

fn parse_hash(s: &str) -> Option<Hash> {
    decode(s)?.try_into().ok()
}

fn decode(s: &str) -> Option<Vec<u8>> {
    let bytes = crate::package_tree::base64_decode(s)?;
    (crate::package_tree::base64_encode(&bytes) == s).then_some(bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    Ed25519([u8; 32]),
    MlDsa44(Box<[u8; ML_DSA_44_KEY]>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verifier {
    name: String,
    key_hash: u32,
    key: Key,
}

impl Verifier {
    pub fn parse(vkey: &str) -> Result<Verifier, String> {
        let bad = || format!("`{vkey}` is not a verifier key of the form <name>+<hash>+<key>");
        let mut parts = vkey.splitn(3, '+');
        let (Some(name), Some(hash), Some(key)) = (parts.next(), parts.next(), parts.next()) else {
            return Err(bad());
        };
        if !valid_name(name) || hash.len() != 8 {
            return Err(bad());
        }
        let key_hash = u32::from_str_radix(hash, 16).map_err(|_| bad())?;
        let key = decode(key).ok_or_else(bad)?;
        if key_hash != name_key_hash(name, &key) {
            return Err(format!("the hash in `{vkey}` does not match its name and key"));
        }
        let key = match key.split_first() {
            Some((&ALG_ED25519, rest)) => Key::Ed25519(rest.try_into().map_err(|_| bad())?),
            Some((&ALG_ML_DSA_44, rest)) => Key::MlDsa44(Box::new(rest.try_into().map_err(|_| bad())?)),
            Some((alg, _)) => {
                return Err(format!("`{vkey}` uses key algorithm {alg}; Ed25519 (1) and ML-DSA-44 (6) are verified"))
            }
            None => return Err(bad()),
        };
        Ok(Verifier { name: name.to_string(), key_hash, key })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn verifies(&self, text: &str, signature: &[u8]) -> bool {
        match &self.key {
            Key::Ed25519(key) => ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
                .verify(text.as_bytes(), signature)
                .is_ok(),
            Key::MlDsa44(key) => {
                let Some((time, signature)) = signature.split_first_chunk::<8>() else {
                    return false;
                };
                let Ok(signature) = <[u8; ML_DSA_44_SIGNATURE]>::try_from(signature) else {
                    return false;
                };
                let Some(message) = subtree_message(&self.name, u64::from_be_bytes(*time), text) else {
                    return false;
                };
                libcrux_ml_dsa::ml_dsa_44::verify(
                    &libcrux_ml_dsa::ml_dsa_44::MLDSA44VerificationKey::new(**key),
                    &message,
                    b"",
                    &libcrux_ml_dsa::ml_dsa_44::MLDSA44Signature::new(signature),
                )
                .is_ok()
            }
        }
    }
}

fn subtree_message(name: &str, time: u64, text: &str) -> Option<Vec<u8>> {
    let mut lines = text.split('\n');
    let (Some(origin), Some(size), Some(hash), Some(""), None) =
        (lines.next(), lines.next(), lines.next(), lines.next(), lines.next())
    else {
        return None;
    };
    let size = parse_decimal(size)?;
    let hash = parse_hash(hash)?;
    let empty: Hash = Sha256::digest(b"").into();
    if time > i64::MAX as u64 || size > i64::MAX as u64 || (size == 0 && hash != empty) {
        return None;
    }
    if !(1..=255).contains(&name.len()) || !(1..=255).contains(&origin.len()) {
        return None;
    }
    let mut m = b"subtree/v1\n\0".to_vec();
    m.push(name.len() as u8);
    m.extend_from_slice(name.as_bytes());
    m.extend_from_slice(&time.to_be_bytes());
    m.push(origin.len() as u8);
    m.extend_from_slice(origin.as_bytes());
    m.extend_from_slice(&0u64.to_be_bytes());
    m.extend_from_slice(&size.to_be_bytes());
    m.extend_from_slice(&hash);
    Some(m)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('+') && !name.chars().any(char::is_whitespace)
}

fn name_key_hash(name: &str, key: &[u8]) -> u32 {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update(b"\n");
    h.update(key);
    let d = h.finalize();
    u32::from_be_bytes([d[0], d[1], d[2], d[3]])
}

pub fn open_note<'a>(msg: &'a str, verifiers: &[Verifier]) -> Result<&'a str, String> {
    if verifiers.is_empty() {
        return Err("no verifier key was given".into());
    }
    if msg.chars().any(|c| c < ' ' && c != '\n') {
        return Err("the note holds a control character".into());
    }
    let split = msg.rfind("\n\n").ok_or("the note has no signature block")?;
    let (text, sigs) = (&msg[..split + 1], &msg[split + 2..]);
    if sigs.is_empty() || !sigs.ends_with('\n') {
        return Err("the note's signature block does not end in a newline".into());
    }
    let mut verified = vec![false; verifiers.len()];
    for (count, line) in sigs[..sigs.len() - 1].split('\n').enumerate() {
        if count >= MAX_SIGNATURES {
            return Err("the note carries more than 100 signatures".into());
        }
        let line = line.strip_prefix("\u{2014} ").ok_or("a signature line does not start with an em dash")?;
        let (name, b64) = line.split_once(' ').ok_or("a signature line has no signature")?;
        let sig = decode(b64).filter(|s| s.len() >= 5 && valid_name(name));
        let sig = sig.ok_or("a signature line is malformed")?;
        let key_hash = u32::from_be_bytes([sig[0], sig[1], sig[2], sig[3]]);
        for (verifier, seen) in verifiers.iter().zip(verified.iter_mut()) {
            if name != verifier.name || key_hash != verifier.key_hash {
                continue;
            }
            if !verifier.verifies(text, &sig[4..]) {
                return Err(format!("the signature by {}+{:08x} does not verify", verifier.name, verifier.key_hash));
            }
            *seen = true;
        }
    }
    if let Some((verifier, _)) = verifiers.iter().zip(&verified).find(|(_, seen)| !**seen) {
        return Err(format!("the note carries no signature by {}+{:08x}", verifier.name, verifier.key_hash));
    }
    Ok(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tile {
    pub level: u32,
    pub index: u64,
    pub width: u64,
}

impl Tile {
    pub fn path(&self) -> String {
        let mut n = self.index;
        let mut s = format!("{:03}", n % 1000);
        while n >= 1000 {
            n /= 1000;
            s = format!("x{:03}/{s}", n % 1000);
        }
        let partial = if self.width == TILE_WIDTH { String::new() } else { format!(".p/{}", self.width) };
        format!("tile/{TILE_HEIGHT}/{}/{s}{partial}", self.level)
    }
}

pub trait TileSource {
    fn read(&mut self, tile: &Tile) -> Result<Vec<u8>, String>;
}

struct Hashes<'a, S: TileSource> {
    size: u64,
    source: &'a mut S,
    tiles: HashMap<Tile, Vec<u8>>,
}

impl<'a, S: TileSource> Hashes<'a, S> {
    fn new(size: u64, source: &'a mut S) -> Self {
        Hashes { size, source, tiles: HashMap::new() }
    }

    fn subtree(&mut self, level: u32, k: u64) -> Result<Hash, String> {
        let tile_level = level / TILE_HEIGHT;
        let within = level % TILE_HEIGHT;
        let first = k << within;
        let index = first / TILE_WIDTH;
        let stored = self.size >> (TILE_HEIGHT * tile_level);
        let width = TILE_WIDTH.min(stored.saturating_sub(index * TILE_WIDTH));
        let offset = first - index * TILE_WIDTH;
        let count = 1u64 << within;
        if offset + count > width {
            return Err(format!("the subtree at level {level} index {k} is outside a tree of size {}", self.size));
        }
        let tile = Tile { level: tile_level, index, width };
        if !self.tiles.contains_key(&tile) {
            let data = self.source.read(&tile)?;
            if data.len() as u64 != width * 32 {
                return Err(format!("{} holds {} bytes, not {}", tile.path(), data.len(), width * 32));
            }
            self.tiles.insert(tile, data);
        }
        let data = &self.tiles[&tile];
        let start = (offset * 32) as usize;
        Ok(fold(&data[start..start + (count * 32) as usize]))
    }

    fn range(&mut self, mut lo: u64, hi: u64) -> Result<Hash, String> {
        let mut parts = Vec::new();
        while lo < hi {
            let level = (hi - lo).ilog2();
            parts.push(self.subtree(level, lo >> level)?);
            lo += 1 << level;
        }
        let mut parts = parts.into_iter().rev();
        let last = parts.next().ok_or("an empty range has no hash")?;
        Ok(parts.fold(last, |h, p| node_hash(&p, &h)))
    }
}

fn fold(data: &[u8]) -> Hash {
    if data.len() == 32 {
        return data.try_into().unwrap_or([0; 32]);
    }
    let half = data.len() / 2;
    node_hash(&fold(&data[..half]), &fold(&data[half..]))
}

fn split(n: u64) -> u64 {
    1 << (n - 1).ilog2()
}

pub fn tree_hash<S: TileSource>(size: u64, source: &mut S) -> Result<Hash, String> {
    if size == 0 {
        return Ok(Sha256::digest(b"").into());
    }
    Hashes::new(size, source).range(0, size)
}

pub fn prove_record<S: TileSource>(size: u64, index: u64, source: &mut S) -> Result<Vec<Hash>, String> {
    if index >= size {
        return Err(format!("record {index} is not in a tree of size {size}"));
    }
    let mut hashes = Hashes::new(size, source);
    let (mut lo, mut hi) = (0, size);
    let mut proof = Vec::new();
    while hi - lo > 1 {
        let k = split(hi - lo);
        if index < lo + k {
            proof.push(hashes.range(lo + k, hi)?);
            hi = lo + k;
        } else {
            proof.push(hashes.range(lo, lo + k)?);
            lo += k;
        }
    }
    proof.reverse();
    Ok(proof)
}

pub fn check_record(proof: &[Hash], size: u64, root: &Hash, index: u64, leaf: &Hash) -> Result<(), String> {
    if index >= size {
        return Err(format!("record {index} is not in a tree of size {size}"));
    }
    let mut path = Vec::new();
    let (mut lo, mut hi) = (0, size);
    while hi - lo > 1 {
        let k = split(hi - lo);
        let left = index < lo + k;
        path.push(left);
        if left { hi = lo + k } else { lo += k }
    }
    if path.len() != proof.len() {
        return Err("the inclusion proof has the wrong length".into());
    }
    let mut h = *leaf;
    for (sibling, left) in proof.iter().zip(path.iter().rev()) {
        h = if *left { node_hash(&h, sibling) } else { node_hash(sibling, &h) };
    }
    if &h != root {
        return Err(format!("record {index} is not in the tree of size {size} with that hash"));
    }
    Ok(())
}

pub fn prove_tree<S: TileSource>(size: u64, old: u64, source: &mut S) -> Result<Vec<Hash>, String> {
    if old == 0 || old > size {
        return Err(format!("no consistency proof from size {old} to size {size}"));
    }
    let mut hashes = Hashes::new(size, source);
    let (mut lo, mut hi) = (0, size);
    let mut proof = Vec::new();
    while old != hi {
        let k = split(hi - lo);
        if old <= lo + k {
            proof.push(hashes.range(lo + k, hi)?);
            hi = lo + k;
        } else {
            proof.push(hashes.range(lo, lo + k)?);
            lo += k;
        }
    }
    if lo != 0 {
        proof.push(hashes.range(lo, hi)?);
    }
    proof.reverse();
    Ok(proof)
}

pub fn check_tree(proof: &[Hash], size: u64, root: &Hash, old: u64, old_root: &Hash) -> Result<(), String> {
    if old == 0 || old > size {
        return Err(format!("no consistency proof from size {old} to size {size}"));
    }
    let mut path = Vec::new();
    let (mut lo, mut hi) = (0, size);
    while old != hi {
        let k = split(hi - lo);
        let left = old <= lo + k;
        path.push(left);
        if left { hi = lo + k } else { lo += k }
    }
    let mut proof = proof.iter();
    let (mut old_hash, mut new_hash) = if lo == 0 {
        (*old_root, *old_root)
    } else {
        let h = *proof.next().ok_or("the consistency proof is too short")?;
        (h, h)
    };
    for left in path.iter().rev() {
        let sibling = proof.next().ok_or("the consistency proof is too short")?;
        if *left {
            new_hash = node_hash(&new_hash, sibling);
        } else {
            old_hash = node_hash(sibling, &old_hash);
            new_hash = node_hash(sibling, &new_hash);
        }
    }
    if proof.next().is_some() {
        return Err("the consistency proof is too long".into());
    }
    if &old_hash != old_root || &new_hash != root {
        return Err(format!("the tree of size {size} does not extend the tree of size {old}"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub id: u64,
    pub text: String,
    pub tree: Tree,
}

pub fn verify_lookup<S: TileSource>(body: &str, verifiers: &[Verifier], origin: &str, source: &mut S) -> Result<Lookup, String> {
    let (id, rest) = body.split_once('\n').ok_or("the lookup answer has no record id")?;
    let id = parse_decimal(id).ok_or_else(|| format!("the record id `{id}` is not a canonical decimal number"))?;
    let end = rest.find("\n\n").ok_or("the lookup answer's record does not end in a blank line")?;
    let (text, note) = (&rest[..end + 1], &rest[end + 2..]);
    if text.chars().any(|c| c < ' ' && c != '\n') {
        return Err("the record holds a control character".into());
    }
    let tree = parse_tree(open_note(note, verifiers)?, origin)?;
    let proof = prove_record(tree.size, id, source)?;
    check_record(&proof, tree.size, &tree.hash, id, &record_hash(text.as_bytes()))?;
    Ok(Lookup { id, text: text.to_string(), tree })
}

#[cfg(test)]
#[path = "sumlog_tests.rs"]
mod tests;
