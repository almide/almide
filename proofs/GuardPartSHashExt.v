(* Almide trust spine — what the hash of a string's bytes is decided by.

   GuardPartSHashReal.v writes the number the routine returns, with the
   engines' meaning of its two 64-bit operations, as `rval m s`: a function
   of the memory. The routine reads eight bytes at a time; for the last
   word it reads the eight bytes that END at the string's end and shifts the
   bytes before the string's own away -- and when the string is shorter than
   eight bytes those are bytes of the string's header (its length and
   capacity words), not of its content. So that the number is a hash OF THE
   STRING is not said by `rval` being a function of the memory.

     top_bytes    the top `k` of eight bytes, read as one number and shifted
                  right by the other `8 - k` bytes, are the last `k` bytes
                  read as a number.
     rval_ext     two memories that hold the same length word for the
                  string at `s` and the same content bytes below that length
                  give the same `rval` -- whatever else they hold, the
                  string's other header words among it -- when the string
                  lies in the address space.

   NOT SAID: that different strings give different numbers, or anything of
   how the numbers spread; the meaning of the two operations (it is
   GuardWasmRefDiff.v's `bo_real`, put against engines by test). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartStrEq GuardPartRot GuardPartEval
  GuardPartBal GuardPartFuel GuardPartSHash GuardWasmRefDiff GuardPartSHashReal.
Import ListNotations.
Open Scope Z_scope.

Lemma mle_split : forall m j k a,
  mle m (j + k) a = mle m j a + 256 ^ Z.of_nat j * mle m k (a + Z.of_nat j).
Proof.
  intros m j. induction j as [|j IH]; intros k a.
  - cbn [Nat.add mle]. change (Z.of_nat 0) with 0. rewrite Z.add_0_r. change (256 ^ 0) with 1. lia.
  - cbn [Nat.add mle]. rewrite IH. rewrite Nat2Z.inj_succ. rewrite Z.pow_succ_r by lia.
    replace (a + 1 + Z.of_nat j) with (a + Z.succ (Z.of_nat j)) by lia. ring.
Qed.

Lemma top_bytes : forall m a (k : nat), (1 <= k <= 8)%nat ->
  u64 (mle m 8 a) / 2 ^ (64 - 8 * Z.of_nat k) = mle m k (a + 8 - Z.of_nat k).
Proof.
  intros m a k Hk.
  pose proof (mle_bound m 8 a) as B8. change (256 ^ Z.of_nat 8) with M64 in B8.
  assert (U : u64 (mle m 8 a) = mle m 8 a) by (unfold u64; apply Z.mod_small; exact B8).
  rewrite U.
  assert (E : 2 ^ (64 - 8 * Z.of_nat k) = 256 ^ Z.of_nat (8 - k)).
  { assert (D : (k = 1 \/ k = 2 \/ k = 3 \/ k = 4 \/ k = 5 \/ k = 6 \/ k = 7 \/ k = 8)%nat) by lia.
    repeat (destruct D as [-> | D]; [reflexivity |]). subst k. reflexivity. }
  rewrite E.
  assert (S8 : mle m 8 a = mle m (8 - k) a + 256 ^ Z.of_nat (8 - k) * mle m k (a + Z.of_nat (8 - k))).
  { rewrite <- mle_split. replace (8 - k + k)%nat with 8%nat by lia. reflexivity. }
  rewrite S8.
  pose proof (mle_bound m (8 - k) a) as Bl.
  assert (P : 0 < 256 ^ Z.of_nat (8 - k)) by (apply Z.pow_pos_nonneg; lia).
  rewrite (Z.mul_comm (256 ^ Z.of_nat (8 - k))). rewrite Z.div_add by lia.
  rewrite Z.div_small by exact Bl.
  rewrite Nat2Z.inj_sub by lia. change (Z.of_nat 8) with 8.
  replace (a + (8 - Z.of_nat k)) with (a + 8 - Z.of_nat k) by lia. lia.
Qed.

Section Ext.

Variable m m' : Z -> Z.
Variable s : Z.
Hypothesis Hfit : u32 s + 12 + u32 (sh_len m s) <= M32.
Hypothesis Hlen : sh_len m s = sh_len m' s.
Hypothesis Hbytes : forall x, u32 s + 12 <= x < u32 s + 12 + u32 (sh_len m s) -> m x = m' x.

Lemma rounds_same : sh_rounds m' s = sh_rounds m s.
Proof using Hlen. unfold sh_rounds. rewrite Hlen. reflexivity. Qed.

Lemma rem_same : sh_rem m' s = sh_rem m s.
Proof using Hlen. unfold sh_rem. rewrite rounds_same, Hlen. reflexivity. Qed.

(* Where a round stands, when it is one of the string's. *)
Lemma round_at : forall k : nat, (k <= sh_rounds m s)%nat ->
  u32 (sh_p s k) = u32 s + 4 + 8 * Z.of_nat k
  /\ (1 <= u32 (sh_len m s) -> 8 * Z.of_nat k <= u32 (sh_len m s) - 1).
Proof using Hfit.
  intros k Hk. pose proof (u32_lt s) as Bs. pose proof (u32_lt (sh_len m s)) as Bl.
  destruct (Z.eq_dec (u32 (sh_len m s)) 0) as [E | E].
  - rewrite (rounds_none m s E) in Hk. assert (k = 0%nat) by lia. subst k.
    split; [| lia]. unfold sh_p. rewrite u32_mod. change (Z.of_nat 0) with 0. apply Z.mod_small. lia.
  - pose proof (rounds_some m s ltac:(lia)) as R.
    assert (K : 8 * Z.of_nat k <= u32 (sh_len m s) - 1) by lia.
    split; [| intros _; exact K]. unfold sh_p. rewrite u32_mod. apply Z.mod_small. lia.
Qed.

Lemma rfold_same : forall k : nat, (k <= sh_rounds m s)%nat -> rfold k m' s = rfold k m s.
Proof using Hfit Hlen Hbytes.
  induction k as [|k IH]; intros Hk; cbn [rfold]; [rewrite Hlen; reflexivity |].
  rewrite (IH ltac:(lia)). f_equal.
  destruct (round_at k ltac:(lia)) as [Ek _]. destruct (round_at (S k) Hk) as [_ Bk].
  rewrite Ek. symmetry. apply mle_ext. intros x Hx. change (Z.of_nat 8) with 8 in Hx.
  apply Hbytes.
  pose proof (u32_lt (sh_len m s)) as Bl.
  assert (L1 : 1 <= u32 (sh_len m s)).
  { destruct (Z.eq_dec (u32 (sh_len m s)) 0) as [E | E]; [| lia].
    rewrite (rounds_none m s E) in Hk. lia. }
  specialize (Bk L1). rewrite Nat2Z.inj_succ in Bk. lia.
Qed.

Theorem rval_ext : rval m' s = rval m s.
Proof using Hfit Hlen Hbytes.
  unfold rval. rewrite rounds_same, rem_same. rewrite (rfold_same (sh_rounds m s) (Nat.le_refl _)).
  destruct (sh_rem m s =? 0) eqn:E0; [reflexivity |].
  apply Z.eqb_neq in E0. pose proof (rem_le m s) as Br.
  f_equal. unfold rtail. f_equal.
  set (K := sh_rounds m s) in *. set (r := sh_rem m s) in *.
  pose proof (u32_lt s) as Bs. pose proof (u32_lt (sh_len m s)) as Bl.
  destruct (round_at K (Nat.le_refl _)) as [EK _].
  assert (Er : r = u32 (sh_len m s) - 8 * Z.of_nat K) by reflexivity.
  assert (Ea : u32 ((u32 (sh_p s K) + r) mod M32) + 0 = u32 s + 4 + u32 (sh_len m s)).
  { rewrite u32_mod, EK, Z.add_0_r. rewrite Z.mod_small by lia. lia. }
  rewrite Ea.
  assert (Hk : (1 <= Z.to_nat r <= 8)%nat) by lia.
  assert (Zr : Z.of_nat (Z.to_nat r) = r) by (apply Z2Nat.id; lia).
  replace (64 - 8 * r) with (64 - 8 * Z.of_nat (Z.to_nat r)) by (rewrite Zr; reflexivity).
  rewrite !(top_bytes _ _ (Z.to_nat r) Hk). rewrite Zr.
  symmetry. apply mle_ext. intros x Hx. rewrite Zr in Hx. apply Hbytes. lia.
Qed.

End Ext.

Print Assumptions rval_ext.
