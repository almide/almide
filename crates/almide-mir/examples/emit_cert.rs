use almide_mir::{
    certificate::{
        call_modes_witness, cap_witness_string, name_witness_string, ownership_certificate,
    },
    CallArg, Capability, Init, IntOp, MirFunction, MirParam, Op, PrimKind, Repr, RtFn, ValueId,
    PLACEHOLDER_LAYOUT,
};
use std::collections::BTreeMap;

fn heap() -> Repr {
    Repr::Ptr {
        layout: PLACEHOLDER_LAYOUT,
    }
}

fn handle_load_at(obj: ValueId) -> Vec<Op> {
    let (h, off, addr, p) = (ValueId(2), ValueId(3), ValueId(4), ValueId(5));
    vec![
        Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![obj] },
        Op::ConstInt { dst: off, value: 12 },
        Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off },
        Op::Prim { kind: PrimKind::LoadHandle, dst: Some(p), args: vec![addr] },
    ]
}

fn scenario(which: &str) -> MirFunction {
    let (a, b) = (ValueId(0), ValueId(1));
    match which {
        "balanced" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc {
                    dst: a,
                    repr: heap(),
                    init: Init::Opaque,
                },
                Op::Dup { dst: b, src: a },
                Op::Drop { v: a },
                Op::Drop { v: b },
            ],
            ..Default::default()
        },
        "leak" => MirFunction {
            name: "f".into(),
            ops: vec![Op::Alloc {
                dst: a,
                repr: heap(),
                init: Init::Opaque,
            }],
            ..Default::default()
        },
        "dangling" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc {
                    dst: a,
                    repr: heap(),
                    init: Init::Opaque,
                },
                Op::Drop { v: a },
                Op::Drop { v: ValueId(9) },
            ],
            ..Default::default()
        },
        "sandboxed" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc {
                    dst: a,
                    repr: heap(),
                    init: Init::Str("hi".into()),
                },
                Op::Call {
                    dst: None,
                    func: RtFn::PrintStr,
                    args: vec![CallArg::Handle(a)],
                    result: None,
                },
                Op::Drop { v: a },
            ],
            declared_caps: vec![Capability::Stdout],
            ..Default::default()
        },
        "undeclared" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc {
                    dst: a,
                    repr: heap(),
                    init: Init::Str("hi".into()),
                },
                Op::Call {
                    dst: None,
                    func: RtFn::PrintStr,
                    args: vec![CallArg::Handle(a)],
                    result: None,
                },
                Op::Drop { v: a },
            ],
            declared_caps: vec![],
            ..Default::default()
        },
        "branch-agree" => {
            let (x, y, c) = (ValueId(0), ValueId(1), ValueId(3));
            MirFunction {
                name: "f".into(),
                ops: vec![
                    Op::Alloc {
                        dst: x,
                        repr: heap(),
                        init: Init::Opaque,
                    },
                    Op::Dup { dst: y, src: x },
                    Op::Const { dst: c },
                    Op::IfThen { cond: c, dst: None },
                    Op::Drop { v: y },
                    Op::Else { val: None },
                    Op::Drop { v: y },
                    Op::EndIf { val: None },
                    Op::Drop { v: x },
                ],
                ..Default::default()
            }
        }
        "branch-mismatch" => {
            let (x, y, c) = (ValueId(0), ValueId(1), ValueId(2));
            MirFunction {
                name: "f".into(),
                ops: vec![
                    Op::Alloc {
                        dst: x,
                        repr: heap(),
                        init: Init::Opaque,
                    },
                    Op::Const { dst: c },
                    Op::IfThen { cond: c, dst: None },
                    Op::Dup { dst: y, src: x },
                    Op::Else { val: None },
                    Op::EndIf { val: None },
                    Op::Drop { v: x },
                ],
                ..Default::default()
            }
        }
        "borrow-live" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc {
                    dst: a,
                    repr: heap(),
                    init: Init::Opaque,
                },
                Op::MakeUnique { v: a },
                Op::Drop { v: a },
            ],
            ..Default::default()
        },
        "alias-after-free" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc {
                    dst: a,
                    repr: heap(),
                    init: Init::Opaque,
                },
                Op::Drop { v: a },
                Op::Dup { dst: b, src: a },
                Op::Consume { v: b },
            ],
            ..Default::default()
        },
        "loadhandle-live" => {
            let mut ops = vec![Op::Alloc { dst: a, repr: heap(), init: Init::Opaque }];
            ops.extend(handle_load_at(a));
            ops.push(Op::Drop { v: a });
            MirFunction { name: "f".into(), ops, ..Default::default() }
        }
        "loadhandle-after-free" => {
            let mut ops = vec![Op::Alloc { dst: a, repr: heap(), init: Init::Opaque }];
            ops.extend(handle_load_at(a));
            ops.push(Op::Drop { v: a });
            ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(ValueId(6)), args: vec![ValueId(4)] });
            MirFunction { name: "f".into(), ops, ..Default::default() }
        }
        "callarg-after-free" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc { dst: a, repr: heap(), init: Init::Str("hi".into()) },
                Op::Drop { v: a },
                Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(a)], result: None },
            ],
            declared_caps: vec![Capability::Stdout],
            ..Default::default()
        },
        "borrow-uaf" => MirFunction {
            name: "f".into(),
            ops: vec![
                Op::Alloc {
                    dst: a,
                    repr: heap(),
                    init: Init::Opaque,
                },
                Op::Drop { v: a },
                Op::MakeUnique { v: a },
            ],
            ..Default::default()
        },
        "branch-ret" => {
            let (x, c) = (ValueId(0), ValueId(2));
            MirFunction {
                name: "f".into(),
                ops: vec![
                    Op::Alloc {
                        dst: x,
                        repr: heap(),
                        init: Init::Opaque,
                    },
                    Op::Const { dst: c },
                    Op::IfThen { cond: c, dst: None },
                    Op::Drop { v: x },
                    Op::Return { val: Some(c) },
                    Op::Else { val: None },
                    Op::EndIf { val: None },
                    Op::Drop { v: x },
                ],
                ret: Some(c),
                ..Default::default()
            }
        }
        "branch-ret-leak" => {
            let (x, c) = (ValueId(0), ValueId(2));
            MirFunction {
                name: "f".into(),
                ops: vec![
                    Op::Alloc {
                        dst: x,
                        repr: heap(),
                        init: Init::Opaque,
                    },
                    Op::Const { dst: c },
                    Op::IfThen { cond: c, dst: None },
                    Op::Return { val: Some(c) },
                    Op::Else { val: None },
                    Op::EndIf { val: None },
                    Op::Drop { v: x },
                ],
                ret: Some(c),
                ..Default::default()
            }
        }
        other => {
            eprintln!(
                "unknown scenario: {other} \
                 (try: balanced | leak | dangling | sandboxed | undeclared | \
                 branch-agree | branch-mismatch | borrow-live | borrow-uaf | alias-after-free | \
                 loadhandle-live | loadhandle-after-free | callarg-after-free | \
                 branch-ret | branch-ret-leak)"
            );
            std::process::exit(2);
        }
    }
}

fn modes_scenario(which: &str) -> BTreeMap<String, MirFunction> {
    let (a, p) = (ValueId(0), ValueId(1));
    let mut program = BTreeMap::new();
    match which {
        "closure-agree" | "closure-unknowable" => {
            let lam = MirFunction {
                name: "lam".into(),
                params: vec![MirParam {
                    value: p,
                    repr: Repr::Scalar {
                        width: almide_mir::ScalarWidth::Double,
                    },
                }],
                ..Default::default()
            };
            let (fr, t) = (ValueId(2), ValueId(3));
            let call = if which == "closure-agree" {
                Op::CallIndirect {
                    dst: None,
                    table_idx: t,
                    args: vec![CallArg::Imm(5)],
                    result: None,
                }
            } else {
                Op::CallIndirect {
                    dst: None,
                    table_idx: t,
                    args: vec![CallArg::Handle(a)],
                    result: None,
                }
            };
            let main = MirFunction {
                name: "main".into(),
                ops: vec![
                    Op::Alloc {
                        dst: a,
                        repr: heap(),
                        init: Init::Opaque,
                    },
                    Op::FuncRef {
                        dst: fr,
                        name: "lam".into(),
                    },
                    call,
                    Op::Drop { v: a },
                ],
                ..Default::default()
            };
            program.insert(lam.name.clone(), lam);
            program.insert(main.name.clone(), main);
        }
        _ => {
            let beep_params = if which == "modes-agree" {
                vec![MirParam {
                    value: p,
                    repr: heap(),
                }]
            } else {
                vec![]
            };
            let beep = MirFunction {
                name: "beep".into(),
                params: beep_params,
                ..Default::default()
            };
            let main = MirFunction {
                name: "main".into(),
                ops: vec![
                    Op::Alloc {
                        dst: a,
                        repr: heap(),
                        init: Init::Opaque,
                    },
                    Op::CallFn {
                        dst: None,
                        name: "beep".into(),
                        args: vec![CallArg::Handle(a)],
                        result: None,
                    },
                    Op::Drop { v: a },
                ],
                ..Default::default()
            };
            program.insert(beep.name.clone(), beep);
            program.insert(main.name.clone(), main);
        }
    }
    program
}

fn main() {
    let which = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "balanced".to_string());
    let property = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "ownership".to_string());
    if property == "modes" {
        print!(
            "{}",
            call_modes_witness(&modes_scenario(&which), &|_: &str| false)
        );
        return;
    }
    let f = scenario(&which);
    match property.as_str() {
        "ownership" => print!("{}", ownership_certificate(&f)),
        "names" => print!("{}", name_witness_string(&f)),
        "caps" => print!("{}", cap_witness_string(&f)),
        other => {
            eprintln!("unknown property: {other} (try: ownership | names | caps | modes)");
            std::process::exit(2);
        }
    }
}
