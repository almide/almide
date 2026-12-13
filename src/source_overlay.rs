use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Debug)]
struct Overlay {
    target: PathBuf,
    text: String,
}

fn slot() -> &'static RwLock<Option<Overlay>> {
    static SLOT: OnceLock<RwLock<Option<Overlay>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(None))
}

/// Arm the overlay a parent `almide survive` handed this child process as
/// `--survive-overlay PATH --survive-overlay-text FILE` (#4129: an argument,
/// never the environment, so only the process that spawned the run can make it
/// compile other text than the disk file).
///
/// Unreadable text is a broken hand-off, and reading the disk file instead
/// would silently judge the wrong program — so it aborts rather than guessing.
pub fn arm_from_args(target: &str, text_path: &str) {
    let text = std::fs::read_to_string(text_path).unwrap_or_else(|e| {
        crate::err(&format!("--survive-overlay-text: cannot read {}: {}", text_path, e));
        std::process::exit(2);
    });
    set(Path::new(target), text);
}

/// The canonical spelling of `path`; the lexical absolute path when the file
/// does not exist (a canonicalize failure must not make two spellings of one
/// file compare unequal when they are lexically the same).
pub fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf())
        }
    })
}

/// Arm the overlay in this process: reads of `target` return `text`.
pub fn set(target: &Path, text: String) {
    let mut g = slot().write().unwrap_or_else(|e| e.into_inner());
    *g = Some(Overlay { target: canonical(target), text });
}

/// Disarm the overlay in this process.
pub fn clear() {
    let mut g = slot().write().unwrap_or_else(|e| e.into_inner());
    *g = None;
}

/// The overlaid text for `path`, when the overlay is armed on exactly it.
pub fn overlaid(path: &Path) -> Option<String> {
    let g = slot().read().unwrap_or_else(|e| e.into_inner());
    let ov = g.as_ref()?;
    (canonical(path) == ov.target).then(|| ov.text.clone())
}

/// Is the overlay armed in this process? A child process that does not take
/// it over must not compile the files it would change (#4441).
pub fn is_armed() -> bool {
    slot().read().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// `std::fs::read_to_string`, overlay-aware. THE read path for `.almd` source.
pub fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
    let path = path.as_ref();
    match overlaid(path) {
        Some(text) => Ok(text),
        None => std::fs::read_to_string(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_replaces_exactly_its_target_and_clears() {
        let dir = std::env::temp_dir().join(format!("almide-overlay-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.almd");
        let b = dir.join("b.almd");
        std::fs::write(&a, "disk a").unwrap();
        std::fs::write(&b, "disk b").unwrap();
        set(&a, "proposed a".to_string());
        let dotted = dir.join(".").join("a.almd");
        assert_eq!(read_to_string(&dotted).unwrap(), "proposed a");
        assert_eq!(read_to_string(&b).unwrap(), "disk b");
        clear();
        assert_eq!(read_to_string(&a).unwrap(), "disk a");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "disk a");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
