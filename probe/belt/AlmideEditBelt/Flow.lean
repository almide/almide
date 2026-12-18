import AlmideEditBelt.Operators

namespace AlmideFlow

open AlmideOperators (IntWidth FloatWidth bits signed)

inductive Ty where
  | int    : IntWidth → Ty
  | float  : FloatWidth → Ty
  | bool   : Ty
  | str    : Ty
  | bytes  : Ty
  | opt    : Ty → Ty
  | list   : Ty → Ty
  | map    : Ty → Ty
  | res    : Ty → Ty → Ty
  | pair   : Ty → Ty → Ty
  | named  : String → Ty
  | box    : String → Ty → Ty
  | anon   : String → Ty → Ty
deriving DecidableEq, Repr

inductive Val where
  | int   : IntWidth → Int → Val
  | float : FloatWidth → Float → Val
  | bool  : Bool → Val
  | str   : String → Val
  | bytes : List UInt8 → Val
  | none  : Val
  | some  : Val → Val
  | list  : List Val → Val
  | map   : List (String × Val) → Val
  | ok    : Val → Val
  | err   : Val → Val
  | pair  : Val → Val → Val
  | named : String → Val
  | box   : String → Val → Val
  | anon  : String → Val → Val

def lowest (w : IntWidth) : Int := if signed w then -(2 : Int) ^ (bits w - 1) else 0

def highest (w : IntWidth) : Int := if signed w then (2 : Int) ^ (bits w - 1) - 1 else (2 : Int) ^ bits w - 1

def Holds (w : IntWidth) (n : Int) : Prop := lowest w ≤ n ∧ n ≤ highest w

instance (w : IntWidth) (n : Int) : Decidable (Holds w n) := inferInstanceAs (Decidable (_ ∧ _))

def Has : Ty → Val → Prop
  | .int w, .int s n => s = w.stored ∧ Holds w n
  | .float w, .float s _ => s = w.stored
  | .bool, .bool _ => True
  | .str, .str _ => True
  | .bytes, .bytes _ => True
  | .opt _, .none => True
  | .opt τ, .some v => Has τ v
  | .list τ, .list vs => ∀ v ∈ vs, Has τ v
  | .map τ, .map es => ∀ e ∈ es, Has τ e.2
  | .res τ _, .ok v => Has τ v
  | .res _ ε, .err v => Has ε v
  | .pair a b, .pair v w => Has a v ∧ Has b w
  | .named n, .named m => n = m
  | .box n τ, .box m v => n = m ∧ Has τ v
  | .anon f τ, .anon g v => f = g ∧ Has τ v
  | _, _ => False

def canon : Ty → Ty
  | .int w => .int w.stored
  | .float w => .float w.stored
  | .opt τ => .opt (canon τ)
  | .list τ => .list (canon τ)
  | .map τ => .map (canon τ)
  | .res τ ε => .res (canon τ) (canon ε)
  | .pair a b => .pair (canon a) (canon b)
  | .box n τ => .box n (canon τ)
  | .anon f τ => .anon f (canon τ)
  | τ => τ

def flows (src dst : Ty) : Bool := canon src = canon dst

def literalFits (n : Int) : Ty → Bool
  | .int w => decide (Holds w n)
  | _ => false

theorem has_canon (τ : Ty) : ∀ v, Has (canon τ) v ↔ Has τ v := by
  induction τ with
  | int w => intro v; cases v <;> cases w <;> simp [canon, Has, IntWidth.stored, Holds, lowest, highest, signed, bits]
  | float w => intro v; cases v <;> cases w <;> simp [canon, Has, FloatWidth.stored]
  | opt _ ih | list _ ih | map _ ih => intro v; cases v <;> simp [canon, Has, ih]
  | res _ _ ih ih' | pair _ _ ih ih' => intro v; cases v <;> simp [canon, Has, ih, ih']
  | box _ _ ih | anon _ _ ih => intro v; cases v <;> simp [canon, Has, ih]
  | _ => intro v; rfl

theorem flows_sound {src dst : Ty} (h : flows src dst = true) {v : Val} (hv : Has src v) : Has dst v := by
  have e : canon src = canon dst := by simpa [flows] using h
  exact (has_canon dst v).mp (e ▸ (has_canon src v).mpr hv)

theorem inhabited (τ : Ty) : ∃ v, Has τ v := by
  induction τ with
  | int w => exact ⟨.int w.stored 0, rfl, by cases w <;> decide⟩
  | float w => exact ⟨.float w.stored 0, rfl⟩
  | bool => exact ⟨.bool true, trivial⟩
  | str => exact ⟨.str "", trivial⟩
  | bytes => exact ⟨.bytes [], trivial⟩
  | opt => exact ⟨.none, trivial⟩
  | list => exact ⟨.list [], by simp [Has]⟩
  | map => exact ⟨.map [], by simp [Has]⟩
  | res _ _ ih => obtain ⟨v, h⟩ := ih; exact ⟨.ok v, h⟩
  | pair _ _ ih ih' => obtain ⟨v, h⟩ := ih; obtain ⟨w, h'⟩ := ih'; exact ⟨.pair v w, h, h'⟩
  | named n => exact ⟨.named n, rfl⟩
  | box n _ ih => obtain ⟨v, h⟩ := ih; exact ⟨.box n v, rfl, h⟩
  | anon f _ ih => obtain ⟨v, h⟩ := ih; exact ⟨.anon f v, rfl, h⟩

theorem same_canon_of_subset (a : Ty) : ∀ b, (∀ v, Has a v → Has b v) → canon a = canon b := by
  induction a with
  | int w =>
    intro b h
    have := h (.int w.stored 0) ⟨rfl, by cases w <;> decide⟩
    cases b <;> simp_all [Has, canon]
  | float w =>
    intro b h
    have := h (.float w.stored 0) rfl
    cases b <;> simp_all [Has, canon]
  | bool => intro b h; have := h (.bool true) trivial; cases b <;> simp_all [Has, canon]
  | str => intro b h; have := h (.str "") trivial; cases b <;> simp_all [Has, canon]
  | bytes => intro b h; have := h (.bytes []) trivial; cases b <;> simp_all [Has, canon]
  | named n => intro b h; have := h (.named n) rfl; cases b <;> simp_all [Has, canon]
  | opt τ ih =>
    intro b h
    have := h .none trivial
    cases b <;> simp only [Has] at this
    case opt σ => simp only [canon, ih σ fun v hv => h (.some v) hv]
  | list τ ih =>
    intro b h
    have := h (.list []) (by simp [Has])
    cases b <;> simp only [Has] at this
    case list σ =>
      simp only [canon, ih σ fun v hv => by simpa [Has] using h (.list [v]) (by simpa [Has] using hv)]
  | map τ ih =>
    intro b h
    have := h (.map []) (by simp [Has])
    cases b <;> simp only [Has] at this
    case map σ =>
      simp only [canon, ih σ fun v hv => by simpa [Has] using h (.map [("", v)]) (by simpa [Has] using hv)]
  | res τ ε ih ih' =>
    intro b h
    obtain ⟨v, hv⟩ := inhabited τ
    have := h (.ok v) hv
    cases b <;> simp only [Has] at this
    case res σ δ => simp only [canon, ih σ fun v hv => h (.ok v) hv, ih' δ fun v hv => h (.err v) hv]
  | pair x y ih ih' =>
    intro b h
    obtain ⟨v, hv⟩ := inhabited x
    obtain ⟨w, hw⟩ := inhabited y
    have := h (.pair v w) ⟨hv, hw⟩
    cases b <;> simp only [Has] at this
    case pair x' y' =>
      simp only [canon, ih x' fun u hu => (h (.pair u w) ⟨hu, hw⟩).1, ih' y' fun u hu => (h (.pair v u) ⟨hv, hu⟩).2]
  | box n τ ih =>
    intro b h
    obtain ⟨v, hv⟩ := inhabited τ
    have := h (.box n v) ⟨rfl, hv⟩
    cases b <;> simp only [Has] at this
    case box m σ =>
      obtain ⟨rfl, _⟩ := this
      simp only [canon, ih σ fun v hv => (h (.box _ v) ⟨rfl, hv⟩).2]
  | anon n τ ih =>
    intro b h
    obtain ⟨v, hv⟩ := inhabited τ
    have := h (.anon n v) ⟨rfl, hv⟩
    cases b <;> simp only [Has] at this
    case anon m σ =>
      obtain ⟨rfl, _⟩ := this
      simp only [canon, ih σ fun v hv => (h (.anon _ v) ⟨rfl, hv⟩).2]

theorem refused_flow_has_a_bad_value {src dst : Ty} (h : flows src dst = false) : ∃ v, Has src v ∧ ¬ Has dst v := by
  apply Classical.byContradiction
  intro none
  have e := same_canon_of_subset src dst fun v hv =>
    Classical.byContradiction fun bad => none ⟨v, hv, bad⟩
  simp [flows, e] at h

theorem literal_fits_exactly (n : Int) (τ : Ty) : literalFits n τ = true ↔ ∃ s, Has τ (.int s n) := by
  cases τ <;> simp [literalFits, Has]

inductive Expr where
  | slot    : Nat → Expr
  | literal : Int → Expr
  | some    : Expr → Expr
  | ok      : Expr → Expr
  | pair    : Expr → Expr → Expr
  | nil     : Expr
  | append  : Expr → Expr → Expr
  | either  : Expr → Expr → Expr → Expr
  | record  : String → Expr → Expr

abbrev Ctx := Nat → Ty

abbrev Store := Nat → Val

abbrev Decls := String → String

def fits (D : Decls) (Γ : Ctx) : Expr → Ty → Bool
  | .slot i, τ => flows (Γ i) τ
  | .literal n, τ => literalFits n τ
  | .some e, .opt τ => fits D Γ e τ
  | .ok e, .res τ _ => fits D Γ e τ
  | .pair a b, .pair τ σ => fits D Γ a τ && fits D Γ b σ
  | .nil, .list _ => true
  | .append xs x, .list τ => fits D Γ xs (.list τ) && fits D Γ x τ
  | .either c a b, τ => fits D Γ c .bool && fits D Γ a τ && fits D Γ b τ
  | .record f e, .anon g τ => f = g && fits D Γ e τ
  | .record f e, .box n τ => D n = f && fits D Γ e τ
  | _, _ => false

def eval (m : Store) : Expr → Ty → Val
  | .slot i, _ => m i
  | .literal n, .int w => .int w.stored n
  | .some e, .opt τ => .some (eval m e τ)
  | .ok e, .res τ _ => .ok (eval m e τ)
  | .pair a b, .pair τ σ => .pair (eval m a τ) (eval m b σ)
  | .append xs x, .list τ =>
    match eval m xs (.list τ) with
    | .list vs => .list (vs ++ [eval m x τ])
    | v => v
  | .either c a b, τ =>
    match eval m c .bool with
    | .bool true => eval m a τ
    | _ => eval m b τ
  | .record _ e, .anon f τ => .anon f (eval m e τ)
  | .record _ e, .box n τ => .box n (eval m e τ)
  | _, _ => .list []

def Typed (Γ : Ctx) (m : Store) : Prop := ∀ i, Has (Γ i) (m i)

theorem fits_sound {D : Decls} {Γ : Ctx} {m : Store} (hm : Typed Γ m) (e : Expr) :
    ∀ τ, fits D Γ e τ = true → Has τ (eval m e τ) := by
  induction e with
  | slot i => intro τ h; exact flows_sound h (hm i)
  | literal n => intro τ h; cases τ <;> simp_all [fits, literalFits, eval, Has]
  | some e ih => intro τ h; cases τ <;> simp_all [fits, eval, Has]
  | ok e ih => intro τ h; cases τ <;> simp_all [fits, eval, Has]
  | pair a b ih ih' => intro τ h; cases τ <;> simp_all [fits, eval, Has]
  | nil => intro τ h; cases τ <;> simp_all [fits, eval, Has]
  | record f e ih => intro τ h; cases τ <;> simp_all [fits, eval, Has]
  | append xs x ih ih' =>
    intro τ h
    cases τ <;> simp only [fits, Bool.and_eq_true] at h <;> try contradiction
    case list σ =>
      have hs := ih _ h.1
      have hx := ih' _ h.2
      simp only [eval]
      split
      · rename_i vs e
        rw [e] at hs
        intro v hv
        rcases List.mem_append.mp hv with hv | hv
        · exact hs v hv
        · simp at hv; subst hv; exact hx
      · exact hs
  | either c a b _ iha ihb =>
    intro τ h
    simp only [fits, Bool.and_eq_true] at h
    simp only [eval]
    split
    · exact iha _ h.1.2
    · exact ihb _ h.2

theorem declared_and_anonymous_are_apart (n f : String) (τ σ : Ty) :
    flows (.box n τ) (.anon f σ) = false ∧ flows (.anon f σ) (.box n τ) = false := by
  simp [flows, canon]

theorem a_record_literal_takes_either (D : Decls) (Γ : Ctx) (n : String) (e : Expr) (τ : Ty) :
    fits D Γ (.record (D n) e) (.box n τ) = fits D Γ e τ ∧ fits D Γ (.record (D n) e) (.anon (D n) τ) = fits D Γ e τ := by
  simp [fits]

structure Assign where
  target : Nat
  source : Expr

def accepted (D : Decls) (Γ : Ctx) (p : List Assign) : Bool := p.all fun s => fits D Γ s.source (Γ s.target)

def step (Γ : Ctx) (m : Store) (s : Assign) : Store :=
  fun i => if i = s.target then eval m s.source (Γ s.target) else m i

def run (Γ : Ctx) (m : Store) (p : List Assign) : Store := p.foldl (step Γ) m

theorem accepted_program_keeps_every_type {D : Decls} {Γ : Ctx} {p : List Assign} (h : accepted D Γ p = true) :
    ∀ {m : Store}, Typed Γ m → Typed Γ (run Γ m p) := by
  induction p with
  | nil => intro m hm; exact hm
  | cons s p ih =>
    intro m hm
    simp only [accepted, List.all_cons, Bool.and_eq_true] at h
    refine ih h.2 (m := step Γ m s) ?_
    intro i
    simp only [step]
    split
    · next e => subst e; exact fits_sound hm _ _ h.1
    · exact hm i

end AlmideFlow
