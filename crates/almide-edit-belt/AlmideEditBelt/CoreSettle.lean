import AlmideEditBelt.CoreText

namespace AlmideCore

def solve : Ty → Ty → Nat → Option Ty
  | .tv i, t, j => if i = j then some t else none
  | .opt a, .opt b, j | .res a, .res b, j | .list a, .list b, j | .set a, .set b, j => solve a b j
  | .pair a b, .pair c d, j | .fn a b, .fn c d, j | .dict a b, .dict c d, j => (solve a c j).or (solve b d j)
  | .data _ a b, .data _ c d, j => (solve a c j).or (solve b d j)
  | .fn2 a b c, .fn2 d e f, j => ((solve a d j).or (solve b e j)).or (solve c f j)
  | _, _, _ => none

def retyped (s : Ty) : Expr → Expr
  | .cons a b => .cons a (retyped s b)
  | .nil _ => .nil s
  | e => e

def callees (W : World) (f : Nat) (e : Expr) : Nat :=
  match W.fns[f]? with
  | some g =>
    match g.firstErrorOf with
    | some k => if ((W.fns[k]?.map (·.takes e)).getD false) then k else f
    | none => if g.takes e then f else ((List.range W.fns.length).find? fun j => (W.fns[j]?.bind (·.firstErrorOf)) = some f).getD f
  | none => f

def settledHof (o : Hof) (e f : Expr) : Expr :=
  if f.isTry then .tryHof o e f
  else match o with
    | .map => .map e f
    | .filter => .filter e f
    | .vals => .mapVals e f
    | .sift => .sift e f

mutual
partial def Expr.settle (W : World) (S : Scope) (Γ : Ctx) (e : Expr) : Expr :=
  let go := Expr.settle W S Γ
  let ty := check W S Γ
  match e with
  | .op o a b => .op o (go a) (go b)
  | .un o e => .un o (go e)
  | .and a b => .and (go a) (go b)
  | .or a b => .or (go a) (go b)
  | .ite c a b => .ite (go c) (go a) (go b)
  | .letE mu ann e b =>
    let e := go e
    let t := (ann.or (ty e)).getD .unit
    .letE mu ann e (b.settle W S (⟨if mu then .cell else .fixed, t⟩ :: Γ))
  | .assign i e b => .assign i (go e) (go b)
  | .each xs i e b =>
    let xs := go xs
    let a := match ty xs with | some (.list a) => a | _ => .unit
    .each xs i (e.settle W S (⟨.fixed, a⟩ :: Γ)) (go b)
  | .some e => .some (go e)
  | .ok e => .ok (go e)
  | .err t e => .err t (go e)
  | .pair a b => .pair (go a) (go b)
  | .fst e => .fst (go e)
  | .snd e => .snd (go e)
  | .matchE e arms =>
    let e := go e
    .matchE e (arms.settle W S Γ ((ty e).getD .unit))
  | .orElse e d => .orElse (go e) (go d)
  | .prop e | .propOpt _ e =>
    let toRes := match S.ret with | some (.opt _) => false | _ => true
    let e := go e
    match ty e with
    | some (.opt _) => .propOpt toRes e
    | _ => .prop e
  | .scope lift b =>
    let S := { S with ret := some (.res .unit) }
    let b := b.settle W S (captured Γ)
    .scope (((check W S (captured Γ) b).map (!·.isRes)).getD lift) b
  | .call f ts e =>
    let e := go e
    let f := callees W f e
    match W.fns[f]?, ty e with
    | some g, some t =>
      let p := payload g.params
      if p.sub (inst ts) = t then .call f ts e
      else .call f ((List.range g.vars).map fun j => (solve p t j).getD (ts.getD j .unit)) e
    | _, _ => .call f ts e
  | .cons a b =>
    let e := Expr.cons (go a) (go b)
    match ty e, e with
    | none, .cons a b => match ty a with
      | some s => let e := Expr.cons a (retyped s b); if (ty e).isSome then e else .cons a b
      | none => e
    | _, e => e
  | .len e => .len (go e)
  | .get e i => .get (go e) (go i)
  | .map e f => settledHof .map (go e) (go f)
  | .filter e f => settledHof .filter (go e) (go f)
  | .mapVals e f => settledHof .vals (go e) (go f)
  | .sift e f => settledHof .sift (go e) (go f)
  | .tryHof o e f => settledHof o (go e) (go f)
  | .data k c a b e =>
    let e := go e
    match (W.decls[k]?.bind (·.cases[c]?)).map payload, ty e with
    | some p, some t =>
      if p.sub (args a b) = t then .data k c a b e
      else .data k c ((solve p t 0).getD a) ((solve p t 1).getD b) e
    | _, _ => .data k c a b e
  | .field e i n => .field (go e) i n
  | .meth p m e => .meth p m (go e)
  | .update e i n v => .update (go e) i n (go v)
  | .lam a (.scope lift b) =>
    if b.bangs then .lam a ((Expr.scope lift b).settle W { S with ret := none } (⟨.fixed, a⟩ :: captured Γ))
    else .lam a (b.settle W { S with ret := none } (⟨.fixed, a⟩ :: captured Γ))
  | .lam a b =>
    let b := if b.bangs then Expr.scope true b else b
    .lam a (b.settle W { S with ret := none } (⟨.fixed, a⟩ :: captured Γ))
  | .app f e => .app (go f) (go e)
  | .lam2 a c b =>
    let b := match b with
      | .scope _ d => if d.bangs then b else d
      | _ => if b.bangs then Expr.scope true b else b
    .lam2 a c (b.settle W { S with ret := none } (⟨.fixed, c⟩ :: ⟨.fixed, a⟩ :: captured Γ))
  | .app2 f x y => .app2 (go f) (go x) (go y)
  | .fold xs z f | .tryFold xs z f =>
    let f := go f
    if f.isTry then .tryFold (go xs) (go z) f else .fold (go xs) (go z) f
  | e => e
partial def Arms.settle (W : World) (S : Scope) (Γ : Ctx) (s : Ty) : Arms → Arms
  | .nil => .nil
  | .cons p e rest =>
    let bs := (patTy W p s).getD (List.replicate p.binders .unit)
    .cons p (e.settle W S (fixed bs ++ Γ)) (rest.settle W S Γ s)
end

def World.least (W : World) : World :=
  let ok (fns : List Fn) : Bool := fns.all (fnOk { W with fns := fns })
  let drops := W.fns.zipIdx.flatMap fun (g, f) => (List.range g.vars).flatMap fun i => [(f, i, true), (f, i, false)]
  let drop (fns : List Fn) (f i : Nat) (equality : Bool) : List Fn :=
    let g := fns.getD f default
    let next := fns.set f (if equality then { g with eq := g.eq.set i false } else { g with key := g.key.set i false })
    if ok next then next else fns
  if ok W.fns then { W with fns := drops.foldl (fun fns (f, i, equality) => drop fns f i equality) W.fns } else W

def flagSets (n : Nat) : List (List Bool) :=
  (List.range n).foldl (fun sets _ => sets.map (false :: ·) ++ sets.map (true :: ·)) [[]]

def World.boundsOf (W : World) (k : Nat) : World :=
  match W.fns[k]? with
  | some g =>
    if g.firstErrorOf.isSome || fnOk W g then W
    else
      let has (flags old : List Bool) : Bool := (flags.zip old).all fun (f, o) => f || !o
      let wider := (flagSets (2 * g.vars)).filterMap fun flags =>
        let (eq, key) := (flags.take g.vars, flags.drop g.vars)
        if has eq g.eq && has key g.key then some { g with eq := eq ++ g.eq.drop g.vars, key := key ++ g.key.drop g.vars } else none
      let sorted := wider.mergeSort fun g h => (g.eq ++ g.key).count true ≤ (h.eq ++ h.key).count true
      (sorted.findSome? fun g =>
        let next := ({ W with fns := W.fns.set k g } : World).copied
        if fnOk next g then some next else none).getD W
  | none => W

def World.bounded (W : World) : World :=
  if W.fns.all (fnOk W) then W
  else
    let bare : World := { W with fns := W.fns.map fun g =>
      { g with eq := List.replicate g.vars false ++ g.eq.drop g.vars, key := List.replicate g.vars false ++ g.key.drop g.vars } }
    let n := bare.fns.length
    let next := (List.range (4 * n)).foldl (fun W _ => (List.range n).foldl World.boundsOf W) bare.copied
    if next.fns.all (fnOk next) then next else W

def World.settleBodies (W : World) : World :=
  ({ W with fns := W.fns.map fun g =>
      if g.firstErrorOf.isSome then g else { g with body := g.body.settle W ⟨some g.ret, g.eq, g.key, g.protos⟩ (fixed g.params) } } : World).withFirstErrors

def World.settle (W : World) : World :=
  W.withFirstErrors.settleBodies.settleBodies.bounded.copied

def Prog.settle (p : Prog) : Prog :=
  let W := p.world.settle
  { p with world := W, main := p.main.settle W ⟨some p.ret, [], [], []⟩ [] }

end AlmideCore
