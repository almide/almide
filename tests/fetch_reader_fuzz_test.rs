use almide::fetch::pack::{self, ObjectFormat, MAX_CHAIN, MAX_INFLATED, MAX_OBJECT, MAX_OBJECTS};
use almide::fetch::pktline::{Pkt, PktReader, MAX_PKT};
use sha1::{Digest, Sha1};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }

    fn mutate(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        for _ in 0..1 + self.below(4) {
            match self.below(5) {
                0 if !out.is_empty() => {
                    let i = self.below(out.len());
                    out[i] = self.next() as u8;
                }
                1 if !out.is_empty() => {
                    let i = self.below(out.len());
                    out[i] ^= 1 << self.below(8);
                }
                2 => {
                    let i = self.below(out.len() + 1);
                    let n = 1 + self.below(8);
                    let extra = self.bytes(n);
                    out.splice(i..i, extra);
                }
                3 if !out.is_empty() => {
                    let i = self.below(out.len());
                    let j = (i + 1 + self.below(8)).min(out.len());
                    out.drain(i..j);
                }
                _ => out.truncate(self.below(out.len() + 1)),
            }
        }
        out
    }
}

const RUNS: usize = 3000;

fn zlib(bytes: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(bytes, 1)
}

fn header(ty: u8, size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut first = (ty << 4) | (size & 0x0f) as u8;
    let mut rest = size >> 4;
    if rest > 0 {
        first |= 0x80;
    }
    out.push(first);
    while rest > 0 {
        let mut b = (rest & 0x7f) as u8;
        rest >>= 7;
        if rest > 0 {
            b |= 0x80;
        }
        out.push(b);
    }
    out
}

fn varint(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn copy(off: usize, len: usize, out: &mut Vec<u8>) {
    let mut op = 0x80u8;
    let mut args = Vec::new();
    for i in 0..4 {
        let b = (off >> (8 * i)) as u8;
        if b != 0 {
            op |= 1 << i;
            args.push(b);
        }
    }
    for i in 0..3 {
        let b = (len >> (8 * i)) as u8;
        if b != 0 {
            op |= 0x10 << i;
            args.push(b);
        }
    }
    out.push(op);
    out.extend(args);
}

fn blob_id(bytes: &[u8]) -> Vec<u8> {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", bytes.len()).as_bytes());
    h.update(bytes);
    h.finalize().to_vec()
}

enum Obj {
    Full(u8, Vec<u8>),
    Ofs(usize, Vec<u8>),
    Ref(Vec<u8>, Vec<u8>),
}

fn pack_of(objs: &[Obj]) -> Vec<u8> {
    let mut out = b"PACK".to_vec();
    out.extend(2u32.to_be_bytes());
    out.extend((objs.len() as u32).to_be_bytes());
    let mut starts = Vec::new();
    for o in objs {
        starts.push(out.len());
        match o {
            Obj::Full(ty, bytes) => {
                out.extend(header(*ty, bytes.len()));
                out.extend(zlib(bytes));
            }
            Obj::Ofs(base, delta) => {
                out.extend(header(6, delta.len()));
                let mut off = starts[starts.len() - 1] - starts[*base];
                let mut enc = vec![(off & 0x7f) as u8];
                off >>= 7;
                while off > 0 {
                    off -= 1;
                    enc.push(0x80 | (off & 0x7f) as u8);
                    off >>= 7;
                }
                enc.reverse();
                out.extend(enc);
                out.extend(zlib(delta));
            }
            Obj::Ref(id, delta) => {
                out.extend(header(7, delta.len()));
                out.extend(id);
                out.extend(zlib(delta));
            }
        }
    }
    seal(out)
}

fn seal(mut body: Vec<u8>) -> Vec<u8> {
    let sum = Sha1::digest(&body);
    body.extend(sum);
    body
}

fn reseal(pack: &[u8]) -> Vec<u8> {
    if pack.len() < 20 {
        return pack.to_vec();
    }
    seal(pack[..pack.len() - 20].to_vec())
}

fn a_random_pack(rng: &mut Rng) -> Vec<u8> {
    let mut objs: Vec<Obj> = Vec::new();
    let mut contents: Vec<Vec<u8>> = Vec::new();
    for _ in 0..1 + rng.below(6) {
        match rng.below(3) {
            0 if !contents.is_empty() => {
                let b = rng.below(contents.len());
                let base = contents[b].clone();
                let n = 1 + rng.below(20);
                let insert = rng.bytes(n);
                let mut delta = Vec::new();
                varint(base.len(), &mut delta);
                varint(base.len() + insert.len(), &mut delta);
                if !base.is_empty() {
                    copy(0, base.len(), &mut delta);
                }
                delta.push(insert.len() as u8);
                delta.extend(&insert);
                let result = [base.clone(), insert].concat();
                if rng.below(2) == 0 {
                    objs.push(Obj::Ofs(b, delta));
                } else {
                    objs.push(Obj::Ref(blob_id(&base), delta));
                }
                contents.push(result);
            }
            _ => {
                let n = rng.below(200);
                let bytes = rng.bytes(n);
                objs.push(Obj::Full(1 + rng.below(4) as u8, bytes.clone()));
                contents.push(bytes);
            }
        }
    }
    pack_of(&objs)
}

#[test]
fn the_pack_reader_takes_generated_and_mutated_packs_without_panicking() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..RUNS {
        let pack = a_random_pack(&mut rng);
        if let Ok(objs) = pack::read(&pack, ObjectFormat::Sha1) {
            assert!(objs.len() <= MAX_OBJECTS);
        }
        let mutated = rng.mutate(&pack);
        let _ = pack::read(&mutated, ObjectFormat::Sha1);
        let _ = pack::read(&reseal(&mutated), ObjectFormat::Sha1);
        let _ = pack::read(&reseal(&mutated), ObjectFormat::Sha256);
    }
}

#[test]
fn every_pack_budget_refuses_the_input_just_past_it() {
    let at_limit = vec![0u8; MAX_OBJECT];
    assert!(pack::read(&pack_of(&[Obj::Full(3, at_limit)]), ObjectFormat::Sha1).is_ok(), "an object at the budget was refused");
    let past = vec![0u8; MAX_OBJECT + 1];
    let e = pack::read(&pack_of(&[Obj::Full(3, past)]), ObjectFormat::Sha1).err().expect("an object past the budget was read");
    assert!(e.contains("bytes"), "{e}");

    let half = vec![0u8; MAX_OBJECT / 2 + 1];
    let mut grow = Vec::new();
    varint(half.len(), &mut grow);
    varint(MAX_OBJECT + 1, &mut grow);
    copy(0, half.len(), &mut grow);
    copy(0, MAX_OBJECT + 1 - half.len(), &mut grow);
    assert!(pack::read(&pack_of(&[Obj::Full(3, half.clone()), Obj::Ofs(0, grow)]), ObjectFormat::Sha1).is_err(), "a delta result past the budget was read");

    let many: Vec<Obj> = (0..=MAX_OBJECTS).map(|_| Obj::Full(3, Vec::new())).collect();
    assert!(pack::read(&pack_of(&many), ObjectFormat::Sha1).is_err(), "a pack of {} objects was read", MAX_OBJECTS + 1);

    let big = vec![0u8; MAX_OBJECT - 1];
    let total = MAX_INFLATED / big.len() + 1;
    let heavy: Vec<Obj> = (0..total).map(|_| Obj::Full(3, big.clone())).collect();
    assert!(pack::read(&pack_of(&heavy), ObjectFormat::Sha1).is_err(), "{} inflated bytes were read", total * big.len());

    let chain = |links: usize| {
        let mut objs = Vec::new();
        for k in (1..=links).rev() {
            let mut delta = Vec::new();
            varint(k - 1, &mut delta);
            varint(k, &mut delta);
            if k > 1 {
                copy(0, k - 1, &mut delta);
            }
            delta.extend([1, b'x']);
            objs.push(Obj::Ref(blob_id("x".repeat(k - 1).as_bytes()), delta));
        }
        objs.push(Obj::Full(3, Vec::new()));
        pack_of(&objs)
    };
    assert!(pack::read(&chain(MAX_CHAIN), ObjectFormat::Sha1).is_ok(), "a chain at the budget was refused");
    assert!(pack::read(&chain(MAX_CHAIN + 1), ObjectFormat::Sha1).is_err(), "a chain past the budget was read");
}

fn read_all(bytes: &[u8]) -> Result<Vec<Pkt>, String> {
    let mut r = PktReader::new(bytes);
    let mut out = Vec::new();
    while let Some(p) = r.next()? {
        out.push(p);
    }
    Ok(out)
}

#[test]
fn the_pkt_line_reader_takes_mutated_streams_and_no_packet_passes_its_budget() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for _ in 0..RUNS {
        let mut stream = Vec::new();
        for _ in 0..rng.below(6) {
            match rng.below(4) {
                0 => stream.extend(b"0000"),
                1 => stream.extend(b"0001"),
                _ => {
                    let n = rng.below(64);
                    stream.extend(format!("{:04x}", n + 4).as_bytes());
                    stream.extend(rng.bytes(n));
                }
            }
        }
        for input in [stream.clone(), rng.mutate(&stream)] {
            if let Ok(pkts) = read_all(&input) {
                for p in pkts {
                    if let Pkt::Data(d) = p {
                        assert!(d.len() <= MAX_PKT - 4);
                    }
                }
            }
        }
    }
    let at = [format!("{MAX_PKT:04x}").into_bytes(), vec![b'a'; MAX_PKT - 4]].concat();
    assert!(read_all(&at).is_ok(), "a packet at the budget was refused");
    let past = [format!("{:04x}", MAX_PKT + 1).into_bytes(), vec![b'a'; MAX_PKT - 3]].concat();
    assert!(read_all(&past).is_err(), "a packet past the budget was read");
}

#[test]
fn the_lock_and_ledger_readers_take_mutated_files_and_accept_only_typed_entries() {
    let sum = "h1:tBEq/SgPPobc4H+bdeB1tLq0KcI5FikjcsspaPXzsMs=";
    let lock = format!(
        "# almide.lock — auto-generated, do not edit\n\nsha1 = {{ git = \"https://github.com/almide/sha1\", ref = \"v0.2.1\", commit = \"858feb09c84228bf91fe87a4cd1c2958794e99c0\", sum = \"{sum}\" }}\nleaf = {{ git = \"https://github.com/almide/leaf\", ref = \"main\", commit = \"858feb09c84228bf91fe87a4cd1c2958794e99c0\", sum = \"{sum}\", subdir = \"pkg\", unchecked = true }}\n"
    );
    let ledger = format!("# ledger\nsha1 v0.2.1 {sum}\nporta v0.6.17 {sum}\n");
    let dir = std::env::temp_dir().join(format!("almide-reader-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("almide.lock");
    let mut rng = Rng(0x1405_7b7e_f767_814f);
    for _ in 0..RUNS {
        let mutated = rng.mutate(lock.as_bytes());
        std::fs::write(&path, &mutated).expect("write");
        for read in [almide::project::parse_lock_file, almide::project::parse_lock_file_for_sums] {
            if let Ok(entries) = read(&path) {
                for e in entries {
                    assert!(matches!(e.commit.as_str().len(), 40 | 64) && e.commit.as_str().bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{e:?}");
                }
            }
        }
        let mutated = rng.mutate(ledger.as_bytes());
        if let Ok(rows) = almide::ledger::parse(&String::from_utf8_lossy(&mutated)) {
            for r in rows {
                assert_eq!(r.git.owner().to_string(), "github.com/almide", "{r:?}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
