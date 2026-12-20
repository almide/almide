import AlmideEditBelt.CoreSettle

namespace AlmideCore

structure Gen where
  seed : Nat
  slips : Nat
  mark : String := "-"
  again : Nat := 0

abbrev G := StateM Gen

def below (n : Nat) : G Nat := do
  let g ← get
  let next := (g.seed * 6364136223846793005 + 1442695040888963407) % 18446744073709551616
  set { g with seed := next }
  return (next / 4294967296) % (max n 1)

def pick [Inhabited α] (xs : List α) : G α := do return xs.getD (← below xs.length) default

def slip (mark : String) (chance : Nat) : G Bool := do
  if (← get).slips = 0 then return false
  if (← below chance) = 0 then
    modify fun g => { g with slips := g.slips - 1, mark := mark }
    return true
  return false

partial def Ty.formed (ds : List Decl) (S : Scope) : Ty → Bool
  | .opt t | .res t | .list t => t.formed ds S
  | .pair a b | .fn a b => a.formed ds S && b.formed ds S
  | .fn2 a b c => a.formed ds S && b.formed ds S && c.formed ds S
  | .dict k v => k.keyOk ds S && k.formed ds S && v.formed ds S
  | .set k => k.keyOk ds S && k.formed ds S
  | .data k a b =>
    a.formed ds S && b.formed ds S && ((ds[k]?.map (·.cases)).getD []).all (·.all fun t => match t with
      | .data j _ _ | .list (.data j _ _) | .opt (.data j _ _) => j = k || (t.sub (args a b)).formed ds S
      | t => (t.sub (args a b)).formed ds S)
  | _ => true

def dataOf (ds : List Decl) (S : Scope) (k : Nat) (a b : Ty) : Ty :=
  let t : Ty := match (ds[k]?.map (·.vars)).getD 0 with
    | 0 => .data k .unit .unit
    | 1 => .data k a .unit
    | _ => .data k a b
  if t.formed ds S then t else match (ds[k]?.map (·.vars)).getD 0 with
    | 1 => .data k .int .unit
    | _ => .data k .int .int

partial def Ty.norm (ds : List Decl) : Ty → Ty
  | .opt a => .opt (a.norm ds)
  | .res a => .res (a.norm ds)
  | .list a => .list (a.norm ds)
  | .set a => .set (a.norm ds)
  | .pair a b => .pair (a.norm ds) (b.norm ds)
  | .fn a b => .fn (a.norm ds) (b.norm ds)
  | .dict a b => .dict (a.norm ds) (b.norm ds)
  | .fn2 a b c => .fn2 (a.norm ds) (b.norm ds) (c.norm ds)
  | .data k a b =>
    let n := (ds[k]?.map (·.vars)).getD 0
    .data k (if n ≥ 1 then a.norm ds else .unit) (if n ≥ 2 then b.norm ds else .unit)
  | t => t

def another (ds : List Decl) (t u : Ty) : Ty := if u.norm ds = t.norm ds then t else u

structure Env where
  world : World
  sigs : List Fn := []
  scope : Scope := {}
  vars : Nat := 0
  again : List (Nat × Nat × Bool) := []
  below : Nat := 1000000

partial def genTy (E : Env) (n : Nat) : G Ty := do
  let base ← pick [.int, .int, .bool, .str]
  if E.vars > 0 ∧ (← below 3) = 0 then return .tv (← below E.vars)
  if n = 0 then return base
  let ds := E.world.decls
  match ← below 13 with
  | 0 => return .opt (← genTy E (n - 1))
  | 1 => return .res (← genTy E (n - 1))
  | 2 => return .pair (← genTy E (n - 1)) (← genTy E (n - 1))
  | 3 | 4 => return .list (← genTy E (n - 1))
  | 5 | 6 | 7 =>
    if ds.length = 0 then genTy E 0 else return dataOf ds E.scope (← below ds.length) (← genTy E (n - 1)) (← genTy E (n - 1))
  | 8 | 9 =>
    let k ← genTy E (n - 1)
    return .dict (if k.keyOk ds E.scope then k else .int) (← genTy E (n - 1))
  | 10 =>
    let k ← genTy E (n - 1)
    return .set (if k.keyOk ds E.scope then k else .int)
  | _ => genTy E 0

partial def genAnyTy (E : Env) (n : Nat) : G Ty := do
  let fnTy : G Ty := do
    if (← below 4) ≠ 0 then return .fn (← genTy E 1) (← genTy E 1)
    let a ← genTy E 1
    let b ← genTy E 1
    let c ← genTy E 1
    return .fn2 a b (if (← below 2) = 0 then a else c)
  match ← below 15 with
  | 0 | 1 => fnTy
  | 11 | 12 => return .fn (← genTy E 1) (.res (← genTy E 1))
  | 13 => return .res (.list (← genTy E 1))
  | 14 => return .res (.dict (← pick [.int, .str]) (← genTy E 1))
  | 2 => do return .list (← fnTy)
  | 3 =>
    match ← below 5 with
    | 0 => return .opt (← fnTy)
    | 1 => return .pair (← fnTy) (← genTy E 0)
    | 2 => return .dict (← pick [.int, .str]) (← fnTy)
    | 3 =>
      let ds := E.world.decls
      if ds.length = 0 then fnTy else return dataOf ds E.scope (← below ds.length) (← fnTy) (← genTy E 0)
    | _ => return .fn (← genTy E 0) (← fnTy)
  | _ => genTy E n

def genDecl (ds : List Decl) : G Decl := do
  let k := ds.length
  let vars ← pick [0, 0, 1, 1, 2]
  let E : Env := { world := { decls := ds, fns := [] }, scope := anyVar, vars := vars }
  let me : Ty := .data k (if vars > 0 then .tv 0 else .unit) (if vars > 1 then .tv 1 else .unit)
  let fieldsOf (least most : Nat) (self : Bool) : G (List Ty) := do
    let n := least + (← below (most - least + 1))
    (List.range n).mapM fun _ => do
      if self ∧ (← below 3) = 0 then return ← pick [me, .list me, .opt me]
      else genTy E 1
  let own := (List.range vars).map Ty.tv
  let record ← below 2
  let cases : List (List Ty) ← if record = 0 then do pure [own ++ (← fieldsOf (1 - vars) 2 false)]
    else do
      let first ← fieldsOf 0 1 false
      let rest ← (List.range (← below 2)).mapM fun _ => fieldsOf 0 2 true
      let last ← if (← below 2) = 0 then pure [me] else fieldsOf 0 1 true
      pure (first :: rest ++ [own ++ last])
  let d : Decl := ⟨record = 0, vars, true, cases⟩
  return { d with key := World.keyed { decls := ds ++ [d], fns := [] } k d }

def genInt : G Int := pick [0, 1, 2, 3, 7, -1, -2, 10, maxInt, minInt + 1]

def genStr : G String := pick ["", "a", "b", "ab"]

def slotsOf (Γ : Ctx) (keep : Slot → Bool) : List Nat :=
  (List.range Γ.length).filter fun i => (Γ[i]?.map keep).getD false

def packed : List Expr → Expr
  | [] => .unit
  | [e] => e
  | e :: es => .pair e (packed es)

partial def genLeaf (W : World) (Γ : Ctx) (t : Ty) : G Expr := do
  let vars := slotsOf Γ (·.ty = t)
  if vars ≠ [] ∧ (← below 4) ≠ 0 then return .var (← pick vars)
  match t with
  | .unit => return .unit
  | .int => return .int (← genInt)
  | .bool => return .bool ((← below 2) = 0)
  | .str => return .str (← genStr)
  | .opt s => if (← below 2) = 0 then return .none s else return .some (← genLeaf W Γ s)
  | .res s =>
    if (← below 2) = 0 then return .err s (.str (← genStr)) else return .ok (← genLeaf W Γ s)
  | .pair a b => return .pair (← genLeaf W Γ a) (← genLeaf W Γ b)
  | .list s =>
    let items ← (List.range (← below 4)).mapM fun _ => genLeaf W Γ s
    return items.foldr .cons (.nil s)
  | .data k a b =>
    let tys := (((W.decls[k]?.bind (·.cases[0]?))).getD []).map (·.sub (args a b))
    return .data k 0 a b (packed (← tys.mapM (genLeaf W Γ)))
  | .fn a b => return .lam a (← genLeaf W (⟨.fixed, a⟩ :: captured Γ) b)
  | .fn2 a b c => return .lam2 a b (← genLeaf W (⟨.fixed, b⟩ :: ⟨.fixed, a⟩ :: captured Γ) c)
  | .dict a b =>
    let items ← (List.range (← below 4)).mapM fun _ => do return .pair (← genLeaf W Γ a) (← genLeaf W Γ b)
    return .un .build (items.foldr .cons (.nil (.pair a b)))
  | .set a =>
    let items ← (List.range (← below 4)).mapM fun _ => genLeaf W Γ a
    return .un .mkSet (items.foldr .cons (.nil a))
  | .tv _ => if vars = [] then return .unit else return .var (← pick vars)

def packedPat : List Pat → Pat
  | [] => .wild
  | [p] => p
  | p :: ps => .pair p (packedPat ps)

partial def genPat (ds : List Decl) (n : Nat) (t : Ty) : G Pat := do
  if n = 0 then return ← pick [.wild, .bind]
  if (← below 4) = 0 then return ← pick [.wild, .bind]
  match t with
  | .int => return .int (← pick [0, 1, 2, 3, 7])
  | .bool => return .bool ((← below 2) = 0)
  | .str => return .str (← genStr)
  | .opt s => if (← below 2) = 0 then return .none else return .some (← genPat ds (n - 1) s)
  | .res s =>
    if (← below 2) = 0 then return .err (← genPat ds (n - 1) .str) else return .ok (← genPat ds (n - 1) s)
  | .pair a b => return .pair (← genPat ds (n - 1) a) (← genPat ds (n - 1) b)
  | .list s =>
    let items ← (List.range (← below 3)).mapM fun _ => genPat ds (n - 1) s
    let last ← if items.isEmpty then pure .nil else pick [.nil, .wild, .bind]
    return items.foldr .cons last
  | .data k a b =>
    let cases := (ds[k]?.map (·.cases)).getD []
    let c ← below cases.length
    return .ctor k c (packedPat (← ((cases.getD c []).map (·.sub (args a b))).mapM (genPat ds (n - 1))))
  | _ => pick [.wild, .bind]

partial def named (ds : List Decl) (p : Pat) : G Pat := do
  match p with
  | .wild => pick [.wild, .bind, .bind]
  | .some p => return .some (← named ds p)
  | .ok p => return .ok (← named ds p)
  | .err p => return .err (← named ds p)
  | .pair p q => return .pair (← named ds p) (← named ds q)
  | .cons p q => return .cons (← named ds p) (← named ds q)
  | .ctor k c p =>
    let n := ((ds[k]?.bind (·.cases[c]?)).map (·.length)).getD 0
    return .ctor k c (packedPat (← (p.split n).mapM (named ds)))
  | p => return p

def genPats (E : Env) (s : Ty) : G (List Pat) := do
  let W := E.world
  let ds := W.decls
  let from' ← if ← slip "pattern-of-another-type" 6 then genTy E 1 else pure s
  let first ← (List.range (← below 3)).mapM fun _ => genPat ds 2 from'
  let last ← if (← below 3) = 0 then pure [← pick [.wild, .bind]]
    else
      let shapes := refine W .wild s
      let shapes ← if (← below 4) = 0 then pure (shapes.flatMap fun p => refine W p s) else pure shapes
      shapes.mapM (named ds)
  let all := first ++ last
  let all ← if ← slip "missing-arm" 4 then pure (all.eraseIdx (← below all.length)) else pure all
  if ← slip "dead-arm" 4 then return all
  return all.foldl (fun kept p => if dead W kept p s then kept else kept ++ [p]) []

def holds (E : Env) (g : Fn) (ts : List Ty) (i : Nat) (t : Ty) : Bool :=
  (!g.eq.getD i false || t.eqOk E.scope) && (!g.key.getD i false || t.keyOk E.world.decls E.scope) &&
    (g.protos.getD i []).all (t.meets E.world E.scope (inst ts))

def meeting (E : Env) (θ : Nat → Ty) (ps : List Nat) : G (Option Ty) := do
  let ds := E.world.decls
  let vars := (List.range E.vars).filter fun j => ps.all fun p => (Ty.tv j).meets E.world E.scope θ p
  let owners := (List.range ds.length).filter fun k => ps.all fun p => (E.world.impl k p).isSome
  let mut found : List Ty := vars.map .tv
  for k in owners do
    let t := dataOf ds E.scope k (← genTy E 0) (← genTy E 0)
    if ps.all fun p => t.meets E.world E.scope θ p then found := found ++ [t]
  if found = [] then return none else return some (← pick found)

def World.openProto (W : World) (p : Nat) : Bool := !(W.argsOf p).all Ty.closed

def World.fitsIn (W : World) (vars i p : Nat) : Bool :=
  (W.argsOf p).all fun t => (List.range 3).all fun j => !t.mentions j || (decide (j < vars) && j != i)

def received (Γ : Ctx) (t : Ty) : G (Option Expr) := do
  let vars := slotsOf Γ fun s => t.isFn && decide (s.mode = .fixed) && decide (s.ty = t)
  if vars = [] ∨ (← below 4) = 0 then return none else return some (.var (← pick vars))

mutual
partial def genExpr (E : Env) (n : Nat) (Γ : Ctx) (t : Ty) : G Expr := do
  let W := E.world
  let ds := W.decls
  let sigs := E.sigs
  let D := ds.length
  let sub := genExpr E (n - 1)
  let mine := E.again.filter fun (f, _, _) => (sigs[f]?.map fun g => decide (g.ret = t)).getD false
  if mine ≠ [] ∧ (← get).again > 0 ∧ (← below 4) = 0 then
    modify fun g => { g with again := g.again - 1 }
    let (f, level, minus) ← pick mine
    let i := Γ.length - 1 - level
    let g := sigs.getD f default
    let rest ← (g.params.drop 1).mapM fun p => do return (← received Γ p).getD (← genExpr E (n - 1) Γ p)
    let first : Expr := if minus then .op .sub (.var i) (.int 1) else .var i
    return .call f ((List.range g.vars).map .tv) (packed (first :: rest))
  if n = 0 then return ← genLeaf W Γ t
  if (W.protos.any fun P => P.meths.any fun (_, r) => r = t ∨ r = .tv selfIx) ∧ (← below 4) = 0 then return ← genMeth E n Γ t
  let passing := (List.range sigs.length).filter fun i =>
    match sigs[i]? with
    | some g => (g.firstErrorOf.isSome || (g.slot = none && g.params.any (·.isFn))) &&
      !(E.again.any fun (f, _, _) => f = i) && decide (g.ret.sub (fun j => (solve g.ret t j).getD (.tv j)) = t)
    | none => false
  if passing ≠ [] ∧ (← below 3) = 0 then return ← genCall E n Γ t (← pick passing)
  let plain := (List.range sigs.length).filter fun i =>
    match sigs[i]? with
    | some g => g.firstErrorOf.isNone && g.slot.isNone && !(E.again.any fun (f, _, _) => f = i) &&
      g.params.any fun t => match t with | .fn _ b | .fn2 _ _ b => !b.isRes | _ => false
    | none => false
  if plain ≠ [] ∧ (← get).slips > 0 ∧ (← below 8) = 0 then
    let f ← pick plain
    let s := ((sigs.getD f default).ret).sub (inst [.int, .str])
    return .letE false (some s) (← genCall E n Γ s f) (← sub (⟨.fixed, s⟩ :: Γ) t)
  let copies := (List.range sigs.length).filter fun i => (sigs[i]?.map (·.firstErrorOf.isSome)).getD false
  if copies ≠ [] ∧ (← below 6) = 0 then
    let f ← pick copies
    let fill ← (List.range 2).mapM fun _ => genTy E 0
    let s := ((sigs.getD f default).ret).sub (inst fill)
    let e ← genCall E n Γ s f
    match E.scope.ret, s with
    | some (.res _), .res u =>
      if (← below 3) ≠ 0 then return .letE false none (.prop e) (← sub (⟨.fixed, u⟩ :: Γ) t)
    | _, _ => pure ()
    return .letE false (some s) e (← sub (⟨.fixed, s⟩ :: Γ) t)
  let t ← if ← slip "value-of-another-type" 25 then pure (another E.world.decls t (← genTy E 1)) else pure t
  let cells := slotsOf Γ (·.mode = .cell)
  let target : G (Option Nat) := do
    let cells ← if ← slip "assign-to-let" 3 then pure (List.range Γ.length) else pure cells
    if cells = [] then return none else return some (← pick cells)
  let tyAt (i : Nat) : Ty := (Γ[i]?.map (·.ty)).getD .int
  let lambda (a b : Ty) : G Expr := do
    return .lam a (← genExpr { E with scope := { E.scope with ret := none } } (n - 1) (⟨.fixed, a⟩ :: captured Γ) b)
  let lambda2 (a b c : Ty) : G Expr := do
    return .lam2 a b (← genExpr { E with scope := { E.scope with ret := none } } (n - 1) (⟨.fixed, b⟩ :: ⟨.fixed, a⟩ :: captured Γ) c)
  let callback := genCallback E n Γ
  match ← below 37 with
  | 34 | 35 | 36 => genMeth E n Γ t
  | 32 | 33 =>
    let a ← genTy E 1
    let z ← if ← slip "fold-starts-from-another-type" 3 then pure (another E.world.decls t (← genTy E 1)) else pure t
    match E.scope.ret, (← below 2) with
    | some (.res _), 0 =>
      return .prop (.tryFold (← sub Γ (.list a)) (← sub Γ z) (← genTryOver E n Γ [t, a] t))
    | _, _ => return .fold (← sub Γ (.list a)) (← sub Γ z) (← genCallback2 E n Γ t a t)
  | 0 | 1 | 2 | 3 =>
    let rets := W.protos.zipIdx.flatMap fun (P, p) =>
      if W.fitsIn E.vars E.vars p then (P.meths.map (·.2)).filter (!·.mentions selfIx) else []
    let s ← if rets ≠ [] ∧ (← below 2) = 0 then pick rets else genAnyTy E 2
    let ann := if (← below 3) = 0 then none else some s
    let e ← if rets.contains s then genMeth E n Γ s else sub Γ s
    let mu := (← below 2) = 0
    return .letE mu ann e (← sub (⟨if mu then .cell else .fixed, s⟩ :: Γ) t)
  | 4 | 5 | 6 =>
    match ← target with
    | some i =>
      match tyAt i with
      | .dict a b =>
        if (← below 2) = 0 then
          let write := .op .put (.var i) (.pair (← genExpr E 0 Γ a) (← genExpr E 0 Γ b))
          return .assign i write (← sub Γ t)
        return .assign i (← sub Γ (tyAt i)) (← sub Γ t)
      | _ => return .assign i (← sub Γ (tyAt i)) (← sub Γ t)
    | none => return .ite (← sub Γ .bool) (← sub Γ t) (← sub Γ t)
  | 7 | 8 =>
    match ← target with
    | some i =>
      let a ← genTy E 1
      return .each (← sub Γ (.list a)) i (← sub (⟨.fixed, a⟩ :: Γ) (tyAt i)) (← sub Γ t)
    | none => genLeaf W Γ t
  | 9 | 10 | 11 | 12 =>
    let vars := slotsOf Γ fun _ => true
    let i ← pick vars
    let (s, e) ← match Γ[i]?, (← below 2) with
      | some s, 0 => pure (s.ty, Expr.var i)
      | _, _ => do let s ← genTy E 2; pure (s, ← sub Γ s)
    let mut arms : List (Pat × Expr) := []
    for p in ← genPats E s do
      let bs := (patTy W p s).getD (List.replicate p.binders .int)
      arms := arms ++ [(p, ← sub (fixed bs ++ Γ) t)]
    return .matchE e (arms.foldr (fun (p, e) rest => .cons p e rest) .nil)
  | 13 => return .ite (← sub Γ .bool) (← sub Γ t) (← sub Γ t)
  | 14 =>
    let s ← genTy E 1
    if (← below 2) = 0 then return .fst (← sub Γ (.pair t s))
    else return .snd (← sub Γ (.pair s t))
  | 15 => return .orElse (← sub Γ (if (← below 2) = 0 then .opt t else .res t)) (← sub Γ t)
  | 16 | 27 | 28 | 29 =>
    match E.scope.ret with
    | some (.res _) =>
      if (← below 3) = 0 then return .propOpt true (← sub Γ (.opt t)) else return .prop (← sub Γ (.res t))
    | some r =>
      if ← slip "propagate-outside-result" 3 then return .prop (← sub Γ (.res t))
      match r with
      | .opt _ => return .propOpt false (← sub Γ (.opt t))
      | _ => genLeaf W Γ t
    | none => genLeaf W Γ t
  | 17 | 18 =>
    let bare := E.again.map (·.1)
    let calls := (List.range sigs.length).filter fun i =>
      !bare.contains i && (sigs[i]?.map fun s => decide (s.ret.sub (fun j => (solve s.ret t j).getD (.tv j)) = t) ||
        decide (s.ret = t)).getD false
    if calls = [] then genLeaf W Γ t
    else
      let f ← pick calls
      genCall E n Γ t f
  | 19 | 20 =>
    let here := slotsOf Γ fun s => match s.ty with
      | .fn _ b | .fn2 _ _ b => decide (b = t)
      | _ => false
    if here ≠ [] then
      let i ← pick here
      match tyAt i with
      | .fn2 a b _ => return .app2 (.var i) (← sub Γ a) (← sub Γ b)
      | .fn a _ => return .app (.var i) (← sub Γ a)
      | _ => genLeaf W Γ t
    else
      let a ← genTy E 1
      if (← below 3) = 0 then
        let b ← genTy E 1
        return .app2 (← sub Γ (.fn2 a b t)) (← sub Γ a) (← sub Γ b)
      return .app (← sub Γ (.fn a t)) (← sub Γ a)
  | 21 =>
    let pairs ← (List.range D).mapM fun k => do
      let other ← genTy E 0
      return (k, if (← below 2) = 0 then (t, other) else (other, t))
    let owners := pairs.filterMap fun (k, a, b) =>
      match dataOf ds E.scope k a b with
      | .data k a b => if ((W.recordTys k a b).map (·.contains t)).getD false then some (k, a, b) else none
      | _ => none
    if owners = [] then genLeaf W Γ t
    else
      let (k, a, b) ← pick owners
      let ts := (W.recordTys k a b).getD []
      let i ← pick ((List.range ts.length).filter fun i => ts[i]? = some t)
      return .field (← sub Γ (.data k a b)) i ts.length
  | _ =>
    match t with
    | .unit => return .unit
    | .int =>
      if (← below 5) = 0 then return .len (← sub Γ (.list (← genAnyTy E 1)))
      if (← below 5) = 0 then
        if ← slip "key-without-equality" 2 then
          let bad ← pick [.fn .int .int, .dict .int .int, .pair .int (.dict .int .int), dataOf ds E.scope 0 (.dict .int .int) .int]
          let bad := if bad.keyOk ds E.scope then .dict .int .int else bad
          return .un .size (.un .build (.cons (.pair (← genLeaf W Γ bad) (.int 1)) (.nil (.pair bad .int))))
        if (← below 2) = 0 then return .un .count (← sub Γ (.set (← pick [.int, .str, .bool])))
        return .un .size (← sub Γ (.dict (← pick [.int, .str, .bool]) (← genAnyTy E 1)))
      return .op (← pick [.add, .sub, .mul, .add, .sub, .div]) (← sub Γ .int) (← sub Γ .int)
    | .str => return .op .cat (← sub Γ .str) (← sub Γ .str)
    | .bool =>
      match ← below 6 with
      | 5 =>
        let k ← genTy E 1
        let k := if k.keyOk ds E.scope then k else .str
        if (← below 2) = 0 then return .op .member (← sub Γ (.set k)) (← sub Γ k)
        return .op .has (← sub Γ (.dict k (← genTy E 0))) (← sub Γ k)
      | 0 => return .and (← sub Γ .bool) (← sub Γ .bool)
      | 1 => return .or (← sub Γ .bool) (← sub Γ .bool)
      | 2 => return .op .lt (← sub Γ .int) (← sub Γ .int)
      | _ =>
        let s ← if ← slip "compare-functions" 3 then do
            let box := dataOf ds E.scope 0 (.fn .int .int) .int
            pure (if (← below 2) = 0 ∧ D > 0 ∧ !box.eqOk E.scope then box else .fn .int .int)
          else genTy E 2
        let s := if s.eqOk E.scope || (← get).mark = "compare-functions" then s else .int
        return .op (← pick [.eq, .ne]) (← sub Γ s) (← sub Γ s)
    | .opt s =>
      if (← below 3) = 0 then
        let k ← genTy E 1
        let k := if k.keyOk ds E.scope then k else .int
        return .op .look (← sub Γ (.dict k s)) (← sub Γ k)
      if (← below 2) = 0 then return .get (← sub Γ (.list s)) (← sub Γ .int)
      return .some (← sub Γ s)
    | .res s =>
      if (← below 3) = 0 then return .ok (← sub Γ s)
      if (← below 4) = 0 then
        let a ← genTy E 1
        return .tryFold (← sub Γ (.list a)) (← sub Γ s) (← genTryOver E n Γ [s, a] s)
      match s with
      | .list u =>
        if (← below 2) = 0 then return .tryHof .filter (← sub Γ s) (← genTry E n Γ u .bool)
        let a ← genTy E 1
        return .tryHof .map (← sub Γ (.list a)) (← genTry E n Γ a u)
      | .dict k v =>
        if !k.keyOk ds E.scope then return ← genLeaf W Γ t
        if (← below 2) = 0 then return .tryHof .sift (← sub Γ s) (← genTry E n Γ (.pair k v) .bool)
        let a ← genTy E 1
        return .tryHof .vals (← sub Γ (.dict k a)) (← genTry E n Γ a v)
      | _ => return .ok (← sub Γ s)
    | .pair a b => return .pair (← sub Γ a) (← sub Γ b)
    | .list s =>
      match ← below 8 with
      | 6 =>
        match s with
        | .pair a b => if a.keyOk ds E.scope then return .un .entries (← sub Γ (.dict a b)) else return .un .vals (← sub Γ (.dict .int s))
        | _ => return .un .vals (← sub Γ (.dict (← pick [.int, .str]) s))
      | 7 =>
        if s.keyOk ds E.scope ∧ (← below 2) = 0 then return .un .members (← sub Γ (.set s))
        if s.keyOk ds E.scope then return .un .keys (← sub Γ (.dict s (← genTy E 0)))
        else return .un .vals (← sub Γ (.dict .int s))
      | 0 | 1 =>
        let a ← genTy E 1
        if ← slip "fallible-callback-as-plain" 2 then
          return .tryHof .map (← sub Γ (.list a)) (← genTry E n Γ a s)
        return .map (← sub Γ (.list a)) (← callback a s)
      | 2 =>
        return .filter (← sub Γ t) (← callback s .bool)
      | 3 => return .op .cat (← sub Γ t) (← sub Γ t)
      | _ => return .cons (← sub Γ s) (← sub Γ t)
    | .tv _ => if ← slip "unit-for-a-type-parameter" 4 then return .unit else genLeaf W Γ t
    | .dict a b =>
      if !a.keyOk ds E.scope then return ← genLeaf W Γ t
      match ← below 7 with
      | 0 | 1 => return .op .put (← sub Γ t) (.pair (← sub Γ a) (← sub Γ b))
      | 2 => return .op .drop (← sub Γ t) (← sub Γ a)
      | 3 =>
        let c ← genTy E 1
        return .mapVals (← sub Γ (.dict a c)) (← callback c b)
      | 4 => return .sift (← sub Γ t) (← lambda (.pair a b) .bool)
      | 5 => return .un .build (← sub Γ (.list (.pair a b)))
      | _ =>
        let items ← (List.range (← below 4)).mapM fun _ => do return .pair (← sub Γ a) (← sub Γ b)
        return .un .build (items.foldr .cons (.nil (.pair a b)))
    | .set a =>
      if !a.keyOk ds E.scope then return ← genLeaf W Γ t
      match ← below 6 with
      | 0 | 1 => return .op .insert (← sub Γ t) (← sub Γ a)
      | 2 => return .op .remove (← sub Γ t) (← sub Γ a)
      | 3 => return .op .union (← sub Γ t) (← sub Γ t)
      | 4 => return .un .mkSet (← sub Γ (.list a))
      | _ =>
        let items ← (List.range (← below 4)).mapM fun _ => sub Γ a
        return .un .mkSet (items.foldr .cons (.nil a))
    | .data k a b =>
      match W.recordTys k a b with
      | some ts =>
        if (← below 2) = 0 then
          let i ← below ts.length
          return .update (← sub Γ t) i ts.length (← sub Γ (ts.getD i .int))
        return .data k 0 a b (packed (← ts.mapM (sub Γ)))
      | none =>
        let cases := (ds[k]?.map (·.cases)).getD []
        let c ← below cases.length
        return .data k c a b (packed (← ((cases.getD c []).map (·.sub (args a b))).mapM (sub Γ)))
    | .fn a b =>
      match b with
      | .res u => if (← below 3) = 0 then lambda a b else genTry E n Γ a u
      | _ => lambda a b
    | .fn2 a b c =>
      match c with
      | .res u => if (← below 3) = 0 then lambda2 a b c else genTryOver E n Γ [a, b] u
      | _ => lambda2 a b c

partial def genMeth (E : Env) (n : Nat) (Γ : Ctx) (t : Ty) : G Expr := do
  let W := E.world
  let ds := W.decls
  let sub := genExpr E (n - 1)
  let sigs := W.protos.zipIdx.flatMap fun (P, p) => P.meths.zipIdx.filterMap fun ((as, r), m) =>
    if (r = t ∨ r = .tv selfIx) ∧ p < E.below ∧ W.fitsIn E.vars E.vars p then some (p, m, as, r) else none
  if sigs = [] then genLeaf W Γ t
  else
    let (p, m, as, r) ← pick sigs
    let wrong ← slip "method-without-its-protocol" 6
    let recv ← if r = .tv selfIx ∧ r ≠ t then
        pure (if wrong ∨ t.meets W E.scope .tv p then some t else none)
      else if wrong then do
        let others := (List.range ds.length).filter fun k => (W.impl k p).isNone
        let bare := (List.range E.vars).filter fun j => !((E.scope.protos.getD j []).any fun q => W.serves q p)
        let mut found : List Ty := [.int, .str] ++ bare.map .tv
        for k in others do
          found := found ++ [dataOf ds E.scope k (← genTy E 0) (← genTy E 0)]
        pure (some (← pick found))
      else meeting E .tv [p]
    match recv with
    | some s => return .meth p m (packed ((← sub Γ s) :: (← (as.map (·.sub (selfAt s))).mapM (sub Γ))))
    | none => genLeaf W Γ t
partial def genTry (E : Env) (n : Nat) (Γ : Ctx) (a b : Ty) : G Expr := genTryOver E n Γ [a] b
partial def genTryOver (E : Env) (n : Nat) (Γ : Ctx) (params : List Ty) (b : Ty) : G Expr := do
  let W := E.world
  let sigs := E.sigs
  let E := { E with scope := { E.scope with ret := some (.res b) } }
  let Γ := fixed params.reverse ++ captured Γ
  let want : Ty := if !b.isRes ∧ (← below 2) = 0 then b else .res b
  let propagated (Γ : Ctx) (t : Ty) : G Expr := do
    if (← below 3) = 0 then return .propOpt true (← genExpr E (n - 1) Γ (.opt t))
    return .prop (← genExpr E (n - 1) Γ (.res t))
  let body ← match ← below 3 with
    | 0 => do
      let e ← propagated Γ b
      pure (if want.isRes then .ok e else e)
    | 1 => genExpr E (n - 1) Γ want
    | _ => pure .unit
  let body ← if body.bangs then pure body else do
    let c ← genTy E 1
    pure (.letE false none (← propagated Γ c) (← genExpr E (n - 1) (⟨.fixed, c⟩ :: Γ) want))
  let found := check { W with fns := sigs } { E.scope with ret := some (.res .unit) } Γ body
  let body := Expr.scope (!(found.getD want).isRes) body
  match params with
  | [a, b] => return .lam2 a b body
  | _ => return .lam (params.getD 0 .unit) body
partial def genCallback2 (E : Env) (n : Nat) (Γ : Ctx) (a b c : Ty) : G Expr := do
  if let some e ← received Γ (.fn2 a b c) then return e
  if (← below 3) = 0 then
    let f ← genExpr E (n - 1) Γ (.fn2 a b c)
    if !f.isTry then return f
  return .lam2 a b (← genExpr { E with scope := { E.scope with ret := none } } (n - 1) (⟨.fixed, b⟩ :: ⟨.fixed, a⟩ :: captured Γ) c)
partial def genCallback (E : Env) (n : Nat) (Γ : Ctx) (a b : Ty) : G Expr := do
  if let some e ← received Γ (.fn a b) then return e
  if (← below 3) = 0 then
    let f ← genExpr E (n - 1) Γ (.fn a b)
    if !f.isTry then return f
  return .lam a (← genExpr { E with scope := { E.scope with ret := none } } (n - 1) (⟨.fixed, a⟩ :: captured Γ) b)
partial def genCall (E : Env) (n : Nat) (Γ : Ctx) (t : Ty) (f : Nat) : G Expr := do
  let ds := E.world.decls
  let g := E.sigs.getD f default
  let named := (List.range g.vars).filter fun j =>
    g.protos.any fun ps => ps.any fun p => (E.world.argsOf p).any (·.mentions j)
  let pool : List Ty := [.int, .str, .bool, .list .int, .opt .str] ++ (List.range E.vars).map .tv
  let ts ← (List.range g.vars).mapM fun j => do
    match solve g.ret t j with
    | some u => pure u
    | none =>
      if named.contains j ∧ (g.protos.getD j []).all (fun p => !E.world.openProto p) ∧ (← below 4) ≠ 0 then
        let u ← pick pool
        if holds E g [] j u then return u
      let bound := g.eq.getD j false || g.key.getD j false
      let ps := g.protos.getD j []
      if ← (if bound then slip "type-argument-without-its-bound" 2 else pure false) then
        pick [.fn .int .int, .dict .int .int, .list (.fn .int .int)]
      else if ← (if ps ≠ [] then slip "type-without-its-protocol" 3 else pure false) then
        pick [.int, .str, .list .int]
      else if ps ≠ [] then
        pure ((← meeting E (inst []) (ps.filter fun p => !E.world.openProto p)).getD .int)
      else
        let u ← genAnyTy E 1
        pure (if holds E g [] j u then u else .int)
  let ts ← (List.range g.vars).mapM fun j => do
    let ps := g.protos.getD j []
    let u := ts.getD j .int
    if (solve g.ret t j).isNone ∧ ps.any E.world.openProto ∧ !holds E g ts j u ∧ (← get).mark != "type-without-its-protocol" then
      pure ((← meeting E (inst ts) ps).getD u)
    else pure u
  let marked := ["type-argument-without-its-bound", "type-without-its-protocol"].contains (← get).mark
  if (List.range g.vars).any (fun j => (solve g.ret t j).isSome && !holds E g ts j (ts.getD j .int)) then genLeaf E.world Γ t
  else if !marked ∧ (List.range g.vars).any (fun j => !holds E g ts j (ts.getD j .int)) then genLeaf E.world Γ t
  else if g.params.any fun p => !((p.sub (inst ts)).formed ds E.scope) then genLeaf E.world Γ t
  else return .call f ts (packed (← g.params.mapM fun p => do
    match p, p.sub (inst ts) with
    | .fn _ (.res _), .fn a (.res b) =>
      if g.firstErrorOf.isSome then genTry E n Γ a b else genExpr E (n - 1) Γ (.fn a (.res b))
    | .fn _ _, .fn a b =>
      if g.slot = none ∧ g.firstErrorOf = none ∧ (← slip "fallible-callback-to-a-plain-function" 1) then genTry E n Γ a b
      else match b with
        | .res u => if g.slot = none ∧ (← below 2) = 0 then genTry E n Γ a u else genCallback E n Γ a b
        | _ => genCallback E n Γ a b
    | .fn2 _ _ (.res _), .fn2 a b (.res c) =>
      if g.firstErrorOf.isSome then genTryOver E n Γ [a, b] c else genExpr E (n - 1) Γ (.fn2 a b (.res c))
    | .fn2 _ _ _, .fn2 a b c =>
      if g.slot = none ∧ g.firstErrorOf = none ∧ (← slip "fallible-callback-to-a-plain-function" 1) then genTryOver E n Γ [a, b] c
      else match c with
        | .res u => if g.slot = none ∧ (← below 2) = 0 then genTryOver E n Γ [a, b] u else genCallback2 E n Γ a b c
        | _ => genCallback2 E n Γ a b c
    | _, t => genExpr E (n - 1) Γ t))
end

def genForward (E : Env) (Γ : Ctx) (i : Nat) (t : Ty) : G (Expr × Ty) := do
  let choice ← below 6
  match t with
  | .fn a b =>
    if choice = 0 then return (.map (← genExpr E 1 Γ (.list a)) (.var i), .list b)
    if choice = 1 ∧ b = .bool then return (.filter (← genExpr E 1 Γ (.list a)) (.var i), .list a)
  | .fn2 a b c =>
    if choice < 3 ∧ a = c then return (.fold (← genExpr E 1 Γ (.list b)) (← genExpr E 1 Γ a) (.var i), a)
  | _ => pure ()
  let takers := (List.range E.sigs.length).filterMap fun f => do
    let g ← E.sigs[f]?
    let j ← g.slot
    let slot ← g.params[j]?
    let ts := (List.range g.vars).map fun v => (solve slot t v).getD .int
    if slot.sub (inst ts) = t ∧ (List.range g.vars).all (fun v => holds E g ts v (ts.getD v .int)) ∧
        g.params.all (fun p => (p.sub (inst ts)).formed E.world.decls E.scope) then some (f, g, j, ts) else none
  if takers ≠ [] ∧ choice ≠ 2 then
    let (f, g, j, ts) ← pick takers
    let es ← g.params.zipIdx.mapM fun (p, k) => if k = j then pure (Expr.var i) else genExpr E 1 Γ (p.sub (inst ts))
    return (.call f ts (packed es), g.ret.sub (inst ts))
  match t with
  | .fn a b => return (.app (.var i) (← genExpr E 1 Γ a), b)
  | .fn2 a b c => return (.app2 (.var i) (← genExpr E 1 Γ a) (← genExpr E 1 Γ b), c)
  | _ => return (.unit, .unit)

inductive Again where
  | never | count | list | data (k : Nat) | both
deriving Inhabited

def genGroup (W : World) : G World := do
  let ds := W.decls
  let trees := (List.range ds.length).filter fun k =>
    ((ds[k]?.map (·.cases)).getD []).any (·.any fun t => match t with | .data j _ _ => j = k | _ => false)
  let takers := W.fns.filter (·.slot.isSome)
  let forwards := takers ≠ [] ∧ (← below 4) ≠ 0
  let kind ← if forwards then pure 0 else below 6
  let shape : Again ← match kind with
    | 0 => pure .never
    | 1 => pure .count
    | 2 => pure .list
    | 3 => pure .both
    | _ => if trees = [] then pick [Again.never, Again.count, Again.list] else do pure (Again.data (← pick trees))
  let vars ← pick [0, 0, 1, 1, 2]
  let flags : List Bool ← (List.range vars).mapM fun _ => do return decide ((← below 3) ≠ 0)
  let protos : List (List Nat) ← (List.range vars).mapM fun i => do
    let usable := (List.range W.protos.length).filter (W.fitsIn vars i)
    if usable = [] ∨ (← below 2) = 0 then return []
    let first ← pick usable
    if usable.length > 1 ∧ (← below 3) = 0 then
      let second ← pick (usable.filter (· != first))
      let base : Nat → Option Nat := fun q => (W.protos[q]?.bind (·.of)).map (·.1)
      let r ← below 8
      if base first = none ∨ base first ≠ base second ∨ r = 0 then return [first, second]
    return [first]
  let protos := if protos.all (·.isEmpty) then [] else protos
  let base := W.fns.length
  let E0 : Env := { world := W, scope := ⟨none, flags, flags, protos⟩, vars := vars }
  let head : List Ty ← match shape with
    | .never => pure []
    | .count | .both => pure [.int]
    | .list => do pure [Ty.list (← genTy E0 1)]
    | .data k => do pure [dataOf ds E0.scope k (← genTy E0 0) (← genTy E0 0)]
  let size := match shape with | .both => 2 | _ => 1
  let sigs ← (List.range size).mapM fun _ => do
    let more ← (List.range (← below 3)).mapM fun _ => genAnyTy E0 1
    let own := (List.range vars).map Ty.tv
    let taker ← if forwards then pure 0 else if size = 1 then below 3 else pure 1
    let more ← if taker = 0 then do
        let first ← genTy E0 1
        let slot : Ty ← if (← below 3) ≠ 0 then do pure (.fn first (← genTy E0 1)) else do
          let second ← genTy E0 1
          let other ← genTy E0 1
          pure (.fn2 first second (if (← below 4) = 0 then other else first))
        let slot ← if !forwards ∨ (← below 6) = 0 then pure slot else do
          let g ← pick takers
          let fill ← (List.range 2).mapM fun _ => genTy E0 0
          pure ((g.params.getD (g.slot.getD 0) slot).sub (inst fill))
        pure ((more.filter fun t => !t.isFn) ++ [slot])
      else pure more
    let ret ← genAnyTy E0 2
    let ret := match ret with | .res t => if forwards then t else ret | _ => ret
    let ret ← if taker ≠ 0 ∧ (← below 4) = 0 then pure (if ret.isRes then ret else .res ret) else pure ret
    return (⟨vars, flags, flags, head ++ own ++ more, ret, .unit, none, none, protos⟩ : Fn)
  let all := W.fns ++ sigs
  let mut fns := W.fns
  for (g, j) in sigs.zipIdx do
    let Γ := fixed g.params
    let E : Env := { E0 with sigs := W.fns, scope := ⟨some g.ret, flags, flags, protos⟩ }
    let top := Γ.length - 1
    let step (Γ : Ctx) (again : List (Nat × Nat × Bool)) : G Expr := do
      modify fun g => { g with again := 2 }
      let E := { E with sigs := all, again := again }
      let direct := again.filter fun (f, _, _) => (all[f]?.map fun h => decide (h.ret = g.ret)).getD false
      let e ← if direct ≠ [] ∧ (← below 2) = 0 then do
          let (f, level, minus) ← pick direct
          let i := Γ.length - 1 - level
          let rest ← ((all.getD f default).params.drop 1).mapM fun p => do return (← received Γ p).getD (← genExpr E 2 Γ p)
          let first : Expr := if minus then .op .sub (.var i) (.int 1) else .var i
          pure (.call f ((List.range vars).map .tv) (packed (first :: rest)))
        else genExpr E 3 Γ g.ret
      modify fun g => { g with again := 0 }
      return e
    let body : Expr ← match shape with
      | .never =>
        match g.params.getLast? with
        | some t =>
          if !t.isFn ∨ (← below 5) = 0 then genExpr E 3 Γ g.ret
          else
            let (e, s) ← genForward E Γ top t
            pure (.letE false none e (← genExpr E 3 (⟨.fixed, s⟩ :: Γ) g.ret))
        | none => genExpr E 3 Γ g.ret
      | .count | .both =>
        let again := (List.range size).map fun i => (base + i, top, true)
        let stop : Expr := .or (.op .lt (.var 0) (.int 1)) (.op .lt (.int 4) (.var 0))
        pure (.ite stop (← genExpr E 2 Γ g.ret) (← step Γ again))
      | .list =>
        let s := match head with | [.list s] => s | _ => .int
        let Γ' := fixed [s, .list s] ++ Γ
        pure (.matchE (.var 0) (.cons .nil (← genExpr E 2 Γ g.ret)
          (.cons (.cons .bind .bind) (← step Γ' [(base + j, Γ'.length - 2, false)]) .nil)))
      | .data k =>
        let me := head.getD 0 .int
        let (a, b) := match me with | .data _ a b => (a, b) | _ => (.unit, .unit)
        let mut arms : List (Pat × Expr) := []
        for (tys, c) in ((ds[k]?.map (·.cases)).getD []).zipIdx do
          let tys := tys.map (·.sub (args a b))
          let Γ' := fixed tys ++ Γ
          let own := (List.range tys.length).filter fun i => tys[i]? = some me
          let again := own.map fun i => (base + j, Γ'.length - 1 - i, false)
          let e ← if again = [] then genExpr E 2 Γ' g.ret else step Γ' again
          arms := arms ++ [(.ctor k c (packedPat (tys.map fun _ => .bind)), e)]
        pure (.matchE (.var 0) (arms.foldr (fun (p, e) rest => .cons p e rest) .nil))
    fns := fns ++ [{ g with body := body }]
  return (World.least { W with fns := fns }).withFirstErrors

def genProtos (ds : List Decl) : G (List Generic × List Proto) := do
  if (← below 2) = 0 then return ([], [])
  let E : Env := { world := { decls := ds, fns := [] } }
  let plain ← (List.range (← below 3)).mapM fun _ => do
    let meths ← (List.range (1 + (← below 2))).mapM fun _ => do
      let as ← (List.range (← below 3)).mapM fun _ => genTy E 1
      let as ← if as ≠ [] ∧ (← below 3) = 0 then pure (as.set (← below as.length) (← pick [.tv selfIx, .list (.tv selfIx), .opt (.tv selfIx)])) else pure as
      let r ← if (← below 4) = 0 then pick [.tv selfIx, .list (.tv selfIx)] else if (← below 2) = 0 then pick [.int, .str, .bool] else genTy E 1
      return (as, r)
    return ({ meths := meths } : Proto)
  if (← below 2) = 0 ∧ plain ≠ [] then return ([], plain)
  let vars := 1 + (← below 2)
  let flags := (List.range vars).map fun _ => false
  let F : Env := { E with vars := vars, scope := ⟨none, flags, flags, []⟩ }
  let meths ← (List.range (1 + (← below 2))).mapM fun _ => do
    let as ← (List.range (1 + (← below 2))).mapM fun _ => genTy F 1
    let as ← if (← below 3) = 0 then pure (as.set (← below as.length) (.tv selfIx)) else pure as
    let r ← if (← below 5) = 0 then pure (.tv selfIx) else if (← below 2) = 0 then pure (.tv (← below vars)) else genTy F 1
    return (as, r)
  let G : Generic := ⟨vars, meths⟩
  let pool : List Ty := [.int, .str, .bool, .list .int, .opt .str]
  let mut seen : List (List Ty) := []
  for _ in List.range (1 + (← below 2)) do
    let ts ← (List.range vars).mapM fun _ => pick pool
    if !seen.contains ts then seen := seen ++ [ts]
  for _ in List.range (1 + (← below 2)) do
    let ts ← (List.range vars).mapM fun _ => do
      if (← below 2) = 0 then pick pool else pure (.tv (← below 2))
    let ts ← if ts.all Ty.closed then pure (ts.set 0 (.tv (← below 2))) else pure ts
    if !seen.contains ts then seen := seen ++ [ts]
  let applied := seen.map fun ts =>
    ({ meths := meths.map (fun (as, r) => (as.map (·.sub (instS ts)), r.sub (instS ts))), of := some (0, ts) } : Proto)
  return ([G], plain ++ applied)

def genImpls (W : World) : G World := do
  let mut W := W
  for (d, k) in W.decls.zipIdx do
    let mut bases : List Nat := []
    for (P, p) in W.protos.zipIdx do
      if (← below 3) = 0 then continue
      if !(((P.of.map (·.2)).getD []).all Ty.closed) then continue
      if let some (g, _) := P.of then
        if bases.contains g then continue
        bases := bases ++ [g]
      let flags := (List.range 2).map fun i => decide (i ≥ d.vars)
      let mut fs : List Nat := []
      for (as, r) in P.meths do
        let dk := Ty.data k (.tv 0) (.tv 1)
        let params := dk :: as.map (·.sub (selfAt dk))
        fs := fs ++ [W.fns.length]
        W := { W with fns := W.fns ++ [{ vars := d.vars, eq := flags, key := flags, params := params, ret := r.sub (selfAt dk), body := .unit }] }
      W := { W with impls := W.impls ++ [⟨k, p, fs⟩] }
  let mut fns := W.fns
  for i in W.impls do
    let flags := (List.range 2).map fun j => decide (j ≥ ((W.decls[i.decl]?.map (·.vars)).getD 0))
    for f in i.fns do
      let g := W.fns.getD f default
      let calls := (← below 2) == 0
      let world : World := if calls then { W with fns := [] } else { decls := W.decls, fns := [] }
      let E : Env := { world := world, scope := ⟨some g.ret, flags, flags, []⟩, vars := 0, below := i.proto }
      let body ← genExpr E 3 (fixed g.params) g.ret
      fns := fns.set f { g with body := body }
  return { W with fns := fns }

def genProg : G Prog := do
  let mut ds : List Decl := []
  for _ in List.range (← below 3) do
    ds := ds ++ [← genDecl ds]
  if ds = [] ∧ (← below 2) = 0 then ds := [← genDecl []]
  let (gs, ps) ← genProtos ds
  let mut W : World := { decls := ds, fns := [], protos := ps, generics := gs }
  W ← genImpls W
  for _ in List.range (← below 3) do
    W ← genGroup W
  if W.fns.any (·.slot.isSome) then W ← genGroup W
  let E : Env := { world := W, sigs := W.fns }
  let ret ← genTy E 2
  let ret ← if (← below 3) = 0 then pure (if ret.isRes then ret else .res ret) else pure ret
  return ⟨W, ret, ← genExpr { E with scope := ⟨some ret, [], [], []⟩ } 4 [] ret⟩

def progAt (seed : Nat) : Prog × String :=
  let (p, g) := genProg.run ⟨seed * 1000003 + 17, if seed % 2 = 0 then 0 else 1, "-", 0⟩
  (p.settle, g.mark)

def row (seed : Nat) : String :=
  let (p, mark) := progAt seed
  let pre := s!"p{seed}"
  let said := if p.accepts then
    match p.run 4000 with
    | .val _ v => "value\t" ++ v.text ⟨pre, p.world⟩
    | .abort => "abort\t"
    | _ => "BROKEN\t"
  else "refuse\t"
  s!"{seed}\t{mark}\t{said}\t" ++ "\\n".intercalate (p.lines pre)

end AlmideCore
