//! A collected certificate of the witness sink (split from witness.rs for
//! the file budget).

use super::paths::{self, Ev};
use super::DECLINE_PREFIX;

/// A collected certificate: its text, or an armed recorder's event log,
/// rendered when it is read. `emit_program` emits in up to three passes and
/// ships one; the build gate reads the shipped pass only, so the other
/// passes' path walks were rendered for nothing. The log is the recorder's
/// own, moved in when its frame closed, and [`paths::render`] is a pure
/// function of it: a frame reads back the bytes it would have rendered at
/// push time.
pub(crate) enum Cert {
    Text(String),
    Log(Vec<Ev>, u32),
}

impl Cert {
    pub(crate) fn render(self) -> String {
        match self {
            Cert::Text(s) => s,
            Cert::Log(log, objects) => render_log(&log, objects),
        }
    }

    /// A marker's text (markers are never logs).
    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Cert::Text(s) => Some(s),
            Cert::Log(..) => None,
        }
    }
}

/// The path rendering of a settled, unpoisoned, undeclined frame.
pub(super) fn render_log(log: &[Ev], objects: u32) -> String {
    match paths::render(log, objects) {
        Ok(s) => s,
        Err(r) => format!("{DECLINE_PREFIX}{r}\n"),
    }
}
