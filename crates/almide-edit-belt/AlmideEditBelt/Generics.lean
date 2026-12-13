import AlmideEditBelt.Operators

namespace AlmideOperators

def Ty.subst : Ty → Ty → Ty
  | .param, σ => σ
  | .list τ, σ => .list (τ.subst σ)
  | τ, _ => τ

structure Req where
  op : Op
  left : Ty
  right : Ty
deriving DecidableEq, Repr

def Req.subst (σ : Ty) (r : Req) : Req := ⟨r.op, r.left.subst σ, r.right.subst σ⟩

def assumed : Op → Ty → Ty
  | .lt, _ | .gt, _ | .le, _ | .ge, _ => .bool
  | .range, τ | .rangeInclusive, τ => .list τ
  | _, τ => τ

inductive Judged (R : List Req) : Op → Ty → Ty → Ty → Prop where
  | table {op a b c} : opResult op a b = some c → Judged R op a b c
  | asked {op a} : ⟨op, a, a⟩ ∈ R → Judged R op a a (assumed op a)

def Met (R : List Req) (r : Req) : Prop := ∃ c, Judged R r.op r.left r.right c

theorem table_assumed {op : Op} {a c : Ty} (h : opResult op a a = some c) : c = assumed op a := by
  cases op <;> cases a <;> simp [opResult, join, sameNumber, order, steps] at h <;> simp [assumed, ← h]

theorem judged_same {R : List Req} {op : Op} {a c : Ty} (h : Judged R op a a c) : c = assumed op a := by
  cases h with
  | table h => exact table_assumed h
  | asked _ => rfl

theorem assumed_subst (σ : Ty) (op : Op) (a : Ty) :
    (assumed op a).subst σ = assumed op (a.subst σ) := by
  cases op <;> simp [assumed, Ty.subst]

theorem table_subst {σ : Ty} {op : Op} {a b c : Ty} (h : opResult op a b = some c) :
    opResult op (a.subst σ) (b.subst σ) = some (c.subst σ) := by
  cases op <;> cases a <;> cases b <;> simp [opResult, join, sameNumber, order, steps] at h <;>
    (try obtain ⟨rfl, rfl⟩ := h) <;> (try obtain ⟨_, rfl⟩ := h) <;> (try subst h) <;>
    simp_all [opResult, join, sameNumber, order, steps, Ty.subst]

theorem judged_subst {R R' : List Req} {σ : Ty} (met : ∀ r ∈ R, Met R' (r.subst σ))
    {op : Op} {a b c : Ty} (h : Judged R op a b c) :
    Judged R' op (a.subst σ) (b.subst σ) (c.subst σ) := by
  cases h with
  | table h => exact .table (table_subst h)
  | asked h =>
    obtain ⟨c', hc⟩ := met _ h
    have hc : Judged R' op (a.subst σ) (a.subst σ) c' := hc
    rw [assumed_subst, ← judged_same hc]
    exact hc

theorem closed_judgement {op : Op} {a b c : Ty} (h : Judged [] op a b c) : opResult op a b = some c := by
  cases h with
  | table h => exact h
  | asked h => cases h

abbrev Name := String

inductive Lit where
  | int : IntWidth → Int → Lit
  | float : FloatWidth → Float → Lit
  | bool : Bool → Lit
  | str : String → Lit
  | other : String → Lit

def Lit.ty : Lit → Ty
  | .int w _ => .int w
  | .float w _ => .float w
  | .bool _ => .bool
  | .str _ => .str
  | .other n => .other n

def Lit.val : Lit → Val
  | .int w n => .int w n
  | .float w x => .float w x
  | .bool b => .bool b
  | .str s => .str s
  | .other n => .other n

theorem lit_val (l : Lit) : HasVal l.val l.ty := by
  cases l <;> simp only [Lit.val, Lit.ty] <;> constructor

inductive Expr where
  | lit : Lit → Expr
  | var : Name → Expr
  | letE : Name → Expr → Expr → Expr
  | bin : Op → Expr → Expr → Expr
  | ite : Expr → Expr → Expr → Expr
  | nil : Ty → Expr
  | single : Expr → Expr
  | call : Name → Ty → Expr → Expr → Expr

structure Fn where
  x : Name
  y : Name
  xTy : Ty
  yTy : Ty
  ret : Ty
  reqs : List Req
  body : Expr

abbrev Fns := Name → Option Fn

abbrev Ctx := Name → Option Ty

def bind {α : Type} (m : Name → Option α) (x : Name) (v : α) : Name → Option α :=
  fun y => if y = x then some v else m y

def Ctx.subst (σ : Ty) (Γ : Ctx) : Ctx := fun x => (Γ x).map (Ty.subst · σ)

inductive HasTy (D : Fns) (R : List Req) : Ctx → Expr → Ty → Prop where
  | lit {Γ l} : HasTy D R Γ (.lit l) l.ty
  | var {Γ x τ} : Γ x = some τ → HasTy D R Γ (.var x) τ
  | letE {Γ x e₁ e₂ τ₁ τ₂} :
      HasTy D R Γ e₁ τ₁ → HasTy D R (bind Γ x τ₁) e₂ τ₂ → HasTy D R Γ (.letE x e₁ e₂) τ₂
  | bin {Γ op e₁ e₂ a b c} :
      HasTy D R Γ e₁ a → HasTy D R Γ e₂ b → Judged R op a b c → HasTy D R Γ (.bin op e₁ e₂) c
  | ite {Γ c e₁ e₂ τ} :
      HasTy D R Γ c .bool → HasTy D R Γ e₁ τ → HasTy D R Γ e₂ τ → HasTy D R Γ (.ite c e₁ e₂) τ
  | nil {Γ τ} : HasTy D R Γ (.nil τ) (.list τ)
  | single {Γ e τ} : HasTy D R Γ e τ → HasTy D R Γ (.single e) (.list τ)
  | call {Γ f d σ e₁ e₂} :
      D f = some d →
      HasTy D R Γ e₁ (d.xTy.subst σ) →
      HasTy D R Γ e₂ (d.yTy.subst σ) →
      (∀ r ∈ d.reqs, Met R (r.subst σ)) →
      HasTy D R Γ (.call f σ e₁ e₂) (d.ret.subst σ)

def Expr.subst (σ : Ty) : Expr → Expr
  | .lit l => .lit l
  | .var x => .var x
  | .letE x a b => .letE x (a.subst σ) (b.subst σ)
  | .bin op a b => .bin op (a.subst σ) (b.subst σ)
  | .ite c a b => .ite (c.subst σ) (a.subst σ) (b.subst σ)
  | .nil τ => .nil (τ.subst σ)
  | .single a => .single (a.subst σ)
  | .call f τ a b => .call f (τ.subst σ) (a.subst σ) (b.subst σ)

def FnOk (D : Fns) (d : Fn) : Prop :=
  HasTy D d.reqs (bind (bind (fun _ => none) d.x d.xTy) d.y d.yTy) d.body d.ret

def ProgramOk (D : Fns) : Prop := ∀ f d, D f = some d → FnOk D d

theorem subst_subst (σ ρ τ : Ty) : (τ.subst ρ).subst σ = τ.subst (ρ.subst σ) := by
  induction τ <;> simp_all [Ty.subst]

theorem lit_subst (σ : Ty) (l : Lit) : l.ty.subst σ = l.ty := by
  cases l <;> simp [Lit.ty, Ty.subst]

theorem bind_subst (σ : Ty) (Γ : Ctx) (x : Name) (τ : Ty) :
    Ctx.subst σ (bind Γ x τ) = bind (Ctx.subst σ Γ) x (τ.subst σ) := by
  funext y
  by_cases h : y = x <;> simp [Ctx.subst, bind, h]

theorem typing_subst {D : Fns} {R R' : List Req} {σ : Ty} (met : ∀ r ∈ R, Met R' (r.subst σ))
    {Γ : Ctx} {e : Expr} {τ : Ty} (h : HasTy D R Γ e τ) :
    HasTy D R' (Ctx.subst σ Γ) (e.subst σ) (τ.subst σ) := by
  induction h with
  | lit => rw [lit_subst]; exact .lit
  | var h => exact .var (by simp [Ctx.subst, h])
  | letE _ _ ih₁ ih₂ => exact .letE ih₁ (by rw [← bind_subst]; exact ih₂)
  | bin _ _ j ih₁ ih₂ => exact .bin ih₁ ih₂ (judged_subst met j)
  | ite _ _ _ ihc ih₁ ih₂ => exact .ite ihc ih₁ ih₂
  | nil => exact .nil
  | single _ ih => exact .single ih
  | call hf _ _ hr ih₁ ih₂ =>
    rw [subst_subst] at ih₁ ih₂ ⊢
    refine .call hf ih₁ ih₂ ?_
    intro r hr'
    obtain ⟨c, hc⟩ := hr r hr'
    have := judged_subst met hc
    simp only [Req.subst, subst_subst] at this ⊢
    exact ⟨_, this⟩

abbrev Env := Name → Option Val

def Out.andThen (o : Out) (k : Val → Out) : Out :=
  match o with
  | .val v => k v
  | o => o

def eval (D : Fns) : Nat → Env → Expr → Out
  | 0, _, _ => .fuel
  | n + 1, ρ, e =>
    match e with
    | .lit l => .val l.val
    | .var x => match ρ x with | some v => .val v | none => .stuck
    | .letE x a b => (eval D n ρ a).andThen fun v => eval D n (bind ρ x v) b
    | .bin op a b => (eval D n ρ a).andThen fun v => (eval D n ρ b).andThen fun w => evalOp op v w
    | .ite c a b => (eval D n ρ c).andThen fun
        | .bool true => eval D n ρ a
        | .bool false => eval D n ρ b
        | _ => .stuck
    | .nil _ => .val (.list [])
    | .single a => (eval D n ρ a).andThen fun v => .val (.list [v])
    | .call f _ a b => match D f with
        | none => .stuck
        | some d => (eval D n ρ a).andThen fun v => (eval D n ρ b).andThen fun w =>
            eval D n (bind (bind (fun _ => none) d.x v) d.y w) d.body

def EnvOk (ρ : Env) (Γ : Ctx) : Prop := ∀ x τ, Γ x = some τ → ∃ v, ρ x = some v ∧ HasVal v τ

theorem env_bind {ρ : Env} {Γ : Ctx} {x : Name} {v : Val} {τ : Ty}
    (h : EnvOk ρ Γ) (hv : HasVal v τ) : EnvOk (bind ρ x v) (bind Γ x τ) := by
  intro y τ' hy
  by_cases e : y = x
  · simp [bind, e] at hy ⊢; subst hy; exact hv
  · simp [bind, e] at hy ⊢; exact h y τ' hy

theorem andThen_good {o : Out} {k : Val → Out} {a b : Ty} (ho : Good o a)
    (hk : ∀ v, HasVal v a → Good (k v) b) : Good (o.andThen k) b := by
  cases o with
  | val v => exact hk v ho
  | abort => trivial
  | fuel => trivial
  | stuck => exact ho.elim

theorem eval_subst (D : Fns) (σ : Ty) : ∀ n ρ e, eval D n ρ (e.subst σ) = eval D n ρ e := by
  intro n
  induction n with
  | zero => intros; rfl
  | succ n ih => intro ρ e; cases e <;> simp [Expr.subst, eval, ih]

theorem type_soundness {D : Fns} (ok : ProgramOk D) :
    ∀ (n : Nat) (ρ : Env) (Γ : Ctx) (e : Expr) (τ : Ty),
      HasTy D [] Γ e τ → EnvOk ρ Γ → Good (eval D n ρ e) τ := by
  intro n
  induction n with
  | zero => intros; trivial
  | succ n ih =>
    intro ρ Γ e τ h hρ
    cases h with
    | lit => exact lit_val _
    | var hx => obtain ⟨v, hv, ht⟩ := hρ _ _ hx; simp only [eval, hv]; exact ht
    | letE h₁ h₂ => exact andThen_good (ih _ _ _ _ h₁ hρ) fun v hv => ih _ _ _ _ h₂ (env_bind hρ hv)
    | bin h₁ h₂ j =>
      exact andThen_good (ih _ _ _ _ h₁ hρ) fun v hv =>
        andThen_good (ih _ _ _ _ h₂ hρ) fun w hw => op_sound (closed_judgement j) hv hw
    | ite hc h₁ h₂ =>
      refine andThen_good (ih _ _ _ _ hc hρ) fun v hv => ?_
      cases hv with
      | @bool b => cases b <;> simp only
                   · exact ih _ _ _ _ h₂ hρ
                   · exact ih _ _ _ _ h₁ hρ
    | nil => exact .list (by simp)
    | single h =>
      exact andThen_good (ih _ _ _ _ h hρ) fun v hv => HasVal.list (by simpa using hv)
    | @call _ f d σ e₁ e₂ hf h₁ h₂ hr =>
      simp only [eval, hf]
      refine andThen_good (ih _ _ _ _ h₁ hρ) fun v hv => ?_
      refine andThen_good (ih _ _ _ _ h₂ hρ) fun w hw => ?_
      have body := typing_subst (σ := σ) hr (ok f d hf)
      rw [bind_subst, bind_subst] at body
      rw [← eval_subst D σ]
      refine ih _ _ _ _ body (env_bind (env_bind ?_ hv) hw)
      intro x τ hx
      simp [Ctx.subst] at hx

theorem accepted_program_never_gets_stuck {D : Fns} (ok : ProgramOk D) {e : Expr} {τ : Ty}
    (h : HasTy D [] (fun _ => none) e τ) (n : Nat) : eval D n (fun _ => none) e ≠ .stuck := by
  intro stuck
  have := type_soundness ok n (fun _ => none) _ e τ h (by intro x τ hx; cases hx)
  rw [stuck] at this
  exact this

def addFn (reqs : List Req) : Fn :=
  ⟨"a", "b", .param, .param, .param, reqs, .bin .add (.var "a") (.var "b")⟩

def withAdd (reqs : List Req) : Fns := fun f => if f = "add" then some (addFn reqs) else none

def addTwoBools : Expr := .call "add" .bool (.lit (.bool true)) (.lit (.bool false))

theorem unasked_operator_is_refused : ¬ FnOk (withAdd []) (addFn []) := by
  intro h
  cases h with
  | bin h₁ h₂ j =>
    cases h₁ with | var h₁ => cases h₂ with | var h₂ =>
      simp [bind, addFn] at h₁ h₂
      subst h₁ h₂
      have := closed_judgement j
      simp [opResult, join, sameNumber] at this

theorem two_bools_get_stuck (reqs : List Req) : eval (withAdd reqs) 3 (fun _ => none) addTwoBools = .stuck := by
  simp [eval, addTwoBools, withAdd, addFn, Out.andThen, bind, Lit.val, evalOp, ordered]

theorem two_bools_are_refused_at_the_call (τ : Ty) :
    ¬ HasTy (withAdd [⟨.add, .param, .param⟩]) [] (fun _ => none) addTwoBools τ := by
  intro h
  cases h with
  | call hf _ _ hr =>
    simp [withAdd] at hf
    subst hf
    obtain ⟨c, hc⟩ := hr ⟨.add, .param, .param⟩ (by simp [addFn])
    have := closed_judgement hc
    simp [Req.subst, Ty.subst, opResult, join, sameNumber] at this

theorem two_ints_are_accepted :
    ProgramOk (withAdd [⟨.add, .param, .param⟩]) ∧
      HasTy (withAdd [⟨.add, .param, .param⟩]) [] (fun _ => none)
        (.call "add" (.int .i64) (.lit (.int .i64 1)) (.lit (.int .i64 2))) (.int .i64) := by
  constructor
  · intro f d hf
    by_cases e : f = "add" <;> simp [withAdd, e] at hf
    subst hf
    exact .bin (.var (by simp [bind, addFn])) (.var (by simp [bind, addFn])) (.asked (by simp [addFn]))
  · exact .call (d := addFn [⟨.add, .param, .param⟩]) (by simp [withAdd]) .lit .lit (by
      intro r hr
      simp [addFn] at hr
      subst hr
      exact ⟨.int .i64, .table (by simp [Req.subst, Ty.subst, opResult, join, sameNumber])⟩)

end AlmideOperators
