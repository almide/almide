(* Almide trust spine — the hash of a string's bytes, with the engines'
   meaning of the two operations the reference run gives none.

   GuardPartSHash.v's `sh_val` is written with the 64-bit exclusive or (133)
   and the 64-bit shift right (136) as WHATEVER functions of two operands
   they are (`bo`). GuardWasmRefDiff.v writes what engines compute for the
   integer instructions outside the reference run's table (`bo_real`), and
   puts the run with them against engines. With those two meanings the value
   is `rval`:

     the number starts as the length; each round takes the next eight bytes
     `w` and makes it `(h xor w) * 2654435761` in 64 bits; when `r` bytes
     (one to eight) are left, the last word is the eight bytes that END
     where the string ends, divided by 2^(64 - 8 r) -- its top `r` bytes,
     the ones not yet taken; and what is returned is the low 32 bits of
     `((h / 2^32 xor h) * 2654435761) / 2^32`.

     sh_val_real        `sh_val bo_real` is `rval`.
     module_shash_real  so of a module's function that is the routine, run
                        with the engines' meanings: it has a run, every run
                        that did not stop for want of fuel is that run, and
                        it returns `rval`, memory as it was.

   This does not make the two meanings part of the reference run: the
   theorem of GuardPartSHash.v is about every pair of functions, and this is
   the one pair an engine has. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel GuardPartSHash GuardWasmRefDiff.
Import ListNotations.
Open Scope Z_scope.

Lemma bo_xor : forall a b, bo_real 133 a b = Z.lxor (u64 a) (u64 b).
Proof. reflexivity. Qed.

Lemma bo_shr : forall a b, bo_real 136 a b = u64 a / 2 ^ (u64 b mod 64).
Proof. reflexivity. Qed.

(* One word folded in. *)
Definition rmix (h w : Z) : Z := (u64 (Z.lxor (u64 h) (u64 w)) * u64 2654435761) mod M64.

Lemma sh_h_real : forall h w, sh_h bo_real h w = rmix h w.
Proof. intros h w. unfold sh_h, rmix. rewrite bo_xor. reflexivity. Qed.

Fixpoint rfold (k : nat) (m : Z -> Z) (s : Z) : Z :=
  match k with
  | 0%nat => u32 (sh_len m s)
  | S k' => rmix (rfold k' m s) (mle m 8 (u32 (sh_p s k') + 8))
  end.

Lemma sh_fold_real : forall k m s, sh_fold bo_real k m s = rfold k m s.
Proof.
  induction k as [|k IH]; intros m s; cbn [sh_fold rfold]; [reflexivity |].
  rewrite sh_h_real, IH. reflexivity.
Qed.

(* The shift of the last word: `-8 r` as 32 bits hold it, taken by the engine
   modulo 64, is 64 - 8 r bits. *)
Lemma tail_shift : forall r, 1 <= r <= 8 -> u64 (u32 ((r * u32 4294967288) mod M32)) mod 64 = 64 - 8 * r.
Proof.
  intros r H.
  assert (D : r = 1 \/ r = 2 \/ r = 3 \/ r = 4 \/ r = 5 \/ r = 6 \/ r = 7 \/ r = 8) by lia.
  repeat (destruct D as [-> | D]; [reflexivity |]). subst r. reflexivity.
Qed.

(* The last word: the eight bytes that end `r` bytes past `p + 8`, their top
   `r` bytes. *)
Definition rtail (m : Z -> Z) (p r h : Z) : Z :=
  rmix h (u64 (mle m 8 (u32 ((u32 p + r) mod M32) + 0)) / 2 ^ (64 - 8 * r)).

Lemma sh_tailr_real : forall m p r h, 1 <= r <= 8 -> sh_tailr bo_real m p r h = rtail m p r h.
Proof.
  intros m p r h H. unfold sh_tailr, rtail. rewrite sh_h_real, bo_shr, (tail_shift r H). reflexivity.
Qed.

(* The last mixing. *)
Definition rout (h : Z) : Z :=
  u64 (u64 ((u64 (Z.lxor (u64 (u64 h / 2 ^ 32)) (u64 h)) * u64 2654435761) mod M64) / 2 ^ 32) mod M32.

Lemma sh_out_real : forall h, sh_out bo_real h = rout h.
Proof. intros h. unfold sh_out, rout. rewrite !bo_shr, bo_xor. reflexivity. Qed.

Definition rval (m : Z -> Z) (s : Z) : Z :=
  rout (if sh_rem m s =? 0 then rfold (sh_rounds m s) m s
        else rtail m (sh_p s (sh_rounds m s)) (sh_rem m s) (rfold (sh_rounds m s) m s)).

Theorem sh_val_real : forall m s, sh_val bo_real m s = rval m s.
Proof.
  intros m s. unfold sh_val, rval. rewrite sh_out_real, sh_fold_real.
  destruct (sh_rem m s =? 0) eqn:E; [reflexivity |].
  rewrite sh_tailr_real; [reflexivity |].
  apply Z.eqb_neq in E. pose proof (rem_le m s). lia.
Qed.

Theorem module_shash_real : forall wasm f,
  module_shashes wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall O st,
    cstk st = [] ->
    (exists F tr s', run uo_real bo_real O F tree st = (tr, ONext s'))
    /\ forall fuel tr o, run uo_real bo_real O fuel tree st = (tr, o) -> o <> OFuel ->
         exists s', o = ONext s'
           /\ cstk s' = [rval (cmem st) (cloc st 0)]
           /\ cmem s' = cmem st /\ cglo s' = cglo st /\ cev s' = cev st.
Proof.
  intros wasm f H tree Ht O st Hs.
  destruct (module_shash_ends wasm f H tree Ht uo_real bo_real O st Hs) as [A B]. split; [exact A |].
  intros fuel tr o E Ho. destruct (B fuel tr o E Ho) as (s' & -> & Hv & R).
  exists s'. split; [reflexivity |]. rewrite <- sh_val_real. split; [exact Hv | exact R].
Qed.

Print Assumptions sh_val_real.
Print Assumptions module_shash_real.
