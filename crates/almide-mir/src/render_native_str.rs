pub(crate) fn almide_string_alias() -> String {
    format!(
        "// ADR-0013: the shared string buffer. ADR-0037: the shared list block.\n\
         #[allow(dead_code, unused_imports, unused_macros)]\npub mod almide_str_block {{\n{}\n{}\n}}\n\
         pub use almide_str_block::AlmideStr;\npub use almide_str_block::almide_str_mark_reachable;\npub type AlmideString = AlmideStr;\n\
         {}",
        almide_str::SOURCE,
        almide_str::LIST_SOURCE,
        almide_list_alias()
    )
}

pub(crate) fn almide_list_alias() -> String {
    format!("pub use almide_str_block::{{AlmideList, AlmideToList, AlmideListElem, AlmideListFill, AlmideListFillZeroed, AlmideZeroValid}};\n{}", almide_list_macro())
}

pub(crate) fn almide_list_macro() -> &'static str {
    "#[allow(unused_macros)]\nmacro_rules! almide_list {\n    \
     () => { AlmideList::new() };\n    \
     ($x:expr; $n:expr) => { (&&AlmideListElem::new($x)).almide_list_fill($n) };\n    \
     ($($x:expr),+ $(,)?) => { AlmideList::from([$($x),+]) };\n}\n\n"
}
