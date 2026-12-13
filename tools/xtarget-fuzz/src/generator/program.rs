use crate::rng::SplitMix64;

use super::sig_type::SigType;
use super::term::{
    gen_expr, gen_final_call, gen_focus_call, Builder, ScopeVar, MAX_GOAL_DEPTH, START_FUEL,
};
use super::types::{render_print, GenType};
use super::{Generated, Origin, Signature};

const MIN_BINDINGS: i64 = 2;
const MAX_BINDINGS: i64 = 6;

const GOAL_TYPE_WEIGHTS: &[(GoalKind, u32)] = &[
    (GoalKind::String, 10),
    (GoalKind::Float, 8),
    (GoalKind::Int, 7),
    (GoalKind::Bool, 4),
    (GoalKind::List, 6),
    (GoalKind::Option, 4),
    (GoalKind::Result, 4),
    (GoalKind::Tuple, 3),
    (GoalKind::Map, 3),
];

#[derive(Debug, Clone, Copy)]
enum GoalKind {
    Int,
    Float,
    String,
    Bool,
    List,
    Option,
    Result,
    Tuple,
    Map,
}

const ELEM_CHOICES: &[GenType] = &[GenType::Int, GenType::String, GenType::Bool, GenType::Float];

fn pick_goal(rng: &mut SplitMix64) -> GenType {
    let weights: Vec<u32> = GOAL_TYPE_WEIGHTS.iter().map(|(_, w)| *w).collect();
    let kind = GOAL_TYPE_WEIGHTS[rng.pick_weighted(&weights)].0;

    let goal = match kind {
        GoalKind::Int => GenType::Int,
        GoalKind::Float => GenType::Float,
        GoalKind::String => GenType::String,
        GoalKind::Bool => GenType::Bool,
        GoalKind::List => GenType::List(Box::new(pick_elem(rng))),
        GoalKind::Option => GenType::Option(Box::new(pick_elem(rng))),
        GoalKind::Result => GenType::Result(Box::new(pick_elem(rng))),
        GoalKind::Tuple => GenType::Tuple2(Box::new(pick_elem(rng)), Box::new(pick_elem(rng))),
        GoalKind::Map => GenType::Map(Box::new(pick_elem(rng))),
    };
    debug_assert!(
        goal.depth() <= MAX_GOAL_DEPTH,
        "synthesized goal type exceeded MAX_GOAL_DEPTH"
    );
    debug_assert!(
        goal.is_observable(),
        "synthesized goal type is not observable"
    );
    goal
}

fn pick_elem(rng: &mut SplitMix64) -> GenType {
    ELEM_CHOICES[rng.below(ELEM_CHOICES.len() as u32) as usize].clone()
}

/// Synthesize one complete program from the current RNG state.
#[cfg(test)]
pub fn synthesize(rng: &mut SplitMix64, catalogue: &[Signature]) -> Generated {
    synthesize_focused(rng, catalogue, None)
}

/// [`synthesize`], and with `focus` (a catalogue index) the first binding is a
/// direct call of that function; the bindings after it may consume it.
pub fn synthesize_focused(
    rng: &mut SplitMix64,
    catalogue: &[Signature],
    focus: Option<usize>,
) -> Generated {
    let n_bindings = rng.in_range(MIN_BINDINGS, MAX_BINDINGS) as usize;

    let mut builder = Builder {
        rng,
        catalogue,
        scope: Vec::new(),
        stmts: Vec::new(),
        fuel: 0,
        fresh: 0,
        effect: false,
    };

    let mut observables: Vec<(String, GenType)> = Vec::new();

    let mut last = None;
    if let Some(idx) = focus.filter(|i| catalogue[*i].ret == SigType::Never) {
        builder.fuel = START_FUEL;
        last = gen_final_call(&mut builder, idx);
    } else if let Some(idx) = focus {
        builder.fuel = START_FUEL;
        match gen_focus_call(&mut builder, idx) {
            Some((call, GenType::Unit)) => {
                if call != "()" {
                    builder.stmts.push(call)
                }
            }
            Some((call, ty)) => {
                let name = format!("r{}", builder.fresh);
                builder.fresh += 1;
                builder
                    .stmts
                    .push(format!("let {name}: {} = {call}", ty.render()));
                builder.scope.push(ScopeVar {
                    name: name.clone(),
                    ty: ty.clone(),
                });
                observables.push((name, ty));
            }
            None => {}
        }
    }

    for _ in 0..n_bindings {
        let goal = pick_goal(builder.rng);
        builder.fuel = START_FUEL;
        let value_src = gen_expr(&mut builder, &goal);

        let name = format!("r{}", builder.fresh);
        builder.fresh += 1;
        builder
            .stmts
            .push(format!("let {name}: {} = {value_src}", goal.render()));
        builder.scope.push(ScopeVar {
            name: name.clone(),
            ty: goal.clone(),
        });
        observables.push((name, goal));
    }

    let mut body = builder.stmts.clone();
    for (name, ty) in &observables {
        body.push(render_print(name, ty));
    }
    body.extend(last);

    let effect = builder.effect || observables.iter().any(|(_, t)| t.observe_calls_effect());
    let source = render_main(&body, effect);

    Generated::plain(source, Origin::Synthesis)
}

fn render_main(body: &[String], effect: bool) -> String {
    let mut main = String::from(if effect {
        "effect fn main() -> Unit = {\n"
    } else {
        "fn main() -> Unit = {\n"
    });
    for line in body {
        main.push_str("  ");
        main.push_str(line);
        main.push('\n');
    }
    main.push_str("}\n");
    let imports = super::catalogue::imports_for(&main);
    format!("// generated by xtarget-fuzz (type-directed synthesis)\n{imports}{main}")
}
