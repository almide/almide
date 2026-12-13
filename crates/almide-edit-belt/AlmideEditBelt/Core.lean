namespace AlmideCore

inductive Ty where
  | int | bool | str
  | opt (t : Ty)
  | res (t : Ty)
  | pair (a b : Ty)
deriving DecidableEq, Repr, Inhabited

inductive Val where
  | int (n : Int) | bool (b : Bool) | str (s : String)
  | none | some (v : Val)
  | ok (v : Val) | err (s : String)
  | pair (a b : Val)
deriving DecidableEq, Repr, Inhabited

def minInt : Int := -9223372036854775808
def maxInt : Int := 9223372036854775807

def inRange (n : Int) : Bool := decide (minInt ≤ n) && decide (n ≤ maxInt)

def wrap (n : Int) : Int := (n + 9223372036854775808) % 18446744073709551616 - 9223372036854775808

theorem wrap_in_range (n : Int) : inRange (wrap n) = true := by
  simp only [inRange, wrap, minInt, maxInt, Bool.and_eq_true, decide_eq_true_eq]
  omega

@[simp] def hasTy : Val → Ty → Prop
  | .int n, .int => inRange n = true
  | .bool _, .bool => True
  | .str _, .str => True
  | .none, .opt _ => True
  | .some v, .opt t => hasTy v t
  | .ok v, .res t => hasTy v t
  | .err _, .res _ => True
  | .pair a b, .pair s t => hasTy a s ∧ hasTy b t
  | _, _ => False

inductive Pat where
  | wild | bind
  | int (n : Int) | bool (b : Bool) | str (s : String)
  | none | some (p : Pat)
  | ok (p : Pat) | err (p : Pat)
  | pair (p q : Pat)
deriving DecidableEq, Repr, Inhabited

def patTy : Pat → Ty → Option (List Ty)
  | .wild, _ => some []
  | .bind, t => some [t]
  | .int n, .int => if inRange n then some [] else none
  | .bool _, .bool => some []
  | .str _, .str => some []
  | .none, .opt _ => some []
  | .some p, .opt t => patTy p t
  | .ok p, .res t => patTy p t
  | .err p, .res _ => patTy p .str
  | .pair p q, .pair s t =>
    match patTy p s, patTy q t with
    | some xs, some ys => some (xs ++ ys)
    | _, _ => none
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
    match patMatch p a, patMatch q b with
    | some xs, some ys => some (xs ++ ys)
    | _, _ => none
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
  | _, _ => false

def refine : Pat → Ty → List Pat
  | .wild, .bool => [.bool true, .bool false]
  | .wild, .opt _ => [.none, .some .wild]
  | .wild, .res _ => [.ok .wild, .err .wild]
  | .wild, .pair _ _ => [.pair .wild .wild]
  | .some p, .opt t => (refine p t).map .some
  | .ok p, .res t => (refine p t).map .ok
  | .err p, .res _ => (refine p .str).map .err
  | .pair p q, .pair s t => (refine p s).flatMap fun a => (refine q t).map (.pair a)
  | p, _ => [p]

def exhausts : Nat → List Pat → Pat → Ty → Bool
  | 0, arms, space, _ => arms.any (covers · space)
  | fuel + 1, arms, space, t =>
    arms.any (covers · space) || (refine space t).all (exhausts fuel arms · t)

def Pat.bare : Pat → Pat
  | .bind => .wild
  | .some p => .some p.bare
  | .ok p => .ok p.bare
  | .err p => .err p.bare
  | .pair p q => .pair p.bare q.bare
  | p => p

def Ty.depth : Ty → Nat
  | .int | .bool | .str => 1
  | .opt t | .res t => t.depth + 1
  | .pair a b => max a.depth b.depth + 1

def dead (before : List Pat) (p : Pat) (s : Ty) : Bool := exhausts (s.depth + 1) before p.bare s

def allReached (s : Ty) : List Pat → List Pat → Bool
  | _, [] => true
  | before, p :: rest => !dead before p s && allReached s (before ++ [p]) rest

inductive Op where
  | add | sub | mul | div | cat | eq | ne | lt
deriving DecidableEq, Repr, Inhabited

def opTy : Op → Ty → Ty → Option Ty
  | .add, .int, .int => some .int
  | .sub, .int, .int => some .int
  | .mul, .int, .int => some .int
  | .div, .int, .int => some .int
  | .cat, .str, .str => some .str
  | .eq, a, b => if a = b then some .bool else none
  | .ne, a, b => if a = b then some .bool else none
  | .lt, .int, .int => some .bool
  | _, _, _ => none

mutual
inductive Expr where
  | int (n : Int) | bool (b : Bool) | str (s : String)
  | var (i : Nat)
  | op (o : Op) (a b : Expr)
  | and (a b : Expr) | or (a b : Expr)
  | ite (c a b : Expr)
  | letE (mu : Bool) (ann : Option Ty) (e body : Expr)
  | assign (i : Nat) (e body : Expr)
  | none (t : Ty) | some (e : Expr)
  | ok (e : Expr) | err (t : Ty) (e : Expr)
  | pair (a b : Expr)
  | fst (e : Expr) | snd (e : Expr)
  | matchE (e : Expr) (arms : Arms)
  | orElse (e d : Expr)
  | prop (e : Expr)
  | call (f : Nat) (e : Expr)
inductive Arms where
  | nil
  | cons (p : Pat) (e : Expr) (rest : Arms)
end

instance : Inhabited Expr := ⟨.int 0⟩

def Arms.pats : Arms → List Pat
  | .nil => []
  | .cons p _ rest => p :: rest.pats

def Arms.pick : Arms → Val → Option (List Val × Expr)
  | .nil, _ => none
  | .cons p e rest, v =>
    match patMatch p v with
    | some vs => some (vs, e)
    | none => rest.pick v

structure Fn where
  param : Ty
  ret : Ty
  body : Expr

structure Slot where
  mu : Bool
  ty : Ty
deriving Inhabited

abbrev Ctx := List Slot

def frozen (ts : List Ty) : Ctx := ts.map (⟨false, ·⟩)

mutual
def check (fns : List Fn) (ρ : Option Ty) (Γ : Ctx) : Expr → Option Ty
  | .int n => if inRange n then some .int else none
  | .bool _ => some .bool
  | .str _ => some .str
  | .var i => Γ[i]?.map (·.ty)
  | .op o a b =>
    match check fns ρ Γ a, check fns ρ Γ b with
    | some s, some t => opTy o s t
    | _, _ => none
  | .and a b | .or a b =>
    match check fns ρ Γ a, check fns ρ Γ b with
    | some .bool, some .bool => some .bool
    | _, _ => none
  | .ite c a b =>
    match check fns ρ Γ c, check fns ρ Γ a, check fns ρ Γ b with
    | some .bool, some s, some t => if s = t then some s else none
    | _, _, _ => none
  | .letE mu ann e body =>
    match check fns ρ Γ e with
    | some t => if ann = none ∨ ann = some t then check fns ρ (⟨mu, t⟩ :: Γ) body else none
    | none => none
  | .assign i e body =>
    match Γ[i]?, check fns ρ Γ e with
    | some ⟨true, s⟩, some t => if s = t then check fns ρ Γ body else none
    | _, _ => none
  | .none t => some (.opt t)
  | .some e => (check fns ρ Γ e).map .opt
  | .ok e => (check fns ρ Γ e).map .res
  | .err t e =>
    match check fns ρ Γ e with
    | some .str => some (.res t)
    | _ => none
  | .pair a b =>
    match check fns ρ Γ a, check fns ρ Γ b with
    | some s, some t => some (.pair s t)
    | _, _ => none
  | .fst e =>
    match check fns ρ Γ e with
    | some (.pair s _) => some s
    | _ => none
  | .snd e =>
    match check fns ρ Γ e with
    | some (.pair _ t) => some t
    | _ => none
  | .matchE e arms =>
    match check fns ρ Γ e with
    | some s =>
      if exhausts (s.depth + 1) arms.pats .wild s && allReached s [] arms.pats then
        match checkArms fns ρ Γ s arms with
        | some (some t) => some t
        | _ => none
      else none
    | none => none
  | .orElse e d =>
    match check fns ρ Γ e, check fns ρ Γ d with
    | some (.opt s), some t => if s = t then some s else none
    | some (.res s), some t => if s = t then some s else none
    | _, _ => none
  | .prop e =>
    match ρ, check fns ρ Γ e with
    | some (.res _), some (.res t) => some t
    | _, _ => none
  | .call f e =>
    match fns[f]?, check fns ρ Γ e with
    | some g, some t => if g.param = t then some g.ret else none
    | _, _ => none
def checkArms (fns : List Fn) (ρ : Option Ty) (Γ : Ctx) (s : Ty) : Arms → Option (Option Ty)
  | .nil => some none
  | .cons p e rest =>
    match patTy p s with
    | some bs =>
      match check fns ρ (frozen bs ++ Γ) e, checkArms fns ρ Γ s rest with
      | some t, some none => some (some t)
      | some t, some (some u) => if t = u then some (some t) else none
      | _, _ => none
    | none => none
end

def fnOk (fns : List Fn) (f : Fn) : Bool :=
  decide (check fns (some f.ret) [⟨false, f.param⟩] f.body = some f.ret)

def FnsOk (fns : List Fn) : Prop := ∀ (k : Nat) (f : Fn), fns[k]? = some f → fnOk fns f = true

abbrev Env := List Val

inductive Out where
  | val (env : Env) (v : Val)
  | early (v : Val)
  | abort
  | timeout
  | stuck
deriving DecidableEq, Repr

def Out.bind (o : Out) (k : Env → Val → Out) : Out :=
  match o with
  | .val env v => k env v
  | o => o

def Out.leave (n : Nat) : Out → Out
  | .val env v => .val (env.drop n) v
  | o => o

def Out.returned (env : Env) : Out → Out
  | .val _ v => .val env v
  | .early v => .val env v
  | o => o

def opEval : Op → Val → Val → Option (Option Val)
  | .add, .int a, .int b => some (some (.int (wrap (a + b))))
  | .sub, .int a, .int b => some (some (.int (wrap (a - b))))
  | .mul, .int a, .int b => some (some (.int (wrap (a * b))))
  | .div, .int a, .int b =>
    if b = 0 ∨ (a = minInt ∧ b = -1) then some none else some (some (.int (wrap (a.tdiv b))))
  | .cat, .str a, .str b => some (some (.str (a ++ b)))
  | .eq, a, b => some (some (.bool (decide (a = b))))
  | .ne, a, b => some (some (.bool (decide (a ≠ b))))
  | .lt, .int a, .int b => some (some (.bool (decide (a < b))))
  | _, _, _ => none

def eval (fns : List Fn) : Nat → Env → Expr → Out
  | 0, _, _ => .timeout
  | n + 1, env, e =>
    match e with
    | .int k => .val env (.int k)
    | .bool b => .val env (.bool b)
    | .str s => .val env (.str s)
    | .var i =>
      match env[i]? with
      | some v => .val env v
      | none => .stuck
    | .op o a b =>
      (eval fns n env a).bind fun env x =>
      (eval fns n env b).bind fun env y =>
      match opEval o x y with
      | some (some v) => .val env v
      | some none => .abort
      | none => .stuck
    | .and a b =>
      (eval fns n env a).bind fun env x =>
      match x with
      | .bool true => eval fns n env b
      | .bool false => .val env (.bool false)
      | _ => .stuck
    | .or a b =>
      (eval fns n env a).bind fun env x =>
      match x with
      | .bool true => .val env (.bool true)
      | .bool false => eval fns n env b
      | _ => .stuck
    | .ite c a b =>
      (eval fns n env c).bind fun env x =>
      match x with
      | .bool true => eval fns n env a
      | .bool false => eval fns n env b
      | _ => .stuck
    | .letE _ _ e body =>
      (eval fns n env e).bind fun env v => (eval fns n (v :: env) body).leave 1
    | .assign i e body =>
      (eval fns n env e).bind fun env v =>
      if i < env.length then eval fns n (env.set i v) body else .stuck
    | .none _ => .val env .none
    | .some e => (eval fns n env e).bind fun env v => .val env (.some v)
    | .ok e => (eval fns n env e).bind fun env v => .val env (.ok v)
    | .err _ e =>
      (eval fns n env e).bind fun env v =>
      match v with
      | .str s => .val env (.err s)
      | _ => .stuck
    | .pair a b =>
      (eval fns n env a).bind fun env x =>
      (eval fns n env b).bind fun env y => .val env (.pair x y)
    | .fst e =>
      (eval fns n env e).bind fun env v =>
      match v with
      | .pair a _ => .val env a
      | _ => .stuck
    | .snd e =>
      (eval fns n env e).bind fun env v =>
      match v with
      | .pair _ b => .val env b
      | _ => .stuck
    | .matchE e arms =>
      (eval fns n env e).bind fun env v =>
      match arms.pick v with
      | some (vs, body) => (eval fns n (vs ++ env) body).leave vs.length
      | none => .stuck
    | .orElse e d =>
      (eval fns n env e).bind fun env v =>
      match v with
      | .some x => .val env x
      | .ok x => .val env x
      | .none => eval fns n env d
      | .err _ => eval fns n env d
      | _ => .stuck
    | .prop e =>
      (eval fns n env e).bind fun env v =>
      match v with
      | .ok x => .val env x
      | .err s => .early (.err s)
      | _ => .stuck
    | .call f e =>
      (eval fns n env e).bind fun env v =>
      match fns[f]? with
      | some g => (eval fns n [v] g.body).returned env
      | none => .stuck

inductive EnvOk : Ctx → Env → Prop where
  | nil : EnvOk [] []
  | cons {s : Slot} {Γ : Ctx} {v : Val} {env : Env} :
      hasTy v s.ty → EnvOk Γ env → EnvOk (s :: Γ) (v :: env)

def Good (Γ : Ctx) (ρ : Option Ty) (t : Ty) : Out → Prop
  | .val env v => EnvOk Γ env ∧ hasTy v t
  | .early v => ∃ r, ρ = some r ∧ hasTy v r
  | .abort => True
  | .timeout => True
  | .stuck => False

theorem EnvOk.read {Γ : Ctx} {env : Env} (h : EnvOk Γ env) :
    ∀ {i : Nat} {s : Slot}, Γ[i]? = some s → ∃ v, env[i]? = some v ∧ hasTy v s.ty := by
  induction h with
  | nil => intro i s hs; simp at hs
  | cons hv _ ih =>
    intro i s hs
    cases i with
    | zero => simp at hs; subst hs; exact ⟨_, rfl, hv⟩
    | succ i => simpa using ih (by simpa using hs)

theorem EnvOk.write {Γ : Ctx} {env : Env} (h : EnvOk Γ env) :
    ∀ {i : Nat} {s : Slot} {v : Val}, Γ[i]? = some s → hasTy v s.ty → EnvOk Γ (env.set i v) := by
  induction h with
  | nil => intro i s v hs; simp at hs
  | cons hw hrest ih =>
    intro i s v hs hv
    cases i with
    | zero => simp at hs; subst hs; exact .cons hv hrest
    | succ i => exact .cons hw (ih (by simpa using hs) hv)

theorem EnvOk.append {Γ Δ : Ctx} {xs ys : Env} (h : EnvOk Γ xs) (g : EnvOk Δ ys) :
    EnvOk (Γ ++ Δ) (xs ++ ys) := by
  induction h with
  | nil => exact g
  | cons hv _ ih => exact .cons hv ih

theorem EnvOk.length_eq {Γ : Ctx} {env : Env} (h : EnvOk Γ env) : env.length = Γ.length := by
  induction h with
  | nil => rfl
  | cons _ _ ih => simp [ih]

theorem EnvOk.drop {Δ Γ : Ctx} : ∀ {env : Env}, EnvOk (Δ ++ Γ) env → EnvOk Γ (env.drop Δ.length) := by
  induction Δ with
  | nil => intro env h; simpa using h
  | cons s Δ ih => intro env h; cases h with | cons _ h => simpa using ih h

theorem Good.bind {Γ : Ctx} {ρ : Option Ty} {t u : Ty} {o : Out} {k : Env → Val → Out} (h : Good Γ ρ t o)
    (hk : ∀ env v, EnvOk Γ env → hasTy v t → Good Γ ρ u (k env v)) : Good Γ ρ u (o.bind k) := by
  cases o with
  | val env v => exact hk env v h.1 h.2
  | early v => exact h
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem Good.leave {Δ Γ : Ctx} {ρ : Option Ty} {t : Ty} {o : Out} {n : Nat} (h : Good (Δ ++ Γ) ρ t o)
    (hn : n = Δ.length) : Good Γ ρ t (o.leave n) := by
  subst hn
  cases o with
  | val env v => exact ⟨h.1.drop, h.2⟩
  | early v => exact h
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem Good.returned {Δ Γ : Ctx} {ρ : Option Ty} {t : Ty} {o : Out} {env : Env} (h : Good Δ (some t) t o)
    (he : EnvOk Γ env) : Good Γ ρ t (o.returned env) := by
  cases o with
  | val _ v => exact ⟨he, h.2⟩
  | early v => obtain ⟨_, hr, hv⟩ := h; cases hr; exact ⟨he, hv⟩
  | abort => trivial
  | timeout => trivial
  | stuck => exact h

theorem patMatch_ok : ∀ (p : Pat) (t : Ty) (v : Val) (ts : List Ty) (vs : List Val),
    patTy p t = some ts → hasTy v t → patMatch p v = some vs → EnvOk (frozen ts) vs := by
  intro p
  induction p with
  | wild => intro t v ts vs h _ m; simp [patTy] at h; simp [patMatch] at m; subst h m; exact .nil
  | bind => intro t v ts vs h hv m; simp [patTy] at h; simp [patMatch] at m; subst h m; exact .cons hv .nil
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
    split at h <;> simp at h
    split at m <;> simp at m
    subst h m
    simp only [frozen, List.map_append]
    exact (ihp _ _ _ _ ‹_› hv.1 ‹_›).append (ihq _ _ _ _ ‹_› hv.2 ‹_›)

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
    cases s with
    | pair r s =>
      simp [covers] at h
      cases v with
      | pair a b =>
        have hp := ihp r a h.1
        have hq := ihq s b h.2
        simp only [patMatch] at m ⊢
        cases hr : patMatch r a <;> cases hs : patMatch s b <;> simp [hr, hs] at m hp hq
        obtain ⟨_, hp⟩ := Option.isSome_iff_exists.mp hp
        obtain ⟨_, hq⟩ := Option.isSome_iff_exists.mp hq
        simp [hp, hq]
      | _ => simp [patMatch] at m
    | _ => simp [covers] at h

theorem refine_total : ∀ (s : Pat) (t : Ty) (v : Val), hasTy v t → (patMatch s v).isSome →
    ∃ r ∈ refine s t, (patMatch r v).isSome := by
  intro s
  induction s with
  | wild =>
    intro t v hv _
    cases t <;> cases v <;> simp [refine, patMatch] at hv ⊢
  | some p ih =>
    intro t v hv m
    cases t <;> cases v <;> simp [refine, patMatch] at hv m ⊢
    obtain ⟨r, hr, hm⟩ := ih _ _ hv m
    exact ⟨_, ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | ok p ih =>
    intro t v hv m
    cases t <;> cases v <;> simp [refine, patMatch] at hv m ⊢
    obtain ⟨r, hr, hm⟩ := ih _ _ hv m
    exact ⟨_, ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | err p ih =>
    intro t v hv m
    cases t <;> cases v <;> simp [patMatch] at hv m
    obtain ⟨r, hr, hm⟩ := ih .str (.str _) trivial m
    exact ⟨.err r, List.mem_map.mpr ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | pair p q ihp ihq =>
    intro t v hv m
    cases t with
    | pair s t =>
      cases v with
      | pair a b =>
        simp only [patMatch] at m
        cases hp : patMatch p a <;> cases hq : patMatch q b <;> simp [hp, hq] at m
        obtain ⟨r, hr, hra⟩ := ihp s a hv.1 (by simp [hp])
        obtain ⟨u, hu, hub⟩ := ihq t b hv.2 (by simp [hq])
        refine ⟨.pair r u, ?_, ?_⟩
        · simp only [refine, List.mem_flatMap, List.mem_map]
          exact ⟨r, hr, u, hu, rfl⟩
        · obtain ⟨_, hra⟩ := Option.isSome_iff_exists.mp hra
          obtain ⟨_, hub⟩ := Option.isSome_iff_exists.mp hub
          simp [patMatch, hra, hub]
      | _ => simp at hv
    | _ => exact ⟨_, by simp [refine], m⟩
  | _ => intro t v _ m; exact ⟨_, by simp [refine], m⟩

theorem exhausts_match : ∀ (fuel : Nat) (arms : List Pat) (s : Pat) (t : Ty) (v : Val),
    exhausts fuel arms s t = true → hasTy v t → (patMatch s v).isSome →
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
  | pair p q ihp ihq =>
    intro v
    cases v with
    | pair a b =>
      have hp := ihp a
      have hq := ihq b
      simp only [Pat.bare, patMatch]
      cases h1 : patMatch p.bare a <;> cases h2 : patMatch q.bare b <;>
        cases h3 : patMatch p a <;> cases h4 : patMatch q b <;> simp_all
    | _ => simp [Pat.bare, patMatch]
  | _ => intro v; cases v <;> simp [Pat.bare, patMatch]

theorem dead_arm_never_first {before : List Pat} {p : Pat} {s : Ty} {v : Val}
    (h : dead before p s = true) (hv : hasTy v s) (hm : (patMatch p v).isSome) :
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

theorem pick_checked {fns : List Fn} {ρ : Option Ty} {Γ : Ctx} {s : Ty} {v : Val} (hv : hasTy v s) :
    ∀ (arms : Arms) (t : Ty) (vs : List Val) (e : Expr),
      checkArms fns ρ Γ s arms = some (some t) → arms.pick v = some (vs, e) →
      ∃ ts, EnvOk (frozen ts) vs ∧ check fns ρ (frozen ts ++ Γ) e = some t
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

theorem opEval_ok {o : Op} {s t u : Ty} {x y : Val} (h : opTy o s t = some u)
    (hx : hasTy x s) (hy : hasTy y t) :
    opEval o x y = some none ∨ ∃ v, opEval o x y = some (some v) ∧ hasTy v u := by
  cases o
  case eq => simp [opTy] at h; obtain ⟨_, rfl⟩ := h; exact .inr ⟨_, rfl, trivial⟩
  case ne => simp [opTy] at h; obtain ⟨_, rfl⟩ := h; exact .inr ⟨_, rfl, trivial⟩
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

theorem checked_never_stuck {fns : List Fn} (hf : FnsOk fns) :
    ∀ (n : Nat) (ρ : Option Ty) (Γ : Ctx) (env : Env) (e : Expr) (t : Ty),
      check fns ρ Γ e = some t → EnvOk Γ env → Good Γ ρ t (eval fns n env e) := by
  intro n
  induction n with
  | zero => intros; trivial
  | succ n ih =>
    intro ρ Γ env e t h he
    cases e with
    | int k => simp [check] at h; obtain ⟨hk, rfl⟩ := h; exact ⟨he, hk⟩
    | bool b => simp [check] at h; subst h; exact ⟨he, trivial⟩
    | str s => simp [check] at h; subst h; exact ⟨he, trivial⟩
    | var i =>
      simp only [check, Option.map_eq_some_iff] at h
      obtain ⟨s, hs, rfl⟩ := h
      obtain ⟨v, hv, ht⟩ := he.read hs
      simp only [eval, hv]; exact ⟨he, ht⟩
    | op o a b =>
      simp only [check] at h
      split at h
      · rename_i s u ha hb
        simp only [eval]
        refine (ih _ _ _ _ _ ha he).bind fun env x he hx => ?_
        refine (ih _ _ _ _ _ hb he).bind fun env y he hy => ?_
        rcases opEval_ok h hx hy with hr | ⟨v, hr, hv⟩
        · simp only [hr]; trivial
        · simp only [hr]; exact ⟨he, hv⟩
      · simp at h
    | and a b =>
      simp only [check] at h
      split at h
      · rename_i ha hb
        simp at h; subst h
        simp only [eval]
        refine (ih _ _ _ _ _ ha he).bind fun env x he hx => ?_
        cases x <;> simp at hx
        rename_i c; cases c
        · exact ⟨he, trivial⟩
        · exact ih _ _ _ _ _ hb he
      · simp at h
    | or a b =>
      simp only [check] at h
      split at h
      · rename_i ha hb
        simp at h; subst h
        simp only [eval]
        refine (ih _ _ _ _ _ ha he).bind fun env x he hx => ?_
        cases x <;> simp at hx
        rename_i c; cases c
        · exact ih _ _ _ _ _ hb he
        · exact ⟨he, trivial⟩
      · simp at h
    | ite c a b =>
      simp only [check] at h
      split at h
      · rename_i s u hc ha hb
        split at h
        · rename_i hsu
          simp at h; subst h; subst hsu
          simp only [eval]
          refine (ih _ _ _ _ _ hc he).bind fun env x he hx => ?_
          cases x <;> simp at hx
          rename_i c; cases c
          · exact ih _ _ _ _ _ hb he
          · exact ih _ _ _ _ _ ha he
        · simp at h
      · simp at h
    | letE mu ann e body =>
      simp only [check] at h
      split at h
      · rename_i s hs
        split at h
        · simp only [eval]
          refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
          exact Good.leave (Δ := [⟨mu, s⟩]) (ih _ _ _ _ _ h (.cons hv he)) rfl
        · simp at h
      · simp at h
    | assign i e body =>
      simp only [check] at h
      split at h
      · rename_i s u hs hu
        split at h
        · rename_i hsu
          subst hsu
          simp only [eval]
          refine (ih _ _ _ _ _ hu he).bind fun env v he hv => ?_
          have hi : i < env.length := by
            rw [he.length_eq]; exact (List.getElem?_eq_some_iff.mp hs).1
          simp only [hi, if_true]
          exact ih _ _ _ _ _ h (he.write hs hv)
        · simp at h
      · simp at h
    | none s => simp [check] at h; subst h; exact ⟨he, trivial⟩
    | some e =>
      simp only [check, Option.map_eq_some_iff] at h
      obtain ⟨s, hs, rfl⟩ := h
      exact (ih _ _ _ _ _ hs he).bind fun env v he hv => ⟨he, hv⟩
    | ok e =>
      simp only [check, Option.map_eq_some_iff] at h
      obtain ⟨s, hs, rfl⟩ := h
      exact (ih _ _ _ _ _ hs he).bind fun env v he hv => ⟨he, hv⟩
    | err u e =>
      simp only [check] at h
      split at h
      · rename_i hs
        simp at h; subst h
        simp only [eval]
        refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
        cases v <;> simp at hv
        exact ⟨he, trivial⟩
      · simp at h
    | pair a b =>
      simp only [check] at h
      split at h
      · rename_i s u ha hb
        simp at h; subst h
        simp only [eval]
        refine (ih _ _ _ _ _ ha he).bind fun env x he hx => ?_
        refine (ih _ _ _ _ _ hb he).bind fun env y he hy => ?_
        exact ⟨he, hx, hy⟩
      · simp at h
    | fst e =>
      simp only [check] at h
      split at h
      · rename_i s u hs
        simp at h; subst h
        simp only [eval]
        refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
        cases v <;> simp at hv
        exact ⟨he, hv.1⟩
      · simp at h
    | snd e =>
      simp only [check] at h
      split at h
      · rename_i s u hs
        simp at h; subst h
        simp only [eval]
        refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
        cases v <;> simp at hv
        exact ⟨he, hv.2⟩
      · simp at h
    | matchE e arms =>
      simp only [check] at h
      split at h
      · rename_i s hs
        split at h
        · rename_i hx
          simp only [Bool.and_eq_true] at hx
          replace hx := hx.1
          split at h
          · rename_i u hu
            simp at h; subst h
            simp only [eval]
            refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
            obtain ⟨vs, b, hp⟩ := pick_some arms v
              (exhausts_match _ _ _ _ v hx hv (by simp [patMatch]))
            obtain ⟨ts, hts, hb⟩ := pick_checked hv arms u vs b hu hp
            simp only [hp]
            exact Good.leave (ih _ _ _ _ _ hb (hts.append he)) hts.length_eq
          · simp at h
        · simp at h
      · simp at h
    | orElse e d =>
      simp only [check] at h
      split at h
      · rename_i s u hs hd
        split at h
        · rename_i hsu
          simp at h; subst h; subst hsu
          simp only [eval]
          refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
          cases v <;> simp at hv
          · exact ih _ _ _ _ _ hd he
          · exact ⟨he, hv⟩
        · simp at h
      · rename_i s u hs hd
        split at h
        · rename_i hsu
          simp at h; subst h; subst hsu
          simp only [eval]
          refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
          cases v <;> simp at hv
          · exact ⟨he, hv⟩
          · exact ih _ _ _ _ _ hd he
        · simp at h
      · simp at h
    | prop e =>
      simp only [check] at h
      split at h
      · rename_i s u hs
        simp at h; subst h
        simp only [eval]
        refine (ih _ _ _ _ _ hs he).bind fun env v he hv => ?_
        cases v <;> simp at hv
        · exact ⟨he, hv⟩
        · exact ⟨_, rfl, trivial⟩
      · simp at h
    | call f e =>
      simp only [check] at h
      split at h
      · rename_i g u hg hu
        split at h
        · rename_i hgu
          simp at h; subst h
          simp only [eval]
          refine (ih _ _ _ _ _ hu he).bind fun env v he hv => ?_
          simp only [hg]
          have hbody := hf f g hg
          simp only [fnOk, decide_eq_true_eq] at hbody
          exact (ih _ _ _ _ _ hbody (.cons (hgu ▸ hv) .nil)).returned he
        · simp at h
      · simp at h

structure Prog where
  fns : List Fn
  ret : Ty
  main : Expr

def Prog.accepts (p : Prog) : Bool :=
  p.fns.all (fnOk p.fns) && decide (AlmideCore.check p.fns (some p.ret) [] p.main = some p.ret)

def Prog.run (p : Prog) (fuel : Nat) : Out := (eval p.fns fuel [] p.main).returned []

theorem accepted_program_runs (p : Prog) (h : p.accepts = true) (fuel : Nat) :
    (∃ v, p.run fuel = .val [] v ∧ hasTy v p.ret) ∨ p.run fuel = .abort ∨ p.run fuel = .timeout := by
  simp only [Prog.accepts, Bool.and_eq_true, decide_eq_true_eq] at h
  have hf : FnsOk p.fns := fun _ f hk => List.all_eq_true.mp h.1 f (List.mem_of_getElem? hk)
  have g := checked_never_stuck hf fuel (some p.ret) [] [] p.main p.ret h.2 .nil
  simp only [Prog.run]
  cases hr : eval p.fns fuel [] p.main with
  | val env v => rw [hr] at g; exact .inl ⟨v, rfl, g.2⟩
  | early v => rw [hr] at g; obtain ⟨_, hn, hv⟩ := g; cases hn; exact .inl ⟨v, rfl, hv⟩
  | abort => exact .inr (.inl rfl)
  | timeout => exact .inr (.inr rfl)
  | stuck => rw [hr] at g; exact g.elim

theorem accepted_match_takes_an_arm {fuel : Nat} {arms : Arms} {s : Ty} {v : Val}
    (h : exhausts fuel arms.pats .wild s = true) (hv : hasTy v s) :
    ∃ vs e, arms.pick v = some (vs, e) :=
  pick_some arms v (exhausts_match _ _ _ _ v h hv (by simp [patMatch]))

end AlmideCore
