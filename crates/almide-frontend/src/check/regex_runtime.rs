#![allow(dead_code, unused, clippy::all, clippy::pedantic)]

pub(crate) type AlmideString = String;
pub(crate) use almide_str::{almide_list, AlmideList, AlmideToList};

pub(crate) trait IntoAlmide<T> {
    fn into_almide(self) -> T;
}

impl<T> IntoAlmide<T> for T {
    fn into_almide(self) -> T {
        self
    }
}

fn almide_abort(msg: impl std::fmt::Display) -> ! {
    panic!("{msg}")
}

include!("../generated/regex_rt.rs");

pub(crate) fn check(pat: &str) -> Option<String> {
    rx_check(pat)
}
