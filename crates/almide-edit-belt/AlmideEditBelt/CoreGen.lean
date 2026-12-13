import AlmideEditBelt.CoreText

namespace AlmideCore

structure Gen where
  seed : Nat
  slips : Nat
  mark : String := "-"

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

partial def genTy (decls : Nat) (n : Nat) : G Ty := do
  if n = 0 then return ← pick [.int, .int, .bool, .str]
  match ← below 11 with
  | 0 => return .opt (← genTy decls (n - 1))
  | 1 => return .res (← genTy decls (n - 1))
  | 2 => return .pair (← genTy decls (n - 1)) (← genTy decls (n - 1))
  | 3 | 4 => return .list (← genTy decls (n - 1))
  | 5 | 6 | 7 => if decls = 0 then genTy decls 0 else return .data (← below decls)
  | _ => genTy decls 0

partial def genAnyTy (decls : Nat) (n : Nat) : G Ty := do
  let fnTy : G Ty := do return .fn (← genTy decls 1) (← genTy decls 1)
  match ← below 10 with
  | 0 | 1 => fnTy
  | 2 => do return .list (← fnTy)
  | 3 =>
    match ← below 3 with
    | 0 => return .opt (← fnTy)
    | 1 => return .pair (← fnTy) (← genTy decls 0)
    | _ => return .fn (← genTy decls 0) (← fnTy)
  | _ => genTy decls n

def genDecl (k : Nat) : G Decl := do
  let fieldsOf (least most : Nat) (self : Bool) : G (List Ty) := do
    let n := least + (← below (most - least + 1))
    (List.range n).mapM fun _ => do
      if self ∧ (← below 3) = 0 then return ← pick [.data k, .list (.data k), .opt (.data k)]
      else genTy k 1
  if (← below 2) = 0 then return ⟨true, [← fieldsOf 1 3 false]⟩
  let first ← fieldsOf 0 1 false
  let rest ← (List.range (1 + (← below 2))).mapM fun _ => fieldsOf 0 2 true
  return ⟨false, first :: rest⟩

def genInt : G Int := pick [0, 1, 2, 3, 7, -1, -2, 10, maxInt, minInt + 1]

def genStr : G String := pick ["", "a", "b", "ab"]

def slotsOf (Γ : Ctx) (keep : Slot → Bool) : List Nat :=
  (List.range Γ.length).filter fun i => (Γ[i]?.map keep).getD false

def packed : List Expr → Expr
  | [] => .unit
  | [e] => e
  | e :: es => .pair e (packed es)

partial def genLeaf (ds : List Decl) (Γ : Ctx) (t : Ty) : G Expr := do
  let vars := slotsOf Γ (·.ty = t)
  if vars ≠ [] ∧ (← below 4) ≠ 0 then return .var (← pick vars)
  match t with
  | .unit => return .unit
  | .int => return .int (← genInt)
  | .bool => return .bool ((← below 2) = 0)
  | .str => return .str (← genStr)
  | .opt s => if (← below 2) = 0 then return .none s else return .some (← genLeaf ds Γ s)
  | .res s =>
    if (← below 2) = 0 then return .err s (.str (← genStr)) else return .ok (← genLeaf ds Γ s)
  | .pair a b => return .pair (← genLeaf ds Γ a) (← genLeaf ds Γ b)
  | .list s =>
    let items ← (List.range (← below 4)).mapM fun _ => genLeaf ds Γ s
    return items.foldr .cons (.nil s)
  | .data k =>
    let tys := ((ds[k]?.bind (·.cases[0]?))).getD []
    return .data k 0 (packed (← tys.mapM (genLeaf ds Γ)))
  | .fn a b => return .lam a (← genLeaf ds (⟨.fixed, a⟩ :: captured Γ) b)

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
  | .data k =>
    let cases := (ds[k]?.map (·.cases)).getD []
    let c ← below cases.length
    return .ctor k c (packedPat (← (cases.getD c []).mapM (genPat ds (n - 1))))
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

def genPats (W : World) (s : Ty) : G (List Pat) := do
  let ds := W.decls
  let from' ← if ← slip "pattern-of-another-type" 6 then genTy ds.length 1 else pure s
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

structure Sig where
  param : Ty
  ret : Ty
deriving Inhabited

partial def genExpr (W : World) (sigs : List Sig) (ρ : Option Ty) (n : Nat) (Γ : Ctx) (t : Ty) : G Expr := do
  let ds := W.decls
  let D := ds.length
  if n = 0 then return ← genLeaf ds Γ t
  let t ← if ← slip "value-of-another-type" 25 then genTy D 1 else pure t
  let sub := genExpr W sigs ρ (n - 1)
  let cells := slotsOf Γ (·.mode = .cell)
  let target : G (Option Nat) := do
    let cells ← if ← slip "assign-to-let" 3 then pure (List.range Γ.length) else pure cells
    if cells = [] then return none else return some (← pick cells)
  let tyAt (i : Nat) : Ty := (Γ[i]?.map (·.ty)).getD .int
  let lambda (a b : Ty) : G Expr := do
    return .lam a (← genExpr W sigs none (n - 1) (⟨.fixed, a⟩ :: captured Γ) b)
  match ← below 27 with
  | 0 | 1 | 2 | 3 =>
    let s ← genAnyTy D 2
    let ann := if (← below 3) = 0 then none else some s
    let e ← sub Γ s
    let mu := (← below 2) = 0
    return .letE mu ann e (← sub (⟨if mu then .cell else .fixed, s⟩ :: Γ) t)
  | 4 | 5 | 6 =>
    match ← target with
    | some i => return .assign i (← sub Γ (tyAt i)) (← sub Γ t)
    | none => return .ite (← sub Γ .bool) (← sub Γ t) (← sub Γ t)
  | 7 | 8 =>
    match ← target with
    | some i =>
      let a ← genTy D 1
      return .each (← sub Γ (.list a)) i (← sub (⟨.fixed, a⟩ :: Γ) (tyAt i)) (← sub Γ t)
    | none => genLeaf ds Γ t
  | 9 | 10 | 11 | 12 =>
    let vars := slotsOf Γ fun _ => true
    let i ← pick vars
    let (s, e) ← match Γ[i]?, (← below 2) with
      | some s, 0 => pure (s.ty, Expr.var i)
      | _, _ => do let s ← genTy D 2; pure (s, ← sub Γ s)
    let mut arms : List (Pat × Expr) := []
    for p in ← genPats W s do
      let bs := (patTy W p s).getD (List.replicate p.binders .int)
      arms := arms ++ [(p, ← sub (fixed bs ++ Γ) t)]
    return .matchE e (arms.foldr (fun (p, e) rest => .cons p e rest) .nil)
  | 13 => return .ite (← sub Γ .bool) (← sub Γ t) (← sub Γ t)
  | 14 =>
    let s ← genTy D 1
    if (← below 2) = 0 then return .fst (← sub Γ (.pair t s))
    else return .snd (← sub Γ (.pair s t))
  | 15 => return .orElse (← sub Γ (if (← below 2) = 0 then .opt t else .res t)) (← sub Γ t)
  | 16 =>
    let slipped ← match ρ with
      | some (.res _) => pure true
      | some _ => slip "propagate-outside-result" 3
      | none => pure false
    if slipped then return .prop (← sub Γ (.res t)) else genLeaf ds Γ t
  | 17 | 18 =>
    let calls := (List.range sigs.length).filter fun i => (sigs[i]?.map fun s => decide (s.ret = t)).getD false
    if calls = [] then genLeaf ds Γ t
    else
      let f ← pick calls
      return .call f (← sub Γ ((sigs[f]?.map (·.param)).getD .int))
  | 19 | 20 =>
    let here := slotsOf Γ fun s => match s.ty with
      | .fn _ b => decide (b = t)
      | _ => false
    if here ≠ [] then
      let i ← pick here
      let a := match tyAt i with
        | .fn a _ => a
        | _ => .int
      return .app (.var i) (← sub Γ a)
    else
      let a ← genTy D 1
      return .app (← sub Γ (.fn a t)) (← sub Γ a)
  | 21 =>
    let owners := (List.range D).filter fun k => ((W.recordTys k).map (·.contains t)).getD false
    if owners = [] then genLeaf ds Γ t
    else
      let k ← pick owners
      let ts := (W.recordTys k).getD []
      let i ← pick ((List.range ts.length).filter fun i => ts[i]? = some t)
      return .field (← sub Γ (.data k)) i ts.length
  | _ =>
    match t with
    | .unit => return .unit
    | .int =>
      if (← below 5) = 0 then return .len (← sub Γ (.list (← genAnyTy D 1)))
      return .op (← pick [.add, .sub, .mul, .add, .sub, .div]) (← sub Γ .int) (← sub Γ .int)
    | .str => return .op .cat (← sub Γ .str) (← sub Γ .str)
    | .bool =>
      match ← below 5 with
      | 0 => return .and (← sub Γ .bool) (← sub Γ .bool)
      | 1 => return .or (← sub Γ .bool) (← sub Γ .bool)
      | 2 => return .op .lt (← sub Γ .int) (← sub Γ .int)
      | _ =>
        let s ← if ← slip "compare-functions" 3 then pure (.fn .int .int) else genTy D 2
        return .op (← pick [.eq, .ne]) (← sub Γ s) (← sub Γ s)
    | .opt s =>
      if (← below 2) = 0 then return .get (← sub Γ (.list s)) (← sub Γ .int)
      return .some (← sub Γ s)
    | .res s => return .ok (← sub Γ s)
    | .pair a b => return .pair (← sub Γ a) (← sub Γ b)
    | .list s =>
      match ← below 6 with
      | 0 | 1 =>
        let a ← genTy D 1
        return .map (← sub Γ (.list a)) (← if (← below 3) = 0 then sub Γ (.fn a s) else lambda a s)
      | 2 =>
        return .filter (← sub Γ t) (← if (← below 3) = 0 then sub Γ (.fn s .bool) else lambda s .bool)
      | 3 => return .op .cat (← sub Γ t) (← sub Γ t)
      | _ => return .cons (← sub Γ s) (← sub Γ t)
    | .data k =>
      match W.recordTys k with
      | some ts =>
        if (← below 2) = 0 then
          let i ← below ts.length
          return .update (← sub Γ t) i ts.length (← sub Γ (ts.getD i .int))
        return .data k 0 (packed (← ts.mapM (sub Γ)))
      | none =>
        let cases := (ds[k]?.map (·.cases)).getD []
        let c ← below cases.length
        return .data k c (packed (← (cases.getD c []).mapM (sub Γ)))
    | .fn a b => lambda a b

def genProg : G Prog := do
  let mut ds : List Decl := []
  for k in List.range (← below 3) do
    ds := ds ++ [← genDecl k]
  let mut sigs : List Sig := []
  let mut fns : List Fn := []
  for _ in List.range (← below 3) do
    let s : Sig := ⟨← genAnyTy ds.length 1, ← genAnyTy ds.length 2⟩
    let body ← genExpr ⟨ds, fns⟩ sigs (some s.ret) 3 [⟨.fixed, s.param⟩] s.ret
    sigs := sigs ++ [s]
    fns := fns ++ [⟨s.param, s.ret, body⟩]
  let ret ← genTy ds.length 2
  let W : World := ⟨ds, fns⟩
  return ⟨W, ret, ← genExpr W sigs (some ret) 4 [] ret⟩

def progAt (seed : Nat) : Prog × String :=
  let (p, g) := genProg.run ⟨seed * 1000003 + 17, if seed % 2 = 0 then 0 else 1, "-"⟩
  (p, g.mark)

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
