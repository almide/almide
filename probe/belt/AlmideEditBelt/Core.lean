namespace AlmideCore

inductive Ty where
  | unit | int | bool | str
  | opt (t : Ty)
  | res (t : Ty)
  | pair (a b : Ty)
  | list (t : Ty)
  | data (k : Nat) (a b : Ty)
  | fn (a b : Ty)
  | fn2 (a b c : Ty)
  | dict (k v : Ty)
  | set (k : Ty)
  | tv (i : Nat)
deriving DecidableEq, Repr, Inhabited

@[simp] def Ty.sub (σ : Nat → Ty) : Ty → Ty
  | .unit => .unit
  | .int => .int
  | .bool => .bool
  | .str => .str
  | .opt t => .opt (t.sub σ)
  | .res t => .res (t.sub σ)
  | .pair a b => .pair (a.sub σ) (b.sub σ)
  | .list t => .list (t.sub σ)
  | .data k a b => .data k (a.sub σ) (b.sub σ)
  | .fn a b => .fn (a.sub σ) (b.sub σ)
  | .fn2 a b c => .fn2 (a.sub σ) (b.sub σ) (c.sub σ)
  | .dict k v => .dict (k.sub σ) (v.sub σ)
  | .set k => .set (k.sub σ)
  | .tv i => σ i

theorem sub_sub (σ τ : Nat → Ty) (t : Ty) : (t.sub σ).sub τ = t.sub fun i => (σ i).sub τ := by
  induction t <;> simp [*]

theorem sub_tv (t : Ty) : t.sub .tv = t := by induction t <;> simp [*]

def args (a b : Ty) : Nat → Ty
  | 0 => a
  | 1 => b
  | _ => .unit

theorem args_sub (a b : Ty) (σ : Nat → Ty) : (fun i => (args a b i).sub σ) = args (a.sub σ) (b.sub σ) := by
  funext i
  match i with
  | 0 => rfl
  | 1 => rfl
  | _ + 2 => rfl

def inst (ts : List Ty) (i : Nat) : Ty := ts.getD i .unit

structure Scope where
  ret : Option Ty := none
  eq : List Bool := []
  key : List Bool := []
  protos : List (List Nat) := []

def Ty.eqOk (S : Scope) : Ty → Bool
  | .fn _ _ | .fn2 _ _ _ => false
  | .opt t | .res t | .list t | .set t => t.eqOk S
  | .pair a b | .data _ a b | .dict a b => a.eqOk S && b.eqOk S
  | .tv i => S.eq.getD i false
  | _ => true

structure Decl where
  isRecord : Bool
  vars : Nat
  key : Bool
  cases : List (List Ty)
deriving Inhabited

def Ty.keyOk (ds : List Decl) (S : Scope) : Ty → Bool
  | .fn _ _ | .fn2 _ _ _ | .dict _ _ | .set _ => false
  | .opt t | .res t | .list t => t.keyOk ds S
  | .pair a b => a.keyOk ds S && b.keyOk ds S
  | .data k a b => ((ds[k]?.map (·.key)).getD false) && a.keyOk ds S && b.keyOk ds S
  | .tv i => S.key.getD i false
  | _ => true

def payload : List Ty → Ty
  | [] => .unit
  | [t] => t
  | t :: ts => .pair t (payload ts)

theorem payload_sub (σ : Nat → Ty) : ∀ ts : List Ty, payload (ts.map (·.sub σ)) = (payload ts).sub σ
  | [] => rfl
  | [_] => rfl
  | t :: u :: ts => by
    have := payload_sub σ (u :: ts)
    simp only [List.map_cons] at this ⊢
    simp only [payload, Ty.sub, this]

inductive Pat where
  | wild | bind
  | int (n : Int) | bool (b : Bool) | str (s : String)
  | none | some (p : Pat)
  | ok (p : Pat) | err (p : Pat)
  | pair (p q : Pat)
  | nil | cons (p q : Pat)
  | ctor (k c : Nat) (p : Pat)
deriving DecidableEq, Repr, Inhabited

inductive Op where
  | add | sub | mul | div | cat | eq | ne | lt
  | look | has | drop | put
  | member | insert | remove | union
deriving DecidableEq, Repr, Inhabited

inductive Un where
  | build | keys | vals | entries | size
  | mkSet | members | count
deriving DecidableEq, Repr, Inhabited

inductive Hof where
  | map | filter | vals | sift
deriving DecidableEq, Repr, Inhabited

mutual
inductive Expr where
  | unit
  | int (n : Int) | bool (b : Bool) | str (s : String)
  | var (i : Nat)
  | op (o : Op) (a b : Expr)
  | un (o : Un) (e : Expr)
  | and (a b : Expr) | or (a b : Expr)
  | ite (c a b : Expr)
  | letE (mu : Bool) (ann : Option Ty) (e body : Expr)
  | assign (i : Nat) (e body : Expr)
  | each (xs : Expr) (i : Nat) (e body : Expr)
  | none (t : Ty) | some (e : Expr)
  | ok (e : Expr) | err (t : Ty) (e : Expr)
  | pair (a b : Expr)
  | fst (e : Expr) | snd (e : Expr)
  | matchE (e : Expr) (arms : Arms)
  | orElse (e d : Expr)
  | prop (e : Expr)
  | propOpt (toRes : Bool) (e : Expr)
  | call (f : Nat) (ts : List Ty) (e : Expr)
  | meth (p m : Nat) (e : Expr)
  | nil (t : Ty) | cons (a b : Expr)
  | len (e : Expr) | get (e i : Expr)
  | map (e f : Expr) | filter (e f : Expr)
  | mapVals (e f : Expr) | sift (e f : Expr)
  | data (k c : Nat) (a b : Ty) (e : Expr)
  | field (e : Expr) (i n : Nat)
  | update (e : Expr) (i n : Nat) (v : Expr)
  | lam (a : Ty) (body : Expr)
  | app (f e : Expr)
  | scope (lift : Bool) (body : Expr)
  | tryHof (o : Hof) (e f : Expr)
  | lam2 (a b : Ty) (body : Expr)
  | app2 (f x y : Expr)
  | fold (xs z f : Expr)
  | tryFold (xs z f : Expr)
deriving DecidableEq
inductive Arms where
  | nil
  | cons (p : Pat) (e : Expr) (rest : Arms)
deriving DecidableEq
end

instance : Inhabited Expr := ⟨.int 0⟩

mutual
def Expr.bangs : Expr → Bool
  | .prop _ | .propOpt _ _ => true
  | .op _ a b | .and a b | .or a b | .pair a b | .orElse a b | .cons a b | .get a b | .map a b
  | .filter a b | .mapVals a b | .sift a b | .app a b | .tryHof _ a b
  | .letE _ _ a b | .assign _ a b | .update a _ _ b => a.bangs || b.bangs
  | .ite a b c | .each a _ b c | .app2 a b c | .fold a b c | .tryFold a b c => a.bangs || b.bangs || c.bangs
  | .un _ e | .some e | .ok e | .err _ e | .fst e | .snd e | .call _ _ e | .len e | .data _ _ _ _ e
  | .field e _ _ | .meth _ _ e => e.bangs
  | .matchE e arms => e.bangs || arms.bangs
  | _ => false
def Arms.bangs : Arms → Bool
  | .nil => false
  | .cons _ e rest => e.bangs || rest.bangs
end

def Expr.isTry : Expr → Bool
  | .lam _ (.scope _ _) | .lam2 _ _ (.scope _ _) => true
  | _ => false

def Ty.isRes : Ty → Bool
  | .res _ => true
  | _ => false

def Pat.binders : Pat → Nat
  | .bind => 1
  | .some p | .ok p | .err p | .ctor _ _ p => p.binders
  | .pair p q | .cons p q => p.binders + q.binders
  | _ => 0

def Expr.split : Nat → Expr → List Expr
  | 0, _ => []
  | 1, e => [e]
  | n + 2, .pair a b => a :: b.split (n + 1)
  | _ + 2, e => [e]

def Expr.isVar (i : Nat) : Expr → Bool
  | .var j => i = j
  | _ => false

structure Taker where
  at' : Nat
  arity : Nat
  copy : Nat

def Expr.fills (i : Nat) (s : Option Taker) (e : Expr) : Bool :=
  (s.bind fun s => (e.split s.arity)[s.at']?.map (·.isVar i)).getD false

mutual
def Expr.uses (i : Nat) : Expr → Nat
  | .var j => if i = j then 1 else 0
  | .op _ a b | .and a b | .or a b | .pair a b | .orElse a b | .cons a b | .get a b | .map a b
  | .filter a b | .mapVals a b | .sift a b | .app a b | .tryHof _ a b
  | .assign _ a b | .update a _ _ b => a.uses i + b.uses i
  | .letE _ _ a b => a.uses i + b.uses (i + 1)
  | .ite a b c | .app2 a b c | .fold a b c | .tryFold a b c => a.uses i + b.uses i + c.uses i
  | .each a _ b c => a.uses i + b.uses (i + 1) + c.uses i
  | .un _ e | .some e | .ok e | .err _ e | .fst e | .snd e | .call _ _ e | .len e | .data _ _ _ _ e
  | .field e _ _ | .prop e | .propOpt _ e | .scope _ e | .meth _ _ e => e.uses i
  | .lam _ e => e.uses (i + 1)
  | .lam2 _ _ e => e.uses (i + 2)
  | .matchE e arms => e.uses i + arms.uses i
  | _ => 0
def Arms.uses (i : Nat) : Arms → Nat
  | .nil => 0
  | .cons p e rest => e.uses (i + p.binders) + rest.uses i
end

mutual
def Expr.handled (slots : Nat → Option Taker) (i : Nat) : Expr → Nat
  | .app f e => (if f.isVar i then 1 else 0) + f.handled slots i + e.handled slots i
  | .call f _ e => (if e.fills i (slots f) then 1 else 0) + e.handled slots i
  | .map a b | .filter a b | .mapVals a b | .sift a b =>
    (if b.isVar i then 1 else 0) + a.handled slots i + b.handled slots i
  | .op _ a b | .and a b | .or a b | .pair a b | .orElse a b | .cons a b | .get a b | .tryHof _ a b
  | .assign _ a b | .update a _ _ b => a.handled slots i + b.handled slots i
  | .letE _ _ a b => a.handled slots i + b.handled slots (i + 1)
  | .app2 f a b => (if f.isVar i then 1 else 0) + f.handled slots i + a.handled slots i + b.handled slots i
  | .fold a b f => (if f.isVar i then 1 else 0) + a.handled slots i + b.handled slots i + f.handled slots i
  | .ite a b c | .tryFold a b c => a.handled slots i + b.handled slots i + c.handled slots i
  | .each _ _ _ c => c.handled slots i
  | .un _ e | .some e | .ok e | .err _ e | .fst e | .snd e | .len e | .data _ _ _ _ e
  | .field e _ _ | .prop e | .propOpt _ e | .scope _ e | .meth _ _ e => e.handled slots i
  | .matchE e arms => e.handled slots i + arms.handled slots i
  | _ => 0
def Arms.handled (slots : Nat → Option Taker) (i : Nat) : Arms → Nat
  | .nil => 0
  | .cons p e rest => e.handled slots (i + p.binders) + rest.handled slots i
end

mutual
def Expr.calls : Expr → List (Nat × List Ty)
  | .call f ts e => (f, ts) :: e.calls
  | .op _ a b | .and a b | .or a b | .pair a b | .orElse a b | .cons a b | .get a b | .map a b
  | .filter a b | .mapVals a b | .sift a b | .app a b | .tryHof _ a b
  | .assign _ a b | .update a _ _ b | .letE _ _ a b => a.calls ++ b.calls
  | .ite a b c | .each a _ b c | .app2 a b c | .fold a b c | .tryFold a b c => a.calls ++ b.calls ++ c.calls
  | .un _ e | .some e | .ok e | .err _ e | .fst e | .snd e | .len e | .data _ _ _ _ e
  | .field e _ _ | .prop e | .propOpt _ e | .scope _ e | .lam _ e | .lam2 _ _ e | .meth _ _ e => e.calls
  | .matchE e arms => e.calls ++ arms.calls
  | _ => []
def Arms.calls : Arms → List (Nat × List Ty)
  | .nil => []
  | .cons _ e rest => e.calls ++ rest.calls
end

def Ty.mentions (i : Nat) : Ty → Bool
  | .tv j => i = j
  | .opt a | .res a | .list a | .set a => a.mentions i
  | .pair a b | .fn a b | .dict a b | .data _ a b => a.mentions i || b.mentions i
  | .fn2 a b c => a.mentions i || b.mentions i || c.mentions i
  | _ => false

def forwarded (a : Ty) (i : Nat) : Expr :=
  .lam a (.scope true (.prop (.app (.var (i + 1)) (.var 0))))

def forwarded2 (z a : Ty) (i : Nat) : Expr :=
  .lam2 z a (.scope true (.prop (.app2 (.var (i + 2)) (.var 1) (.var 0))))

mutual
def Expr.passing (slots : Nat → Option Taker) (a' : Ty × Ty) (i : Nat) : Expr → Expr
  | .app (.var j) e => if i = j then .prop (.app (.var j) (e.passing slots a' i)) else .app (.var j) (e.passing slots a' i)
  | .op o a b => .op o (a.passing slots a' i) (b.passing slots a' i)
  | .un o e => .un o (e.passing slots a' i)
  | .and a b => .and (a.passing slots a' i) (b.passing slots a' i)
  | .or a b => .or (a.passing slots a' i) (b.passing slots a' i)
  | .ite c a b => .ite (c.passing slots a' i) (a.passing slots a' i) (b.passing slots a' i)
  | .letE mu ann e b => .letE mu ann (e.passing slots a' i) (b.passing slots a' (i + 1))
  | .assign j e b => .assign j (e.passing slots a' i) (b.passing slots a' i)
  | .each xs j e b => .each xs j e (b.passing slots a' i)
  | .some e => .some (e.passing slots a' i)
  | .ok e => .ok (e.passing slots a' i)
  | .err t e => .err t (e.passing slots a' i)
  | .pair a b => .pair (a.passing slots a' i) (b.passing slots a' i)
  | .fst e => .fst (e.passing slots a' i)
  | .snd e => .snd (e.passing slots a' i)
  | .matchE e arms => .matchE (e.passing slots a' i) (arms.passing slots a' i)
  | .orElse e d => .orElse (e.passing slots a' i) (d.passing slots a' i)
  | .prop e => .prop (e.passing slots a' i)
  | .propOpt toRes e => .propOpt toRes (e.passing slots a' i)
  | .call f ts e =>
    if e.fills i (slots f) then .prop (.call (((slots f).map (·.copy)).getD f) ts (e.passing slots a' i))
    else .call f ts (e.passing slots a' i)
  | .cons a b => .cons (a.passing slots a' i) (b.passing slots a' i)
  | .len e => .len (e.passing slots a' i)
  | .get e j => .get (e.passing slots a' i) (j.passing slots a' i)
  | .map e f =>
    if f.isVar i then .prop (.tryHof .map (e.passing slots a' i) (forwarded a'.1 i))
    else .map (e.passing slots a' i) (f.passing slots a' i)
  | .filter e f =>
    if f.isVar i then .prop (.tryHof .filter (e.passing slots a' i) (forwarded a'.1 i))
    else .filter (e.passing slots a' i) (f.passing slots a' i)
  | .mapVals e f =>
    if f.isVar i then .prop (.tryHof .vals (e.passing slots a' i) (forwarded a'.1 i))
    else .mapVals (e.passing slots a' i) (f.passing slots a' i)
  | .sift e f =>
    if f.isVar i then .prop (.tryHof .sift (e.passing slots a' i) (forwarded a'.1 i))
    else .sift (e.passing slots a' i) (f.passing slots a' i)
  | .data k c a b e => .data k c a b (e.passing slots a' i)
  | .meth q m e => .meth q m (e.passing slots a' i)
  | .field e j n => .field (e.passing slots a' i) j n
  | .update e j n v => .update (e.passing slots a' i) j n (v.passing slots a' i)
  | .app f e => .app (f.passing slots a' i) (e.passing slots a' i)
  | .scope lift e => .scope lift (e.passing slots a' i)
  | .tryHof o e f => .tryHof o (e.passing slots a' i) (f.passing slots a' i)
  | .app2 f x y =>
    if f.isVar i then .prop (.app2 f (x.passing slots a' i) (y.passing slots a' i))
    else .app2 (f.passing slots a' i) (x.passing slots a' i) (y.passing slots a' i)
  | .fold xs z f =>
    if f.isVar i then .prop (.tryFold (xs.passing slots a' i) (z.passing slots a' i) (forwarded2 a'.1 a'.2 i))
    else .fold (xs.passing slots a' i) (z.passing slots a' i) (f.passing slots a' i)
  | .tryFold xs z f => .tryFold (xs.passing slots a' i) (z.passing slots a' i) (f.passing slots a' i)
  | e => e
def Arms.passing (slots : Nat → Option Taker) (a' : Ty × Ty) (i : Nat) : Arms → Arms
  | .nil => .nil
  | .cons p e rest => .cons p (e.passing slots a' (i + p.binders)) (rest.passing slots a' i)
end

structure Fn where
  vars : Nat
  eq : List Bool
  key : List Bool
  params : List Ty
  ret : Ty
  body : Expr
  firstErrorOf : Option Nat := none
  slot : Option Nat := none
  protos : List (List Nat) := []
deriving DecidableEq, Inhabited

def Ty.isFn : Ty → Bool
  | .fn _ _ | .fn2 _ _ _ => true
  | _ => false

def Fn.slotByType (g : Fn) : Option Nat :=
  match (List.range g.params.length).filter fun i => (g.params.getD i .unit).isFn with
  | [i] =>
    match g.params.getD i .unit with
    | .fn _ b | .fn2 _ _ b => if g.firstErrorOf = none ∧ !b.isRes ∧ !g.ret.isRes ∧ !g.body.bangs then some i else none
    | _ => none
  | _ => none

def Fn.takes (g : Fn) (e : Expr) : Bool :=
  match g.slot with
  | some i => ((e.split g.params.length)[i]?.map (·.isTry)).getD false = false
  | none => true

structure Proto where
  meths : List (List Ty × Ty)
  of : Option (Nat × List Ty) := none
deriving Inhabited

structure Generic where
  vars : Nat
  meths : List (List Ty × Ty)
deriving Inhabited

structure Impl where
  decl : Nat
  proto : Nat
  fns : List Nat
deriving Inhabited

structure World where
  decls : List Decl
  fns : List Fn
  protos : List Proto := []
  impls : List Impl := []
  generics : List Generic := []

def World.base (W : World) (p : Nat) : Option Nat := (W.protos[p]?.bind (·.of)).map (·.1)

def World.argsOf (W : World) (p : Nat) : List Ty := ((W.protos[p]?.bind (·.of)).map (·.2)).getD []

def World.serves (W : World) (q p : Nat) : Bool :=
  match W.base p with
  | some g => W.base q == some g
  | none => q == p

def World.impl (W : World) (k p : Nat) : Option Impl :=
  W.impls.find? fun i => i.decl == k && W.serves i.proto p

def World.sig (W : World) (p m : Nat) : Option (List Ty × Ty) :=
  W.protos[p]?.bind (·.meths[m]?)

def World.same (W : World) (θ : Nat → Ty) (q p : Nat) : Bool :=
  W.serves q p && W.argsOf q == (W.argsOf p).map (·.sub θ)

def Ty.meets (W : World) (S : Scope) (θ : Nat → Ty) (p : Nat) : Ty → Bool
  | .data k _ _ => match W.impl k p with
    | some i => W.argsOf i.proto == (W.argsOf p).map (·.sub θ)
    | none => false
  | .tv i => (S.protos.getD i []).any fun q => W.same θ q p
  | _ => false

def Ty.conforms (W : World) (p : Nat) (σ : Nat → Ty) : Ty → Prop
  | .data k _ _ => ∃ i, W.impl k p = some i ∧ W.argsOf i.proto = (W.argsOf p).map (·.sub σ)
  | _ => False

def Meets (W : World) (S : Scope) (σ : Nat → Ty) : Prop :=
  ∀ i p, (S.protos.getD i []).contains p = true → (σ i).conforms W p σ

def Ty.closed : Ty → Bool
  | .tv _ => false
  | .opt a | .res a | .list a | .set a => a.closed
  | .pair a b | .fn a b | .dict a b | .data _ a b => a.closed && b.closed
  | .fn2 a b c => a.closed && b.closed && c.closed
  | _ => true

theorem closed_sub {σ : Nat → Ty} : ∀ {t : Ty}, t.closed = true → t.sub σ = t := by
  intro t h
  induction t <;> simp_all [Ty.closed]

theorem closed_map {σ : Nat → Ty} : ∀ {ts : List Ty}, ts.all Ty.closed = true → ts.map (·.sub σ) = ts
  | [], _ => rfl
  | t :: ts, h => by
    simp only [List.all_cons, Bool.and_eq_true] at h
    simp [closed_sub h.1, closed_map h.2]

def ArgsClosed (W : World) : Prop := ∀ k p i, W.impl k p = some i → (W.argsOf i.proto).all Ty.closed = true

theorem impl_serves {W : World} {q p : Nat} (h : W.serves q p = true) (k : Nat) : W.impl k q = W.impl k p := by
  unfold World.impl
  congr 1
  funext i
  congr 1
  unfold World.serves at h ⊢
  cases hp : W.base p with
  | none => rw [hp] at h; simp at h; subst h; simp [hp]
  | some g => rw [hp] at h; simp at h; rw [h]

theorem meets_conforms {W : World} {S : Scope} {θ σ : Nat → Ty} {p : Nat} {t : Ty} (hc : ArgsClosed W)
    (h : t.meets W S θ p = true) (hm : Meets W S σ) : (t.sub σ).conforms W p (fun j => (θ j).sub σ) := by
  cases t with
  | data k a b =>
    simp only [Ty.meets] at h
    split at h
    · rename_i i hi
      simp only [beq_iff_eq] at h
      refine ⟨i, hi, ?_⟩
      have := hc k p i hi
      rw [← closed_map (σ := σ) this, h, List.map_map]
      congr 1; funext x; simp [sub_sub]
    · simp at h
  | tv i =>
    simp only [Ty.meets, List.any_eq_true] at h
    obtain ⟨q, hq, hs⟩ := h
    simp only [World.same, Bool.and_eq_true, beq_iff_eq] at hs
    have := hm i q (by simpa using hq)
    simp only [Ty.sub]
    revert this
    cases σ i <;> simp only [Ty.conforms] <;> try exact id
    rename_i k a b
    rintro ⟨i', hi', ha⟩
    refine ⟨i', by rw [← impl_serves hs.1]; exact hi', ?_⟩
    rw [ha, hs.2, List.map_map]
    congr 1; funext x; simp [sub_sub]
  | _ => simp [Ty.meets] at h

def selfIx : Nat := 9

def selfAt (s : Ty) (j : Nat) : Ty := if j = selfIx then s else .tv j

def instS (ts : List Ty) (j : Nat) : Ty := if j = selfIx then .tv selfIx else inst ts j

def Ty.closedS : Ty → Bool
  | .tv i => i == selfIx
  | .opt a | .res a | .list a | .set a => a.closedS
  | .pair a b | .fn a b | .dict a b | .data _ a b => a.closedS && b.closedS
  | .fn2 a b c => a.closedS && b.closedS && c.closedS
  | _ => true

theorem sub_ext {σ τ : Nat → Ty} (t : Ty) (h : ∀ i, t.mentions i = true → σ i = τ i) : t.sub σ = t.sub τ := by
  induction t with
  | tv j => exact h j (by simp [Ty.mentions])
  | opt a ih | res a ih | list a ih | set a ih =>
    simp only [Ty.sub]; rw [ih fun i hi => h i (by simpa [Ty.mentions] using hi)]
  | pair a b iha ihb | fn a b iha ihb | dict a b iha ihb | data _ a b iha ihb =>
    simp only [Ty.sub]
    rw [iha fun i hi => h i (by simp [Ty.mentions, hi]), ihb fun i hi => h i (by simp [Ty.mentions, hi])]
  | fn2 a b c iha ihb ihc =>
    simp only [Ty.sub]
    rw [iha fun i hi => h i (by simp [Ty.mentions, hi]), ihb fun i hi => h i (by simp [Ty.mentions, hi]),
      ihc fun i hi => h i (by simp [Ty.mentions, hi])]
  | _ => rfl

theorem closedS_mentions {i : Nat} : ∀ {t : Ty}, t.closedS = true → t.mentions i = true → i = selfIx := by
  intro t
  induction t with
  | tv j =>
    intro h1 h2
    simp only [Ty.closedS, Ty.mentions, beq_iff_eq, decide_eq_true_eq] at h1 h2
    exact h2.trans h1
  | opt a ih | res a ih | list a ih | set a ih => intro h1 h2; exact ih h1 h2
  | pair a b iha ihb | fn a b iha ihb | dict a b iha ihb | data _ a b iha ihb =>
    intro h1 h2
    simp only [Ty.closedS, Ty.mentions, Bool.and_eq_true, Bool.or_eq_true] at h1 h2
    rcases h2 with h2 | h2
    · exact iha h1.1 h2
    · exact ihb h1.2 h2
  | fn2 a b c iha ihb ihc =>
    intro h1 h2
    simp only [Ty.closedS, Ty.mentions, Bool.and_eq_true, Bool.or_eq_true] at h1 h2
    rcases h2 with (h2 | h2) | h2
    · exact iha h1.1.1 h2
    · exact ihb h1.1.2 h2
    · exact ihc h1.2 h2
  | _ => intro _ h2; simp [Ty.mentions] at h2

theorem closedS_ext {σ τ : Nat → Ty} {t : Ty} (h : t.closedS = true) (he : σ selfIx = τ selfIx) : t.sub σ = t.sub τ :=
  sub_ext t fun i hi => by rw [closedS_mentions h hi]; exact he

theorem closed_mentions {i : Nat} : ∀ {t : Ty}, t.closed = true → t.mentions i = false := by
  intro t
  induction t <;> simp_all [Ty.closed, Ty.mentions]

def selfTy (as : List Ty) (t : Ty) : Ty :=
  if as.isEmpty then t else match t with | .pair s _ => s | _ => .unit

def World.slotTable (W : World) (slots : List (Option Nat)) (f : Nat) : Option Taker :=
  (slots.getD f none).map fun i =>
    ⟨i, ((W.fns[f]?).map (·.params.length)).getD 0,
      ((List.range W.fns.length).find? fun j => (W.fns[j]?.bind (·.firstErrorOf)) = some f).getD f⟩

def World.slots (W : World) : List (Option Nat) :=
  (List.range W.fns.length).foldl (fun slots _ =>
    (W.fns.zip slots).map fun (g, s) =>
      s.filter fun i => g.body.uses i = g.body.handled (W.slotTable slots) i) (W.fns.map (·.slotByType))

def World.firstError (W : World) (k : Nat) : Option Fn :=
  W.fns[k]?.bind fun g => g.slot.map fun i =>
    let a := match g.params.getD i .unit with | .fn a _ => (a, .unit) | .fn2 a b _ => (a, b) | _ => (.unit, .unit)
    let body := g.body.passing (W.slotTable (W.fns.map (·.slot))) a i
    { g with
      params := g.params.modify i fun | .fn a b => .fn a (.res b) | .fn2 a b c => .fn2 a b (.res c) | t => t
      ret := .res g.ret
      body := if body.bangs then .scope true body else .ok body
      firstErrorOf := some k
      slot := none }

structure Flow where
  source : Nat × Nat
  target : Nat × Nat
  grows : Bool

def World.flows (W : World) : List Flow :=
  W.fns.zipIdx.flatMap fun (g, k) => g.body.calls.flatMap fun (f, ts) =>
    let vars := ((W.fns[f]?).map (·.vars)).getD 0
    (ts.take vars).zipIdx.flatMap fun (t, j) =>
      ((List.range g.vars).filter (t.mentions ·)).map fun i => ⟨(k, i), (f, j), decide (t ≠ .tv i)⟩

def reaches (flows : List Flow) (a b : Nat × Nat) : Bool :=
  (flows.foldl (fun seen _ =>
    flows.foldl (fun seen f => if f.source ∈ seen ∧ f.target ∉ seen then f.target :: seen else seen) seen) [a]).contains b

def World.growsForever (W : World) : Bool :=
  W.flows.any fun f => f.grows && reaches W.flows f.target f.source

def World.firstErrorsOk (W : World) : Bool :=
  !W.growsForever && decide (W.fns.map (·.slot) = W.slots) && W.fns.all fun g =>
    match g.firstErrorOf with
    | some k => decide (W.firstError k = some g)
    | none => true

def World.slotted (W : World) : World :=
  { W with fns := (W.fns.zip W.slots).map fun (g, s) => { g with slot := s } }

def World.copied (W : World) : World :=
  { W with fns := W.fns.map fun g =>
      match g.firstErrorOf with
      | some k => (W.firstError k).getD g
      | none => g }

def World.withFirstErrors (W : World) : World :=
  let W := W.slotted
  let missing := (List.range W.fns.length).filter fun k =>
    ((W.fns[k]?.bind (·.slot)).isSome) && !(W.fns.any fun g => g.firstErrorOf = some k)
  ({ W with fns := W.fns ++ missing.map fun k => { W.fns.getD k default with firstErrorOf := some k, slot := none } } : World).copied

def World.caseTy (W : World) (k c : Nat) (a b : Ty) : Option Ty :=
  W.decls[k]?.bind fun d => d.cases[c]?.map fun ts => (payload ts).sub (args a b)

def World.recordTys (W : World) (k : Nat) (a b : Ty) : Option (List Ty) :=
  W.decls[k]?.bind fun d => if d.isRecord then d.cases[0]?.map (·.map (·.sub (args a b))) else none

theorem caseTy_sub {W : World} {k c : Nat} {a b t : Ty} (σ : Nat → Ty) (h : W.caseTy k c a b = some t) :
    W.caseTy k c (a.sub σ) (b.sub σ) = some (t.sub σ) := by
  simp only [World.caseTy, Option.bind_eq_some_iff, Option.map_eq_some_iff] at h ⊢
  obtain ⟨d, hd, ts, hts, rfl⟩ := h
  exact ⟨d, hd, ts, hts, by rw [sub_sub, args_sub]⟩

theorem recordTys_sub {W : World} {k : Nat} {a b : Ty} {ts : List Ty} (σ : Nat → Ty)
    (h : W.recordTys k a b = some ts) :
    W.recordTys k (a.sub σ) (b.sub σ) = some (ts.map (·.sub σ)) := by
  simp only [World.recordTys, Option.bind_eq_some_iff] at h ⊢
  obtain ⟨d, hd, h⟩ := h
  refine ⟨d, hd, ?_⟩
  split at h
  · rename_i hr
    rw [if_pos hr]
    simp only [Option.map_eq_some_iff] at h ⊢
    obtain ⟨us, hus, rfl⟩ := h
    refine ⟨us, hus, ?_⟩
    simp only [List.map_map]
    apply List.map_congr_left
    intro u _
    simp only [Function.comp, sub_sub, args_sub]
  · simp at h

def minInt : Int := -9223372036854775808
def maxInt : Int := 9223372036854775807

def inRange (n : Int) : Bool := decide (minInt ≤ n) && decide (n ≤ maxInt)

def wrap (n : Int) : Int := (n + 9223372036854775808) % 18446744073709551616 - 9223372036854775808

theorem wrap_in_range (n : Int) : inRange (wrap n) = true := by
  simp only [inRange, wrap, minInt, maxInt, Bool.and_eq_true, decide_eq_true_eq]
  omega

inductive Val where
  | unit
  | int (n : Int) | bool (b : Bool) | str (s : String)
  | none | some (v : Val)
  | ok (v : Val) | err (s : String)
  | pair (a b : Val)
  | nil | cons (v w : Val)
  | data (k c : Nat) (v : Val)
  | dict (v : Val)
  | set (v : Val)
  | loc (l : Nat)
  | clo (env : Val) (body : Expr)

instance : Inhabited Val := ⟨.unit⟩

def selfVal (as : List Ty) (v : Val) : Val :=
  if as.isEmpty then v else match v with | .pair a _ => a | _ => .unit

def anyOf (p : Val → Bool) : Val → Bool
  | .cons v w => p v || anyOf p w
  | _ => false

def Val.count : Val → Nat
  | .cons _ w => w.count + 1
  | _ => 0

mutual
def same : Val → Val → Bool
  | .unit, .unit => true
  | .int a, .int b => decide (a = b)
  | .bool a, .bool b => decide (a = b)
  | .str a, .str b => decide (a = b)
  | .none, .none => true
  | .some a, .some b => same a b
  | .ok a, .ok b => same a b
  | .err a, .err b => decide (a = b)
  | .pair a b, .pair c d => same a c && same b d
  | .nil, .nil => true
  | .cons a b, .cons c d => same a c && same b d
  | .data k c v, .data j d w => decide (k = j) && decide (c = d) && same v w
  | .dict a, .dict b => decide (a.count = b.count) && within a b
  | .set a, .set b => decide (a.count = b.count) && within a b
  | _, _ => false
def within : Val → Val → Bool
  | .cons v w, d => anyOf (fun u => same v u) d && within w d
  | _, _ => true
end

def lookIn (k : Val) : Val → Option Val
  | .cons (.pair a v) w => if same k a then some v else lookIn k w
  | _ => none

def dropIn (k : Val) : Val → Val
  | .cons (.pair a v) w => if same k a then w else .cons (.pair a v) (dropIn k w)
  | w => w

def putIn (k v : Val) : Val → Val
  | .cons (.pair a u) w => if same k a then .cons (.pair a v) w else .cons (.pair a u) (putIn k v w)
  | _ => .cons (.pair k v) .nil

def addIn (k : Val) : Val → Val
  | .cons a w => if same k a then .cons a w else .cons a (addIn k w)
  | _ => .cons k .nil

def delIn (k : Val) : Val → Val
  | .cons a w => if same k a then w else .cons a (delIn k w)
  | w => w

def addAll : Val → Val → Val
  | .cons k w, s => addAll w (addIn k s)
  | _, s => s

def buildFrom : Val → Val → Val
  | .cons (.pair k v) w, d => buildFrom w (putIn k v d)
  | _, d => d

def keysOf : Val → Val
  | .cons (.pair k _) w => .cons k (keysOf w)
  | _ => .nil

def valsOf : Val → Val
  | .cons (.pair _ v) w => .cons v (valsOf w)
  | _ => .nil

def rezip : Val → Val → Val
  | .cons (.pair k _) w, .cons v u => .cons (.pair k v) (rezip w u)
  | _, _ => .nil

def Val.push : List Val → Val → Val
  | [], w => w
  | v :: vs, w => .cons v (Val.push vs w)

def cellAt : Val → Nat → Option Val
  | .cons v _, 0 => some v
  | .cons _ w, i + 1 => cellAt w i
  | _, _ => none

def spread : Nat → Val → List Val
  | 0, _ => []
  | 1, v => [v]
  | n + 2, .pair a b => a :: spread (n + 1) b
  | _, _ => []

def Val.append : Val → Val → Val
  | .cons v w, u => .cons v (w.append u)
  | _, u => u

def nthOf : Nat → Nat → Val → Option Val
  | 0, 1, v => some v
  | 0, _ + 2, .pair a _ => some a
  | i + 1, n + 2, .pair _ b => nthOf i (n + 1) b
  | _, _, _ => none

def setNthOf : Nat → Nat → Val → Val → Option Val
  | 0, 1, _, w => some w
  | 0, _ + 2, .pair _ b, w => some (.pair w b)
  | i + 1, n + 2, .pair a b, w => (setNthOf i (n + 1) b w).map (.pair a)
  | _, _, _, _ => none

def joined {α : Type} : Option (List α) → Option (List α) → Option (List α)
  | some xs, some ys => some (xs ++ ys)
  | _, _ => none

theorem joined_some {α : Type} {a b : Option (List α)} :
    (joined a b).isSome = (a.isSome && b.isSome) := by cases a <;> cases b <;> rfl

theorem joined_eq {α : Type} {a b : Option (List α)} {c : List α} (h : joined a b = some c) :
    ∃ x y, a = some x ∧ b = some y ∧ x ++ y = c := by
  cases a <;> cases b <;> simp [joined] at h ⊢; exact h

def patTy (W : World) : Pat → Ty → Option (List Ty)
  | .wild, _ => some []
  | .bind, t => some [t]
  | .int n, .int => if inRange n then some [] else none
  | .bool _, .bool => some []
  | .str _, .str => some []
  | .none, .opt _ => some []
  | .some p, .opt t => patTy W p t
  | .ok p, .res t => patTy W p t
  | .err p, .res _ => patTy W p .str
  | .pair p q, .pair s t =>
    joined (patTy W p s) (patTy W q t)
  | .nil, .list _ => some []
  | .cons p q, .list t =>
    joined (patTy W p t) (patTy W q (.list t))
  | .ctor k c p, .data j a b =>
    if k = j then
      match W.caseTy k c a b with
      | some t => patTy W p t
      | none => none
    else none
  | _, _ => none

def patMatch : Pat → Val → Option (List Val)
  | .wild, _ => some []
  | .bind, v => some [v]
  | .int n, .int m => if n = m then some [] else none
  | .bool a, .bool b => if a = b then some [] else none
  | .str a, .str b => if a = b then some [] else none
  | .none, .none => some []
  | .some p, .some v => patMatch p v
  | .ok p, .ok v => patMatch p v
  | .err p, .err s => patMatch p (.str s)
  | .pair p q, .pair a b =>
    joined (patMatch p a) (patMatch q b)
  | .nil, .nil => some []
  | .cons p q, .cons a b =>
    joined (patMatch p a) (patMatch q b)
  | .ctor k c p, .data j d v => if k = j ∧ c = d then patMatch p v else none
  | _, _ => none

def covers : Pat → Pat → Bool
  | .wild, _ => true
  | .bind, _ => true
  | .int a, .int b => decide (a = b)
  | .bool a, .bool b => decide (a = b)
  | .str a, .str b => decide (a = b)
  | .none, .none => true
  | .some p, .some q => covers p q
  | .ok p, .ok q => covers p q
  | .err p, .err q => covers p q
  | .pair p q, .pair r s => covers p r && covers q s
  | .nil, .nil => true
  | .cons p q, .cons r s => covers p r && covers q s
  | .ctor k c p, .ctor j d q => decide (k = j ∧ c = d) && covers p q
  | _, _ => false

def refine (W : World) : Pat → Ty → List Pat
  | .wild, .bool => [.bool true, .bool false]
  | .wild, .opt _ => [.none, .some .wild]
  | .wild, .res _ => [.ok .wild, .err .wild]
  | .wild, .pair _ _ => [.pair .wild .wild]
  | .wild, .list _ => [.nil, .cons .wild .wild]
  | .wild, .data k _ _ =>
    match W.decls[k]? with
    | some d => (List.range d.cases.length).map (.ctor k · .wild)
    | none => [.wild]
  | .some p, .opt t => (refine W p t).map .some
  | .ok p, .res t => (refine W p t).map .ok
  | .err p, .res _ => (refine W p .str).map .err
  | .pair p q, .pair s t => (refine W p s).flatMap fun a => (refine W q t).map (.pair a)
  | .cons p q, .list t => (refine W p t).flatMap fun a => (refine W q (.list t)).map (.cons a)
  | .ctor k c p, .data _ a b =>
    match W.caseTy k c a b with
    | some t => (refine W p t).map (.ctor k c)
    | none => [.ctor k c p]
  | p, _ => [p]

def exhausts (W : World) : Nat → List Pat → Pat → Ty → Bool
  | 0, arms, space, _ => arms.any (covers · space)
  | fuel + 1, arms, space, t =>
    arms.any (covers · space) || (refine W space t).all (exhausts W fuel arms · t)

def Pat.bare : Pat → Pat
  | .bind => .wild
  | .some p => .some p.bare
  | .ok p => .ok p.bare
  | .err p => .err p.bare
  | .pair p q => .pair p.bare q.bare
  | .cons p q => .cons p.bare q.bare
  | .ctor k c p => .ctor k c p.bare
  | p => p

def Pat.depth : Pat → Nat
  | .some p | .ok p | .err p | .ctor _ _ p => p.depth + 1
  | .pair p q | .cons p q => max p.depth q.depth + 1
  | .wild | .bind => 0
  | _ => 1

def deepest (ps : List Pat) : Nat := ps.foldl (fun n p => max n p.depth) 0

def dead (W : World) (before : List Pat) (p : Pat) (s : Ty) : Bool :=
  exhausts W (deepest before + 1) before p.bare s

def allReached (W : World) (s : Ty) : List Pat → List Pat → Bool
  | _, [] => true
  | before, p :: rest => !dead W before p s && allReached W s (before ++ [p]) rest

def unTy (W : World) (S : Scope) : Un → Ty → Option Ty
  | .build, .list (.pair k v) => if k.keyOk W.decls S then some (.dict k v) else none
  | .keys, .dict k _ => some (.list k)
  | .vals, .dict _ v => some (.list v)
  | .entries, .dict k v => some (.list (.pair k v))
  | .size, .dict _ _ => some .int
  | .mkSet, .list k => if k.keyOk W.decls S then some (.set k) else none
  | .members, .set k => some (.list k)
  | .count, .set _ => some .int
  | _, _ => none

def opTy (W : World) (S : Scope) : Op → Ty → Ty → Option Ty
  | .add, .int, .int => some .int
  | .sub, .int, .int => some .int
  | .mul, .int, .int => some .int
  | .div, .int, .int => some .int
  | .cat, .str, .str => some .str
  | .cat, .list a, .list b => if a = b then some (.list a) else none
  | .eq, a, b => if a = b ∧ a.eqOk S then some .bool else none
  | .ne, a, b => if a = b ∧ a.eqOk S then some .bool else none
  | .lt, .int, .int => some .bool
  | .look, .dict k v, t => if k = t ∧ k.keyOk W.decls S then some (.opt v) else none
  | .has, .dict k _, t => if k = t ∧ k.keyOk W.decls S then some .bool else none
  | .drop, .dict k v, t => if k = t ∧ k.keyOk W.decls S then some (.dict k v) else none
  | .put, .dict k v, .pair t u => if (k = t ∧ v = u) ∧ k.keyOk W.decls S then some (.dict k v) else none
  | .member, .set k, t => if k = t ∧ k.keyOk W.decls S then some .bool else none
  | .insert, .set k, t => if k = t ∧ k.keyOk W.decls S then some (.set k) else none
  | .remove, .set k, t => if k = t ∧ k.keyOk W.decls S then some (.set k) else none
  | .union, .set k, .set t => if k = t ∧ k.keyOk W.decls S then some (.set k) else none
  | _, _, _ => none

def Arms.pats : Arms → List Pat
  | .nil => []
  | .cons p _ rest => p :: rest.pats

def Arms.pick : Arms → Val → Option (List Val × Expr)
  | .nil, _ => none
  | .cons p e rest, v =>
    match patMatch p v with
    | some vs => some (vs, e)
    | none => rest.pick v

inductive Mode where
  | fixed | cell | seen
deriving DecidableEq, Repr

structure Slot where
  mode : Mode
  ty : Ty

instance : Inhabited Slot := ⟨⟨.fixed, .int⟩⟩

abbrev Ctx := List Slot

def fixed (ts : List Ty) : Ctx := ts.map (⟨.fixed, ·⟩)

def Slot.inst (σ : Nat → Ty) (s : Slot) : Slot := ⟨s.mode, s.ty.sub σ⟩

abbrev Ctx.inst (σ : Nat → Ty) (Γ : Ctx) : Ctx := Γ.map (Slot.inst σ)

theorem inst_at {σ : Nat → Ty} {Γ : Ctx} {i : Nat} {s : Slot} (h : Γ[i]? = some s) :
    (Ctx.inst σ Γ)[i]? = some (s.inst σ) := by simp [Ctx.inst, h]

theorem inst_fixed (σ : Nat → Ty) (ts : List Ty) (Γ : Ctx) :
    Ctx.inst σ (fixed ts ++ Γ) = fixed (ts.map (·.sub σ)) ++ Ctx.inst σ Γ := by
  simp [Ctx.inst, fixed, Slot.inst]

def Slot.shut (s : Slot) : Slot :=
  match s.mode with
  | .cell => ⟨.seen, s.ty⟩
  | _ => s

def captured (Γ : Ctx) : Ctx := Γ.map Slot.shut

theorem inst_captured (σ : Nat → Ty) (Γ : Ctx) : Ctx.inst σ (captured Γ) = captured (Ctx.inst σ Γ) := by
  simp only [Ctx.inst, captured, List.map_map]
  apply List.map_congr_left
  intro s _
  obtain ⟨m, t⟩ := s
  cases m <;> rfl

def boundsOk (W : World) (S : Scope) (g : Fn) (ts : List Ty) : Bool :=
  ((List.range g.vars).all fun i =>
    (!g.eq.getD i false || (inst ts i).eqOk S) && (!g.key.getD i false || (inst ts i).keyOk W.decls S)) &&
  (List.range g.protos.length).all fun i => (g.protos.getD i []).all fun p => (inst ts i).meets W S (inst ts) p

def hofTy : Hof → Ty → Ty → Option Ty
  | .map, .list t, .fn a (.res b) => if t = a then some (.res (.list b)) else none
  | .filter, .list t, .fn a (.res .bool) => if t = a then some (.res (.list t)) else none
  | .vals, .dict k t, .fn a (.res b) => if t = a then some (.res (.dict k b)) else none
  | .sift, .dict k t, .fn a (.res .bool) => if .pair k t = a then some (.res (.dict k t)) else none
  | _, _, _ => none

def scopeTy (lift : Bool) : Ty → Option Ty
  | .res t => if lift then none else some (.res t)
  | t => if lift then some (.res t) else none

mutual
def check (W : World) (S : Scope) (Γ : Ctx) : Expr → Option Ty
  | .unit => some .unit
  | .int n => if inRange n then some .int else none
  | .bool _ => some .bool
  | .str _ => some .str
  | .var i => Γ[i]?.map (·.ty)
  | .op o a b =>
    match check W S Γ a, check W S Γ b with
    | some s, some t => opTy W S o s t
    | _, _ => none
  | .un o e => (check W S Γ e).bind (unTy W S o)
  | .and a b | .or a b =>
    match check W S Γ a, check W S Γ b with
    | some .bool, some .bool => some .bool
    | _, _ => none
  | .ite c a b =>
    match check W S Γ c, check W S Γ a, check W S Γ b with
    | some .bool, some s, some t => if s = t then some s else none
    | _, _, _ => none
  | .letE mu ann e body =>
    match check W S Γ e with
    | some t =>
      if ann = none ∨ ann = some t then check W S (⟨if mu then .cell else .fixed, t⟩ :: Γ) body else none
    | none => none
  | .assign i e body =>
    match Γ[i]?, check W S Γ e with
    | some ⟨.cell, s⟩, some t => if s = t then check W S Γ body else none
    | _, _ => none
  | .each xs i e body =>
    match check W S Γ xs, Γ[i]? with
    | some (.list a), some ⟨.cell, s⟩ =>
      if check W S (⟨.fixed, a⟩ :: Γ) e = some s then check W S Γ body else none
    | _, _ => none
  | .none t => some (.opt t)
  | .some e => (check W S Γ e).map .opt
  | .ok e => (check W S Γ e).map .res
  | .err t e =>
    match check W S Γ e with
    | some .str => some (.res t)
    | _ => none
  | .pair a b =>
    match check W S Γ a, check W S Γ b with
    | some s, some t => some (.pair s t)
    | _, _ => none
  | .fst e =>
    match check W S Γ e with
    | some (.pair s _) => some s
    | _ => none
  | .snd e =>
    match check W S Γ e with
    | some (.pair _ t) => some t
    | _ => none
  | .matchE e arms =>
    match check W S Γ e with
    | some s =>
      if exhausts W (deepest arms.pats + 1) arms.pats .wild s && allReached W s [] arms.pats then
        match checkArms W S Γ s arms with
        | some (some t) => some t
        | _ => none
      else none
    | none => none
  | .orElse e d =>
    match check W S Γ e, check W S Γ d with
    | some (.opt s), some t => if s = t then some s else none
    | some (.res s), some t => if s = t then some s else none
    | _, _ => none
  | .prop e =>
    match S.ret, check W S Γ e with
    | some (.res _), some (.res t) => some t
    | _, _ => none
  | .propOpt toRes e =>
    match S.ret, toRes, check W S Γ e with
    | some (.res _), true, some (.opt t) => some t
    | some (.opt _), false, some (.opt t) => some t
    | _, _, _ => none
  | .call f ts e =>
    match W.fns[f]?, check W S Γ e with
    | some g, some t =>
      if (payload g.params).sub (inst ts) = t ∧ boundsOk W S g ts ∧ g.takes e then some (g.ret.sub (inst ts)) else none
    | _, _ => none
  | .meth p m e =>
    match W.sig p m, check W S Γ e with
    | some (as, r), some t =>
      if t = payload (selfTy as t :: as.map (·.sub (selfAt (selfTy as t)))) ∧ (selfTy as t).meets W S .tv p = true then
        some (r.sub (selfAt (selfTy as t))) else none
    | _, _ => none
  | .nil t => some (.list t)
  | .cons a b =>
    match check W S Γ a, check W S Γ b with
    | some s, some (.list t) => if s = t then some (.list t) else none
    | _, _ => none
  | .len e =>
    match check W S Γ e with
    | some (.list _) => some .int
    | _ => none
  | .get e i =>
    match check W S Γ e, check W S Γ i with
    | some (.list t), some .int => some (.opt t)
    | _, _ => none
  | .map e f =>
    match check W S Γ e, check W S Γ f with
    | some (.list t), some (.fn a b) => if t = a ∧ f.isTry = false then some (.list b) else none
    | _, _ => none
  | .filter e f =>
    match check W S Γ e, check W S Γ f with
    | some (.list t), some (.fn a .bool) => if t = a ∧ f.isTry = false then some (.list t) else none
    | _, _ => none
  | .mapVals e f =>
    match check W S Γ e, check W S Γ f with
    | some (.dict k t), some (.fn a b) => if t = a ∧ f.isTry = false then some (.dict k b) else none
    | _, _ => none
  | .sift e f =>
    match check W S Γ e, check W S Γ f with
    | some (.dict k t), some (.fn a .bool) => if .pair k t = a ∧ f.isTry = false then some (.dict k t) else none
    | _, _ => none
  | .data k c a b e =>
    match W.caseTy k c a b, check W S Γ e with
    | some s, some t => if s = t then some (.data k a b) else none
    | _, _ => none
  | .field e i n =>
    match check W S Γ e with
    | some (.data k a b) =>
      match W.recordTys k a b with
      | some ts => if ts.length = n then ts[i]? else none
      | none => none
    | _ => none
  | .update e i n v =>
    match check W S Γ e, check W S Γ v with
    | some (.data k a b), some t =>
      match W.recordTys k a b with
      | some ts => if ts.length = n ∧ ts[i]? = some t then some (.data k a b) else none
      | none => none
    | _, _ => none
  | .lam a body => (check W { S with ret := none } (⟨.fixed, a⟩ :: captured Γ) body).map (.fn a)
  | .app f e =>
    match check W S Γ f, check W S Γ e with
    | some (.fn a b), some t => if a = t then some b else none
    | _, _ => none
  | .scope lift body =>
    if body.bangs then (check W { S with ret := some (.res .unit) } (captured Γ) body).bind (scopeTy lift) else none
  | .tryHof o e f =>
    match check W S Γ e, check W S Γ f with
    | some s, some t => if f.isTry then hofTy o s t else none
    | _, _ => none
  | .lam2 a b body => (check W { S with ret := none } (⟨.fixed, b⟩ :: ⟨.fixed, a⟩ :: captured Γ) body).map (.fn2 a b)
  | .app2 f x y =>
    match check W S Γ f, check W S Γ x, check W S Γ y with
    | some (.fn2 a b c), some s, some t => if a = s ∧ b = t then some c else none
    | _, _, _ => none
  | .fold xs z f =>
    match check W S Γ xs, check W S Γ z, check W S Γ f with
    | some (.list t), some s, some (.fn2 a b c) =>
      if f.isTry = false ∧ a = s ∧ b = t ∧ c = s then some s else none
    | _, _, _ => none
  | .tryFold xs z f =>
    match check W S Γ xs, check W S Γ z, check W S Γ f with
    | some (.list t), some s, some (.fn2 a b c) =>
      if f.isTry = true ∧ a = s ∧ b = t ∧ c = .res s then some (.res s) else none
    | _, _, _ => none
def checkArms (W : World) (S : Scope) (Γ : Ctx) (s : Ty) : Arms → Option (Option Ty)
  | .nil => some none
  | .cons p e rest =>
    match patTy W p s with
    | some bs =>
      match check W S (fixed bs ++ Γ) e, checkArms W S Γ s rest with
      | some t, some none => some (some t)
      | some t, some (some u) => if t = u then some (some t) else none
      | _, _ => none
    | none => none
end

def fnOk (W : World) (f : Fn) : Bool :=
  decide (check W ⟨some f.ret, f.eq, f.key, f.protos⟩ (fixed f.params) f.body = some f.ret)

def FnsOk (W : World) : Prop := ∀ (k : Nat) (f : Fn), W.fns[k]? = some f → fnOk W f = true

abbrev Heap := List Val

inductive Out where
  | val (h : Heap) (v : Val)
  | early (h : Heap) (v : Val)
  | abort
  | timeout
  | stuck

def Out.bind (o : Out) (k : Heap → Val → Out) : Out :=
  match o with
  | .val h v => k h v
  | o => o

def Out.returned : Out → Out
  | .early h v => .val h v
  | o => o

def Out.scoped (lift : Bool) : Out → Out
  | .early h v => .val h v
  | .val h v => .val h (if lift then .ok v else v)
  | o => o

def opEval : Op → Val → Val → Option (Option Val)
  | .add, .int a, .int b => some (some (.int (wrap (a + b))))
  | .sub, .int a, .int b => some (some (.int (wrap (a - b))))
  | .mul, .int a, .int b => some (some (.int (wrap (a * b))))
  | .div, .int a, .int b =>
    if b = 0 ∨ (a = minInt ∧ b = -1) then some none else some (some (.int (wrap (a.tdiv b))))
  | .cat, .str a, .str b => some (some (.str (a ++ b)))
  | .cat, a, b => some (some (a.append b))
  | .eq, a, b => some (some (.bool (same a b)))
  | .ne, a, b => some (some (.bool (!same a b)))
  | .lt, .int a, .int b => some (some (.bool (decide (a < b))))
  | .look, .dict d, k =>
    match lookIn k d with
    | some v => some (some (.some v))
    | none => some (some .none)
  | .has, .dict d, k => some (some (.bool (lookIn k d).isSome))
  | .drop, .dict d, k => some (some (.dict (dropIn k d)))
  | .put, .dict d, .pair k v => some (some (.dict (putIn k v d)))
  | .member, .set d, k => some (some (.bool (anyOf (same k) d)))
  | .insert, .set d, k => some (some (.set (addIn k d)))
  | .remove, .set d, k => some (some (.set (delIn k d)))
  | .union, .set a, .set b => some (some (.set (addAll b a)))
  | _, _, _ => none

def unEval : Un → Val → Option Val
  | .build, v => some (.dict (buildFrom v .nil))
  | .keys, .dict d => some (keysOf d)
  | .vals, .dict d => some (valsOf d)
  | .entries, .dict d => some d
  | .size, .dict d => some (.int (wrap d.count))
  | .mkSet, v => some (.set (addAll v .nil))
  | .members, .set d => some d
  | .count, .set d => some (.int (wrap d.count))
  | _, _ => none

mutual
def eval (W : World) : Nat → Heap → Val → Expr → Out
  | 0, _, _, _ => .timeout
  | n + 1, h, env, e =>
    match e with
    | .unit => .val h .unit
    | .int k => .val h (.int k)
    | .bool b => .val h (.bool b)
    | .str s => .val h (.str s)
    | .var i =>
      match cellAt env i with
      | some (.loc l) =>
        match h[l]? with
        | some v => .val h v
        | none => .stuck
      | some v => .val h v
      | none => .stuck
    | .op o a b =>
      (eval W n h env a).bind fun h x =>
      (eval W n h env b).bind fun h y =>
      match opEval o x y with
      | some (some v) => .val h v
      | some none => .abort
      | none => .stuck
    | .un o e =>
      (eval W n h env e).bind fun h v =>
      match unEval o v with
      | some w => .val h w
      | none => .stuck
    | .and a b =>
      (eval W n h env a).bind fun h x =>
      match x with
      | .bool true => eval W n h env b
      | .bool false => .val h (.bool false)
      | _ => .stuck
    | .or a b =>
      (eval W n h env a).bind fun h x =>
      match x with
      | .bool true => .val h (.bool true)
      | .bool false => eval W n h env b
      | _ => .stuck
    | .ite c a b =>
      (eval W n h env c).bind fun h x =>
      match x with
      | .bool true => eval W n h env a
      | .bool false => eval W n h env b
      | _ => .stuck
    | .letE mu _ e body =>
      (eval W n h env e).bind fun h v =>
      if mu then eval W n (h ++ [v]) (.cons (.loc h.length) env) body
      else eval W n h (.cons v env) body
    | .assign i e body =>
      (eval W n h env e).bind fun h v =>
      match cellAt env i with
      | some (.loc l) => eval W n (h.set l v) env body
      | _ => .stuck
    | .each xs i e body =>
      (eval W n h env xs).bind fun h v =>
      match cellAt env i with
      | some (.loc l) => (eachV W n h env l e v).bind fun h _ => eval W n h env body
      | _ => .stuck
    | .none _ => .val h .none
    | .some e => (eval W n h env e).bind fun h v => .val h (.some v)
    | .ok e => (eval W n h env e).bind fun h v => .val h (.ok v)
    | .err _ e =>
      (eval W n h env e).bind fun h v =>
      match v with
      | .str s => .val h (.err s)
      | _ => .stuck
    | .pair a b =>
      (eval W n h env a).bind fun h x =>
      (eval W n h env b).bind fun h y => .val h (.pair x y)
    | .fst e =>
      (eval W n h env e).bind fun h v =>
      match v with
      | .pair a _ => .val h a
      | _ => .stuck
    | .snd e =>
      (eval W n h env e).bind fun h v =>
      match v with
      | .pair _ b => .val h b
      | _ => .stuck
    | .matchE e arms =>
      (eval W n h env e).bind fun h v =>
      match arms.pick v with
      | some (vs, body) => eval W n h (Val.push vs env) body
      | none => .stuck
    | .orElse e d =>
      (eval W n h env e).bind fun h v =>
      match v with
      | .some x => .val h x
      | .ok x => .val h x
      | .none => eval W n h env d
      | .err _ => eval W n h env d
      | _ => .stuck
    | .prop e =>
      (eval W n h env e).bind fun h v =>
      match v with
      | .ok x => .val h x
      | .err s => .early h (.err s)
      | _ => .stuck
    | .propOpt toRes e =>
      (eval W n h env e).bind fun h v =>
      match v with
      | .some x => .val h x
      | .none => .early h (if toRes then .err "none" else .none)
      | _ => .stuck
    | .call f _ e =>
      (eval W n h env e).bind fun h v =>
      match W.fns[f]? with
      | some g => (eval W n h (Val.push (spread g.params.length v) .nil) g.body).returned
      | none => .stuck
    | .meth p m e =>
      (eval W n h env e).bind fun h v =>
      match selfVal (((W.sig p m).map (·.1)).getD []) v with
      | .data k _ _ =>
        match ((W.impl k p).bind (·.fns[m]?)).bind (W.fns[·]?) with
        | some g => (eval W n h (Val.push (spread g.params.length v) .nil) g.body).returned
        | none => .stuck
      | _ => .stuck
    | .nil _ => .val h .nil
    | .cons a b =>
      (eval W n h env a).bind fun h x =>
      (eval W n h env b).bind fun h y => .val h (.cons x y)
    | .len e => (eval W n h env e).bind fun h v => .val h (.int (wrap v.count))
    | .get e i =>
      (eval W n h env e).bind fun h v =>
      (eval W n h env i).bind fun h j =>
      match j with
      | .int j =>
        if j < 0 then .val h .none
        else
          match cellAt v j.toNat with
          | some x => .val h (.some x)
          | none => .val h .none
      | _ => .stuck
    | .map e f =>
      (eval W n h env e).bind fun h v => (eval W n h env f).bind fun h g => mapV W n h g v
    | .filter e f =>
      (eval W n h env e).bind fun h v => (eval W n h env f).bind fun h g => filterV W n h g v
    | .mapVals e f =>
      (eval W n h env e).bind fun h v => (eval W n h env f).bind fun h g =>
      match v with
      | .dict d => (mapV W n h g (valsOf d)).bind fun h r => .val h (.dict (rezip d r))
      | _ => .stuck
    | .sift e f =>
      (eval W n h env e).bind fun h v => (eval W n h env f).bind fun h g =>
      match v with
      | .dict d => (filterV W n h g d).bind fun h r => .val h (.dict r)
      | _ => .stuck
    | .data k c _ _ e => (eval W n h env e).bind fun h v => .val h (.data k c v)
    | .field e i m =>
      (eval W n h env e).bind fun h v =>
      match v with
      | .data _ _ v =>
        match nthOf i m v with
        | some x => .val h x
        | none => .stuck
      | _ => .stuck
    | .update e i m u =>
      (eval W n h env e).bind fun h v =>
      (eval W n h env u).bind fun h x =>
      match v with
      | .data k c v =>
        match setNthOf i m v x with
        | some w => .val h (.data k c w)
        | none => .stuck
      | _ => .stuck
    | .lam _ body => .val h (.clo env body)
    | .app f e =>
      (eval W n h env f).bind fun h g =>
      (eval W n h env e).bind fun h v =>
      match g with
      | .clo env body => eval W n h (.cons v env) body
      | _ => .stuck
    | .scope lift body => (eval W n h env body).scoped lift
    | .tryHof o e f =>
      (eval W n h env e).bind fun h v => (eval W n h env f).bind fun h g =>
      match o, v with
      | .map, v => tryMapV W n h g v
      | .filter, v => tryFilterV W n h g v
      | .vals, .dict d =>
        (tryMapV W n h g (valsOf d)).bind fun h r =>
        match r with
        | .ok r => .val h (.ok (.dict (rezip d r)))
        | r => .val h r
      | .sift, .dict d =>
        (tryFilterV W n h g d).bind fun h r =>
        match r with
        | .ok r => .val h (.ok (.dict r))
        | r => .val h r
      | _, _ => .stuck
    | .lam2 _ _ body => .val h (.clo env body)
    | .app2 f x y =>
      (eval W n h env f).bind fun h g =>
      (eval W n h env x).bind fun h u =>
      (eval W n h env y).bind fun h v =>
      match g with
      | .clo env body => eval W n h (.cons v (.cons u env)) body
      | _ => .stuck
    | .fold xs z f =>
      (eval W n h env xs).bind fun h v => (eval W n h env z).bind fun h u =>
      (eval W n h env f).bind fun h g => foldV W n h g u v
    | .tryFold xs z f =>
      (eval W n h env xs).bind fun h v => (eval W n h env z).bind fun h u =>
      (eval W n h env f).bind fun h g => tryFoldV W n h g u v
def foldV (W : World) : Nat → Heap → Val → Val → Val → Out
  | 0, _, _, _, _ => .timeout
  | n + 1, h, g, u, xs =>
    match xs, g with
    | .nil, _ => .val h u
    | .cons v w, .clo env body =>
      (eval W n h (.cons v (.cons u env)) body).bind fun h x => foldV W n h g x w
    | _, _ => .stuck
def tryFoldV (W : World) : Nat → Heap → Val → Val → Val → Out
  | 0, _, _, _, _ => .timeout
  | n + 1, h, g, u, xs =>
    match xs, g with
    | .nil, _ => .val h (.ok u)
    | .cons v w, .clo env body =>
      (eval W n h (.cons v (.cons u env)) body).bind fun h x =>
      match x with
      | .err s => .val h (.err s)
      | .ok x => tryFoldV W n h g x w
      | _ => .stuck
    | _, _ => .stuck
def tryMapV (W : World) : Nat → Heap → Val → Val → Out
  | 0, _, _, _ => .timeout
  | n + 1, h, g, xs =>
    match xs, g with
    | .nil, _ => .val h (.ok .nil)
    | .cons v w, .clo env body =>
      (eval W n h (.cons v env) body).bind fun h x =>
      match x with
      | .err s => .val h (.err s)
      | .ok x =>
        (tryMapV W n h g w).bind fun h r =>
        match r with
        | .ok r => .val h (.ok (.cons x r))
        | r => .val h r
      | _ => .stuck
    | _, _ => .stuck
def tryFilterV (W : World) : Nat → Heap → Val → Val → Out
  | 0, _, _, _ => .timeout
  | n + 1, h, g, xs =>
    match xs, g with
    | .nil, _ => .val h (.ok .nil)
    | .cons v w, .clo env body =>
      (eval W n h (.cons v env) body).bind fun h x =>
      match x with
      | .err s => .val h (.err s)
      | .ok x =>
        (tryFilterV W n h g w).bind fun h r =>
        match x, r with
        | .bool true, .ok r => .val h (.ok (.cons v r))
        | .bool false, .ok r => .val h (.ok r)
        | .bool _, r => .val h r
        | _, _ => .stuck
      | _ => .stuck
    | _, _ => .stuck
def mapV (W : World) : Nat → Heap → Val → Val → Out
  | 0, _, _, _ => .timeout
  | n + 1, h, g, xs =>
    match xs, g with
    | .nil, _ => .val h .nil
    | .cons v w, .clo env body =>
      (eval W n h (.cons v env) body).bind fun h x =>
      (mapV W n h g w).bind fun h r => .val h (.cons x r)
    | _, _ => .stuck
def filterV (W : World) : Nat → Heap → Val → Val → Out
  | 0, _, _, _ => .timeout
  | n + 1, h, g, xs =>
    match xs, g with
    | .nil, _ => .val h .nil
    | .cons v w, .clo env body =>
      (eval W n h (.cons v env) body).bind fun h x =>
      (filterV W n h g w).bind fun h r =>
      match x with
      | .bool true => .val h (.cons v r)
      | .bool false => .val h r
      | _ => .stuck
    | _, _ => .stuck
def eachV (W : World) : Nat → Heap → Val → Nat → Expr → Val → Out
  | 0, _, _, _, _, _ => .timeout
  | n + 1, h, env, l, e, xs =>
    match xs with
    | .nil => .val h .unit
    | .cons v w => (eval W n h (.cons v env) e).bind fun h x => eachV W n (h.set l x) env l e w
    | _ => .stuck
end

inductive Shape where
  | ty (t : Ty)
  | env (Γ : Ctx)

abbrev Store := List Ty

@[simp] def fits (W : World) (Ψ : Store) : Val → Shape → Prop
  | .unit, .ty .unit => True
  | .int n, .ty .int => inRange n = true
  | .bool _, .ty .bool => True
  | .str _, .ty .str => True
  | .none, .ty (.opt _) => True
  | .some v, .ty (.opt t) => fits W Ψ v (.ty t)
  | .ok v, .ty (.res t) => fits W Ψ v (.ty t)
  | .err _, .ty (.res _) => True
  | .pair a b, .ty (.pair s t) => fits W Ψ a (.ty s) ∧ fits W Ψ b (.ty t)
  | .nil, .ty (.list _) => True
  | .cons v w, .ty (.list t) => fits W Ψ v (.ty t) ∧ fits W Ψ w (.ty (.list t))
  | .data k c v, .ty (.data j a b) => k = j ∧ ∃ t, W.caseTy k c a b = some t ∧ fits W Ψ v (.ty t)
  | .dict d, .ty (.dict k v) => fits W Ψ d (.ty (.list (.pair k v)))
  | .set d, .ty (.set k) => fits W Ψ d (.ty (.list k))
  | .clo env body, .ty (.fn a b) =>
    ∃ (Γ : Ctx) (S : Scope) (σ : Nat → Ty) (a' b' : Ty), S.ret = none ∧ Meets W S σ ∧ a'.sub σ = a ∧ b'.sub σ = b ∧
      fits W Ψ env (.env (Ctx.inst σ Γ)) ∧ check W S (⟨.fixed, a'⟩ :: Γ) body = some b'
  | .clo env body, .ty (.fn2 a b c) =>
    ∃ (Γ : Ctx) (S : Scope) (σ : Nat → Ty) (a' b' c' : Ty), S.ret = none ∧ Meets W S σ ∧ a'.sub σ = a ∧ b'.sub σ = b ∧ c'.sub σ = c ∧
      fits W Ψ env (.env (Ctx.inst σ Γ)) ∧ check W S (⟨.fixed, b'⟩ :: ⟨.fixed, a'⟩ :: Γ) body = some c'
  | .nil, .env [] => True
  | .cons v w, .env (s :: Γ) =>
    ((s.mode = .fixed ∧ fits W Ψ v (.ty s.ty)) ∨
      (s.mode ≠ .fixed ∧ ∃ l, v = .loc l ∧ Ψ[l]? = some s.ty)) ∧ fits W Ψ w (.env Γ)
  | _, _ => False

def Grows (Ψ Ψ' : Store) : Prop := ∃ X, Ψ' = Ψ ++ X

theorem Grows.refl (Ψ : Store) : Grows Ψ Ψ := ⟨[], by simp⟩

theorem Grows.trans {a b c : Store} : Grows a b → Grows b c → Grows a c := by
  rintro ⟨x, rfl⟩ ⟨y, rfl⟩; exact ⟨x ++ y, by simp⟩

theorem Grows.at {Ψ Ψ' : Store} (g : Grows Ψ Ψ') {l : Nat} {t : Ty} (h : Ψ[l]? = some t) :
    Ψ'[l]? = some t := by
  obtain ⟨x, rfl⟩ := g
  have := (List.getElem?_eq_some_iff.mp h).1
  rw [List.getElem?_append_left this]; exact h

theorem fits_grows {W : World} {Ψ Ψ' : Store} (g : Grows Ψ Ψ') :
    ∀ (v : Val) (s : Shape), fits W Ψ v s → fits W Ψ' v s := by
  intro v
  induction v with
  | some v ih => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢; exact ih _ h
    | env Γ => simp at h
  | ok v ih => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢; exact ih _ h
    | env Γ => simp at h
  | pair a b iha ihb => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢; exact ⟨iha _ h.1, ihb _ h.2⟩
    | env Γ => simp at h
  | cons a b iha ihb => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢; exact ⟨iha _ h.1, ihb _ h.2⟩
    | env Γ => cases Γ with
      | nil => simp at h
      | cons s Γ =>
        simp only [fits] at h ⊢
        refine ⟨?_, ihb _ h.2⟩
        rcases h.1 with ⟨hm, hv⟩ | ⟨hm, l, hl, ht⟩
        · exact .inl ⟨hm, iha _ hv⟩
        · exact .inr ⟨hm, l, hl, g.at ht⟩
  | data k c v ih => intro s h; cases s with
    | ty t =>
      cases t <;> simp at h ⊢
      obtain ⟨hk, t, ht, hv⟩ := h
      exact ⟨hk, t, ht, ih _ hv⟩
    | env Γ => simp at h
  | clo env body ih => intro s h; cases s with
    | ty t =>
      cases t <;> simp at h ⊢
      · obtain ⟨Γ, S, σ, a, b, hs, hm, ha, hb, he, hc⟩ := h
        exact ⟨Γ, S, σ, a, b, hs, hm, ha, hb, ih _ he, hc⟩
      · obtain ⟨Γ, S, hs, σ, hm, a, ha, b, hb, c, hc, he, hd⟩ := h
        exact ⟨Γ, S, hs, σ, hm, a, ha, b, hb, c, hc, ih _ he, hd⟩
    | env Γ => simp at h
  | dict d ih => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢; exact ih _ h
    | env Γ => simp at h
  | set d ih => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢; exact ih _ h
    | env Γ => simp at h
  | nil => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢
    | env Γ => cases Γ <;> simp at h ⊢
  | _ => intro s h; cases s with
    | ty t => cases t <;> simp at h ⊢ <;> exact h
    | env Γ => simp at h

structure HeapOk (W : World) (Ψ : Store) (h : Heap) : Prop where
  size : h.length = Ψ.length
  cell : ∀ {l : Nat} {t : Ty}, Ψ[l]? = some t → ∃ v, h[l]? = some v ∧ fits W Ψ v (.ty t)

theorem HeapOk.write {W : World} {Ψ : Store} {h : Heap} {l : Nat} {t : Ty} {v : Val}
    (hh : HeapOk W Ψ h) (hl : Ψ[l]? = some t) (hv : fits W Ψ v (.ty t)) : HeapOk W Ψ (h.set l v) := by
  refine ⟨by simpa using hh.size, ?_⟩
  intro j s hj
  by_cases e : l = j
  · subst e
    rw [hl] at hj; cases hj
    have : l < h.length := by rw [hh.size]; exact (List.getElem?_eq_some_iff.mp hl).1
    exact ⟨v, by simp [this], hv⟩
  · obtain ⟨w, hw, hf⟩ := hh.cell hj
    exact ⟨w, by simp [e, hw], hf⟩

theorem HeapOk.alloc {W : World} {Ψ : Store} {h : Heap} {t : Ty} {v : Val}
    (hh : HeapOk W Ψ h) (hv : fits W Ψ v (.ty t)) : HeapOk W (Ψ ++ [t]) (h ++ [v]) := by
  have g : Grows Ψ (Ψ ++ [t]) := ⟨[t], rfl⟩
  refine ⟨by simp [hh.size], ?_⟩
  intro j s hj
  by_cases e : j < Ψ.length
  · rw [List.getElem?_append_left e] at hj
    obtain ⟨w, hw, hf⟩ := hh.cell hj
    exact ⟨w, by rw [List.getElem?_append_left (by rw [hh.size]; exact e)]; exact hw, fits_grows g _ _ hf⟩
  · have hj' := (List.getElem?_eq_some_iff.mp hj).1
    simp at hj'
    have : j = Ψ.length := by omega
    subst this
    simp at hj; subst hj
    exact ⟨v, by rw [← hh.size]; simp, fits_grows g _ _ hv⟩

def Bails : Ty → Val → Prop
  | .res _, .err _ => True
  | .opt _, .none => True
  | _, _ => False

theorem Bails.fits {W : World} {Ψ : Store} {t : Ty} {v : Val} (h : Bails t v) : fits W Ψ v (.ty t) := by
  cases t <;> cases v <;> simp_all [Bails]

def Good (W : World) (Ψ : Store) (ρ : Option Ty) (t : Ty) : Out → Prop
  | .val h v => ∃ Ψ', Grows Ψ Ψ' ∧ HeapOk W Ψ' h ∧ fits W Ψ' v (.ty t)
  | .early h v => ∃ r, ρ = some r ∧ ∃ Ψ', Grows Ψ Ψ' ∧ HeapOk W Ψ' h ∧ Bails r v
  | .abort => True
  | .timeout => True
  | .stuck => False

theorem Good.done {W : World} {Ψ : Store} {ρ : Option Ty} {t : Ty} {h : Heap} {v : Val}
    (hh : HeapOk W Ψ h) (hv : fits W Ψ v (.ty t)) : Good W Ψ ρ t (.val h v) :=
  ⟨Ψ, .refl Ψ, hh, hv⟩

theorem Good.later {W : World} {Ψ Ψ' : Store} {ρ : Option Ty} {t : Ty} {o : Out} (g : Grows Ψ Ψ')
    (h : Good W Ψ' ρ t o) : Good W Ψ ρ t o := by
  cases o with
  | val h' v => obtain ⟨x, gx, hx⟩ := h; exact ⟨x, g.trans gx, hx⟩
  | early h' v => obtain ⟨r, hr, x, gx, hx⟩ := h; exact ⟨r, hr, x, g.trans gx, hx⟩
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem Good.bind {W : World} {Ψ : Store} {ρ : Option Ty} {t u : Ty} {o : Out} {k : Heap → Val → Out}
    (h : Good W Ψ ρ t o)
    (hk : ∀ Ψ' h v, Grows Ψ Ψ' → HeapOk W Ψ' h → fits W Ψ' v (.ty t) → Good W Ψ' ρ u (k h v)) :
    Good W Ψ ρ u (o.bind k) := by
  cases o with
  | val h' v => obtain ⟨x, gx, hx, hv⟩ := h; exact (hk x h' v gx hx hv).later gx
  | early h' v => exact h
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem Good.returned {W : World} {Ψ : Store} {ρ : Option Ty} {t : Ty} {o : Out}
    (h : Good W Ψ (some t) t o) : Good W Ψ ρ t o.returned := by
  cases o with
  | val h' v => exact h
  | early h' v => obtain ⟨r, hr, x, gx, hx, hv⟩ := h; cases hr; exact ⟨x, gx, hx, hv.fits⟩
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem Good.scoped {W : World} {Ψ : Store} {ρ : Option Ty} {u t s : Ty} {σ : Nat → Ty} {lift : Bool} {o : Out}
    (h : Good W Ψ (some (.res u)) (t.sub σ) o) (hs : scopeTy lift t = some s) :
    Good W Ψ ρ (s.sub σ) (o.scoped lift) := by
  have shape : (∃ u, t = .res u ∧ lift = false ∧ s = t) ∨ (lift = true ∧ s = .res t) := by
    cases t <;> cases lift <;> simp [scopeTy] at hs ⊢ <;> exact hs.symm
  have isRes : ∃ w, s = .res w := by rcases shape with ⟨u, rfl, _, rfl⟩ | ⟨_, rfl⟩ <;> exact ⟨_, rfl⟩
  cases o with
  | val h' v =>
    obtain ⟨x, gx, hx, hv⟩ := h
    rcases shape with ⟨_, _, rfl, rfl⟩ | ⟨rfl, rfl⟩ <;> exact ⟨x, gx, hx, hv⟩
  | early h' v =>
    obtain ⟨r, hr, x, gx, hx, hv⟩ := h
    cases hr
    obtain ⟨w, rfl⟩ := isRes
    cases v <;> simp [Bails] at hv
    exact ⟨x, gx, hx, trivial⟩
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem Good.sealed {W : World} {Ψ : Store} {ρ : Option Ty} {t : Ty} {o : Out}
    (h : Good W Ψ none t o) : Good W Ψ ρ t o := by
  cases o with
  | val h' v => exact h
  | early h' v => obtain ⟨r, hr, _⟩ := h; cases hr
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem env_read {W : World} {Ψ : Store} : ∀ {Γ : Ctx} {env : Val} {i : Nat} {s : Slot},
    fits W Ψ env (.env Γ) → Γ[i]? = some s →
    ∃ v, cellAt env i = some v ∧ ((s.mode = .fixed ∧ fits W Ψ v (.ty s.ty)) ∨
      (s.mode ≠ .fixed ∧ ∃ l, v = .loc l ∧ Ψ[l]? = some s.ty)) := by
  intro Γ
  induction Γ with
  | nil => intro env i s _ hs; simp at hs
  | cons s Γ ih =>
    intro env i s' he hs
    cases env <;> simp only [fits] at he <;> try exact he.elim
    cases i with
    | zero => simp at hs; subst hs; exact ⟨_, rfl, he.1⟩
    | succ i =>
      have := ih (i := i) he.2 (by simpa using hs)
      simpa only [cellAt] using this

theorem env_push {W : World} {Ψ : Store} {Γ : Ctx} {env : Val} (he : fits W Ψ env (.env Γ)) :
    ∀ {ts : List Ty} {vs : List Val}, vs.length = ts.length →
      (∀ (i : Nat) (v : Val) (t : Ty), vs[i]? = some v → ts[i]? = some t → fits W Ψ v (.ty t)) →
      fits W Ψ (Val.push vs env) (.env (fixed ts ++ Γ)) := by
  intro ts
  induction ts with
  | nil => intro vs hl _; cases vs <;> simp at hl; simpa [Val.push, fixed] using he
  | cons t ts ih =>
    intro vs hl h
    cases vs with
    | nil => simp at hl
    | cons v vs =>
      simp only [Val.push, fixed, List.map_cons, List.cons_append, fits]
      exact ⟨.inl ⟨by simp, h 0 v t rfl rfl⟩, ih (by simpa using hl) fun i v t hv ht => h (i + 1) v t hv ht⟩

theorem env_captured {W : World} {Ψ : Store} : ∀ {Γ : Ctx} {env : Val},
    fits W Ψ env (.env Γ) → fits W Ψ env (.env (captured Γ)) := by
  intro Γ
  induction Γ with
  | nil => intro env h; exact h
  | cons s Γ ih =>
    intro env h
    cases env <;> simp only [fits] at h <;> try exact h.elim
    simp only [captured, List.map_cons, fits]
    refine ⟨?_, ih h.2⟩
    obtain ⟨m, t⟩ := s
    cases m <;> simpa [Slot.shut] using h.1

structure Binds (W : World) (Ψ : Store) (ts : List Ty) (vs : List Val) : Prop where
  size : vs.length = ts.length
  each : ∀ (i : Nat) (v : Val) (t : Ty), vs[i]? = some v → ts[i]? = some t → fits W Ψ v (.ty t)

theorem Binds.nil {W : World} {Ψ : Store} : Binds W Ψ [] [] := ⟨rfl, by intro i v t h; simp at h⟩

theorem Binds.append {W : World} {Ψ : Store} {ts us : List Ty} {vs ws : List Val}
    (a : Binds W Ψ ts vs) (b : Binds W Ψ us ws) : Binds W Ψ (ts ++ us) (vs ++ ws) := by
  refine ⟨by simp [a.size, b.size], ?_⟩
  intro i v t hv ht
  by_cases h : i < vs.length
  · rw [List.getElem?_append_left h] at hv
    rw [List.getElem?_append_left (by rw [← a.size]; exact h)] at ht
    exact a.each i v t hv ht
  · rw [List.getElem?_append_right (by omega)] at hv
    rw [List.getElem?_append_right (by rw [← a.size]; omega), ← a.size] at ht
    exact b.each _ v t hv ht

theorem patMatch_ok {W : World} {Ψ : Store} {σ : Nat → Ty} : ∀ (p : Pat) (t : Ty) (v : Val) (ts : List Ty) (vs : List Val),
    patTy W p t = some ts → fits W Ψ v (.ty (t.sub σ)) → patMatch p v = some vs → Binds W Ψ (ts.map (·.sub σ)) vs := by
  intro p
  induction p with
  | wild => intro t v ts vs h _ m; simp [patTy] at h; simp [patMatch] at m; subst h m; exact .nil
  | bind =>
    intro t v ts vs h hv m
    simp [patTy] at h; simp [patMatch] at m; subst h m
    refine ⟨rfl, ?_⟩
    intro i w s hw hs
    cases i with
    | zero => simp at hw hs; subst hw hs; exact hv
    | succ i => simp at hw
  | int n =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    obtain ⟨_, rfl⟩ := h; obtain ⟨_, rfl⟩ := m; exact .nil
  | bool b =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    subst h; obtain ⟨_, rfl⟩ := m; exact .nil
  | str s =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    subst h; obtain ⟨_, rfl⟩ := m; exact .nil
  | none =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    subst h m; exact .nil
  | nil =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    subst h m; exact .nil
  | some p ih =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    exact ih _ _ _ _ h hv m
  | ok p ih =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    exact ih _ _ _ _ h hv m
  | err p ih =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    exact ih .str (.str _) _ _ h trivial m
  | pair p q ihp ihq =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    obtain ⟨a, b, ha, hb, rfl⟩ := joined_eq h
    obtain ⟨c, d, hc, hd, rfl⟩ := joined_eq m
    rw [List.map_append]; exact (ihp _ _ _ _ ha hv.1 hc).append (ihq _ _ _ _ hb hv.2 hd)
  | cons p q ihp ihq =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    obtain ⟨a, b, ha, hb, rfl⟩ := joined_eq h
    obtain ⟨c, d, hc, hd, rfl⟩ := joined_eq m
    rw [List.map_append]; exact (ihp _ _ _ _ ha hv.1 hc).append (ihq (.list _) _ _ _ hb hv.2 hd)
  | ctor k c p ih =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    obtain ⟨_, h⟩ := h
    obtain ⟨⟨rfl, rfl⟩, m⟩ := m
    obtain ⟨_, s, hs, hv⟩ := hv
    split at h
    · rename_i u hu
      rw [caseTy_sub σ hu] at hs; cases hs
      exact ih _ _ _ _ h hv m
    · simp at h

theorem covers_match : ∀ (p s : Pat) (v : Val), covers p s = true →
    (patMatch s v).isSome → (patMatch p v).isSome := by
  intro p
  induction p with
  | wild => intro s v _ _; simp [patMatch]
  | bind => intro s v _ _; simp [patMatch]
  | int n => intro s v h m; cases s <;> simp [covers] at h; subst h; exact m
  | bool n => intro s v h m; cases s <;> simp [covers] at h; subst h; exact m
  | str n => intro s v h m; cases s <;> simp [covers] at h; subst h; exact m
  | none => intro s v h m; cases s <;> simp [covers] at h; exact m
  | nil => intro s v h m; cases s <;> simp [covers] at h; exact m
  | some p ih =>
    intro s v h m
    cases s <;> simp [covers] at h
    cases v <;> simp [patMatch] at m ⊢
    exact ih _ _ h m
  | ok p ih =>
    intro s v h m
    cases s <;> simp [covers] at h
    cases v <;> simp [patMatch] at m ⊢
    exact ih _ _ h m
  | err p ih =>
    intro s v h m
    cases s <;> simp [covers] at h
    cases v <;> simp [patMatch] at m ⊢
    exact ih _ _ h m
  | pair p q ihp ihq =>
    intro s v h m
    cases s <;> simp [covers] at h
    cases v <;> simp only [patMatch] at m ⊢ <;> try simp at m
    rw [joined_some, Bool.and_eq_true] at m ⊢
    exact ⟨ihp _ _ h.1 m.1, ihq _ _ h.2 m.2⟩
  | cons p q ihp ihq =>
    intro s v h m
    cases s <;> simp [covers] at h
    cases v <;> simp only [patMatch] at m ⊢ <;> try simp at m
    rw [joined_some, Bool.and_eq_true] at m ⊢
    exact ⟨ihp _ _ h.1 m.1, ihq _ _ h.2 m.2⟩
  | ctor k c p ih =>
    intro s v h m
    cases s <;> simp [covers] at h
    obtain ⟨⟨rfl, rfl⟩, h⟩ := h
    cases v <;> simp only [patMatch] at m ⊢ <;> try simp at m
    split at m
    · rename_i e; rw [if_pos e]; exact ih _ _ h m
    · simp at m

theorem refine_total {W : World} {Ψ : Store} {σ : Nat → Ty} : ∀ (s : Pat) (t : Ty) (v : Val), fits W Ψ v (.ty (t.sub σ)) →
    (patMatch s v).isSome → ∃ r ∈ refine W s t, (patMatch r v).isSome := by
  intro s
  induction s with
  | wild =>
    intro t v hv m
    cases t with
    | data k a b =>
      cases v <;> simp at hv
      rename_i j c v
      obtain ⟨rfl, t, ht, _⟩ := hv
      simp only [World.caseTy, Option.bind_eq_some_iff, Option.map_eq_some_iff] at ht
      obtain ⟨d, hd, ts, hts, _⟩ := ht
      simp only [refine, hd]
      refine ⟨.ctor j c .wild, List.mem_map.mpr ⟨c, ?_, rfl⟩, by simp [patMatch]⟩
      exact List.mem_range.mpr (List.getElem?_eq_some_iff.mp hts).1
    | fn a b => exact ⟨.wild, by simp [refine], m⟩
    | dict a b => exact ⟨.wild, by simp [refine], m⟩
    | set a => exact ⟨.wild, by simp [refine], m⟩
    | tv i => exact ⟨.wild, by simp [refine], m⟩
    | _ => cases v <;> simp [refine, patMatch, joined] at hv ⊢
  | some p ih =>
    intro t v hv m
    by_cases ht : ∃ i, t = .tv i
    · obtain ⟨i, rfl⟩ := ht; exact ⟨_, by simp [refine], m⟩
    cases t <;> first | exact (ht ⟨_, rfl⟩).elim | skip
    all_goals cases v <;> simp [patMatch] at hv m
    obtain ⟨r, hr, hm⟩ := ih _ _ hv m
    exact ⟨.some r, List.mem_map.mpr ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | ok p ih =>
    intro t v hv m
    by_cases ht : ∃ i, t = .tv i
    · obtain ⟨i, rfl⟩ := ht; exact ⟨_, by simp [refine], m⟩
    cases t <;> first | exact (ht ⟨_, rfl⟩).elim | skip
    all_goals cases v <;> simp [patMatch] at hv m
    obtain ⟨r, hr, hm⟩ := ih _ _ hv m
    exact ⟨.ok r, List.mem_map.mpr ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | err p ih =>
    intro t v hv m
    by_cases ht : ∃ i, t = .tv i
    · obtain ⟨i, rfl⟩ := ht; exact ⟨_, by simp [refine], m⟩
    cases t <;> first | exact (ht ⟨_, rfl⟩).elim | skip
    all_goals cases v <;> simp [patMatch] at hv m
    obtain ⟨r, hr, hm⟩ := ih .str (.str _) trivial m
    exact ⟨.err r, List.mem_map.mpr ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | pair p q ihp ihq =>
    intro t v hv m
    by_cases ht : ∃ i, t = .tv i
    · obtain ⟨i, rfl⟩ := ht; exact ⟨_, by simp [refine], m⟩
    cases v <;> simp only [patMatch] at m <;> try simp at m
    cases t <;> first | exact (ht ⟨_, rfl⟩).elim | simp at hv
    rw [joined_some, Bool.and_eq_true] at m
    obtain ⟨r, hr, hra⟩ := ihp _ _ hv.1 m.1
    obtain ⟨u, hu, hub⟩ := ihq _ _ hv.2 m.2
    refine ⟨.pair r u, ?_, by simp only [patMatch, joined_some, hra, hub, Bool.and_self]⟩
    simp only [refine, List.mem_flatMap, List.mem_map]
    exact ⟨r, hr, u, hu, rfl⟩
  | cons p q ihp ihq =>
    intro t v hv m
    by_cases ht : ∃ i, t = .tv i
    · obtain ⟨i, rfl⟩ := ht; exact ⟨_, by simp [refine], m⟩
    cases v <;> simp only [patMatch] at m <;> try simp at m
    cases t <;> first | exact (ht ⟨_, rfl⟩).elim | simp at hv
    rw [joined_some, Bool.and_eq_true] at m
    obtain ⟨r, hr, hra⟩ := ihp _ _ hv.1 m.1
    obtain ⟨u, hu, hub⟩ := ihq (.list _) _ hv.2 m.2
    refine ⟨.cons r u, ?_, by simp only [patMatch, joined_some, hra, hub, Bool.and_self]⟩
    simp only [refine, List.mem_flatMap, List.mem_map]
    exact ⟨r, hr, u, hu, rfl⟩
  | ctor k c p ih =>
    intro t v hv m
    by_cases ht : ∃ i, t = .tv i
    · obtain ⟨i, rfl⟩ := ht; exact ⟨_, by simp [refine], m⟩
    cases v <;> simp only [patMatch] at m <;> try simp at m
    cases t <;> first | exact (ht ⟨_, rfl⟩).elim | simp at hv
    split at m <;> try simp at m
    rename_i e
    obtain ⟨rfl, rfl⟩ := e
    rename_i a b
    obtain ⟨_, s, hs, hv⟩ := hv
    cases hu : W.caseTy k c a b with
    | none => exact ⟨.ctor k c p, by simp [refine, hu], by simpa [patMatch] using m⟩
    | some u =>
      rw [caseTy_sub σ hu] at hs; cases hs
      obtain ⟨r, hr, hm⟩ := ih _ _ hv m
      refine ⟨.ctor k c r, ?_, by simpa [patMatch] using hm⟩
      simp only [refine, hu]
      exact List.mem_map.mpr ⟨r, hr, rfl⟩
  | _ => intro t v _ m; exact ⟨_, by simp [refine], m⟩

theorem exhausts_match {W : World} {Ψ : Store} {σ : Nat → Ty} : ∀ (fuel : Nat) (arms : List Pat) (s : Pat) (t : Ty) (v : Val),
    exhausts W fuel arms s t = true → fits W Ψ v (.ty (t.sub σ)) → (patMatch s v).isSome →
    ∃ p ∈ arms, (patMatch p v).isSome := by
  intro fuel
  induction fuel with
  | zero =>
    intro arms s t v h _ m
    simp only [exhausts, List.any_eq_true] at h
    obtain ⟨p, hp, hc⟩ := h
    exact ⟨p, hp, covers_match _ _ _ hc m⟩
  | succ fuel ih =>
    intro arms s t v h hv m
    simp only [exhausts, Bool.or_eq_true, List.any_eq_true, List.all_eq_true] at h
    rcases h with ⟨p, hp, hc⟩ | h
    · exact ⟨p, hp, covers_match _ _ _ hc m⟩
    · obtain ⟨r, hr, hm⟩ := refine_total s t v hv m
      exact ih arms r t v (h r hr) hv hm

theorem bare_match : ∀ (p : Pat) (v : Val), (patMatch p.bare v).isSome = (patMatch p v).isSome := by
  intro p
  induction p with
  | some p ih => intro v; cases v <;> simp [Pat.bare, patMatch, ih]
  | ok p ih => intro v; cases v <;> simp [Pat.bare, patMatch, ih]
  | err p ih => intro v; cases v <;> simp [Pat.bare, patMatch, ih]
  | ctor k c p ih =>
    intro v
    cases v <;> simp only [Pat.bare, patMatch]
    split
    · exact ih _
    · rfl
  | pair p q ihp ihq =>
    intro v
    cases v <;> simp only [Pat.bare, patMatch]
    rw [joined_some, joined_some, ihp, ihq]
  | cons p q ihp ihq =>
    intro v
    cases v <;> simp only [Pat.bare, patMatch]
    rw [joined_some, joined_some, ihp, ihq]
  | _ => intro v; cases v <;> simp [Pat.bare, patMatch]

theorem dead_arm_never_first {W : World} {Ψ : Store} {σ : Nat → Ty} {before : List Pat} {p : Pat} {s : Ty} {v : Val}
    (h : dead W before p s = true) (hv : fits W Ψ v (.ty (s.sub σ))) (hm : (patMatch p v).isSome) :
    ∃ q ∈ before, (patMatch q v).isSome :=
  exhausts_match _ _ _ _ _ h hv (by rw [bare_match]; exact hm)

theorem pick_some : ∀ (arms : Arms) (v : Val), (∃ p ∈ arms.pats, (patMatch p v).isSome) →
    ∃ vs e, arms.pick v = some (vs, e)
  | .nil, v, h => by simp [Arms.pats] at h
  | .cons p e rest, v, h => by
    simp only [Arms.pick]
    cases hp : patMatch p v with
    | some vs => exact ⟨vs, e, rfl⟩
    | none =>
      apply pick_some rest v
      simpa [Arms.pats, hp] using h

theorem pick_checked {W : World} {Ψ : Store} {S : Scope} {σ : Nat → Ty} {Γ : Ctx} {s : Ty} {v : Val}
    (hv : fits W Ψ v (.ty (s.sub σ))) :
    ∀ (arms : Arms) (t : Ty) (vs : List Val) (e : Expr),
      checkArms W S Γ s arms = some (some t) → arms.pick v = some (vs, e) →
      ∃ ts, Binds W Ψ (ts.map (·.sub σ)) vs ∧ check W S (fixed ts ++ Γ) e = some t
  | .nil, t, vs, e, h, _ => by simp [checkArms] at h
  | .cons p e rest, t, vs, e', h, hp => by
    simp only [checkArms] at h
    split at h
    · rename_i ts hts
      simp only [Arms.pick] at hp
      split at h
      · rename_i u hu hr
        simp at h; subst h
        split at hp
        · rename_i ws hw
          simp at hp; obtain ⟨rfl, rfl⟩ := hp
          exact ⟨ts, patMatch_ok _ _ _ _ _ hts hv hw, hu⟩
        · cases rest with
          | nil => simp [Arms.pick] at hp
          | cons q f rest =>
            simp only [checkArms] at hr
            repeat' split at hr
            all_goals simp at hr
      · rename_i u w hu hr
        split at h
        · rename_i huw
          simp at h; subst h
          split at hp
          · rename_i ws hw
            simp at hp; obtain ⟨rfl, rfl⟩ := hp
            exact ⟨ts, patMatch_ok _ _ _ _ _ hts hv hw, hu⟩
          · exact pick_checked hv rest u vs e' (huw ▸ hr) hp
        · simp at h
      · simp at h
    · simp at h

theorem append_ok {W : World} {Ψ : Store} {t : Ty} {y : Val} (hy : fits W Ψ y (.ty (.list t))) :
    ∀ {x : Val}, fits W Ψ x (.ty (.list t)) → fits W Ψ (x.append y) (.ty (.list t)) := by
  intro x
  induction x with
  | cons v w _ ih => intro h; exact ⟨h.1, ih h.2⟩
  | nil => intro _; exact hy
  | _ => intro h; simp at h

theorem at_ok {W : World} {Ψ : Store} {t : Ty} : ∀ {x : Val} {i : Nat} {v : Val},
    fits W Ψ x (.ty (.list t)) → cellAt x i = some v → fits W Ψ v (.ty t) := by
  intro x
  induction x with
  | cons v w _ ih =>
    intro i u h hu
    cases i with
    | zero => simp [cellAt] at hu; subst hu; exact h.1
    | succ i => exact ih h.2 hu
  | _ => intro i v _ h; simp [cellAt] at h

theorem nth_ok {W : World} {Ψ : Store} : ∀ {ts : List Ty} {v : Val} {i : Nat} {t : Ty},
    fits W Ψ v (.ty (payload ts)) → ts[i]? = some t →
    ∃ w, nthOf i ts.length v = some w ∧ fits W Ψ w (.ty t) := by
  intro ts
  induction ts with
  | nil => intro v i t _ h; simp at h
  | cons s ts ih =>
    intro v i t hv ht
    cases ts with
    | nil =>
      cases i with
      | zero => simp at ht; subst ht; exact ⟨v, by simp [nthOf], hv⟩
      | succ i => simp at ht
    | cons u ts =>
      cases v <;> simp [payload] at hv
      cases i with
      | zero => simp at ht; subst ht; exact ⟨_, by simp [nthOf], hv.1⟩
      | succ i => simpa [nthOf] using ih hv.2 (by simpa using ht)

theorem setNth_ok {W : World} {Ψ : Store} : ∀ {ts : List Ty} {v w : Val} {i : Nat} {t : Ty},
    fits W Ψ v (.ty (payload ts)) → ts[i]? = some t → fits W Ψ w (.ty t) →
    ∃ u, setNthOf i ts.length v w = some u ∧ fits W Ψ u (.ty (payload ts)) := by
  intro ts
  induction ts with
  | nil => intro v w i t _ h; simp at h
  | cons s ts ih =>
    intro v w i t hv ht hw
    cases ts with
    | nil =>
      cases i with
      | zero => simp at ht; subst ht; exact ⟨w, by simp [setNthOf], hw⟩
      | succ i => simp at ht
    | cons u ts =>
      cases v <;> simp [payload] at hv
      cases i with
      | zero => simp at ht; subst ht; rename_i a b; exact ⟨.pair w b, by simp [setNthOf], hw, hv.2⟩
      | succ i =>
        obtain ⟨x, hx, hf⟩ := ih hv.2 (by simpa using ht) hw
        exact ⟨.pair _ x, by simp only [List.length_cons] at hx ⊢; simp only [setNthOf, hx, Option.map_some], hv.1, hf⟩

theorem record_payload {W : World} {Ψ : Store} {k c : Nat} {a b : Ty} {ts : List Ty} {v : Val}
    (hr : W.recordTys k a b = some ts) (one : ∀ d, W.decls[k]? = some d → d.isRecord = true → d.cases.length = 1)
    {t : Ty} (ht : W.caseTy k c a b = some t) (hv : fits W Ψ v (.ty t)) :
    c = 0 ∧ t = payload ts ∧ fits W Ψ v (.ty (payload ts)) := by
  simp only [World.recordTys, Option.bind_eq_some_iff] at hr
  obtain ⟨d, hd, hr⟩ := hr
  split at hr
  · rename_i hrec
    simp only [World.caseTy, hd, Option.bind_some, Option.map_eq_some_iff] at ht hr
    obtain ⟨us, hus, rfl⟩ := ht
    obtain ⟨ws, hws, rfl⟩ := hr
    have hc := (List.getElem?_eq_some_iff.mp hus).1
    rw [one d hd hrec] at hc
    have : c = 0 := by omega
    subst this
    rw [hws] at hus; cases hus
    rw [payload_sub]
    exact ⟨rfl, rfl, hv⟩
  · simp at hr

theorem spread_ok {W : World} {Ψ : Store} : ∀ {ts : List Ty} {v : Val},
    fits W Ψ v (.ty (payload ts)) → Binds W Ψ ts (spread ts.length v)
  | [], _, _ => .nil
  | [t], v, h => ⟨rfl, by
      intro i w s hw hs
      cases i with
      | zero => simp [spread] at hw hs; subst hw hs; exact h
      | succ i => simp at hs⟩
  | t :: u :: ts, v, h => by
    cases v <;> simp [payload] at h
    have rest := spread_ok (ts := u :: ts) h.2
    refine ⟨by simpa [spread] using rest.size, ?_⟩
    intro i w s hw hs
    cases i with
    | zero => simp [spread] at hw hs; subst hw hs; exact h.1
    | succ i => exact rest.each i w s (by simpa [spread] using hw) (by simpa using hs)

abbrev Entries (W : World) (Ψ : Store) (k v : Ty) (d : Val) : Prop := fits W Ψ d (.ty (.list (.pair k v)))

theorem look_ok {W : World} {Ψ : Store} {a b : Ty} {k u : Val} : ∀ {d : Val},
    Entries W Ψ a b d → lookIn k d = some u → fits W Ψ u (.ty b) := by
  intro d
  induction d with
  | cons v w _ ih =>
    intro h hl
    cases v <;> simp at h
    simp only [lookIn] at hl
    split at hl
    · cases hl; exact h.1.2
    · exact ih h.2 hl
  | _ => intro _ hl; simp [lookIn] at hl

theorem drop_ok {W : World} {Ψ : Store} {a b : Ty} {k : Val} : ∀ {d : Val},
    Entries W Ψ a b d → Entries W Ψ a b (dropIn k d) := by
  intro d
  induction d with
  | cons v w _ ih =>
    intro h
    cases v <;> simp at h
    simp only [dropIn]
    split
    · exact h.2
    · exact ⟨h.1, ih h.2⟩
  | _ => intro h; exact h

theorem put_ok {W : World} {Ψ : Store} {a b : Ty} {k u : Val} (hk : fits W Ψ k (.ty a)) (hu : fits W Ψ u (.ty b)) :
    ∀ {d : Val}, Entries W Ψ a b d → Entries W Ψ a b (putIn k u d) := by
  intro d
  induction d with
  | cons v w _ ih =>
    intro h
    cases v <;> simp at h
    simp only [putIn]
    split
    · exact ⟨⟨h.1.1, hu⟩, h.2⟩
    · exact ⟨h.1, ih h.2⟩
  | _ => intro _; exact ⟨⟨hk, hu⟩, trivial⟩

theorem build_ok {W : World} {Ψ : Store} {a b : Ty} : ∀ {w d : Val},
    Entries W Ψ a b w → Entries W Ψ a b d → Entries W Ψ a b (buildFrom w d) := by
  intro w
  induction w with
  | cons v w _ ih =>
    intro d h hd
    cases v <;> simp at h
    exact ih h.2 (put_ok h.1.1 h.1.2 hd)
  | _ => intro d _ hd; exact hd

theorem keys_ok {W : World} {Ψ : Store} {a b : Ty} : ∀ {d : Val},
    Entries W Ψ a b d → fits W Ψ (keysOf d) (.ty (.list a)) := by
  intro d
  induction d with
  | cons v w _ ih => intro h; cases v <;> simp at h; exact ⟨h.1.1, ih h.2⟩
  | _ => intro _; trivial

theorem vals_ok {W : World} {Ψ : Store} {a b : Ty} : ∀ {d : Val},
    Entries W Ψ a b d → fits W Ψ (valsOf d) (.ty (.list b)) := by
  intro d
  induction d with
  | cons v w _ ih => intro h; cases v <;> simp at h; exact ⟨h.1.2, ih h.2⟩
  | _ => intro _; trivial

theorem rezip_ok {W : World} {Ψ : Store} {a b c : Ty} : ∀ {d r : Val},
    Entries W Ψ a b d → fits W Ψ r (.ty (.list c)) → Entries W Ψ a c (rezip d r) := by
  intro d
  induction d with
  | cons v w _ ih =>
    intro r h hr
    cases v <;> simp at h
    cases r <;> simp at hr
    · trivial
    · exact ⟨⟨h.1.1, hr.1⟩, ih h.2 hr.2⟩
  | _ => intro r _ _; trivial

theorem add_ok {W : World} {Ψ : Store} {a : Ty} {k : Val} (hk : fits W Ψ k (.ty a)) :
    ∀ {d : Val}, fits W Ψ d (.ty (.list a)) → fits W Ψ (addIn k d) (.ty (.list a)) := by
  intro d
  induction d with
  | cons v w _ ih =>
    intro h
    simp at h
    simp only [addIn]
    split
    · exact ⟨h.1, h.2⟩
    · exact ⟨h.1, ih h.2⟩
  | _ => intro _; exact ⟨hk, trivial⟩

theorem del_ok {W : World} {Ψ : Store} {a : Ty} {k : Val} :
    ∀ {d : Val}, fits W Ψ d (.ty (.list a)) → fits W Ψ (delIn k d) (.ty (.list a)) := by
  intro d
  induction d with
  | cons v w _ ih =>
    intro h
    simp at h
    simp only [delIn]
    split
    · exact h.2
    · exact ⟨h.1, ih h.2⟩
  | _ => intro h; exact h

theorem addAll_ok {W : World} {Ψ : Store} {a : Ty} : ∀ {w d : Val},
    fits W Ψ w (.ty (.list a)) → fits W Ψ d (.ty (.list a)) → fits W Ψ (addAll w d) (.ty (.list a)) := by
  intro w
  induction w with
  | cons v w _ ih =>
    intro d h hd
    simp at h
    exact ih h.2 (add_ok h.1 hd)
  | _ => intro d _ hd; exact hd

theorem unEval_ok {W : World} {S : Scope} {Ψ : Store} {σ : Nat → Ty} {o : Un} {s u : Ty} {x : Val}
    (h : unTy W S o s = some u) (hx : fits W Ψ x (.ty (s.sub σ))) :
    ∃ v, unEval o x = some v ∧ fits W Ψ v (.ty (u.sub σ)) := by
  cases o
  case build =>
    cases s <;> simp [unTy] at h
    rename_i s
    cases s <;> simp at h
    obtain ⟨_, rfl⟩ := h
    exact ⟨_, rfl, build_ok hx trivial⟩
  case mkSet =>
    cases s <;> simp [unTy] at h
    obtain ⟨_, rfl⟩ := h
    exact ⟨_, rfl, addAll_ok hx trivial⟩
  all_goals
    cases s <;> simp [unTy] at h
    subst h
    cases x <;> simp at hx
  case keys => exact ⟨_, rfl, keys_ok hx⟩
  case vals => exact ⟨_, rfl, vals_ok hx⟩
  case entries => exact ⟨_, rfl, hx⟩
  case size => exact ⟨_, rfl, wrap_in_range _⟩
  case members => exact ⟨_, rfl, hx⟩
  case count => exact ⟨_, rfl, wrap_in_range _⟩

theorem opEval_ok {W : World} {S : Scope} {Ψ : Store} {σ : Nat → Ty} {o : Op} {s t u : Ty} {x y : Val}
    (h : opTy W S o s t = some u) (hx : fits W Ψ x (.ty (s.sub σ))) (hy : fits W Ψ y (.ty (t.sub σ))) :
    opEval o x y = some none ∨ ∃ v, opEval o x y = some (some v) ∧ fits W Ψ v (.ty (u.sub σ)) := by
  cases o
  case eq => simp [opTy] at h; obtain ⟨_, rfl⟩ := h; exact .inr ⟨_, rfl, trivial⟩
  case ne => simp [opTy] at h; obtain ⟨_, rfl⟩ := h; exact .inr ⟨_, rfl, trivial⟩
  case cat =>
    cases s <;> cases t <;> simp [opTy] at h
    · subst h
      cases x <;> simp at hx
      cases y <;> simp at hy
      exact .inr ⟨_, rfl, trivial⟩
    · obtain ⟨rfl, rfl⟩ := h
      refine .inr ⟨x.append y, ?_, append_ok hy hx⟩
      cases x <;> simp at hx <;> rfl
  case look =>
    cases s <;> simp [opTy] at h
    obtain ⟨_, rfl⟩ := h
    cases x <;> simp at hx
    rename_i d
    simp only [opEval]
    cases hl : lookIn y d with
    | none => exact .inr ⟨_, rfl, trivial⟩
    | some v => exact .inr ⟨_, rfl, (show fits W Ψ v _ from look_ok hx hl)⟩
  case has =>
    cases s <;> simp [opTy] at h
    obtain ⟨_, rfl⟩ := h
    cases x <;> simp at hx
    exact .inr ⟨_, rfl, trivial⟩
  case drop =>
    cases s <;> simp [opTy] at h
    obtain ⟨_, rfl⟩ := h
    cases x <;> simp at hx
    exact .inr ⟨_, rfl, drop_ok hx⟩
  case put =>
    cases s <;> cases t <;> simp [opTy] at h
    obtain ⟨⟨⟨rfl, rfl⟩, _⟩, rfl⟩ := h
    cases x <;> simp at hx
    cases y <;> simp at hy
    exact .inr ⟨_, rfl, put_ok hy.1 hy.2 hx⟩
  case member =>
    cases s <;> simp [opTy] at h
    obtain ⟨_, rfl⟩ := h
    cases x <;> simp at hx
    exact .inr ⟨_, rfl, trivial⟩
  case insert =>
    cases s <;> simp [opTy] at h
    obtain ⟨⟨rfl, _⟩, rfl⟩ := h
    cases x <;> simp at hx
    exact .inr ⟨_, rfl, add_ok hy hx⟩
  case remove =>
    cases s <;> simp [opTy] at h
    obtain ⟨_, rfl⟩ := h
    cases x <;> simp at hx
    exact .inr ⟨_, rfl, del_ok hx⟩
  case union =>
    cases s <;> cases t <;> simp [opTy] at h
    obtain ⟨⟨rfl, _⟩, rfl⟩ := h
    cases x <;> simp at hx
    cases y <;> simp at hy
    exact .inr ⟨_, rfl, addAll_ok hy hx⟩
  all_goals
    cases s <;> cases t <;> simp [opTy] at h
    subst h
    cases x <;> simp at hx
    cases y <;> simp at hy
  case div a b =>
    simp only [opEval]
    split
    · exact .inl rfl
    · exact .inr ⟨_, rfl, wrap_in_range _⟩
  all_goals first
    | exact .inr ⟨_, rfl, wrap_in_range _⟩
    | exact .inr ⟨_, rfl, trivial⟩

def anyVar : Scope := ⟨none, [true, true], [true, true], []⟩

def World.keyed (W : World) (k : Nat) (d : Decl) : Bool :=
  d.cases.all (·.all (Ty.keyOk (W.decls.set k { d with key := true }) anyVar))

def World.declOk (W : World) (k : Nat) (d : Decl) : Bool :=
  (!d.isRecord || decide (d.cases.length = 1)) && d.cases.all (·.all (Ty.eqOk anyVar)) && d.key == W.keyed k d

def World.protosOk (W : World) : Bool :=
  W.protos.all fun P => P.of.isSome || P.meths.all fun (as, r) => as.all Ty.closedS && r.closedS

def World.implOk (W : World) (i : Impl) : Bool :=
  match W.decls[i.decl]?, W.protos[i.proto]? with
  | some _, some P =>
    (P.meths.all fun (as, r) => as.all Ty.closedS && r.closedS) && ((P.of.map (·.2)).getD []).all Ty.closed &&
    decide (i.fns.length = P.meths.length) && (i.fns.zip P.meths).all fun (f, (as, r)) =>
      match W.fns[f]? with
      | some g =>
        decide (g.params = .data i.decl (.tv 0) (.tv 1) :: as.map (·.sub (selfAt (.data i.decl (.tv 0) (.tv 1))))) &&
          decide (g.ret = r.sub (selfAt (.data i.decl (.tv 0) (.tv 1)))) && g.protos.all (·.isEmpty)
      | none => false
  | _, _ => false

def Ty.within (n : Nat) : Ty → Bool
  | .tv i => decide (i < n) || i == selfIx
  | .opt a | .res a | .list a | .set a => a.within n
  | .pair a b | .fn a b | .dict a b | .data _ a b => a.within n && b.within n
  | .fn2 a b c => a.within n && b.within n && c.within n
  | _ => true

def World.appliedOk (W : World) (P : Proto) : Bool :=
  match P.of with
  | some (g, ts) => match W.generics[g]? with
    | some G => decide (ts.length = G.vars) && ts.all (fun t => !t.mentions selfIx) &&
        decide (P.meths = G.meths.map fun (as, r) => (as.map (·.sub (instS ts)), r.sub (instS ts)))
    | none => false
  | none => true

def World.genericsOk (W : World) : Bool :=
  W.generics.all (fun G => decide (0 < G.vars) && G.meths.all fun (as, r) => as.all (·.within G.vars) && r.within G.vars) &&
  W.protos.all W.appliedOk &&
  decide ((W.protos.filterMap (·.of)).Nodup) &&
  (W.decls.zipIdx.all fun (_, k) =>
    decide (((W.impls.filter (·.decl = k)).filterMap fun i => (W.protos[i.proto]?.bind (·.of)).map (·.1)).Nodup)) &&
  W.fns.all fun g => g.protos.all fun ps => decide ((ps.filterMap fun p => (W.protos[p]?.bind (·.of)).map (·.1)).Nodup)

def ImplsOk (W : World) : Prop := W.protosOk = true ∧ (∀ i ∈ W.impls, W.implOk i = true) ∧ W.genericsOk = true

def DeclsOk (W : World) : Prop :=
  ∀ (k : Nat) (d : Decl), W.decls[k]? = some d → d.isRecord = true → d.cases.length = 1

theorem bounds_meets {W : World} {S : Scope} {σ : Nat → Ty} {g : Fn} {ts : List Ty} {r : Option Ty}
    {e k : List Bool} (hac : ArgsClosed W) (hb : boundsOk W S g ts = true) (hm : Meets W S σ) :
    Meets W ⟨r, e, k, g.protos⟩ (fun i => (inst ts i).sub σ) := by
  intro i p hc
  simp only [boundsOk, Bool.and_eq_true, List.all_eq_true, List.mem_range] at hb
  have hp : p ∈ g.protos.getD i [] := by simpa using hc
  by_cases hi : i < g.protos.length
  · exact meets_conforms hac (hb.2 i hi p hp) hm
  · simp [List.getD_eq_getElem?_getD, List.getElem?_eq_none (Nat.le_of_not_lt hi)] at hp

theorem self_fits {W : World} {Ψ : Store} {s : Ty} : ∀ {as : List Ty} {v : Val},
    fits W Ψ v (.ty (payload (s :: as))) → fits W Ψ (selfVal as v) (.ty s)
  | [], v, h => by simpa [selfVal, payload] using h
  | a :: as, v, h => by
    cases v <;> simp [payload, fits] at h
    simp only [selfVal, List.isEmpty_cons]
    exact h.1

theorem impl_mem {W : World} {k p : Nat} {i : Impl} (hk : W.impl k p = some i) :
    i ∈ W.impls ∧ i.decl = k ∧ W.serves i.proto p = true := by
  have hpred := List.find?_some hk
  simp only [Bool.and_eq_true, beq_iff_eq] at hpred
  exact ⟨List.mem_of_find?_eq_some hk, hpred.1, hpred.2⟩

theorem impl_ok_parts {W : World} (hi : ImplsOk W) {i : Impl} (hmem : i ∈ W.impls) :
    ∃ P, W.protos[i.proto]? = some P ∧ (P.meths.all fun (as, r) => as.all Ty.closedS && r.closedS) = true ∧
      ((P.of.map (·.2)).getD []).all Ty.closed = true ∧ i.fns.length = P.meths.length ∧
      ∀ f as r, (f, (as, r)) ∈ i.fns.zip P.meths → ∃ g, W.fns[f]? = some g ∧
        g.params = .data i.decl (.tv 0) (.tv 1) :: as.map (·.sub (selfAt (.data i.decl (.tv 0) (.tv 1)))) ∧
        g.ret = r.sub (selfAt (.data i.decl (.tv 0) (.tv 1))) ∧ g.protos.all (·.isEmpty) = true := by
  have hok := hi.2.1 i hmem
  simp only [World.implOk] at hok
  split at hok
  · rename_i d P hd hP
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hok
    obtain ⟨⟨⟨hc, ha⟩, hlen⟩, hall⟩ := hok
    refine ⟨P, hP, hc, ha, hlen, fun f as r hz => ?_⟩
    have := List.all_eq_true.mp hall _ hz
    simp only at this
    split at this
    · rename_i g hg
      simp only [Bool.and_eq_true, decide_eq_true_eq] at this
      exact ⟨g, hg, this.1.1, this.1.2, this.2⟩
    · simp at this
  · simp at hok

theorem args_closed {W : World} (hi : ImplsOk W) : ArgsClosed W := by
  intro k p i hk
  obtain ⟨P, hP, -, ha, -⟩ := impl_ok_parts hi (impl_mem hk).1
  simpa [World.argsOf, hP] using ha

theorem impl_sig_closed {W : World} (hi : ImplsOk W) {k p m : Nat} {as : List Ty} {r : Ty} {i : Impl}
    (hk : W.impl k p = some i) (hs : W.sig i.proto m = some (as, r)) : as.all Ty.closedS = true ∧ r.closedS = true := by
  obtain ⟨P, hP, hc, -⟩ := impl_ok_parts hi (impl_mem hk).1
  simp only [World.sig, hP, Option.bind_some] at hs
  have := List.all_eq_true.mp hc (as, r) (List.mem_of_getElem? hs)
  simpa using this

theorem impl_lookup {W : World} (hi : ImplsOk W) {k p m : Nat} {as : List Ty} {r : Ty} {i : Impl}
    (hk : W.impl k p = some i) (hs : W.sig i.proto m = some (as, r)) :
    ∃ f g, i.fns[m]? = some f ∧ W.fns[f]? = some g ∧
      g.params = .data k (.tv 0) (.tv 1) :: as.map (·.sub (selfAt (.data k (.tv 0) (.tv 1)))) ∧
      g.ret = r.sub (selfAt (.data k (.tv 0) (.tv 1))) ∧ g.protos.all (·.isEmpty) = true := by
  obtain ⟨hmem, rfl, -⟩ := impl_mem hk
  obtain ⟨P, hP, -, -, hlen, hall⟩ := impl_ok_parts hi hmem
  simp only [World.sig, hP, Option.bind_some] at hs
  have hlt : m < i.fns.length := by rw [hlen]; exact (List.getElem?_eq_some_iff.mp hs).1
  have hz : (i.fns[m], (as, r)) ∈ i.fns.zip P.meths :=
    List.mem_of_getElem? (List.getElem?_zip_eq_some.mpr ⟨List.getElem?_eq_getElem hlt, hs⟩)
  obtain ⟨g, hg, h1, h2, h3⟩ := hall _ _ _ hz
  exact ⟨_, g, List.getElem?_eq_getElem hlt, hg, h1, h2, h3⟩

theorem inst_map (σ : Nat → Ty) (ts : List Ty) : inst (ts.map (·.sub σ)) = fun j => (inst ts j).sub σ := by
  funext j
  simp only [inst, List.getD_eq_getElem?_getD, List.getElem?_map]
  cases ts[j]? <;> rfl

theorem inst_closed {ts : List Ty} (h : ts.all Ty.closed = true) (j : Nat) : (inst ts j).closed = true := by
  simp only [inst, List.getD_eq_getElem?_getD]
  cases hj : ts[j]? with
  | none => rfl
  | some t => exact List.all_eq_true.mp h t (List.mem_of_getElem? hj)

theorem inst_noSelf {ts : List Ty} (h : ts.all (fun t => !t.mentions selfIx) = true) (j : Nat) :
    (inst ts j).mentions selfIx = false := by
  simp only [inst, List.getD_eq_getElem?_getD]
  cases hj : ts[j]? with
  | none => rfl
  | some t => simpa using List.all_eq_true.mp h t (List.mem_of_getElem? hj)

theorem applied_meths {W : World} (hi : ImplsOk W) {p : Nat} {P : Proto} {g : Nat} {ts : List Ty}
    (hP : W.protos[p]? = some P) (hof : P.of = some (g, ts)) :
    ∃ G, W.generics[g]? = some G ∧ ts.all (fun t => !t.mentions selfIx) = true ∧
      P.meths = G.meths.map fun (as, r) => (as.map (·.sub (instS ts)), r.sub (instS ts)) := by
  have hg := hi.2.2
  simp only [World.genericsOk, Bool.and_eq_true] at hg
  have := List.all_eq_true.mp hg.1.1.1.2 P (List.mem_of_getElem? hP)
  simp only [World.appliedOk, hof] at this
  split at this
  · rename_i G hG
    simp only [Bool.and_eq_true, decide_eq_true_eq] at this
    exact ⟨G, hG, this.1.2, this.2⟩
  · simp at this

theorem base_some {W : World} {p g : Nat} (h : W.base p = some g) :
    ∃ P, W.protos[p]? = some P ∧ P.of = some (g, W.argsOf p) := by
  simp only [World.base, Option.map_eq_some_iff, Option.bind_eq_some_iff] at h
  obtain ⟨⟨g', ts⟩, ⟨P, hP, hof⟩, rfl⟩ := h
  exact ⟨P, hP, by simp [World.argsOf, hP, hof]⟩

theorem self_plain {σ : Nat → Ty} {s x : Ty} (h : x.closedS = true) :
    (x.sub (selfAt s)).sub σ = x.sub (selfAt (s.sub σ)) := by
  rw [sub_sub]
  exact closedS_ext h (by simp [selfAt])

theorem self_applied {σ : Nat → Ty} {s a0 : Ty} {ts : List Ty} (hn : ts.all (fun t => !t.mentions selfIx) = true)
    (hc : (ts.map (·.sub σ)).all Ty.closed = true) :
    ((a0.sub (instS ts)).sub (selfAt s)).sub σ = (a0.sub (instS (ts.map (·.sub σ)))).sub (selfAt (s.sub σ)) := by
  rw [sub_sub, sub_sub, sub_sub]
  congr 1
  funext j
  by_cases hj : j = selfIx
  · subst hj; simp [instS, selfAt, Ty.sub]
  · simp only [instS, hj, if_false]
    have hcl : ((inst ts j).sub σ).closed = true := by
      rw [← congrFun (inst_map σ ts) j]; exact inst_closed hc j
    rw [congrFun (inst_map σ ts) j, closed_sub hcl]
    exact sub_ext _ fun i hi => by
      have : i ≠ selfIx := by
        intro e; subst e; rw [inst_noSelf hn j] at hi; exact absurd hi (by simp)
      simp [selfAt, this, Ty.sub]

theorem sig_agree {W : World} (hi : ImplsOk W) {k p m : Nat} {σ : Nat → Ty} {as : List Ty} {r : Ty} {i : Impl}
    (hk : W.impl k p = some i) (ha : W.argsOf i.proto = (W.argsOf p).map (·.sub σ))
    (hs : W.sig p m = some (as, r)) :
    ∃ as' r', W.sig i.proto m = some (as', r') ∧ ∀ s,
      (as.map (·.sub (selfAt s))).map (·.sub σ) = as'.map (·.sub (selfAt (s.sub σ))) ∧
      (r.sub (selfAt s)).sub σ = r'.sub (selfAt (s.sub σ)) := by
  obtain ⟨-, -, hsv⟩ := impl_mem hk
  have hac := args_closed hi k p i hk
  unfold World.serves at hsv
  cases hb : W.base p with
  | none =>
    rw [hb] at hsv; simp only [beq_iff_eq] at hsv
    rw [hsv]
    simp only [World.sig, Option.bind_eq_some_iff] at hs
    obtain ⟨P, hP, hm⟩ := hs
    have hn : P.of = none := by
      simp only [World.base, hP, Option.bind_some, Option.map_eq_none_iff] at hb; exact hb
    have := List.all_eq_true.mp hi.1 P (List.mem_of_getElem? hP)
    simp only [hn, Option.isSome_none, Bool.false_or] at this
    have hc := List.all_eq_true.mp this (as, r) (List.mem_of_getElem? hm)
    simp only [Bool.and_eq_true] at hc
    refine ⟨as, r, by simp [World.sig, hP, hm], fun s => ⟨?_, self_plain hc.2⟩⟩
    rw [List.map_map]
    exact List.map_congr_left fun x hx => self_plain (List.all_eq_true.mp hc.1 x hx)
  | some g =>
    rw [hb] at hsv; simp only [beq_iff_eq] at hsv
    obtain ⟨P, hP, hof⟩ := base_some hb
    obtain ⟨Q, hQ, hqf⟩ := base_some hsv
    obtain ⟨G, hG, hn, hPm⟩ := applied_meths hi hP hof
    obtain ⟨G', hG', -, hQm⟩ := applied_meths hi hQ hqf
    rw [hG] at hG'; cases hG'
    simp only [World.sig, Option.bind_eq_some_iff] at hs
    obtain ⟨P', hP', hm⟩ := hs
    rw [hP] at hP'; cases hP'
    rw [hPm, List.getElem?_map, Option.map_eq_some_iff] at hm
    obtain ⟨⟨as0, r0⟩, hm0, he⟩ := hm
    simp only [Prod.mk.injEq] at he
    obtain ⟨rfl, rfl⟩ := he
    rw [ha] at hac
    refine ⟨as0.map (·.sub (instS ((W.argsOf p).map (·.sub σ)))), r0.sub (instS ((W.argsOf p).map (·.sub σ))), ?_, fun s => ⟨?_, self_applied hn hac⟩⟩
    · simp [World.sig, hQ, hQm, hm0, ha]
    · simp only [List.map_map]
      exact List.map_congr_left fun x _ => self_applied hn hac

theorem self_args {k : Nat} {a' b' x : Ty} (h : x.closedS = true) :
    (x.sub (selfAt (.data k (.tv 0) (.tv 1)))).sub (args a' b') = x.sub (selfAt (.data k a' b')) := by
  rw [sub_sub]
  exact closedS_ext h (by simp [selfAt, Ty.sub, args])

structure Sound (W : World) (n : Nat) : Prop where
  eval : ∀ (S : Scope) (σ : Nat → Ty) (Γ : Ctx) (Ψ : Store) (h : Heap) (env : Val) (e : Expr) (t : Ty),
    Meets W S σ → check W S Γ e = some t → HeapOk W Ψ h → fits W Ψ env (.env (Ctx.inst σ Γ)) →
    Good W Ψ (S.ret.map (·.sub σ)) (t.sub σ) (eval W n h env e)
  map : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g v : Val) (a b : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn a b)) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ (.list b) (mapV W n h g v)
  filter : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g v : Val) (a : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn a .bool)) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ (.list a) (filterV W n h g v)
  tryMap : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g v : Val) (a b : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn a (.res b))) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ (.res (.list b)) (tryMapV W n h g v)
  tryFilter : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g v : Val) (a : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn a (.res .bool))) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ (.res (.list a)) (tryFilterV W n h g v)
  each : ∀ (S : Scope) (σ : Nat → Ty) (Γ : Ctx) (Ψ : Store) (h : Heap) (env : Val) (l : Nat) (e : Expr) (v : Val) (a s : Ty),
    Meets W S σ → check W S (⟨.fixed, a⟩ :: Γ) e = some s → HeapOk W Ψ h → fits W Ψ env (.env (Ctx.inst σ Γ)) →
    Ψ[l]? = some (s.sub σ) → fits W Ψ v (.ty (.list (a.sub σ))) →
    Good W Ψ (S.ret.map (·.sub σ)) .unit (eachV W n h env l e v)
  fold : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g u v : Val) (a b : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn2 b a b)) → fits W Ψ u (.ty b) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ b (foldV W n h g u v)
  tryFold : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g u v : Val) (a b : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn2 b a (.res b))) → fits W Ψ u (.ty b) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ (.res b) (tryFoldV W n h g u v)

theorem env_cell {W : World} {Ψ : Store} {Γ : Ctx} {env : Val} {i : Nat} {s : Ty}
    {σ : Nat → Ty} (he : fits W Ψ env (.env (Ctx.inst σ Γ)))
    (hs : Γ[i]? = some ⟨.cell, s⟩) : ∃ l, cellAt env i = some (.loc l) ∧ Ψ[l]? = some (s.sub σ) := by
  obtain ⟨v, hv, h⟩ := env_read he (inst_at hs)
  rcases h with ⟨hm, _⟩ | ⟨_, l, rfl, hl⟩
  · cases hm
  · exact ⟨l, hv, hl⟩

theorem fits_bound {W : World} {Ψ : Store} {Γ : Ctx} {v env : Val} {a : Ty} (hv : fits W Ψ v (.ty a))
    (he : fits W Ψ env (.env Γ)) : fits W Ψ (.cons v env) (.env (⟨.fixed, a⟩ :: Γ)) := by
  simp only [fits]; exact ⟨.inl ⟨by simp, hv⟩, he⟩

theorem run_closure {W : World} {n : Nat} (ih : Sound W n) {ρ : Option Ty} {Ψ : Store} {h : Heap}
    {env v : Val} {body : Expr} {a b : Ty} (hh : HeapOk W Ψ h)
    (hg : fits W Ψ (.clo env body) (.ty (.fn a b))) (hv : fits W Ψ v (.ty a)) :
    Good W Ψ ρ b (eval W n h (.cons v env) body) := by
  obtain ⟨Γ, S, σ, a, b, hs, hm, rfl, rfl, he, hb⟩ := hg
  have := ih.eval _ σ _ _ _ _ _ _ hm hb hh (fits_bound hv he)
  rw [hs] at this
  exact this.sealed

theorem run_closure2 {W : World} {n : Nat} (ih : Sound W n) {ρ : Option Ty} {Ψ : Store} {h : Heap}
    {env u v : Val} {body : Expr} {a b c : Ty} (hh : HeapOk W Ψ h)
    (hg : fits W Ψ (.clo env body) (.ty (.fn2 a b c))) (hu : fits W Ψ u (.ty a)) (hv : fits W Ψ v (.ty b)) :
    Good W Ψ ρ c (eval W n h (.cons v (.cons u env)) body) := by
  obtain ⟨Γ, S, σ, a, b, c, hs, hm, rfl, rfl, rfl, he, hb⟩ := hg
  have := ih.eval _ σ _ _ _ _ _ _ hm hb hh (fits_bound hv (fits_bound hu he))
  rw [hs] at this
  exact this.sealed

theorem checked_never_stuck {W : World} (hf : FnsOk W) (hd : DeclsOk W) (hi : ImplsOk W) : ∀ n, Sound W n := by
  intro n
  induction n with
  | zero => exact ⟨by intros; trivial, by intros; trivial, by intros; trivial, by intros; trivial, by intros; trivial, by intros; trivial, by intros; trivial, by intros; trivial⟩
  | succ n ih =>
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    rotate_left
    · intro ρ Ψ h g v a b hh hg hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [mapV]; exact .done hh trivial
      · have keep := hg
        cases g <;> simp only [fits] at hg <;> try exact hg.elim
        simp only [mapV]
        refine (run_closure ih hh keep hv.1).bind fun Ψ1 h x g1 hh hx => ?_
        refine (ih.map _ _ _ _ _ _ _ hh (fits_grows g1 _ _ keep) (fits_grows g1 _ _ hv.2)).bind
          fun Ψ2 h r g2 hh hr => ?_
        exact .done hh ⟨fits_grows g2 _ _ hx, hr⟩
    · intro ρ Ψ h g v a hh hg hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [filterV]; exact .done hh trivial
      · have keep := hg
        cases g <;> simp only [fits] at hg <;> try exact hg.elim
        simp only [filterV]
        refine (run_closure ih hh keep hv.1).bind fun Ψ1 h x g1 hh hx => ?_
        refine (ih.filter _ _ _ _ _ _ hh (fits_grows g1 _ _ keep) (fits_grows g1 _ _ hv.2)).bind
          fun Ψ2 h r g2 hh hr => ?_
        cases x <;> simp at hx
        rename_i c; cases c
        · exact .done hh hr
        · exact .done hh ⟨fits_grows g2 _ _ (fits_grows g1 _ _ hv.1), hr⟩
    · intro ρ Ψ h g v a b hh hg hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [tryMapV]; exact .done hh trivial
      · have keep := hg
        cases g <;> simp only [fits] at hg <;> try exact hg.elim
        simp only [tryMapV]
        refine (run_closure ih hh keep hv.1).bind fun Ψ1 h x g1 hh hx => ?_
        cases x <;> simp at hx
        · refine (ih.tryMap _ _ _ _ _ _ _ hh (fits_grows g1 _ _ keep) (fits_grows g1 _ _ hv.2)).bind
            fun Ψ2 h r g2 hh hr => ?_
          cases r <;> simp at hr
          · exact .done hh ⟨fits_grows g2 _ _ hx, hr⟩
          · exact .done hh trivial
        · exact .done hh trivial
    · intro ρ Ψ h g v a hh hg hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [tryFilterV]; exact .done hh trivial
      · have keep := hg
        cases g <;> simp only [fits] at hg <;> try exact hg.elim
        simp only [tryFilterV]
        refine (run_closure ih hh keep hv.1).bind fun Ψ1 h x g1 hh hx => ?_
        cases x <;> simp at hx
        · refine (ih.tryFilter _ _ _ _ _ _ hh (fits_grows g1 _ _ keep) (fits_grows g1 _ _ hv.2)).bind
            fun Ψ2 h r g2 hh hr => ?_
          rename_i x
          cases x <;> simp at hx
          rename_i c
          cases r <;> simp at hr
          · cases c
            · exact .done hh hr
            · exact .done hh ⟨fits_grows g2 _ _ (fits_grows g1 _ _ hv.1), hr⟩
          · cases c <;> exact .done hh trivial
        · exact .done hh trivial
    · intro S σ Γ Ψ h env l e v a s hm hc hh he hl hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [eachV]; exact .done hh trivial
      · simp only [eachV]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hc hh (fits_bound hv.1 he)).bind fun Ψ1 h x g1 hh hx => ?_
        exact ih.each _ _ _ _ _ _ _ _ _ _ _ hm hc (hh.write (g1.at hl) hx) (fits_grows g1 _ _ he) (g1.at hl)
          (fits_grows g1 _ _ hv.2)
    · intro ρ Ψ h g u v a b hh hg hu hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [foldV]; exact .done hh hu
      · have keep := hg
        cases g <;> simp only [fits] at hg <;> try exact hg.elim
        simp only [foldV]
        refine (run_closure2 ih hh keep hu hv.1).bind fun Ψ1 h x g1 hh hx => ?_
        exact ih.fold _ _ _ _ _ _ _ _ hh (fits_grows g1 _ _ keep) hx (fits_grows g1 _ _ hv.2)
    · intro ρ Ψ h g u v a b hh hg hu hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [tryFoldV]; exact .done hh hu
      · have keep := hg
        cases g <;> simp only [fits] at hg <;> try exact hg.elim
        simp only [tryFoldV]
        refine (run_closure2 ih hh keep hu hv.1).bind fun Ψ1 h x g1 hh hx => ?_
        cases x <;> simp at hx
        · exact ih.tryFold _ _ _ _ _ _ _ _ hh (fits_grows g1 _ _ keep) hx (fits_grows g1 _ _ hv.2)
        · exact .done hh trivial
    intro S σ Γ Ψ h env e t hm hc hh he
    cases e with
    | unit => simp [check] at hc; subst hc; exact .done hh trivial
    | int k => simp [check] at hc; obtain ⟨hk, rfl⟩ := hc; exact .done hh hk
    | bool b => simp [check] at hc; subst hc; exact .done hh trivial
    | str s => simp [check] at hc; subst hc; exact .done hh trivial
    | var i =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨s, hs, rfl⟩ := hc
      obtain ⟨v, hv, hr⟩ := env_read he (inst_at hs)
      simp only [AlmideCore.eval, hv]
      rcases hr with ⟨_, hr⟩ | ⟨_, l, rfl, hl⟩
      · cases v <;> first | (simp at hr; done) | exact .done hh hr
      · obtain ⟨w, hw, hf⟩ := hh.cell hl
        simp only [hw]; exact .done hh hf
    | op o a b =>
      simp only [check] at hc
      split at hc
      · rename_i s u ha hb
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        refine (ih.eval _ _ _ _ _ _ _ _ hm hb hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
        rcases opEval_ok hc (fits_grows g2 _ _ hx) hy with hr | ⟨v, hr, hv⟩
        · simp only [hr]; trivial
        · simp only [hr]; exact .done hh hv
      · simp at hc
    | un o e =>
      simp only [check, Option.bind_eq_some_iff] at hc
      obtain ⟨s, hs, hc⟩ := hc
      simp only [AlmideCore.eval]
      refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
      obtain ⟨w, hw, hf⟩ := unEval_ok hc hv
      simp only [hw]; exact .done hh hf
    | and a b =>
      simp only [check] at hc
      split at hc
      · rename_i ha hb
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        cases x <;> simp at hx
        rename_i c; cases c
        · exact .done hh trivial
        · exact ih.eval _ _ _ _ _ _ _ _ hm hb hh (fits_grows g1 _ _ he)
      · simp at hc
    | or a b =>
      simp only [check] at hc
      split at hc
      · rename_i ha hb
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        cases x <;> simp at hx
        rename_i c; cases c
        · exact ih.eval _ _ _ _ _ _ _ _ hm hb hh (fits_grows g1 _ _ he)
        · exact .done hh trivial
      · simp at hc
    | ite c a b =>
      simp only [check] at hc
      split at hc
      · rename_i s u hc' ha hb
        split at hc
        · rename_i hsu
          simp at hc; subst hc; subst hsu
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hc' hh he).bind fun Ψ1 h x g1 hh hx => ?_
          cases x <;> simp at hx
          rename_i c; cases c
          · exact ih.eval _ _ _ _ _ _ _ _ hm hb hh (fits_grows g1 _ _ he)
          · exact ih.eval _ _ _ _ _ _ _ _ hm ha hh (fits_grows g1 _ _ he)
        · simp at hc
      · simp at hc
    | letE mu ann e body =>
      simp only [check] at hc
      split at hc
      · rename_i s hs
        split at hc
        · simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          cases mu
          · exact ih.eval _ _ _ _ _ _ _ _ hm hc hh (fits_bound hv (fits_grows g1 _ _ he))
          · have g2 : Grows Ψ1 (Ψ1 ++ [s.sub σ]) := ⟨[s.sub σ], rfl⟩
            refine Good.later g2 (ih.eval _ _ _ _ _ _ _ _ hm hc (hh.alloc hv)
              ⟨.inr ⟨by simp [Slot.inst], h.length, rfl, ?_⟩, fits_grows (g1.trans g2) _ _ he⟩)
            rw [hh.size]; simp [Slot.inst]
        · simp at hc
      · simp at hc
    | assign i e body =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs hu
        split at hc
        · rename_i hsu
          subst hsu
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hu hh he).bind fun Ψ1 h v g1 hh hv => ?_
          obtain ⟨l, hl, hc'⟩ := env_cell he hs
          simp only [hl]
          exact ih.eval _ _ _ _ _ _ _ _ hm hc (hh.write (g1.at hc') hv) (fits_grows g1 _ _ he)
        · simp at hc
      · simp at hc
    | each xs i e body =>
      simp only [check] at hc
      split at hc
      · rename_i a s hx hs
        split at hc
        · rename_i hb
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hx hh he).bind fun Ψ1 h v g1 hh hv => ?_
          obtain ⟨l, hl, hc'⟩ := env_cell he hs
          simp only [hl]
          refine (ih.each _ _ _ _ _ _ _ _ _ _ _ hm hb hh (fits_grows g1 _ _ he) (g1.at hc') hv).bind
            fun Ψ2 h _ g2 hh _ => ?_
          exact ih.eval _ _ _ _ _ _ _ _ hm hc hh (fits_grows (g1.trans g2) _ _ he)
        · simp at hc
      · simp at hc
    | none s => simp [check] at hc; subst hc; exact .done hh trivial
    | some e =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨s, hs, rfl⟩ := hc
      exact (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun _ _ _ _ hh hv => .done hh hv
    | ok e =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨s, hs, rfl⟩ := hc
      exact (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun _ _ _ _ hh hv => .done hh hv
    | err u e =>
      simp only [check] at hc
      split at hc
      · rename_i hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        exact .done hh trivial
      · simp at hc
    | pair a b =>
      simp only [check] at hc
      split at hc
      · rename_i s u ha hb
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        refine (ih.eval _ _ _ _ _ _ _ _ hm hb hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
        exact .done hh ⟨fits_grows g2 _ _ hx, hy⟩
      · simp at hc
    | fst e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        exact .done hh hv.1
      · simp at hc
    | snd e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        exact .done hh hv.2
      · simp at hc
    | matchE e arms =>
      simp only [check] at hc
      split at hc
      · rename_i s hs
        split at hc
        · rename_i hx
          simp only [Bool.and_eq_true] at hx
          replace hx := hx.1
          split at hc
          · rename_i u hu
            simp at hc; subst hc
            simp only [AlmideCore.eval]
            refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
            obtain ⟨vs, b, hp⟩ := pick_some arms v
              (exhausts_match _ _ _ _ v hx hv (by simp [patMatch]))
            obtain ⟨ts, hts, hb⟩ := pick_checked hv arms u vs b hu hp
            simp only [hp]
            exact ih.eval _ _ _ _ _ _ _ _ hm hb hh (by
              rw [inst_fixed]; exact env_push (fits_grows g1 _ _ he) hts.size hts.each)
          · simp at hc
        · simp at hc
      · simp at hc
    | orElse e d =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs hd
        split at hc
        · rename_i hsu
          simp at hc; subst hc; subst hsu
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          cases v <;> simp at hv
          · exact ih.eval _ _ _ _ _ _ _ _ hm hd hh (fits_grows g1 _ _ he)
          · exact .done hh hv
        · simp at hc
      · rename_i s u hs hd
        split at hc
        · rename_i hsu
          simp at hc; subst hc; subst hsu
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          cases v <;> simp at hv
          · exact .done hh hv
          · exact ih.eval _ _ _ _ _ _ _ _ hm hd hh (fits_grows g1 _ _ he)
        · simp at hc
      · simp at hc
    | prop e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hr hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        · exact .done hh hv
        · exact ⟨_, congrArg (Option.map _) hr, Ψ1, .refl _, hh, trivial⟩
      · simp at hc
    | propOpt toRes e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hr hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        · exact ⟨_, congrArg (Option.map _) hr, Ψ1, .refl _, hh, trivial⟩
        · exact .done hh hv
      · rename_i s u hr hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        · exact ⟨_, congrArg (Option.map _) hr, Ψ1, .refl _, hh, trivial⟩
        · exact .done hh hv
      · simp at hc
    | call f ts e =>
      simp only [check] at hc
      split at hc
      · rename_i g u hg hu
        split at hc
        · rename_i hgu
          simp at hc; subst hc
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hu hh he).bind fun Ψ1 h v g1 hh hv => ?_
          simp only [hg]
          have hbody := hf f g hg
          simp only [fnOk, decide_eq_true_eq] at hbody
          rw [← hgu.1, sub_sub, ← payload_sub] at hv
          have binds := spread_ok hv
          simp only [List.length_map] at binds
          have := ih.eval _ (fun i => (inst ts i).sub σ) _ _ _ _ _ _ (bounds_meets (args_closed hi) hgu.2.1 hm) hbody hh (by
            have := env_push (Γ := []) (env := .nil) (Ψ := Ψ1) (W := W) (by simp only [fits]) binds.size binds.each
            simpa [Ctx.inst, fixed, Slot.inst, Function.comp_def] using this)
          rw [← sub_sub] at this
          simp only [Option.map_some, ← sub_sub] at this
          exact this.returned
        · simp at hc
      · simp at hc
    | meth p m e =>
      simp only [check] at hc
      split at hc
      · rename_i as r u hsig hu
        split at hc
        · rename_i hgu
          simp at hc; subst hc
          obtain ⟨ht, hmeet⟩ := hgu
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hu hh he).bind fun Ψ1 h v g1 hh hv => ?_
          have hconf := meets_conforms (args_closed hi) hmeet hm
          simp only [Ty.sub] at hconf
          rw [ht, ← payload_sub, List.map_cons] at hv
          generalize hS : selfTy as u = s at hv hconf ⊢
          cases hσ : s.sub σ <;> rw [hσ] at hconf <;> simp only [Ty.conforms] at hconf <;> try exact hconf.elim
          rename_i k a' b'
          obtain ⟨i, hk, hargs⟩ := hconf
          obtain ⟨as', r', hsig', hall⟩ := sig_agree hi hk hargs hsig
          obtain ⟨ha1, hr1⟩ := hall s
          rw [hσ] at ha1 hr1
          rw [hσ, ha1] at hv
          obtain ⟨hac, hrc⟩ := impl_sig_closed hi hk hsig'
          obtain ⟨f, g, hf', hg, hpar, hret, hpro⟩ := impl_lookup hi hk hsig'
          have hm' : as'.map ((·.sub (args a' b')) ∘ (·.sub (selfAt (.data k (.tv 0) (.tv 1))))) =
              as'.map (·.sub (selfAt (.data k a' b'))) :=
            List.map_congr_left fun x hx => self_args (List.all_eq_true.mp hac x hx)
          have hrr := self_args (k := k) (a' := a') (b' := b') hrc
          have hemp : as'.isEmpty = as.isEmpty := by
            have := congrArg List.isEmpty ha1; simpa using this.symm
          have hself := self_fits hv
          have hsame : selfVal (as'.map (·.sub (selfAt (.data k a' b')))) v = selfVal as v := by
            simp [selfVal, hemp]
          rw [hsame] at hself
          generalize hsv : selfVal as v = sv at hself
          cases sv <;> simp only [fits] at hself <;> try exact hself.elim
          rename_i k' c w
          obtain ⟨rfl, -⟩ := hself
          simp only [hsig, Option.map_some, Option.getD_some, hsv, hk, Option.bind_some, hf', hg]
          have hbody := hf f g hg
          simp only [fnOk, decide_eq_true_eq] at hbody
          have hv' : fits W Ψ1 v (.ty (payload (g.params.map (·.sub (args a' b'))))) := by
            rw [hpar, List.map_cons, List.map_map]
            rw [hm']; simpa [Ty.sub, args] using hv
          have binds := spread_ok hv'
          simp only [List.length_map] at binds
          have hmg : Meets W ⟨some g.ret, g.eq, g.key, g.protos⟩ (args a' b') := by
            intro j q hq
            simp only [List.all_eq_true] at hpro
            have hnil : g.protos.getD j [] = [] := by
              rw [List.getD_eq_getElem?_getD]
              cases hj : g.protos[j]? with
              | none => rfl
              | some l => simpa using hpro l (List.mem_of_getElem? hj)
            change (g.protos.getD j []).contains q = true at hq
            rw [hnil] at hq; simp at hq
          have := ih.eval _ (args a' b') _ _ _ _ _ _ hmg hbody hh (by
            have := env_push (Γ := []) (env := .nil) (Ψ := Ψ1) (W := W) (by simp only [fits]) binds.size binds.each
            simpa [Ctx.inst, fixed, Slot.inst, Function.comp_def] using this)
          simp only [Option.map_some] at this
          rw [hret, hrr] at this
          rw [hr1]
          exact this.returned
        · simp at hc
      · simp at hc
    | nil s => simp [check] at hc; subst hc; exact .done hh trivial
    | cons a b =>
      simp only [check] at hc
      split at hc
      · rename_i s u ha hb
        split at hc
        · rename_i hsu
          simp at hc; subst hc; subst hsu
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hb hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
          exact .done hh ⟨fits_grows g2 _ _ hx, hy⟩
        · simp at hc
      · simp at hc
    | len e =>
      simp only [check] at hc
      split at hc
      · rename_i s hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        exact (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun _ _ _ _ hh _ => .done hh (wrap_in_range _)
      · simp at hc
    | get e i =>
      simp only [check] at hc
      split at hc
      · rename_i s hs hi
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        refine (ih.eval _ _ _ _ _ _ _ _ hm hi hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
        cases j <;> simp at hj
        simp only
        split
        · exact .done hh trivial
        · split
          · rename_i x hx; have := at_ok (fits_grows g2 _ _ hv) hx; exact .done hh this
          · exact .done hh trivial
      · simp at hc
    | map e f =>
      simp only [check] at hc
      split at hc
      · rename_i s a b hs hg
        split at hc
        · rename_i hsa
          replace hsa := hsa.1
          simp at hc; subst hc; subst hsa
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
          exact ih.map _ _ _ _ _ _ _ hh hj (fits_grows g2 _ _ hv)
        · simp at hc
      · simp at hc
    | filter e f =>
      simp only [check] at hc
      split at hc
      · rename_i s a hs hg
        split at hc
        · rename_i hsa
          replace hsa := hsa.1
          simp at hc; subst hc; subst hsa
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
          exact ih.filter _ _ _ _ _ _ hh hj (fits_grows g2 _ _ hv)
        · simp at hc
      · simp at hc
    | mapVals e f =>
      simp only [check] at hc
      split at hc
      · rename_i k s a b hs hg
        split at hc
        · rename_i hsa
          replace hsa := hsa.1
          simp at hc; subst hc; subst hsa
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
          replace hv := fits_grows g2 _ _ hv
          cases v <;> simp at hv
          refine (ih.map _ _ _ _ _ _ _ hh hj (vals_ok hv)).bind fun Ψ3 h r g3 hh hr => ?_
          exact .done hh (rezip_ok (fits_grows g3 _ _ hv) hr)
        · simp at hc
      · simp at hc
    | sift e f =>
      simp only [check] at hc
      split at hc
      · rename_i k s a hs hg
        split at hc
        · rename_i hsa
          replace hsa := hsa.1
          simp at hc; subst hc; subst hsa
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
          replace hv := fits_grows g2 _ _ hv
          cases v <;> simp at hv
          exact (ih.filter _ _ _ _ _ _ hh hj hv).bind fun Ψ3 h r g3 hh hr => .done hh hr
        · simp at hc
      · simp at hc
    | data k c a b e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs hu
        split at hc
        · rename_i hsu
          simp at hc; subst hc; subst hsu
          simp only [AlmideCore.eval]
          exact (ih.eval _ _ _ _ _ _ _ _ hm hu hh he).bind fun _ _ _ _ hh hv => .done hh ⟨rfl, _, caseTy_sub σ hs, hv⟩
        · simp at hc
      · simp at hc
    | field e i m =>
      simp only [check] at hc
      split at hc
      · rename_i k a b hs
        split at hc
        · rename_i ts hts
          split at hc
          · rename_i hm
            subst hm
            simp only [AlmideCore.eval]
            refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
            cases v <;> simp at hv
            obtain ⟨rfl, u, hu, hv⟩ := hv
            obtain ⟨w, hw, hf⟩ := nth_ok (t := t.sub σ) (record_payload (recordTys_sub σ hts) (hd _) hu hv).2.2
              (by rw [List.getElem?_map, hc]; rfl)
            simp only [List.length_map] at hw
            simp only [hw]; exact .done hh hf
          · simp at hc
        · simp at hc
      · simp at hc
    | update e i m x =>
      simp only [check] at hc
      split at hc
      · rename_i k a b s hs hx
        split at hc
        · rename_i ts hts
          split at hc
          · rename_i hm
            obtain ⟨rfl, hi⟩ := hm
            simp at hc; subst hc
            simp only [AlmideCore.eval]
            refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
            refine (ih.eval _ _ _ _ _ _ _ _ hm hx hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
            replace hv := fits_grows g2 _ _ hv
            cases v <;> simp at hv
            obtain ⟨rfl, u, hu, hv⟩ := hv
            obtain ⟨rfl, rfl, hp⟩ := record_payload (recordTys_sub σ hts) (hd _) hu hv
            obtain ⟨w, hw, hf⟩ := setNth_ok (t := s.sub σ) hp (by rw [List.getElem?_map, hi]; rfl) hy
            simp only [List.length_map] at hw
            simp only [hw]
            exact .done hh ⟨rfl, _, hu, hf⟩
          · simp at hc
        · simp at hc
      · simp at hc
    | lam a body =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨b, hb, rfl⟩ := hc
      exact .done hh ⟨_, _, σ, a, b, rfl, (by exact hm), rfl, rfl, by rw [inst_captured]; exact env_captured he, hb⟩
    | app f e =>
      simp only [check] at hc
      split at hc
      · rename_i a b u hg hu
        split at hc
        · rename_i hau
          simp at hc; subst hc; subst hau
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh he).bind fun Ψ1 h g g1 hh hg => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hu hh (fits_grows g1 _ _ he)).bind fun Ψ2 h v g2 hh hv => ?_
          replace hg := fits_grows g2 _ _ hg
          have keep := hg
          cases g <;> simp only [Ty.sub, fits] at hg <;> try exact hg.elim
          exact run_closure ih hh keep hv
        · simp at hc
      · simp at hc
    | scope lift body =>
      simp only [check] at hc
      split at hc
      · simp only [Option.bind_eq_some_iff] at hc
        obtain ⟨u, hu, hs⟩ := hc
        simp only [AlmideCore.eval]
        have := ih.eval _ σ _ _ _ _ _ _ (by exact hm) hu hh (by rw [inst_captured]; exact env_captured he)
        exact Good.scoped this hs
      · simp at hc
    | tryHof o e f =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs hg
        split at hc
        · simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
          replace hv := fits_grows g2 _ _ hv
          simp only [hofTy] at hc
          split at hc <;> (try split at hc) <;> simp at hc <;> subst hc <;> (rename_i hsa; subst hsa)
          · exact ih.tryMap _ _ _ _ _ _ _ hh hj hv
          · exact ih.tryFilter _ _ _ _ _ _ hh hj hv
          · cases v <;> simp at hv
            refine (ih.tryMap _ _ _ _ _ _ _ hh hj (vals_ok hv)).bind fun Ψ3 h r g3 hh hr => ?_
            cases r <;> simp at hr
            · exact .done hh (rezip_ok (fits_grows g3 _ _ hv) hr)
            · exact .done hh trivial
          · cases v <;> simp at hv
            refine (ih.tryFilter _ _ _ _ _ _ hh hj hv).bind fun Ψ3 h r g3 hh hr => ?_
            cases r <;> simp at hr
            · exact .done hh hr
            · exact .done hh trivial
        · simp at hc
      · simp at hc
    | lam2 a b body =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨c, hb, rfl⟩ := hc
      exact .done hh ⟨_, _, σ, a, b, c, rfl, (by exact hm), rfl, rfl, rfl, by rw [inst_captured]; exact env_captured he, hb⟩
    | app2 f x y =>
      simp only [check] at hc
      split at hc
      · rename_i a b c s u hg hx hy
        split at hc
        · rename_i hab
          obtain ⟨rfl, rfl⟩ := hab
          simp at hc; subst hc
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh he).bind fun Ψ1 h g g1 hh hg => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hx hh (fits_grows g1 _ _ he)).bind fun Ψ2 h u g2 hh hu => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hy hh (fits_grows g2 _ _ (fits_grows g1 _ _ he))).bind fun Ψ3 h v g3 hh hv => ?_
          replace hg := fits_grows g3 _ _ (fits_grows g2 _ _ hg)
          have keep := hg
          cases g <;> simp only [Ty.sub, fits] at hg <;> try exact hg.elim
          exact run_closure2 ih hh keep (fits_grows g3 _ _ hu) hv
        · simp at hc
      · simp at hc
    | fold xs z f =>
      simp only [check] at hc
      split at hc
      · rename_i t s a b c hx hz hg
        split at hc
        · rename_i hab
          obtain ⟨_, rfl, rfl, rfl⟩ := hab
          simp at hc; subst hc
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hx hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hz hh (fits_grows g1 _ _ he)).bind fun Ψ2 h u g2 hh hu => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh (fits_grows g2 _ _ (fits_grows g1 _ _ he))).bind fun Ψ3 h j g3 hh hj => ?_
          exact ih.fold _ _ _ _ _ _ _ _ hh hj (fits_grows g3 _ _ hu) (fits_grows g3 _ _ (fits_grows g2 _ _ hv))
        · simp at hc
      · simp at hc
    | tryFold xs z f =>
      simp only [check] at hc
      split at hc
      · rename_i t s a b c hx hz hg
        split at hc
        · rename_i hab
          obtain ⟨_, rfl, rfl, rfl⟩ := hab
          simp at hc; subst hc
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ _ hm hx hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hz hh (fits_grows g1 _ _ he)).bind fun Ψ2 h u g2 hh hu => ?_
          refine (ih.eval _ _ _ _ _ _ _ _ hm hg hh (fits_grows g2 _ _ (fits_grows g1 _ _ he))).bind fun Ψ3 h j g3 hh hj => ?_
          exact ih.tryFold _ _ _ _ _ _ _ _ hh hj (fits_grows g3 _ _ hu) (fits_grows g3 _ _ (fits_grows g2 _ _ hv))
        · simp at hc
      · simp at hc

structure Prog where
  world : World
  ret : Ty
  main : Expr

def Prog.accepts (p : Prog) : Bool :=
  p.world.decls.zipIdx.all (fun (d, k) => p.world.declOk k d) && p.world.fns.all (fnOk p.world) &&
    p.world.firstErrorsOk && p.world.protosOk && p.world.impls.all p.world.implOk &&
    p.world.genericsOk && decide (check p.world ⟨some p.ret, [], [], []⟩ [] p.main = some p.ret)

def Prog.run (p : Prog) (fuel : Nat) : Out := (eval p.world fuel [] .nil p.main).returned

theorem accepted_program_runs (p : Prog) (h : p.accepts = true) (fuel : Nat) :
    (∃ heap v Ψ, p.run fuel = .val heap v ∧ fits p.world Ψ v (.ty p.ret)) ∨
      p.run fuel = .abort ∨ p.run fuel = .timeout := by
  simp only [Prog.accepts, Bool.and_eq_true, decide_eq_true_eq] at h
  have hf : FnsOk p.world := fun _ f hk => List.all_eq_true.mp h.1.1.1.1.1.2 f (List.mem_of_getElem? hk)
  have hd : DeclsOk p.world := by
    intro k d hk hr
    have := List.all_eq_true.mp h.1.1.1.1.1.1 (d, k) (List.mem_zipIdx_iff_getElem?.mpr (by simpa using hk))
    simp only [World.declOk, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at this
    rcases this.1.1 with h' | h'
    · simp [hr] at h'
    · exact h'
  have hi : ImplsOk p.world := ⟨h.1.1.1.2, fun i hi => List.all_eq_true.mp h.1.1.2 i hi, h.1.2⟩
  have g := (checked_never_stuck hf hd hi fuel).eval _ .tv [] [] [] .nil p.main p.ret (by intro i q h; simp at h) h.2
    ⟨rfl, by intro l t h; simp at h⟩ trivial
  simp only [Option.map_some, sub_tv] at g
  simp only [Prog.run]
  cases hr : eval p.world fuel [] .nil p.main with
  | val heap v => rw [hr] at g; obtain ⟨Ψ, _, _, hv⟩ := g; exact .inl ⟨heap, v, Ψ, rfl, hv⟩
  | early heap v =>
    rw [hr] at g; obtain ⟨_, hn, Ψ, _, _, hv⟩ := g; cases hn; exact .inl ⟨heap, v, Ψ, rfl, hv.fits⟩
  | abort => exact .inr (.inl rfl)
  | timeout => exact .inr (.inr rfl)
  | stuck => rw [hr] at g; exact g.elim

theorem accepted_match_takes_an_arm {W : World} {Ψ : Store} {σ : Nat → Ty} {fuel : Nat} {arms : Arms} {s : Ty} {v : Val}
    (h : exhausts W fuel arms.pats .wild s = true) (hv : fits W Ψ v (.ty (s.sub σ))) :
    ∃ vs e, arms.pick v = some (vs, e) :=
  pick_some arms v (exhausts_match _ _ _ _ v h hv (by simp [patMatch]))

end AlmideCore
