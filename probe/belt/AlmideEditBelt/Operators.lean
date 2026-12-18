namespace AlmideOperators

inductive IntWidth where
  | canonical | i8 | i16 | i32 | i64 | u8 | u16 | u32 | u64
deriving DecidableEq, Repr

inductive FloatWidth where
  | canonical | f32 | f64
deriving DecidableEq, Repr

inductive Ty where
  | int   : IntWidth → Ty
  | float : FloatWidth → Ty
  | bool  : Ty
  | str   : Ty
  | bytes : Ty
  | list  : Ty → Ty
  | other : String → Ty
  | param : Ty
deriving DecidableEq, Repr

inductive Op where
  | add | sub | mul | div | mod | pow
  | lt | gt | le | ge
  | range | rangeInclusive
deriving DecidableEq, Repr

def IntWidth.stored : IntWidth → IntWidth
  | .canonical => .i64
  | w => w

def FloatWidth.stored : FloatWidth → FloatWidth
  | .canonical => .f64
  | w => w

def sameNumber : Ty → Ty → Option Ty
  | .int a, .int b => if a = b then some (.int a) else none
  | .float a, .float b => if a = b then some (.float a) else none
  | _, _ => none

def join : Ty → Ty → Option Ty
  | .str, .str => some .str
  | .bytes, .bytes => some .bytes
  | .list a, .list b => if a = b then some (.list a) else none
  | a, b => sameNumber a b

def order : Ty → Ty → Option Ty
  | .str, .str => some .bool
  | .bool, .bool => some .bool
  | .int a, .int b => if a.stored = b.stored then some .bool else none
  | .float a, .float b => if a.stored = b.stored then some .bool else none
  | _, _ => none

def steps : Ty → Ty → Option Ty
  | .int a, .int b => if a.stored = b.stored then some (.list (.int a)) else none
  | _, _ => none

def opResult : Op → Ty → Ty → Option Ty
  | .add => join
  | .sub | .mul | .div | .mod | .pow => sameNumber
  | .lt | .gt | .le | .ge => order
  | .range | .rangeInclusive => steps

inductive Val where
  | int   : IntWidth → Int → Val
  | float : FloatWidth → Float → Val
  | bool  : Bool → Val
  | str   : String → Val
  | bytes : List UInt8 → Val
  | list  : List Val → Val
  | other : String → Val

inductive HasVal : Val → Ty → Prop where
  | int {w n} : HasVal (.int w n) (.int w)
  | float {w x} : HasVal (.float w x) (.float w)
  | bool {b} : HasVal (.bool b) .bool
  | str {s} : HasVal (.str s) .str
  | bytes {b} : HasVal (.bytes b) .bytes
  | list {vs τ} : (∀ v ∈ vs, HasVal v τ) → HasVal (.list vs) (.list τ)
  | other {n} : HasVal (.other n) (.other n)

inductive Out where
  | val   : Val → Out
  | abort : Out
  | stuck : Out
  | fuel  : Out

def bits : IntWidth → Nat
  | .i8 | .u8 => 8
  | .i16 | .u16 => 16
  | .i32 | .u32 => 32
  | .canonical | .i64 | .u64 => 64

def signed : IntWidth → Bool
  | .canonical | .i8 | .i16 | .i32 | .i64 => true
  | _ => false

def wrap (w : IntWidth) (n : Int) : Int :=
  let m : Int := (2 : Int) ^ bits w
  let r := n % m
  if signed w ∧ r ≥ m / 2 then r - m else r

def intOp (w : IntWidth) (op : Op) (a b : Int) : Out :=
  let num (n : Int) : Out := .val (.int w (wrap w n))
  let steps (n : Nat) : Out := .val (.list ((List.range n).map fun (i : Nat) => .int w (a + (i : Int))))
  match op with
  | .add => num (a + b)
  | .sub => num (a - b)
  | .mul => num (a * b)
  | .div => if b = 0 then .abort else num (a.tdiv b)
  | .mod => if b = 0 then .abort else num (a.tmod b)
  | .pow => if b < 0 then .abort else num (a ^ b.toNat)
  | .lt => .val (.bool (a < b))
  | .gt => .val (.bool (b < a))
  | .le => .val (.bool (a ≤ b))
  | .ge => .val (.bool (b ≤ a))
  | .range => steps (b - a).toNat
  | .rangeInclusive => steps (b - a + 1).toNat

opaque fmod : Float → Float → Float

def floatOp (w : FloatWidth) (op : Op) (a b : Float) : Out :=
  match op with
  | .add => .val (.float w (a + b))
  | .sub => .val (.float w (a - b))
  | .mul => .val (.float w (a * b))
  | .div => .val (.float w (a / b))
  | .mod => .val (.float w (fmod a b))
  | .pow => .val (.float w (a ^ b))
  | .lt => .val (.bool (a < b))
  | .gt => .val (.bool (b < a))
  | .le => .val (.bool (a ≤ b))
  | .ge => .val (.bool (b ≤ a))
  | .range | .rangeInclusive => .stuck

def ordered {α : Type} (less : α → α → Bool) (op : Op) (a b : α) : Out :=
  match op with
  | .lt => .val (.bool (less a b))
  | .gt => .val (.bool (less b a))
  | .le => .val (.bool (!less b a))
  | .ge => .val (.bool (!less a b))
  | _ => .stuck

def Op.bridges : Op → Bool
  | .lt | .gt | .le | .ge | .range | .rangeInclusive => true
  | _ => false

def evalOp (op : Op) : Val → Val → Out
  | .int w a, .int w' b => if w = w' ∨ (op.bridges ∧ w.stored = w'.stored) then intOp w op a b else .stuck
  | .float w a, .float w' b => if w = w' ∨ (op.bridges ∧ w.stored = w'.stored) then floatOp w op a b else .stuck
  | .str a, .str b => if op = .add then .val (.str (a ++ b)) else ordered (fun x y => decide (x < y)) op a b
  | .bool a, .bool b => ordered (fun x y => !x && y) op a b
  | .bytes a, .bytes b => if op = .add then .val (.bytes (a ++ b)) else .stuck
  | .list a, .list b => if op = .add then .val (.list (a ++ b)) else .stuck
  | _, _ => .stuck

def Good (o : Out) (τ : Ty) : Prop :=
  match o with
  | .val v => HasVal v τ
  | .abort => True
  | .fuel => True
  | .stuck => False

theorem intOp_good {w : IntWidth} {op : Op} {a b : Int} {τ : Ty}
    (h : opResult op (.int w) (.int w) = some τ) : Good (intOp w op a b) τ := by
  cases op <;> simp [opResult, join, sameNumber, order, steps] at h <;> subst h <;>
    simp only [intOp] <;> (try split) <;> simp only [Good] <;>
    first
      | exact .int
      | exact .bool
      | exact .list (by intro v hv; simp at hv; obtain ⟨i, _, rfl⟩ := hv; exact .int)

theorem floatOp_good {w : FloatWidth} {op : Op} {a b : Float} {τ : Ty}
    (h : opResult op (.float w) (.float w) = some τ) : Good (floatOp w op a b) τ := by
  cases op <;> simp [opResult, join, sameNumber, order, steps] at h <;> subst h <;>
    simp only [floatOp, Good] <;> first | exact .float | exact .bool

theorem op_sound {op : Op} {a b τ : Ty} {v w : Val}
    (h : opResult op a b = some τ) (hv : HasVal v a) (hw : HasVal w b) :
    Good (evalOp op v w) τ := by
  cases hv <;> cases hw <;> simp only [evalOp]
  case int.int w n w' n' =>
    by_cases e : w = w'
    · subst e; simpa using intOp_good h
    · cases op <;> simp [opResult, join, sameNumber, order, steps, e] at h <;>
        obtain ⟨s, rfl⟩ := h <;> simp [Op.bridges, s, intOp, Good] <;>
        first
          | exact .bool
          | exact .list (by intro v hv; simp at hv; obtain ⟨i, _, rfl⟩ := hv; exact .int)
  case float.float w x w' x' =>
    by_cases e : w = w'
    · subst e; simpa using floatOp_good h
    · cases op <;> simp [opResult, join, sameNumber, order, steps, e] at h <;>
        obtain ⟨s, rfl⟩ := h <;> simp [Op.bridges, s, floatOp, Good] <;> exact .bool
  case list.list vs σ hvs vs' σ' hvs' =>
    cases op <;> simp [opResult, join, sameNumber, order, steps] at h
    obtain ⟨rfl, rfl⟩ := h
    simp only [if_true, Good]
    refine .list ?_
    intro x hx
    rcases List.mem_append.mp hx with hx | hx
    · exact hvs x hx
    · exact hvs' x hx
  all_goals
    cases op <;> simp [opResult, join, sameNumber, order, steps] at h <;> subst h <;>
      simp [ordered, Good] <;> first | exact .str | exact .bool | exact .bytes

theorem refused_is_stuck {op : Op} {a b : Ty} {v w : Val}
    (h : opResult op a b = none) (hv : HasVal v a) (hw : HasVal w b)
    (elems : ∀ σ σ', a = .list σ → b = .list σ' → op ≠ .add) :
    evalOp op v w = .stuck := by
  cases hv <;> cases hw <;> cases op <;>
    simp_all [opResult, join, sameNumber, order, steps, evalOp, ordered, floatOp, Op.bridges] <;>
    (intro e; subst e; exact absurd rfl h)

end AlmideOperators
