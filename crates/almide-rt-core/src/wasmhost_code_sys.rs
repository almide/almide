// wasmhost_core's one `unsafe` line: loading code wasmtime compiled before
// (#5198). Beside the other `*_sys.rs` modules of almide-rt-core, so the
// crate's lint allowance stays in files of that name
// (tests/net_unix_core.rs). `include!`d inside wasmhost_core.rs's
// `almide_wasmhost` module on Unix, where wasmhost_code_core.rs can tell whose
// a file is; inlined at embed time like every runtime `include!`.

    #[cfg(unix)]
    #[allow(unsafe_code)]
    mod almide_wasmhost_sys {
        use super::kept::Checked;
        use super::{Code, Component, Engine, Module};

        /// The code in a checked file, mapped from it. `Err` when wasmtime
        /// does not take it as its own for `engine`: it refuses another
        /// version's code and another engine's.
        ///
        /// Both functions below ask that the file be what `serialize` wrote
        /// and that nobody change it while it is mapped. A `Checked` file is
        /// this user's own, in a directory of this user's own, neither
        /// writable by anyone else, its content unchanged since
        /// wasmhost_code_core.rs wrote it there; and it is never written in
        /// place, only replaced by a rename, which leaves a mapping of the
        /// old one as it was.
        pub fn load(engine: &Engine, code: &Checked<'_>) -> wasmtime::Result<Code> {
            // SAFETY: the file is `serialize`'s, whole, and nobody else's to
            // change, as `Checked` says (above).
            unsafe {
                if code.component() {
                    Component::deserialize_file(engine, code.file()).map(Code::Component)
                } else {
                    Module::deserialize_file(engine, code.file()).map(Code::Module)
                }
            }
        }
    }
