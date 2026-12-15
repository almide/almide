use super::*;
use std::path::PathBuf;

const GO_KEY: &str = "sum.golang.org+033de0ae+Ac4zctda0e5eza+HJyk9SxEdh+s3Ux18htTTAD8OuAn8";
const GO_ORIGIN: &str = "go.sum database tree";

struct Dir(PathBuf, Vec<String>);

impl TileSource for Dir {
    fn read(&mut self, tile: &Tile) -> Result<Vec<u8>, String> {
        self.1.push(tile.path());
        std::fs::read(self.0.join(tile.path())).map_err(|e| format!("{}: {e}", tile.path()))
    }
}

fn go_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sumlog/sum.golang.org")
}

fn go_file(name: &str) -> String {
    std::fs::read_to_string(go_dir().join(name)).unwrap()
}

fn go_tiles() -> Dir {
    Dir(go_dir(), Vec::new())
}

fn go_lookup() -> String {
    go_file("lookup-golang.org-x-mod-v0.44.0.txt")
}

fn go_tree(note: &str) -> Tree {
    let verifier = Verifier::parse(GO_KEY).unwrap();
    parse_tree(open_note(note, &verifier).unwrap(), GO_ORIGIN).unwrap()
}

fn lookup_tree() -> Tree {
    let body = go_lookup();
    let note = &body[body.find("\n\n").unwrap() + 2..];
    go_tree(note)
}

struct Memory {
    levels: Vec<Vec<Hash>>,
}

impl Memory {
    fn new(size: u64) -> Memory {
        let mut levels = vec![(0..size).map(leaf).collect::<Vec<_>>()];
        loop {
            let below = levels.last().unwrap();
            let above: Vec<Hash> = below
                .chunks(TILE_WIDTH as usize)
                .filter(|c| c.len() == TILE_WIDTH as usize)
                .map(|c| fold(&c.concat()))
                .collect();
            if above.is_empty() {
                break;
            }
            levels.push(above);
        }
        Memory { levels }
    }
}

impl TileSource for Memory {
    fn read(&mut self, tile: &Tile) -> Result<Vec<u8>, String> {
        let level = self.levels.get(tile.level as usize).ok_or("no such level")?;
        let start = (tile.index * TILE_WIDTH) as usize;
        let slice = level.get(start..start + tile.width as usize).ok_or("no such tile")?;
        Ok(slice.concat())
    }
}

fn leaf(i: u64) -> Hash {
    record_hash(format!("record {i}\n").as_bytes())
}

fn reference_root(leaves: &[Hash]) -> Hash {
    match leaves.len() {
        0 => Sha256::digest(b"").into(),
        1 => leaves[0],
        n => {
            let k = split(n as u64) as usize;
            node_hash(&reference_root(&leaves[..k]), &reference_root(&leaves[k..]))
        }
    }
}

fn sizes() -> Vec<u64> {
    let mut v: Vec<u64> = (1..=33).collect();
    v.extend([255, 256, 257, 511, 512, 513, 700]);
    v
}

#[test]
fn the_go_verifier_key_parses_and_a_wrong_hash_is_refused() {
    assert_eq!(Verifier::parse(GO_KEY).unwrap().name(), "sum.golang.org");
    let wrong = GO_KEY.replace("033de0ae", "033de0af");
    assert!(Verifier::parse(&wrong).unwrap_err().contains("does not match"));
    assert!(Verifier::parse("sum.golang.org+033de0ae").is_err());
    assert!(Verifier::parse("a b+033de0ae+Ac4zctda0e5eza+HJyk9SxEdh+s3Ux18htTTAD8OuAn8").is_err());
}

#[test]
fn the_note_example_from_the_go_documentation_opens() {
    let verifier = Verifier::parse("PeterNeumann+c74f20a3+ARpc2QcUPDhMQegwxbzhKqiBfsVkmqq/LDE4izWy10TW").unwrap();
    let text = "If you think cryptography is the answer to your problem,\nthen you don't know what your problem is.\n";
    let msg = format!("{text}\n\u{2014} PeterNeumann x08go/ZJkuBS9UG/SffcvIAQxVBtiFupLLr8pAcElZInNIuGUgYN1FFYC2pZSNXgKvqfqdngotpRZb6KE6RyyBwJnAM=\n");
    assert_eq!(open_note(&msg, &verifier).unwrap(), text);
    let changed = msg.replace("answer", "Answer");
    assert!(open_note(&changed, &verifier).unwrap_err().contains("does not verify"));
}

#[test]
fn a_go_tree_head_signed_twice_opens_by_its_ed25519_signature() {
    let tree = go_tree(&go_file("latest.txt"));
    assert_eq!(tree.size, 73906654);
}

#[test]
fn a_note_without_a_signature_by_the_key_is_refused() {
    let note = go_file("latest.txt");
    let other = Verifier::parse("PeterNeumann+c74f20a3+ARpc2QcUPDhMQegwxbzhKqiBfsVkmqq/LDE4izWy10TW").unwrap();
    assert!(open_note(&note, &other).unwrap_err().contains("no signature by PeterNeumann"));
    let verifier = Verifier::parse(GO_KEY).unwrap();
    let resized = note.replace("73906654", "73906655");
    assert!(open_note(&resized, &verifier).unwrap_err().contains("does not verify"));
    let unsigned = &note[..note.find("\n\n").unwrap() + 2];
    assert!(open_note(unsigned, &verifier).is_err());
}

#[test]
fn the_tree_head_text_is_read_strictly() {
    let hash = "baPIx9VOTxOctKpLPvwD4COMxWgEGyntQh1p2891b88=";
    assert_eq!(parse_tree(&format!("{GO_ORIGIN}\n7\n{hash}\n"), GO_ORIGIN).unwrap().size, 7);
    assert!(parse_tree(&format!("{GO_ORIGIN}\n07\n{hash}\n"), GO_ORIGIN).is_err());
    assert!(parse_tree(&format!("{GO_ORIGIN}\n-7\n{hash}\n"), GO_ORIGIN).is_err());
    assert!(parse_tree(&format!("other\n7\n{hash}\n"), GO_ORIGIN).is_err());
    assert!(parse_tree(&format!("{GO_ORIGIN}\n7\nAAAA\n"), GO_ORIGIN).is_err());
    assert!(parse_tree(&format!("{GO_ORIGIN}\n7\n{hash}"), GO_ORIGIN).is_err());
}

#[test]
fn tile_paths_follow_the_go_layout() {
    assert_eq!(Tile { level: 0, index: 1234067, width: 256 }.path(), "tile/8/0/x001/x234/067");
    assert_eq!(Tile { level: 3, index: 1234067, width: 1 }.path(), "tile/8/3/x001/x234/067.p/1");
    assert_eq!(Tile { level: 2, index: 4, width: 103 }.path(), "tile/8/2/004.p/103");
}

#[test]
fn the_root_of_both_go_trees_is_rebuilt_from_its_tiles() {
    for tree in [lookup_tree(), go_tree(&go_file("latest.txt"))] {
        assert_eq!(tree_hash(tree.size, &mut go_tiles()).unwrap(), tree.hash);
    }
}

#[test]
fn a_go_lookup_is_proved_to_be_in_its_signed_tree() {
    let verifier = Verifier::parse(GO_KEY).unwrap();
    let mut tiles = go_tiles();
    let found = verify_lookup(&go_lookup(), &verifier, GO_ORIGIN, &mut tiles).unwrap();
    assert_eq!(found.id, 73237839);
    assert!(found.text.starts_with("golang.org/x/mod v0.44.0 h1:hg0fDBZ88WVX4qybWUskhnZCKlW/QT+FsC6RL0a8DhQ=\n"));
    assert_eq!(found.tree.size, 73896090);
    assert!(tiles.1.contains(&"tile/8/0/x286/085".to_string()));
}

#[test]
fn a_go_lookup_with_another_hash_or_id_is_refused() {
    let verifier = Verifier::parse(GO_KEY).unwrap();
    let body = go_lookup();
    let forged = body.replace("hg0fDBZ88WVX4qyb", "hg0fDBZ88WVX4qyc");
    assert!(verify_lookup(&forged, &verifier, GO_ORIGIN, &mut go_tiles()).unwrap_err().contains("is not in the tree"));
    let moved = body.replacen("73237839", "73237838", 1);
    assert!(verify_lookup(&moved, &verifier, GO_ORIGIN, &mut go_tiles()).is_err());
}

#[test]
fn a_changed_tile_cannot_prove_a_go_record() {
    let dir = std::env::temp_dir().join(format!("almide-sumlog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&go_dir(), &dir);
    let target = dir.join("tile/8/0/x286/085");
    let mut data = std::fs::read(&target).unwrap();
    data[100] ^= 1;
    std::fs::write(&target, data).unwrap();
    let verifier = Verifier::parse(GO_KEY).unwrap();
    let result = verify_lookup(&go_lookup(), &verifier, GO_ORIGIN, &mut Dir(dir.clone(), Vec::new()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(result.unwrap_err().contains("is not in the tree"));
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

#[test]
fn the_later_go_tree_extends_the_earlier_one() {
    let old = lookup_tree();
    let new = go_tree(&go_file("latest.txt"));
    let proof = prove_tree(new.size, old.size, &mut go_tiles()).unwrap();
    check_tree(&proof, new.size, &new.hash, old.size, &old.hash).unwrap();
    let mut forked = old.hash;
    forked[0] ^= 1;
    assert!(check_tree(&proof, new.size, &new.hash, old.size, &forked).is_err());
    assert!(check_tree(&proof[1..], new.size, &new.hash, old.size, &old.hash).is_err());
}

#[test]
fn every_root_matches_the_rfc_6962_definition() {
    for size in sizes() {
        let leaves: Vec<Hash> = (0..size).map(leaf).collect();
        assert_eq!(tree_hash(size, &mut Memory::new(size)).unwrap(), reference_root(&leaves), "size {size}");
    }
    assert_eq!(tree_hash(0, &mut Memory::new(0)).unwrap(), reference_root(&[]));
}

#[test]
fn every_record_proof_checks_and_no_other_record_does() {
    for size in sizes() {
        let root = reference_root(&(0..size).map(leaf).collect::<Vec<_>>());
        let mut source = Memory::new(size);
        for index in 0..size {
            let proof = prove_record(size, index, &mut source).unwrap();
            check_record(&proof, size, &root, index, &leaf(index)).unwrap();
            assert!(check_record(&proof, size, &root, index, &leaf(index + size)).is_err());
            if size > 1 {
                assert!(check_record(&proof, size, &root, (index + 1) % size, &leaf(index)).is_err());
            }
        }
        assert!(prove_record(size, size, &mut source).is_err());
    }
}

#[test]
fn every_consistency_proof_checks_and_a_rewritten_prefix_does_not() {
    for size in sizes() {
        let leaves: Vec<Hash> = (0..size).map(leaf).collect();
        let root = reference_root(&leaves);
        let mut source = Memory::new(size);
        for old in 1..=size {
            if size > 40 && old % 7 != 0 && old != size {
                continue;
            }
            let old_root = reference_root(&leaves[..old as usize]);
            let proof = prove_tree(size, old, &mut source).unwrap();
            check_tree(&proof, size, &root, old, &old_root).unwrap();
            let mut rewritten = leaves[..old as usize].to_vec();
            rewritten[0] = leaf(size + 1);
            assert!(check_tree(&proof, size, &root, old, &reference_root(&rewritten)).is_err(), "{size} {old}");
        }
        assert!(prove_tree(size, 0, &mut source).is_err());
        assert!(prove_tree(size, size + 1, &mut source).is_err());
    }
}
