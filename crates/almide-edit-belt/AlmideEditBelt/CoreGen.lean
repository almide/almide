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

def genTy : Nat → G Ty
  | 0 => pick [.int, .int, .bool, .str]
  | n + 1 => do
    match ← below 7 with
    | 0 => return .opt (← genTy n)
    | 1 => return .res (← genTy n)
    | 2 => return .pair (← genTy n) (← genTy n)
    | _ => genTy 0

def genInt : G Int := pick [0, 1, 2, 3, 7, -1, -2, 10, maxInt, minInt + 1]

def genStr : G String := pick ["", "a", "b", "ab"]

def slotsOf (Γ : Ctx) (keep : Slot → Bool) : List Nat :=
  (List.range Γ.length).filter fun i => (Γ[i]?.map keep).getD false

def genLeaf (Γ : Ctx) (t : Ty) : G Expr := do
  let vars := slotsOf Γ (·.ty = t)
  if vars ≠ [] ∧ (← below 4) ≠ 0 then return .var (← pick vars)
  match t with
  | .int => return .int (← genInt)
  | .bool => return .bool ((← below 2) = 0)
  | .str => return .str (← genStr)
  | .opt s => if (← below 2) = 0 then return .none s else return .some (← genLeaf Γ s)
  | .res s => if (← below 2) = 0 then return .err s (.str (← genStr)) else return .ok (← genLeaf Γ s)
  | .pair a b => return .pair (← genLeaf Γ a) (← genLeaf Γ b)

def genPat : Nat → Ty → G Pat
  | 0, _ => pick [.wild, .bind]
  | n + 1, t => do
    if (← below 4) = 0 then return ← pick [.wild, .bind]
    match t with
    | .int => return .int (← pick [0, 1, 2, 3, 7])
    | .bool => return .bool ((← below 2) = 0)
    | .str => return .str (← genStr)
    | .opt s => if (← below 2) = 0 then return .none else return .some (← genPat n s)
    | .res s => if (← below 2) = 0 then return .err (← genPat n .str) else return .ok (← genPat n s)
    | .pair a b => return .pair (← genPat n a) (← genPat n b)

def named : Pat → G Pat
  | .wild => pick [.wild, .bind, .bind]
  | .some p => return .some (← named p)
  | .ok p => return .ok (← named p)
  | .err p => return .err (← named p)
  | .pair p q => return .pair (← named p) (← named q)
  | p => return p

def genPats (s : Ty) : G (List Pat) := do
  let patTy ← if ← slip "pattern-of-another-type" 6 then genTy 1 else pure s
  let first ← (List.range (← below 3)).mapM fun _ => genPat 2 patTy
  let last ← if (← below 2) = 0 then pure [← pick [.wild, .bind]]
    else
      let shapes := refine .wild s
      let shapes ← if (← below 3) = 0 then pure (shapes.flatMap fun p => refine p s) else pure shapes
      shapes.mapM named
  let all := first ++ last
  let all ← if ← slip "missing-arm" 4 then pure (all.eraseIdx (← below all.length)) else pure all
  if ← slip "dead-arm" 4 then return all
  return all.foldl (fun kept p => if dead kept p s then kept else kept ++ [p]) []

structure Sig where
  param : Ty
  ret : Ty
deriving Inhabited

def genExpr (sigs : List Sig) (ρ : Ty) : Nat → Ctx → Ty → G Expr
  | 0, Γ, t => genLeaf Γ t
  | n + 1, Γ, t => do
    let t ← if ← slip "value-of-another-type" 25 then genTy 1 else pure t
    let sub := genExpr sigs ρ n
    let cells := slotsOf Γ (·.mu)
    let calls := (List.range sigs.length).filter fun i => (sigs[i]?.map fun s => decide (s.ret = t)).getD false
    match ← below 18 with
    | 0 | 1 | 2 =>
      let s ← genTy 2
      let ann := if (← below 3) = 0 then none else some s
      let e ← sub Γ s
      let mu := (← below 2) = 0
      return .letE mu ann e (← sub (⟨mu, s⟩ :: Γ) t)
    | 3 | 4 | 5 =>
      let cells ← if ← slip "assign-to-let" 3 then pure (List.range Γ.length) else pure cells
      if cells = [] then return .ite (← sub Γ .bool) (← sub Γ t) (← sub Γ t)
      let i ← pick cells
      let s := (Γ[i]?.map (·.ty)).getD .int
      return .assign i (← sub Γ s) (← sub Γ t)
    | 6 | 7 | 8 | 9 =>
      let vars := slotsOf Γ fun _ => true
      let i ← pick vars
      let known := (Γ[i]?.map (·.ty))
      let (s, e) ← match known, (← below 2) with
        | some s, 0 => pure (s, Expr.var i)
        | _, _ => do let s ← genTy 2; pure (s, ← sub Γ s)
      let pats ← genPats s
      let mut arms : List (Pat × Expr) := []
      for p in pats do
        let bs := (patTy p s).getD (List.replicate p.binders .int)
        arms := arms ++ [(p, ← sub (frozen bs ++ Γ) t)]
      return .matchE e (arms.foldr (fun (p, e) rest => .cons p e rest) .nil)
    | 10 => return .ite (← sub Γ .bool) (← sub Γ t) (← sub Γ t)
    | 11 =>
      let s ← genTy 1
      if (← below 2) = 0 then return .fst (← sub Γ (.pair t s))
      else return .snd (← sub Γ (.pair s t))
    | 12 => return .orElse (← sub Γ (if (← below 2) = 0 then .opt t else .res t)) (← sub Γ t)
    | 13 =>
      let may := match ρ with
        | .res _ => true
        | _ => false
      let slipped ← slip "propagate-outside-result" 3
      if may || slipped then return .prop (← sub Γ (.res t))
      else genLeaf Γ t
    | 14 | 15 =>
      if calls = [] then genLeaf Γ t
      else
        let f ← pick calls
        return .call f (← sub Γ ((sigs[f]?.map (·.param)).getD .int))
    | _ =>
      match t with
      | .int => return .op (← pick [.add, .sub, .mul, .add, .sub, .div]) (← sub Γ .int) (← sub Γ .int)
      | .str => return .op .cat (← sub Γ .str) (← sub Γ .str)
      | .bool =>
        match ← below 5 with
        | 0 => return .and (← sub Γ .bool) (← sub Γ .bool)
        | 1 => return .or (← sub Γ .bool) (← sub Γ .bool)
        | 2 => return .op .lt (← sub Γ .int) (← sub Γ .int)
        | _ =>
          let s ← genTy 1
          return .op (← pick [.eq, .ne]) (← sub Γ s) (← sub Γ s)
      | .opt s => return .some (← sub Γ s)
      | .res s => return .ok (← sub Γ s)
      | .pair a b => return .pair (← sub Γ a) (← sub Γ b)

def genProg : G Prog := do
  let mut sigs : List Sig := []
  let mut fns : List Fn := []
  for _ in List.range (← below 3) do
    let s : Sig := ⟨← genTy 1, ← genTy 2⟩
    let body ← genExpr sigs s.ret 3 [⟨false, s.param⟩] s.ret
    sigs := sigs ++ [s]
    fns := fns ++ [⟨s.param, s.ret, body⟩]
  let ret ← genTy 2
  return ⟨fns, ret, ← genExpr sigs ret 4 [] ret⟩

def progAt (seed : Nat) : Prog × String :=
  let (p, g) := genProg.run ⟨seed * 1000003 + 17, if seed % 2 = 0 then 0 else 1, "-"⟩
  (p, g.mark)

def row (seed : Nat) : String :=
  let (p, mark) := progAt seed
  let said := if p.accepts then
    match p.run 4000 with
    | .val _ v => "value\t" ++ v.text
    | .abort => "abort\t"
    | _ => "BROKEN\t"
  else "refuse\t"
  s!"{seed}\t{mark}\t{said}\t" ++ "\\n".intercalate (p.lines s!"p{seed}")

end AlmideCore
