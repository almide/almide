import AlmideEditBelt.Core

/-!
# One range test for a run of reads

`almide-wasm`'s `read_group.rs` replaces the range tests of consecutive reads
`b[start + d₁], …, b[start + dₙ]` by one test of the window that covers them.
When that test fails, the original tests run in order, and the last one stops
without being asked. This file proves the two programs stop at the same read,
or at none, with positions computed in wrapping 64-bit arithmetic.
-/

namespace AlmideEditBelt.ReadGroup

open AlmideCore

/-- A read of `width` bytes at `start + off`. -/
structure Read where
  off : Int
  width : Int

/-- `room#(b, p, w)`: the window of `w` bytes at `p` lies in a buffer of `len` bytes. -/
def fits (len w p : Int) : Prop := 0 ≤ p ∧ p + w ≤ len

instance (len w p : Int) : Decidable (fits len w p) := inferInstanceAs (Decidable (_ ∧ _))

def reads (len start : Int) (r : Read) : Prop := fits len r.width (wrap (start + r.off))

instance (len start : Int) (r : Read) : Decidable (reads len start r) := inferInstanceAs (Decidable (fits ..))

/-- The original program: the first read that is out of range stops it. -/
def stopsAt (len start : Int) : List Read → Option Read
  | [] => none
  | r :: rs => if reads len start r then stopsAt len start rs else some r

/-- The failing arm: every read but the last is tested, the last one stops. -/
def coldArm (len start : Int) : List Read → Option Read
  | [] => none
  | [r] => some r
  | r :: rs => if reads len start r then coldArm len start rs else some r

def grouped (len start w : Int) (rs : List Read) : Option Read :=
  if fits len w start then none else coldArm len start rs

/-- What `checked_once` builds: `w` is the exact hull of the reads. -/
structure Hull (w : Int) (rs : List Read) : Prop where
  small : w ≤ 255
  inside : ∀ r ∈ rs, 0 ≤ r.off ∧ 0 < r.width ∧ r.off + r.width ≤ w
  low : ∃ r ∈ rs, r.off = 0
  high : ∃ r ∈ rs, r.off + r.width = w

/-- A buffer length is an unsigned 32-bit number. -/
def IsLen (len : Int) : Prop := 0 ≤ len ∧ len < 4294967296

theorem window_iff_every_read {len start w : Int} {rs : List Read}
    (hl : IsLen len) (hs : inRange start = true) (h : Hull w rs) :
    fits len w start ↔ ∀ r ∈ rs, reads len start r := by
  have hsmall := h.small
  simp only [inRange, minInt, maxInt, Bool.and_eq_true, decide_eq_true_eq] at hs
  obtain ⟨hl0, hl1⟩ := hl
  constructor
  · intro ⟨h0, h1⟩ r hr
    obtain ⟨a, b, c⟩ := h.inside r hr
    simp only [reads, fits, wrap]
    omega
  · intro all
    obtain ⟨lo, hlo, elo⟩ := h.low
    obtain ⟨hi, hhi, ehi⟩ := h.high
    have a := all lo hlo
    have b := all hi hhi
    have ia := h.inside lo hlo
    have ib := h.inside hi hhi
    simp only [reads, fits, wrap] at a b
    simp only [fits]
    omega

theorem stopsAt_none_iff {len start : Int} {rs : List Read} :
    stopsAt len start rs = none ↔ ∀ r ∈ rs, reads len start r := by
  induction rs with
  | nil => simp [stopsAt]
  | cons r rs ih =>
    by_cases h : reads len start r <;> simp [stopsAt, h, ih]

theorem coldArm_eq_stopsAt {len start : Int} :
    ∀ {rs : List Read}, stopsAt len start rs ≠ none → coldArm len start rs = stopsAt len start rs
  | [], h => absurd rfl h
  | [r], h => by
    by_cases hr : reads len start r
    · simp [stopsAt, hr] at h
    · simp [coldArm, stopsAt, hr]
  | r :: s :: rs, h => by
    by_cases hr : reads len start r
    · have h' : stopsAt len start (s :: rs) ≠ none := by
        intro e; apply h; simp only [stopsAt, hr, if_true] at e ⊢; exact e
      have ih := coldArm_eq_stopsAt h'
      simp only [coldArm, hr, if_true, ih]
      simp only [stopsAt, hr, if_true]
    · simp [coldArm, stopsAt, hr]

/-- The rewrite stops at the read the original stops at, and only then. -/
theorem grouped_eq_stopsAt {len start w : Int} {rs : List Read}
    (hl : IsLen len) (hs : inRange start = true) (h : Hull w rs) :
    grouped len start w rs = stopsAt len start rs := by
  by_cases hw : fits len w start
  · simp only [grouped, hw, if_true]
    exact (stopsAt_none_iff.mpr ((window_iff_every_read hl hs h).mp hw)).symm
  · simp only [grouped, hw, if_false]
    apply coldArm_eq_stopsAt
    intro none
    exact hw ((window_iff_every_read hl hs h).mpr (stopsAt_none_iff.mp none))

/-- Past the test, `start + off` does not wrap, so a load may use a constant offset. -/
theorem offset_is_exact {len start w : Int} {rs : List Read}
    (hl : IsLen len) (h : Hull w rs) (hw : fits len w start) :
    ∀ r ∈ rs, wrap (start + r.off) = start + r.off := by
  intro r hr
  have hsmall := h.small
  obtain ⟨a, b, c⟩ := h.inside r hr
  obtain ⟨h0, h1⟩ := hw
  obtain ⟨hl0, hl1⟩ := hl
  simp only [wrap]
  omega

theorem wrap_eq_of_dvd {a b : Int} (h : (18446744073709551616 : Int) ∣ a - b) : wrap a = wrap b := by
  simp only [wrap]; omega

theorem wrap_sub_self_dvd (a : Int) : (18446744073709551616 : Int) ∣ wrap a - a := by
  simp only [wrap]; omega

/-- `place_of` may collect constants through `+`: an inner wrap changes nothing. -/
theorem wrap_add_inner (a b : Int) : wrap (wrap a + b) = wrap (a + b) := by
  apply wrap_eq_of_dvd
  have := wrap_sub_self_dvd a
  omega

/-- `place_of` may collect constants through `*`. -/
theorem wrap_mul_inner (a m : Int) : wrap (wrap a * m) = wrap (a * m) := by
  apply wrap_eq_of_dvd
  rw [← Int.sub_mul]
  exact Int.dvd_mul_of_dvd_left (wrap_sub_self_dvd a)

/-- `(v * m + c) * k + d` is spelled `v * (m * k) + (c * k + d)`. -/
theorem place_is_affine (v m c k d : Int) :
    wrap (wrap (wrap (wrap (v * m) + c) * k) + d) = wrap (v * (m * k) + (c * k + d)) := by
  rw [wrap_add_inner, wrap_add_inner]
  have h : wrap (wrap (v * m + c) * k + d) = wrap ((v * m + c) * k + d) := by
    rw [← wrap_add_inner, wrap_mul_inner, wrap_add_inner]
  rw [h, Int.add_mul, Int.mul_assoc, Int.add_assoc]

#print axioms grouped_eq_stopsAt
#print axioms offset_is_exact
#print axioms place_is_affine

end AlmideEditBelt.ReadGroup
