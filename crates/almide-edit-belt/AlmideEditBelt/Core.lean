namespace AlmideCore

inductive Ty where
  | unit | int | bool | str
  | opt (t : Ty)
  | res (t : Ty)
  | pair (a b : Ty)
  | list (t : Ty)
  | data (k : Nat)
  | fn (a b : Ty)
deriving DecidableEq, Repr, Inhabited

def Ty.noFn : Ty → Bool
  | .fn _ _ => false
  | .opt t | .res t | .list t => t.noFn
  | .pair a b => a.noFn && b.noFn
  | _ => true

structure Decl where
  isRecord : Bool
  cases : List (List Ty)
deriving Inhabited

def payload : List Ty → Ty
  | [] => .unit
  | [t] => t
  | t :: ts => .pair t (payload ts)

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
deriving DecidableEq, Repr, Inhabited

mutual
inductive Expr where
  | unit
  | int (n : Int) | bool (b : Bool) | str (s : String)
  | var (i : Nat)
  | op (o : Op) (a b : Expr)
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
  | call (f : Nat) (e : Expr)
  | nil (t : Ty) | cons (a b : Expr)
  | len (e : Expr) | get (e i : Expr)
  | map (e f : Expr) | filter (e f : Expr)
  | data (k c : Nat) (e : Expr)
  | field (e : Expr) (i n : Nat)
  | update (e : Expr) (i n : Nat) (v : Expr)
  | lam (a : Ty) (body : Expr)
  | app (f e : Expr)
inductive Arms where
  | nil
  | cons (p : Pat) (e : Expr) (rest : Arms)
end

instance : Inhabited Expr := ⟨.int 0⟩

structure Fn where
  param : Ty
  ret : Ty
  body : Expr

structure World where
  decls : List Decl
  fns : List Fn

def World.caseTy (W : World) (k c : Nat) : Option Ty :=
  W.decls[k]?.bind fun d => d.cases[c]?.map payload

def World.recordTys (W : World) (k : Nat) : Option (List Ty) :=
  W.decls[k]?.bind fun d => if d.isRecord then d.cases[0]? else none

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
  | loc (l : Nat)
  | clo (env : Val) (body : Expr)

instance : Inhabited Val := ⟨.unit⟩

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
  | _, _ => false

def Val.push : List Val → Val → Val
  | [], w => w
  | v :: vs, w => .cons v (Val.push vs w)

def cellAt : Val → Nat → Option Val
  | .cons v _, 0 => some v
  | .cons _ w, i + 1 => cellAt w i
  | _, _ => none

def Val.count : Val → Nat
  | .cons _ w => w.count + 1
  | _ => 0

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
  | .ctor k c p, .data j =>
    if k = j then
      match W.caseTy k c with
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
  | .wild, .data k =>
    match W.decls[k]? with
    | some d => (List.range d.cases.length).map (.ctor k · .wild)
    | none => [.wild]
  | .some p, .opt t => (refine W p t).map .some
  | .ok p, .res t => (refine W p t).map .ok
  | .err p, .res _ => (refine W p .str).map .err
  | .pair p q, .pair s t => (refine W p s).flatMap fun a => (refine W q t).map (.pair a)
  | .cons p q, .list t => (refine W p t).flatMap fun a => (refine W q (.list t)).map (.cons a)
  | .ctor k c p, .data _ =>
    match W.caseTy k c with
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

def opTy : Op → Ty → Ty → Option Ty
  | .add, .int, .int => some .int
  | .sub, .int, .int => some .int
  | .mul, .int, .int => some .int
  | .div, .int, .int => some .int
  | .cat, .str, .str => some .str
  | .cat, .list a, .list b => if a = b then some (.list a) else none
  | .eq, a, b => if a = b ∧ a.noFn then some .bool else none
  | .ne, a, b => if a = b ∧ a.noFn then some .bool else none
  | .lt, .int, .int => some .bool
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

def Slot.shut (s : Slot) : Slot :=
  match s.mode with
  | .cell => ⟨.seen, s.ty⟩
  | _ => s

def captured (Γ : Ctx) : Ctx := Γ.map Slot.shut

mutual
def check (W : World) (ρ : Option Ty) (Γ : Ctx) : Expr → Option Ty
  | .unit => some .unit
  | .int n => if inRange n then some .int else none
  | .bool _ => some .bool
  | .str _ => some .str
  | .var i => Γ[i]?.map (·.ty)
  | .op o a b =>
    match check W ρ Γ a, check W ρ Γ b with
    | some s, some t => opTy o s t
    | _, _ => none
  | .and a b | .or a b =>
    match check W ρ Γ a, check W ρ Γ b with
    | some .bool, some .bool => some .bool
    | _, _ => none
  | .ite c a b =>
    match check W ρ Γ c, check W ρ Γ a, check W ρ Γ b with
    | some .bool, some s, some t => if s = t then some s else none
    | _, _, _ => none
  | .letE mu ann e body =>
    match check W ρ Γ e with
    | some t =>
      if ann = none ∨ ann = some t then check W ρ (⟨if mu then .cell else .fixed, t⟩ :: Γ) body else none
    | none => none
  | .assign i e body =>
    match Γ[i]?, check W ρ Γ e with
    | some ⟨.cell, s⟩, some t => if s = t then check W ρ Γ body else none
    | _, _ => none
  | .each xs i e body =>
    match check W ρ Γ xs, Γ[i]? with
    | some (.list a), some ⟨.cell, s⟩ =>
      if check W ρ (⟨.fixed, a⟩ :: Γ) e = some s then check W ρ Γ body else none
    | _, _ => none
  | .none t => some (.opt t)
  | .some e => (check W ρ Γ e).map .opt
  | .ok e => (check W ρ Γ e).map .res
  | .err t e =>
    match check W ρ Γ e with
    | some .str => some (.res t)
    | _ => none
  | .pair a b =>
    match check W ρ Γ a, check W ρ Γ b with
    | some s, some t => some (.pair s t)
    | _, _ => none
  | .fst e =>
    match check W ρ Γ e with
    | some (.pair s _) => some s
    | _ => none
  | .snd e =>
    match check W ρ Γ e with
    | some (.pair _ t) => some t
    | _ => none
  | .matchE e arms =>
    match check W ρ Γ e with
    | some s =>
      if exhausts W (deepest arms.pats + 1) arms.pats .wild s && allReached W s [] arms.pats then
        match checkArms W ρ Γ s arms with
        | some (some t) => some t
        | _ => none
      else none
    | none => none
  | .orElse e d =>
    match check W ρ Γ e, check W ρ Γ d with
    | some (.opt s), some t => if s = t then some s else none
    | some (.res s), some t => if s = t then some s else none
    | _, _ => none
  | .prop e =>
    match ρ, check W ρ Γ e with
    | some (.res _), some (.res t) => some t
    | _, _ => none
  | .call f e =>
    match W.fns[f]?, check W ρ Γ e with
    | some g, some t => if g.param = t then some g.ret else none
    | _, _ => none
  | .nil t => some (.list t)
  | .cons a b =>
    match check W ρ Γ a, check W ρ Γ b with
    | some s, some (.list t) => if s = t then some (.list t) else none
    | _, _ => none
  | .len e =>
    match check W ρ Γ e with
    | some (.list _) => some .int
    | _ => none
  | .get e i =>
    match check W ρ Γ e, check W ρ Γ i with
    | some (.list t), some .int => some (.opt t)
    | _, _ => none
  | .map e f =>
    match check W ρ Γ e, check W ρ Γ f with
    | some (.list t), some (.fn a b) => if t = a then some (.list b) else none
    | _, _ => none
  | .filter e f =>
    match check W ρ Γ e, check W ρ Γ f with
    | some (.list t), some (.fn a .bool) => if t = a then some (.list t) else none
    | _, _ => none
  | .data k c e =>
    match W.caseTy k c, check W ρ Γ e with
    | some s, some t => if s = t then some (.data k) else none
    | _, _ => none
  | .field e i n =>
    match check W ρ Γ e with
    | some (.data k) =>
      match W.recordTys k with
      | some ts => if ts.length = n then ts[i]? else none
      | none => none
    | _ => none
  | .update e i n v =>
    match check W ρ Γ e, check W ρ Γ v with
    | some (.data k), some t =>
      match W.recordTys k with
      | some ts => if ts.length = n ∧ ts[i]? = some t then some (.data k) else none
      | none => none
    | _, _ => none
  | .lam a body => (check W none (⟨.fixed, a⟩ :: captured Γ) body).map (.fn a)
  | .app f e =>
    match check W ρ Γ f, check W ρ Γ e with
    | some (.fn a b), some t => if a = t then some b else none
    | _, _ => none
def checkArms (W : World) (ρ : Option Ty) (Γ : Ctx) (s : Ty) : Arms → Option (Option Ty)
  | .nil => some none
  | .cons p e rest =>
    match patTy W p s with
    | some bs =>
      match check W ρ (fixed bs ++ Γ) e, checkArms W ρ Γ s rest with
      | some t, some none => some (some t)
      | some t, some (some u) => if t = u then some (some t) else none
      | _, _ => none
    | none => none
end

def fnOk (W : World) (f : Fn) : Bool :=
  decide (check W (some f.ret) [⟨.fixed, f.param⟩] f.body = some f.ret)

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
  | _, _, _ => none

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
    | .call f e =>
      (eval W n h env e).bind fun h v =>
      match W.fns[f]? with
      | some g => (eval W n h (.cons v .nil) g.body).returned
      | none => .stuck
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
    | .data k c e => (eval W n h env e).bind fun h v => .val h (.data k c v)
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
  | .data k c v, .ty (.data j) => k = j ∧ ∃ t, W.caseTy k c = some t ∧ fits W Ψ v (.ty t)
  | .clo env body, .ty (.fn a b) =>
    ∃ Γ, fits W Ψ env (.env Γ) ∧ check W none (⟨.fixed, a⟩ :: Γ) body = some b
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
      obtain ⟨Γ, he, hb⟩ := h
      exact ⟨Γ, ih _ he, hb⟩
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

def Good (W : World) (Ψ : Store) (ρ : Option Ty) (t : Ty) : Out → Prop
  | .val h v => ∃ Ψ', Grows Ψ Ψ' ∧ HeapOk W Ψ' h ∧ fits W Ψ' v (.ty t)
  | .early h v => ∃ r, ρ = some r ∧ ∃ Ψ', Grows Ψ Ψ' ∧ HeapOk W Ψ' h ∧ fits W Ψ' v (.ty r)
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
  | early h' v => obtain ⟨r, hr, hx⟩ := h; cases hr; exact hx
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

theorem patMatch_ok {W : World} {Ψ : Store} : ∀ (p : Pat) (t : Ty) (v : Val) (ts : List Ty) (vs : List Val),
    patTy W p t = some ts → fits W Ψ v (.ty t) → patMatch p v = some vs → Binds W Ψ ts vs := by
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
    exact (ihp _ _ _ _ ha hv.1 hc).append (ihq _ _ _ _ hb hv.2 hd)
  | cons p q ihp ihq =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    obtain ⟨a, b, ha, hb, rfl⟩ := joined_eq h
    obtain ⟨c, d, hc, hd, rfl⟩ := joined_eq m
    exact (ihp _ _ _ _ ha hv.1 hc).append (ihq _ _ _ _ hb hv.2 hd)
  | ctor k c p ih =>
    intro t v ts vs h hv m
    cases t <;> simp [patTy] at h
    cases v <;> simp [patMatch] at m
    obtain ⟨_, h⟩ := h
    obtain ⟨⟨rfl, rfl⟩, m⟩ := m
    obtain ⟨_, s, hs, hv⟩ := hv
    simp only [hs] at h
    exact ih _ _ _ _ h hv m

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

theorem refine_total {W : World} {Ψ : Store} : ∀ (s : Pat) (t : Ty) (v : Val), fits W Ψ v (.ty t) →
    (patMatch s v).isSome → ∃ r ∈ refine W s t, (patMatch r v).isSome := by
  intro s
  induction s with
  | wild =>
    intro t v hv m
    cases t with
    | data k =>
      cases v <;> simp at hv
      rename_i j c v
      obtain ⟨rfl, t, ht, _⟩ := hv
      simp only [World.caseTy, Option.bind_eq_some_iff, Option.map_eq_some_iff] at ht
      obtain ⟨d, hd, ts, hts, _⟩ := ht
      simp only [refine, hd]
      refine ⟨.ctor j c .wild, List.mem_map.mpr ⟨c, ?_, rfl⟩, by simp [patMatch]⟩
      exact List.mem_range.mpr (List.getElem?_eq_some_iff.mp hts).1
    | fn a b => exact ⟨.wild, by simp [refine], m⟩
    | _ => cases v <;> simp [refine, patMatch, joined] at hv ⊢
  | some p ih =>
    intro t v hv m
    cases t <;> cases v <;> simp [patMatch] at hv m
    obtain ⟨r, hr, hm⟩ := ih _ _ hv m
    exact ⟨.some r, List.mem_map.mpr ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | ok p ih =>
    intro t v hv m
    cases t <;> cases v <;> simp [patMatch] at hv m
    obtain ⟨r, hr, hm⟩ := ih _ _ hv m
    exact ⟨.ok r, List.mem_map.mpr ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | err p ih =>
    intro t v hv m
    cases t <;> cases v <;> simp [patMatch] at hv m
    obtain ⟨r, hr, hm⟩ := ih .str (.str _) trivial m
    exact ⟨.err r, List.mem_map.mpr ⟨r, hr, rfl⟩, by simpa [patMatch] using hm⟩
  | pair p q ihp ihq =>
    intro t v hv m
    cases v <;> simp only [patMatch] at m <;> try simp at m
    cases t <;> simp at hv
    rw [joined_some, Bool.and_eq_true] at m
    obtain ⟨r, hr, hra⟩ := ihp _ _ hv.1 m.1
    obtain ⟨u, hu, hub⟩ := ihq _ _ hv.2 m.2
    refine ⟨.pair r u, ?_, by simp only [patMatch, joined_some, hra, hub, Bool.and_self]⟩
    simp only [refine, List.mem_flatMap, List.mem_map]
    exact ⟨r, hr, u, hu, rfl⟩
  | cons p q ihp ihq =>
    intro t v hv m
    cases v <;> simp only [patMatch] at m <;> try simp at m
    cases t <;> simp at hv
    rw [joined_some, Bool.and_eq_true] at m
    obtain ⟨r, hr, hra⟩ := ihp _ _ hv.1 m.1
    obtain ⟨u, hu, hub⟩ := ihq _ _ hv.2 m.2
    refine ⟨.cons r u, ?_, by simp only [patMatch, joined_some, hra, hub, Bool.and_self]⟩
    simp only [refine, List.mem_flatMap, List.mem_map]
    exact ⟨r, hr, u, hu, rfl⟩
  | ctor k c p ih =>
    intro t v hv m
    cases v <;> simp only [patMatch] at m <;> try simp at m
    cases t <;> simp at hv
    split at m <;> try simp at m
    rename_i e
    obtain ⟨rfl, rfl⟩ := e
    obtain ⟨_, s, hs, hv⟩ := hv
    obtain ⟨r, hr, hm⟩ := ih _ _ hv m
    refine ⟨.ctor k c r, ?_, by simpa [patMatch] using hm⟩
    simp only [refine, hs]
    exact List.mem_map.mpr ⟨r, hr, rfl⟩
  | _ => intro t v _ m; exact ⟨_, by simp [refine], m⟩

theorem exhausts_match {W : World} {Ψ : Store} : ∀ (fuel : Nat) (arms : List Pat) (s : Pat) (t : Ty) (v : Val),
    exhausts W fuel arms s t = true → fits W Ψ v (.ty t) → (patMatch s v).isSome →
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

theorem dead_arm_never_first {W : World} {Ψ : Store} {before : List Pat} {p : Pat} {s : Ty} {v : Val}
    (h : dead W before p s = true) (hv : fits W Ψ v (.ty s)) (hm : (patMatch p v).isSome) :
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

theorem pick_checked {W : World} {Ψ : Store} {ρ : Option Ty} {Γ : Ctx} {s : Ty} {v : Val}
    (hv : fits W Ψ v (.ty s)) :
    ∀ (arms : Arms) (t : Ty) (vs : List Val) (e : Expr),
      checkArms W ρ Γ s arms = some (some t) → arms.pick v = some (vs, e) →
      ∃ ts, Binds W Ψ ts vs ∧ check W ρ (fixed ts ++ Γ) e = some t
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

theorem record_payload {W : World} {Ψ : Store} {k c : Nat} {ts : List Ty} {v : Val}
    (hr : W.recordTys k = some ts) (one : ∀ d, W.decls[k]? = some d → d.isRecord = true → d.cases.length = 1)
    {t : Ty} (ht : W.caseTy k c = some t) (hv : fits W Ψ v (.ty t)) : c = 0 ∧ fits W Ψ v (.ty (payload ts)) := by
  simp only [World.recordTys, Option.bind_eq_some_iff] at hr
  obtain ⟨d, hd, hr⟩ := hr
  split at hr
  · rename_i hrec
    simp only [World.caseTy, hd, Option.bind_some, Option.map_eq_some_iff] at ht
    obtain ⟨us, hus, rfl⟩ := ht
    have hc := (List.getElem?_eq_some_iff.mp hus).1
    rw [one d hd hrec] at hc
    have : c = 0 := by omega
    subst this
    rw [hr] at hus; cases hus
    exact ⟨rfl, hv⟩
  · simp at hr

theorem opEval_ok {W : World} {Ψ : Store} {o : Op} {s t u : Ty} {x y : Val} (h : opTy o s t = some u)
    (hx : fits W Ψ x (.ty s)) (hy : fits W Ψ y (.ty t)) :
    opEval o x y = some none ∨ ∃ v, opEval o x y = some (some v) ∧ fits W Ψ v (.ty u) := by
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

def declOk (d : Decl) : Bool := (!d.isRecord || decide (d.cases.length = 1)) && d.cases.all (·.all Ty.noFn)

def DeclsOk (W : World) : Prop :=
  ∀ (k : Nat) (d : Decl), W.decls[k]? = some d → d.isRecord = true → d.cases.length = 1

structure Sound (W : World) (n : Nat) : Prop where
  eval : ∀ (ρ : Option Ty) (Γ : Ctx) (Ψ : Store) (h : Heap) (env : Val) (e : Expr) (t : Ty),
    check W ρ Γ e = some t → HeapOk W Ψ h → fits W Ψ env (.env Γ) → Good W Ψ ρ t (eval W n h env e)
  map : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g v : Val) (a b : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn a b)) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ (.list b) (mapV W n h g v)
  filter : ∀ (ρ : Option Ty) (Ψ : Store) (h : Heap) (g v : Val) (a : Ty),
    HeapOk W Ψ h → fits W Ψ g (.ty (.fn a .bool)) → fits W Ψ v (.ty (.list a)) →
    Good W Ψ ρ (.list a) (filterV W n h g v)
  each : ∀ (ρ : Option Ty) (Γ : Ctx) (Ψ : Store) (h : Heap) (env : Val) (l : Nat) (e : Expr) (v : Val) (a s : Ty),
    check W ρ (⟨.fixed, a⟩ :: Γ) e = some s → HeapOk W Ψ h → fits W Ψ env (.env Γ) → Ψ[l]? = some s →
    fits W Ψ v (.ty (.list a)) → Good W Ψ ρ .unit (eachV W n h env l e v)

theorem env_cell {W : World} {Ψ : Store} {Γ : Ctx} {env : Val} {i : Nat} {s : Ty}
    (he : fits W Ψ env (.env Γ)) (hs : Γ[i]? = some ⟨.cell, s⟩) :
    ∃ l, cellAt env i = some (.loc l) ∧ Ψ[l]? = some s := by
  obtain ⟨v, hv, h⟩ := env_read he hs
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
  obtain ⟨Γ, he, hb⟩ := hg
  exact (ih.eval _ _ _ _ _ _ _ hb hh (fits_bound hv he)).sealed

theorem checked_never_stuck {W : World} (hf : FnsOk W) (hd : DeclsOk W) : ∀ n, Sound W n := by
  intro n
  induction n with
  | zero => exact ⟨by intros; trivial, by intros; trivial, by intros; trivial, by intros; trivial⟩
  | succ n ih =>
    refine ⟨?_, ?_, ?_, ?_⟩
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
    · intro ρ Γ Ψ h env l e v a s hc hh he hl hv
      cases v <;> simp only [fits] at hv <;> try exact hv.elim
      · simp only [eachV]; exact .done hh trivial
      · simp only [eachV]
        refine (ih.eval _ _ _ _ _ _ _ hc hh (fits_bound hv.1 he)).bind fun Ψ1 h x g1 hh hx => ?_
        exact ih.each _ _ _ _ _ _ _ _ _ _ hc (hh.write (g1.at hl) hx) (fits_grows g1 _ _ he) (g1.at hl)
          (fits_grows g1 _ _ hv.2)
    intro ρ Γ Ψ h env e t hc hh he
    cases e with
    | unit => simp [check] at hc; subst hc; exact .done hh trivial
    | int k => simp [check] at hc; obtain ⟨hk, rfl⟩ := hc; exact .done hh hk
    | bool b => simp [check] at hc; subst hc; exact .done hh trivial
    | str s => simp [check] at hc; subst hc; exact .done hh trivial
    | var i =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨s, hs, rfl⟩ := hc
      obtain ⟨v, hv, hr⟩ := env_read he hs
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
        refine (ih.eval _ _ _ _ _ _ _ ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        refine (ih.eval _ _ _ _ _ _ _ hb hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
        rcases opEval_ok hc (fits_grows g2 _ _ hx) hy with hr | ⟨v, hr, hv⟩
        · simp only [hr]; trivial
        · simp only [hr]; exact .done hh hv
      · simp at hc
    | and a b =>
      simp only [check] at hc
      split at hc
      · rename_i ha hb
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        cases x <;> simp at hx
        rename_i c; cases c
        · exact .done hh trivial
        · exact ih.eval _ _ _ _ _ _ _ hb hh (fits_grows g1 _ _ he)
      · simp at hc
    | or a b =>
      simp only [check] at hc
      split at hc
      · rename_i ha hb
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        cases x <;> simp at hx
        rename_i c; cases c
        · exact ih.eval _ _ _ _ _ _ _ hb hh (fits_grows g1 _ _ he)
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
          refine (ih.eval _ _ _ _ _ _ _ hc' hh he).bind fun Ψ1 h x g1 hh hx => ?_
          cases x <;> simp at hx
          rename_i c; cases c
          · exact ih.eval _ _ _ _ _ _ _ hb hh (fits_grows g1 _ _ he)
          · exact ih.eval _ _ _ _ _ _ _ ha hh (fits_grows g1 _ _ he)
        · simp at hc
      · simp at hc
    | letE mu ann e body =>
      simp only [check] at hc
      split at hc
      · rename_i s hs
        split at hc
        · simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          cases mu
          · exact ih.eval _ _ _ _ _ _ _ hc hh (fits_bound hv (fits_grows g1 _ _ he))
          · have g2 : Grows Ψ1 (Ψ1 ++ [s]) := ⟨[s], rfl⟩
            refine Good.later g2 (ih.eval _ _ _ _ _ _ _ hc (hh.alloc hv)
              ⟨.inr ⟨by simp, h.length, rfl, ?_⟩, fits_grows (g1.trans g2) _ _ he⟩)
            rw [hh.size]; simp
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
          refine (ih.eval _ _ _ _ _ _ _ hu hh he).bind fun Ψ1 h v g1 hh hv => ?_
          obtain ⟨l, hl, hc'⟩ := env_cell he hs
          simp only [hl]
          exact ih.eval _ _ _ _ _ _ _ hc (hh.write (g1.at hc') hv) (fits_grows g1 _ _ he)
        · simp at hc
      · simp at hc
    | each xs i e body =>
      simp only [check] at hc
      split at hc
      · rename_i a s hx hs
        split at hc
        · rename_i hb
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ hx hh he).bind fun Ψ1 h v g1 hh hv => ?_
          obtain ⟨l, hl, hc'⟩ := env_cell he hs
          simp only [hl]
          refine (ih.each _ _ _ _ _ _ _ _ _ _ hb hh (fits_grows g1 _ _ he) (g1.at hc') hv).bind
            fun Ψ2 h _ g2 hh _ => ?_
          exact ih.eval _ _ _ _ _ _ _ hc hh (fits_grows (g1.trans g2) _ _ he)
        · simp at hc
      · simp at hc
    | none s => simp [check] at hc; subst hc; exact .done hh trivial
    | some e =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨s, hs, rfl⟩ := hc
      exact (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun _ _ _ _ hh hv => .done hh hv
    | ok e =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨s, hs, rfl⟩ := hc
      exact (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun _ _ _ _ hh hv => .done hh hv
    | err u e =>
      simp only [check] at hc
      split at hc
      · rename_i hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        exact .done hh trivial
      · simp at hc
    | pair a b =>
      simp only [check] at hc
      split at hc
      · rename_i s u ha hb
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
        refine (ih.eval _ _ _ _ _ _ _ hb hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
        exact .done hh ⟨fits_grows g2 _ _ hx, hy⟩
      · simp at hc
    | fst e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        exact .done hh hv.1
      · simp at hc
    | snd e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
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
            refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
            obtain ⟨vs, b, hp⟩ := pick_some arms v
              (exhausts_match _ _ _ _ v hx hv (by simp [patMatch]))
            obtain ⟨ts, hts, hb⟩ := pick_checked hv arms u vs b hu hp
            simp only [hp]
            exact ih.eval _ _ _ _ _ _ _ hb hh (env_push (fits_grows g1 _ _ he) hts.size hts.each)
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
          refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          cases v <;> simp at hv
          · exact ih.eval _ _ _ _ _ _ _ hd hh (fits_grows g1 _ _ he)
          · exact .done hh hv
        · simp at hc
      · rename_i s u hs hd
        split at hc
        · rename_i hsu
          simp at hc; subst hc; subst hsu
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          cases v <;> simp at hv
          · exact .done hh hv
          · exact ih.eval _ _ _ _ _ _ _ hd hh (fits_grows g1 _ _ he)
        · simp at hc
      · simp at hc
    | prop e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        cases v <;> simp at hv
        · exact .done hh hv
        · exact ⟨_, rfl, Ψ1, .refl _, hh, trivial⟩
      · simp at hc
    | call f e =>
      simp only [check] at hc
      split at hc
      · rename_i g u hg hu
        split at hc
        · rename_i hgu
          simp at hc; subst hc
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ hu hh he).bind fun Ψ1 h v g1 hh hv => ?_
          simp only [hg]
          have hbody := hf f g hg
          simp only [fnOk, decide_eq_true_eq] at hbody
          exact (ih.eval _ _ _ _ _ _ _ hbody hh (fits_bound (hgu ▸ hv) (env := .nil) (by simp only [fits]))).returned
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
          refine (ih.eval _ _ _ _ _ _ _ ha hh he).bind fun Ψ1 h x g1 hh hx => ?_
          refine (ih.eval _ _ _ _ _ _ _ hb hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
          exact .done hh ⟨fits_grows g2 _ _ hx, hy⟩
        · simp at hc
      · simp at hc
    | len e =>
      simp only [check] at hc
      split at hc
      · rename_i s hs
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        exact (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun _ _ _ _ hh _ => .done hh (wrap_in_range _)
      · simp at hc
    | get e i =>
      simp only [check] at hc
      split at hc
      · rename_i s hs hi
        simp at hc; subst hc
        simp only [AlmideCore.eval]
        refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
        refine (ih.eval _ _ _ _ _ _ _ hi hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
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
          simp at hc; subst hc; subst hsa
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ hg hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
          exact ih.map _ _ _ _ _ _ _ hh hj (fits_grows g2 _ _ hv)
        · simp at hc
      · simp at hc
    | filter e f =>
      simp only [check] at hc
      split at hc
      · rename_i s a hs hg
        split at hc
        · rename_i hsa
          simp at hc; subst hc; subst hsa
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
          refine (ih.eval _ _ _ _ _ _ _ hg hh (fits_grows g1 _ _ he)).bind fun Ψ2 h j g2 hh hj => ?_
          exact ih.filter _ _ _ _ _ _ hh hj (fits_grows g2 _ _ hv)
        · simp at hc
      · simp at hc
    | data k c e =>
      simp only [check] at hc
      split at hc
      · rename_i s u hs hu
        split at hc
        · rename_i hsu
          simp at hc; subst hc; subst hsu
          simp only [AlmideCore.eval]
          exact (ih.eval _ _ _ _ _ _ _ hu hh he).bind fun _ _ _ _ hh hv => .done hh ⟨rfl, s, hs, hv⟩
        · simp at hc
      · simp at hc
    | field e i m =>
      simp only [check] at hc
      split at hc
      · rename_i k hs
        split at hc
        · rename_i ts hts
          split at hc
          · rename_i hm
            subst hm
            simp only [AlmideCore.eval]
            refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
            cases v <;> simp at hv
            obtain ⟨rfl, u, hu, hv⟩ := hv
            obtain ⟨w, hw, hf⟩ := nth_ok (record_payload hts (hd _) hu hv).2 hc
            simp only [hw]; exact .done hh hf
          · simp at hc
        · simp at hc
      · simp at hc
    | update e i m x =>
      simp only [check] at hc
      split at hc
      · rename_i k s hs hx
        split at hc
        · rename_i ts hts
          split at hc
          · rename_i hm
            obtain ⟨rfl, hi⟩ := hm
            simp at hc; subst hc
            simp only [AlmideCore.eval]
            refine (ih.eval _ _ _ _ _ _ _ hs hh he).bind fun Ψ1 h v g1 hh hv => ?_
            refine (ih.eval _ _ _ _ _ _ _ hx hh (fits_grows g1 _ _ he)).bind fun Ψ2 h y g2 hh hy => ?_
            replace hv := fits_grows g2 _ _ hv
            cases v <;> simp at hv
            obtain ⟨rfl, u, hu, hv⟩ := hv
            obtain ⟨rfl, hp⟩ := record_payload hts (hd _) hu hv
            obtain ⟨w, hw, hf⟩ := setNth_ok hp hi hy
            simp only [hw]
            refine .done hh ⟨rfl, payload ts, ?_, hf⟩
            simp only [World.recordTys, Option.bind_eq_some_iff] at hts
            obtain ⟨d, hd', hts⟩ := hts
            split at hts
            · simp [World.caseTy, hd', hts]
            · simp at hts
          · simp at hc
        · simp at hc
      · simp at hc
    | lam a body =>
      simp only [check, Option.map_eq_some_iff] at hc
      obtain ⟨b, hb, rfl⟩ := hc
      exact .done hh ⟨_, env_captured he, hb⟩
    | app f e =>
      simp only [check] at hc
      split at hc
      · rename_i a b u hg hu
        split at hc
        · rename_i hau
          simp at hc; subst hc; subst hau
          simp only [AlmideCore.eval]
          refine (ih.eval _ _ _ _ _ _ _ hg hh he).bind fun Ψ1 h g g1 hh hg => ?_
          refine (ih.eval _ _ _ _ _ _ _ hu hh (fits_grows g1 _ _ he)).bind fun Ψ2 h v g2 hh hv => ?_
          replace hg := fits_grows g2 _ _ hg
          have keep := hg
          cases g <;> simp only [fits] at hg <;> try exact hg.elim
          exact run_closure ih hh keep hv
        · simp at hc
      · simp at hc

structure Prog where
  world : World
  ret : Ty
  main : Expr

def Prog.accepts (p : Prog) : Bool :=
  p.world.decls.all declOk && p.world.fns.all (fnOk p.world) &&
    decide (check p.world (some p.ret) [] p.main = some p.ret)

def Prog.run (p : Prog) (fuel : Nat) : Out := (eval p.world fuel [] .nil p.main).returned

theorem accepted_program_runs (p : Prog) (h : p.accepts = true) (fuel : Nat) :
    (∃ heap v Ψ, p.run fuel = .val heap v ∧ fits p.world Ψ v (.ty p.ret)) ∨
      p.run fuel = .abort ∨ p.run fuel = .timeout := by
  simp only [Prog.accepts, Bool.and_eq_true, decide_eq_true_eq] at h
  have hf : FnsOk p.world := fun _ f hk => List.all_eq_true.mp h.1.2 f (List.mem_of_getElem? hk)
  have hd : DeclsOk p.world := by
    intro _ d hk hr
    have := List.all_eq_true.mp h.1.1 d (List.mem_of_getElem? hk)
    simp only [declOk, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at this
    rcases this.1 with h' | h'
    · simp [hr] at h'
    · exact h'
  have g := (checked_never_stuck hf hd fuel).eval (some p.ret) [] [] [] .nil p.main p.ret h.2
    ⟨rfl, by intro l t h; simp at h⟩ trivial
  simp only [Prog.run]
  cases hr : eval p.world fuel [] .nil p.main with
  | val heap v => rw [hr] at g; obtain ⟨Ψ, _, _, hv⟩ := g; exact .inl ⟨heap, v, Ψ, rfl, hv⟩
  | early heap v =>
    rw [hr] at g; obtain ⟨_, hn, Ψ, _, _, hv⟩ := g; cases hn; exact .inl ⟨heap, v, Ψ, rfl, hv⟩
  | abort => exact .inr (.inl rfl)
  | timeout => exact .inr (.inr rfl)
  | stuck => rw [hr] at g; exact g.elim

theorem accepted_match_takes_an_arm {W : World} {Ψ : Store} {fuel : Nat} {arms : Arms} {s : Ty} {v : Val}
    (h : exhausts W fuel arms.pats .wild s = true) (hv : fits W Ψ v (.ty s)) :
    ∃ vs e, arms.pick v = some (vs, e) :=
  pick_some arms v (exhausts_match _ _ _ _ v h hv (by simp [patMatch]))

end AlmideCore
