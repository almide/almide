use super::paths::{self, Ev};
use super::DECLINE_PREFIX;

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

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Cert::Text(s) => Some(s),
            Cert::Log(..) => None,
        }
    }
}

pub(super) fn render_log(log: &[Ev], objects: u32) -> String {
    match paths::render(log, objects) {
        Ok(s) => s,
        Err(r) => format!("{DECLINE_PREFIX}{r}\n"),
    }
}
