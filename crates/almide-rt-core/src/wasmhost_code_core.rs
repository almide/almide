// wasmhost_core's compiled code: a guest is compiled once per engine, found
// again by the SHA-256 of its bytes, and, when the run names a directory for
// it, kept there for the next program to load (#5198). `include!`d inside
// wasmhost_core.rs's `almide_wasmhost` module, so it shares that module's
// imports and types; inlined at embed time like every runtime `include!`.
//
// What is loaded is native code and runs as it is, so whoever can write the
// file runs code as this user. A file is loaded only when it and its
// directory are this user's, neither is a symbolic link, neither can be
// written by the group or by others, what it holds is what was written, and
// wasmtime takes it as made by this version of itself for this engine.
// Anything else is passed over: the guest is compiled, and the file replaced
// by one of this user's own. A file is written whole under another name and
// renamed, so no reader finds half of one. Not being able to keep one is no
// error: the run goes on, and the next compiles again.
//
// On a system without Unix owners and modes the first two cannot be told, and
// nothing is kept.

    /// What a guest is compiled to.
    #[derive(Clone)]
    pub enum Code {
        Module(Module),
        Component(Component),
    }

    /// The directory compiled code is kept in. `readonly`: code there is
    /// loaded, and none is added.
    pub struct Keep {
        pub dir: String,
        pub readonly: bool,
    }

    /// Whether `bytes` is a component rather than a core module: the layer
    /// field of the preamble (bytes 6 and 7) is 1 for a component.
    fn is_component(bytes: &[u8]) -> bool {
        bytes.len() >= 8 && bytes[0..4] == *b"\0asm" && bytes[6] == 1 && bytes[7] == 0
    }

    fn compile(engine: &Engine, bytes: &[u8]) -> Result<Code, String> {
        if is_component(bytes) {
            Component::from_binary(engine, bytes).map(Code::Component).map_err(|error| format!("wasmhost.run: not a runnable component: {error}"))
        } else {
            Module::from_binary(engine, bytes).map(Code::Module).map_err(|error| format!("wasmhost.run: not a runnable module: {error}"))
        }
    }

    /// The code this process has compiled or loaded, by engine and by the
    /// guest's digest.
    type CodeCache = HashMap<(Ceilings, [u8; 32]), Code>;

    /// A few kinds of guest at most are run by one process; the cache is
    /// emptied before it holds more than this many.
    const KEPT: usize = 32;

    /// The guest compiled for `engine`: as this process has it, as `keep` has
    /// it, or compiled now.
    fn compiled(ceilings: Ceilings, engine: &Engine, bytes: &[u8], keep: Option<&Keep>) -> Result<Code, String> {
        static CODE: LazyLock<Mutex<CodeCache>> = LazyLock::new(Default::default);
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        let key = (ceilings, digest);
        if let Some(code) = CODE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&key) {
            return Ok(code.clone());
        }
        // Compiled outside the lock: two runs that start together may both
        // compile, and the second keeps its own.
        let place = keep.and_then(|keep| kept::place(keep, engine, is_component(bytes), &digest, kept::user()));
        let code = match place.as_ref().and_then(|place| place.load(engine)) {
            Some(code) => code,
            None => {
                let code = compile(engine, bytes)?;
                if let Some(place) = &place {
                    place.store(&code);
                }
                code
            }
        };
        let mut cache = CODE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache.len() >= KEPT {
            cache.clear();
        }
        cache.insert(key, code.clone());
        Ok(code)
    }

    /// Refuses settings that let the guest write where compiled code is kept:
    /// what is there is run as this program's own code, so a guest that could
    /// put a file there would leave its confinement by the next run. Read-only
    /// keeping is refused too, since it loads what it finds.
    fn kept_apart(settings: &Settings) -> Result<(), String> {
        let Some(keep) = &settings.keep else { return Ok(()) };
        match settings.dirs.iter().find(|dir| !dir.readonly && kept::meet(&dir.host, &keep.dir)) {
            None => Ok(()),
            Some(dir) => Err(format!("wasmhost.run: the guest may write {}, and its compiled code is kept in {}: code kept there would be the guest's to change, so keep it in a directory the guest is not given", dir.host, keep.dir)),
        }
    }

    #[cfg(not(unix))]
    pub mod kept {
        use super::{Code, Engine, Keep};

        pub struct Place(std::convert::Infallible);

        pub fn user() -> u32 {
            0
        }

        pub fn meet(_: &str, _: &str) -> bool {
            false
        }

        pub fn place(_: &Keep, _: &Engine, _: bool, _: &[u8; 32], _: u32) -> Option<Place> {
            None
        }

        impl Place {
            pub fn load(&self, _: &Engine) -> Option<Code> {
                match self.0 {}
            }

            pub fn store(&self, _: &Code) {
                match self.0 {}
            }
        }
    }

    #[cfg(unix)]
    pub mod kept {
        use std::fs::{self, File, Metadata, OpenOptions, Permissions};
        use std::hash::{Hash, Hasher};
        use std::io::{self, Read, Write};
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
        use std::path::{Path, PathBuf};

        use super::{Code, Digest, Engine, Keep, Sha256};

        /// Where one guest's code for one engine is kept: a name in a
        /// directory that is this user's alone to write.
        pub struct Place {
            file: PathBuf,
            component: bool,
            readonly: bool,
            user: u32,
        }

        /// A file that passed every check but wasmtime's own.
        /// Only [`Place::checked`] makes one.
        pub struct Checked<'a> {
            file: &'a Path,
            component: bool,
        }

        impl Checked<'_> {
            pub fn file(&self) -> &Path {
                self.file
            }

            pub fn component(&self) -> bool {
                self.component
            }
        }

        /// Each directory from `path` up to the root, links resolved, as what
        /// it is (device and inode) and not what it is called. A path that does
        /// not exist yet starts at the nearest directory that does.
        fn upwards(path: &str) -> Vec<(u64, u64)> {
            let path = Path::new(if path.is_empty() { "." } else { path });
            let here = path.ancestors().map(|at| if at.as_os_str().is_empty() { Path::new(".") } else { at }).find_map(|at| at.canonicalize().ok());
            here.iter().flat_map(|here| here.ancestors()).filter_map(|at| fs::metadata(at).ok()).map(|at| (at.dev(), at.ino())).collect()
        }

        /// Whether one of two directories is the other or lies inside it.
        pub fn meet(one: &str, other: &str) -> bool {
            let is = |path: &str| fs::metadata(path).ok().map(|at| (at.dev(), at.ino()));
            let inside = |inner: &str, outer: &str| is(outer).is_some_and(|outer| upwards(inner).contains(&outer));
            inside(one, other) || inside(other, one)
        }

        /// The user this process acts as.
        pub fn user() -> u32 {
            rustix::process::geteuid().as_raw()
        }

        /// Whether an entry is `user`'s, is not a link, and can be written by
        /// nobody else. `entry` is the entry's own metadata, no link followed.
        pub fn is_own(entry: &Metadata, user: u32) -> bool {
            !entry.file_type().is_symlink() && entry.uid() == user && entry.mode() & 0o022 == 0
        }

        /// `dir` when it is `user`'s alone to write. A directory just made
        /// under a umask that leaves the group in (002, a Linux default) is
        /// still empty: it is made 0700 first, and used if it was empty after
        /// that too, when nobody else could have put anything there.
        fn own_dir(keep: &Keep, user: u32) -> Option<PathBuf> {
            let dir = PathBuf::from(&keep.dir);
            let entry = fs::symlink_metadata(&dir).ok()?;
            if entry.is_dir() && !is_own(&entry, user) && entry.uid() == user && !keep.readonly {
                let empty = || fs::read_dir(&dir).is_ok_and(|mut entries| entries.next().is_none());
                if !empty() {
                    return None;
                }
                fs::set_permissions(&dir, Permissions::from_mode(0o700)).ok()?;
                if !empty() {
                    let _ = fs::set_permissions(&dir, entry.permissions());
                    return None;
                }
            }
            let entry = fs::symlink_metadata(&dir).ok()?;
            (entry.is_dir() && is_own(&entry, user)).then_some(dir)
        }

        /// A name is the guest's kind and digest and what wasmtime's code for
        /// it depends on (its version, the engine's settings, the machine),
        /// so another engine finds another file.
        pub fn place(keep: &Keep, engine: &Engine, component: bool, guest: &[u8; 32], user: u32) -> Option<Place> {
            let dir = own_dir(keep, user)?;
            let mut made_for = Feed(Sha256::new());
            engine.precompile_compatibility_hash().hash(&mut made_for);
            let kind = if component { "component" } else { "module" };
            let name = format!("{kind}-{}-{}.cwasm", hex(guest), hex(&made_for.0.finalize()[..8]));
            Some(Place { file: dir.join(name), component, readonly: keep.readonly, user })
        }

        impl Place {
            fn checked(&self) -> Option<Checked<'_>> {
                let entry = fs::symlink_metadata(&self.file).ok()?;
                if !entry.is_file() || !is_own(&entry, self.user) {
                    return None;
                }
                undamaged(&self.file).ok()?.then_some(Checked { file: &self.file, component: self.component })
            }

            pub fn load(&self, engine: &Engine) -> Option<Code> {
                super::almide_wasmhost_sys::load(engine, &self.checked()?).ok()
            }

            pub fn store(&self, code: &Code) {
                if !self.readonly {
                    let _ = self.write(code);
                }
            }

            fn write(&self, code: &Code) -> io::Result<()> {
                let made = match code {
                    Code::Module(module) => module.serialize(),
                    Code::Component(component) => component.serialize(),
                }
                .map_err(io::Error::other)?;
                let mut sum = Sum::default();
                sum.add(&made);
                let mut file = tempfile_beside(&self.file)?;
                let written = file.1.write_all(&made).and_then(|()| file.1.write_all(&sum.end().to_le_bytes())).and_then(|()| fs::rename(&file.0, &self.file));
                if written.is_err() {
                    let _ = fs::remove_file(&file.0);
                }
                written
            }
        }

        /// A new 0600 file in the same directory, no link followed, under a
        /// name of this process and this moment.
        fn tempfile_beside(file: &Path) -> io::Result<(PathBuf, File)> {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
            let path = file.with_extension(format!("{}-{now}.part", std::process::id()));
            let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
            Ok((path, file))
        }

        /// Whether a file ends with the sum of what is before it. wasmtime
        /// reads the headers of what it loads, not the code; this finds the
        /// code a failing disk or a full one changed. Not a defence against
        /// someone who writes the file: that is what the owner is for.
        fn undamaged(file: &Path) -> io::Result<bool> {
            const PIECE: usize = 1 << 20;
            let mut file = File::open(file)?;
            let Some(length) = file.metadata()?.len().checked_sub(8) else { return Ok(false) };
            let mut made = (&mut file).take(length);
            let (mut sum, mut piece) = (Sum::default(), vec![0; PIECE]);
            loop {
                // Whole pieces but for the last: `add` pads what is short.
                let mut filled = 0;
                while filled < PIECE {
                    match made.read(&mut piece[filled..])? {
                        0 => break,
                        n => filled += n,
                    }
                }
                sum.add(&piece[..filled]);
                if filled < PIECE {
                    break;
                }
            }
            let mut end = [0; 8];
            file.read_exact(&mut end)?;
            Ok(u64::from_le_bytes(end) == sum.end())
        }

        /// A 64-bit sum of some bytes, read as fast as memory is: four words
        /// at a time, each step of which is undone by no other value of its
        /// word, so a change within one word always changes the sum.
        #[derive(Default)]
        pub struct Sum {
            lanes: [u64; 4],
            length: u64,
        }

        impl Sum {
            /// Adds `bytes`. Only the last piece may be no multiple of 32.
            pub fn add(&mut self, bytes: &[u8]) {
                self.length += bytes.len() as u64;
                for block in bytes.chunks(32) {
                    let mut words = [0; 32];
                    words[..block.len()].copy_from_slice(block);
                    for (lane, word) in self.lanes.iter_mut().zip(words.chunks_exact(8)) {
                        *lane = mix(*lane, word.iter().rev().fold(0, |n, byte| n << 8 | u64::from(*byte)));
                    }
                }
            }

            pub fn end(&self) -> u64 {
                self.lanes.iter().fold(mix(0, self.length), |sum, lane| mix(sum, *lane))
            }
        }

        fn mix(state: u64, word: u64) -> u64 {
            (state ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29).wrapping_add(1)
        }

        fn hex(bytes: &[u8]) -> String {
            bytes.iter().map(|byte| format!("{byte:02x}")).collect()
        }

        /// Feeds what a `Hash` writes to a SHA-256.
        struct Feed(Sha256);

        impl Hasher for Feed {
            fn finish(&self) -> u64 {
                0
            }

            fn write(&mut self, bytes: &[u8]) {
                self.0.update(bytes);
            }
        }
    }
