import AlmideEditBelt.Evaluator

/-!
# A bare `err` tail beside a unit tail

In `effect fn f(..) -> Unit`, a branch may end in `()` and another in
`err(e)` (#5689). The body then has no single type: one tail is a unit, the
other a `Result`. The compiler turns each bare `Result` tail into `tail!`, so
that every tail is a unit, and lifts the whole body in `ok`.

`raise` is that step and `Tails` the bodies it is for. `raise_answers` says
the lifted body answers what the source says: an `err` tail is the function's
`err`, a unit tail is `ok(())`, and the trace and the calls are the same.
`lift_alone_answers_ok` says why the step is needed: the lift without it turns
the error into an `ok`.

The kernel has no `if`; `matchR` stands for every two-way branch. That the
Rust `raise_result_tails` is this function is reviewed, not proven.
-/

namespace LambdaAlmd

/-- Every bare `Result` tail becomes a propagation. -/
def raise : Expr → Expr
  | .err e => .prop (.err e)
  | .ok e => .prop (.ok e)
  | .letE x a b => .letE x a (raise b)
  | .seq a b => .seq a (raise b)
  | .matchR s x a y b => .matchR s x (raise a) y (raise b)
  | e => e

/-- A body whose tails are `print` (the kernel's unit) or bare `Result`
constructors. -/
inductive Tails : Expr → Prop where
  | print {e : Expr} : Tails (.print e)
  | err {e : Expr} : Tails (.err e)
  | ok {e : Expr} : Tails (.ok e)
  | letE {x : Name} {a b : Expr} : Tails b → Tails (.letE x a b)
  | seq {a b : Expr} : Tails b → Tails (.seq a b)
  | matchR {s : Expr} {x y : Name} {a b : Expr} :
      Tails a → Tails b → Tails (.matchR s x a y b)

/-- What the source says the function answers when its body ends in `r`. -/
def Res.says : Res → Val
  | .norm (.vOk v) => .vOk v
  | .norm (.vErr v) => .vErr v
  | .norm v => .vOk v
  | .abrupt v => .vErr v

/-- What a caller receives from a body that ends in `r` (`callNorm`,
`callReify`). -/
def Res.received : Res → Val
  | .norm v => v
  | .abrupt v => .vErr v

/-- **The step keeps the answer**, the trace and the calls. -/
theorem raise_answers {D : Defs} {e : Expr} (ht : Tails e) :
    ∀ {ρ : Env} {r : Res} {t : Trace} {c : Calls}, Ev D ρ e r t c →
      ∃ r', Ev D ρ (.ok (raise e)) r' t c ∧ r'.received = r.says := by
  have lift : ∀ {ρ : Env} {e : Expr} {r : Res} {t : Trace} {c : Calls} {w : Val},
      (∃ q, Ev D ρ e q t c ∧ (match q with | .norm v => Val.vOk v | .abrupt v => .vErr v) = w) →
      ∃ r', Ev D ρ (.ok e) r' t c ∧ r'.received = w := by
    intro ρ e r t c w ⟨q, hq, hw⟩
    cases q with
    | norm v => exact ⟨_, .okNorm hq, hw⟩
    | abrupt v => exact ⟨_, .okAbrupt hq, hw⟩
  suffices h : ∀ {ρ : Env} {r : Res} {t : Trace} {c : Calls}, Ev D ρ e r t c →
      ∃ q, Ev D ρ (raise e) q t c ∧
        (match q with | .norm v => Val.vOk v | .abrupt v => .vErr v) = r.says by
    intro ρ r t c hev
    exact lift (r := r) (h hev)
  induction ht with
  | print =>
    intro ρ r t c hev
    cases hev with
    | printNorm h => exact ⟨_, .printNorm h, rfl⟩
    | printAbrupt h => exact ⟨_, .printAbrupt h, rfl⟩
  | err =>
    intro ρ r t c hev
    cases hev with
    | errNorm h => exact ⟨_, .propErr (.errNorm h), rfl⟩
    | errAbrupt h => exact ⟨_, .propAbrupt (.errAbrupt h), rfl⟩
  | ok =>
    intro ρ r t c hev
    cases hev with
    | okNorm h => exact ⟨_, .propOk (.okNorm h), rfl⟩
    | okAbrupt h => exact ⟨_, .propAbrupt (.okAbrupt h), rfl⟩
  | letE _ ih =>
    intro ρ r t c hev
    cases hev with
    | letNorm h₁ h₂ => obtain ⟨q, hq, hw⟩ := ih h₂; exact ⟨q, .letNorm h₁ hq, hw⟩
    | letAbrupt h => exact ⟨_, .letAbrupt h, rfl⟩
  | seq _ ih =>
    intro ρ r t c hev
    cases hev with
    | seqNorm h₁ h₂ => obtain ⟨q, hq, hw⟩ := ih h₂; exact ⟨q, .seqNorm h₁ hq, hw⟩
    | seqAbrupt h => exact ⟨_, .seqAbrupt h, rfl⟩
  | matchR _ _ iha ihb =>
    intro ρ r t c hev
    cases hev with
    | matchOk h₁ h₂ => obtain ⟨q, hq, hw⟩ := iha h₂; exact ⟨q, .matchOk h₁ hq, hw⟩
    | matchErr h₁ h₂ => obtain ⟨q, hq, hw⟩ := ihb h₂; exact ⟨q, .matchErr h₁ hq, hw⟩
    | matchAbrupt h => exact ⟨_, .matchAbrupt h, rfl⟩

/-- The lift alone turns a bare `err` tail into an `ok`: the defect of #5689. -/
theorem lift_alone_answers_ok {D : Defs} {ρ : Env} {e : Expr} {v : Val}
    {t : Trace} {c : Calls} (h : Ev D ρ (.err e) (.norm (.vErr v)) t c) :
    Ev D ρ (.ok (.err e)) (.norm (.vOk (.vErr v))) t c :=
  .okNorm h

/-- info: 'LambdaAlmd.raise_answers' depends on axioms: [propext] -/
#guard_msgs in
#print axioms raise_answers

end LambdaAlmd
