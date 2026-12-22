use almide_verify::{check, Property};

fn verdicts(property: Property, rows: &[(&str, bool)]) {
    for (witness, want) in rows {
        assert_eq!(
            check(property, witness.as_bytes()),
            *want,
            "{} {witness:?} should {}",
            property.name(),
            if *want { "ACCEPT" } else { "REJECT" }
        );
    }
}

#[test]
fn ownership_checker_examples() {
    verdicts(
        Property::Ownership,
        &[
            ("iidd", true),
            ("idd", false),
            ("iid", false),
            ("id\niidd", true),
            ("id\nidd", false),
            ("id\nid", true),
            ("iadm", true),
            ("im", true),
            ("iadd", true),
            ("m", false),
            ("ir", false),
            ("iamr", false),
            ("ar", false),
            ("amar", false),
            ("i(am)r", false),
            ("isr", false),
            ("iiamdr", false),
            ("{k|a}m", true),
            ("{km|am}", true),
            ("{k|a}d", true),
            ("iud", true),
            ("i(u)m", true),
            ("{k|}m", false),
            ("kdd", false),
            ("u", false),
            ("idu", false),
            ("iubd", false),
            ("iuadd", false),
            ("iusd", false),
            ("iiudd", false),
            ("iuidd", false),
            ("i{u|}d", false),
            ("i(ub)d", false),
            ("iu", false),
            ("iard", false),
            ("ibd", true),
            ("idb", false),
            ("b", false),
            ("iabdd", true),
            ("i(di)m", true),
            ("i(i)m", false),
            ("i(d)m", false),
            ("i[di|]m", true),
            ("i[i|]m", false),
            ("i[di|d]m", false),
            ("i{i|i}dd", true),
            ("i{i|}d", false),
            ("{i|d}", false),
            ("{d|d}", false),
            ("i{i|i}dd", true),
            ("{|id}", true),
            ("{id}", false),
            ("{|id", false),
            ("{im}", false),
            ("{|im", false),
            ("{|id|}", false),
            ("i|d", false),
            ("id)", false),
            ("(id", false),
            ("[id|", false),
            ("i(id(di)m", false),
            ("{(id)|}", false),
            ("i{dx|}d", true),
            ("i{|dx}d", true),
            ("i{mx|}d", true),
            ("i{x|}d", false),
            ("i{xd|}d", false),
            ("i{dx|dx}", false),
            ("idx", false),
            ("i{t|d}", true),
            ("{it|}", true),
            ("i{|t}d", true),
            ("{dt|}", false),
            ("i{td|d}", false),
            ("it", false),
            ("i{t|t}", false),
            ("i{dx|t}", false),
            ("i{t|}", false),
            ("i{tx|}d", false),
            ("i{a{d|m}|}d", true),
            ("i{{a{d|m}|}|b}d", true),
            ("i{{dd|}|}d", false),
            ("i{{a|}|}d", false),
            ("i{{d|m}a|}d", false),
            ("i{{d|m}|a}d", false),
            ("i{{dx|}|}d", false),
            ("i{{d|d}x|}d", false),
            ("i{{(d)|}|}d", false),
            ("i{{d|}|d", false),
            ("idam", false),
            ("iiddam", false),
            ("id(ad)", false),
            ("id{ad|ad}", false),
            ("i(ad)a{d|d}d", true),
            ("amamam", true),
            ("(id)am", true),
            ("iadd", true),
            ("id", true),
            ("idd", false),
        ],
    );
}

#[test]
fn build_checker_rows() {
    verdicts(
        Property::Ownership,
        &[
            ("ID\nIIDD\n", true),
            ("IIDD\nIDD\n", false),
            ("ID\nIID\n", false),
            ("IR\nIADR\n", false),
            ("R\n", false),
            ("IARD\n", false),
            ("IIDD\n", true),
            ("IDD\n", false),
            ("I(DI)M\n", true),
            ("I(I)M\n", false),
            ("I(D)M\n", false),
            ("I[ID|]M\n", true),
            ("I[I|]M\n", false),
            ("I[ID|D]M\n", false),
            ("IBD\n", true),
            ("IDB\n", false),
            ("B\n", false),
            ("I{I|I}DD\n", true),
            ("I{I|}D\n", false),
            ("{I|D}\n", false),
            ("IDAM\n", false),
            ("AMAM\n", true),
        ],
    );
    verdicts(Property::CapsTransitive, &[("1 2|2|1;1|1|", true), ("1 2|2|1;0|0|", false)]);
    verdicts(Property::CallModes, &[("0 1;1|1 1", true), ("0|0 1", false), ("0|5 0", false)]);
}

#[test]
fn subset_checker_examples() {
    for property in [Property::Names, Property::Caps] {
        verdicts(
            property,
            &[
                ("1 2 3|1 3", true),
                ("1 2|1 5", false),
                ("0 1|0", true),
                ("1 2|0", false),
                ("3 1 2|1 3", true),
                ("  7  8 |9", false),
                ("  7  8 |8 7", true),
                ("|", true),
                ("", true),
            ],
        );
    }
}

#[test]
fn capability_reach_examples() {
    verdicts(Property::CapsTransitive, &[("1 2|2|1;1|1|", true), ("1 2|2|1;0|0|", false)]);
}

#[test]
fn call_modes_examples() {
    verdicts(
        Property::CallModes,
        &[
            ("0 1;1|1 1", true),
            ("0|0 1", false),
            ("0 0|0 0", false),
            ("0|5 0", false),
            ("7|0 7", false),
            ("0 0;|", true),
        ],
    );
}

#[test]
fn bounds_examples() {
    verdicts(
        Property::Bounds,
        &[
            ("c0 a0 c1 a1 w0 w1", true),
            ("L{ s0 c0 a0 } ; B{ c3 | c3 a3 } a3", true),
            ("c0 s0 a0", false),
            ("c0 ; a0", false),
            ("B{ c0 | } a0", false),
            ("c0 a0 x", false),
            ("c a0", false),
            ("L{ c0 a0", false),
            ("c0 a0 }", false),
            ("c007 a7", true),
            ("c0a0", true),
            ("", true),
            (";", true),
            ("L {c0}", false),
            ("c0 | a0", false),
            ("c0 a0 c1 a1 w0 w1 s0 s1;c0 a0 c1 a1", true),
            ("a0", false),
            ("c0 a0 s0 a0", false),
            ("w0 w1 c2 a2", false),
            ("c0 a0;e0 a0;e0 a0 c1 a1", true),
            ("L{ e0 a0 s0 }", true),
            ("a0 e0", false),
            ("L{ e0 s0 a0 }", false),
            ("e0 L{ a0 s0 }", false),
            ("e1 a0", false),
            ("e a0", false),
        ],
    );
}

#[test]
fn init_examples() {
    verdicts(
        Property::Init,
        &[
            ("h12 w8 n2 r0 s0 s1 ; h12w4n1r3s0", true),
            ("h12 w8 n3 r0 s0 s1 s2", true),
            ("", true),
            ("h12 w8 n0 r0", true),
            ("h12 w8 n3 r0 s0 s2", false),
            ("h12 w8 n2 r0 s0 s1 s2", false),
            ("h12 w0 n0 r0", false),
            ("h12 w8 n1 r0 s0 x", false),
            ("h12 n1 w8 r0 s0", false),
            ("h12 w8 n1 r0 s", false),
            ("h0 w8 n0 r0", false),
            ("h 12 w8 n0 r0", false),
            ("h12 w8 n1 r0 s0 ;", true),
            ("h012 w8 n01 r0 s000", true),
            (";", false),
            ("h12 w8 v4 r0 f4 t8", true),
            ("h12 w8 v4 r0 f4 t8 ; h12 w8 n1 r0 s0", true),
            ("h12 w8 v4 r0 f5 t8", false),
            ("h12 w8 v4 r0 f4 t16", false),
            ("h12 w8 v4 r0 f4 t8 s0", false),
            ("h12 w8 v4 r0 f4", false),
        ],
    );
}

#[test]
fn fields_examples() {
    verdicts(
        Property::Fields,
        &[
            ("L4 c0 n1 z16 o0 w8 o8 w4 ; k4 c0 s0 s1 ; a4 c0 f1", true),
            ("L6 c0 n2 z8 o0 w4 ; L6 c1 n2 z16 o0 w4 o8 w8 ; k6 c1 s0 s1 ; t6 ; a6 c1 f1", true),
            ("", true),
            ("L4 c0 n1 z16 o0 w8 o8 w4 ; k4 c0 s0", false),
            ("L4 c0 n1 z12 o0 w8 o8 w8", false),
            ("L4 c0 n1 z16 o0 w8 o8 w4 ; a4 c0 f2", false),
            ("L4 c0 n1 z16 o0 w8 o8 w4 ; a5 c0 f0", false),
            ("L6 c0 n1 z8 o0 w8 ; t6", false),
            ("L4 c1 n1 z8", false),
            ("L4 c0 n1 z8 o0 w8 ; L4 c0 n1 z16 o0 w8", false),
            ("L4 c0 n1 z8 o0", false),
            ("a4 c0 f0 x", false),
            ("k4 s0", false),
            (";", false),
        ],
    );
}

#[test]
fn helper_sig_examples() {
    verdicts(
        Property::RcSig,
        &[
            ("1 1|{mx|}d\nm", true),
            ("0 1|{mx|}d\nm", false),
            ("1|", false),
            ("0|", true),
            ("1|{d|}", false),
            ("0|\nim", true),
            ("0|\ni", false),
            ("0|s", true),
            ("2|d", false),
            ("1 1|d", false),
        ],
    );
}

#[test]
fn native_calls_examples() {
    verdicts(
        Property::NativeCalls,
        &[
            ("|1 1|0\niM\nid#1||\nm", true),
            ("|1 0|\nid\nid#0||\nam", true),
            ("|1 1|0\nid\nid#1||\nm", false),
            ("|1 0|0\niM\nid#0||\nam", false),
            ("|1 0|\nid\nid#1||\nm", false),
            ("|1 1|0\niMb\nid#1||\nm", false),
            ("|1 1|0\niM\nid#1||\n", false),
            ("|1 1|0\niM\nid#1||\ndam", false),
            ("|5 0|\nid", false),
            ("||| 0\nid", true),
            ("||| 29\nid", true),
            ("||| 30 31\nid", true),
            ("||| 32 33 34 35 36 37\nid", true),
            ("||| 38\nid", true),
            ("||| 39\nid", true),
            ("||| 40 45 51\nid", true),
            ("||| 52 78 123\nid", true),
            ("||| 125\nid", false),
        ],
    );
}
