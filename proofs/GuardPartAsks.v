(* Almide trust spine — four small statements about routines whose theorems
   are in GuardPartGrow.v and GuardPartCmp.v. Each closes something those
   theorems leave unsaid.

     p8_asks          the routine that adds an eight-byte value, growing:
                      the size it asks the allocator for is the length and
                      eight or more -- when the length is no more than the
                      capacity and that sum is below 2^32. (`push8_grown`
                      says what the new block holds; not that what was asked
                      for holds it.)
     rv_asks          the routine that makes room for `n` bytes, growing:
                      the size it asks for is the length and `n` or more --
                      when the length is no more than the capacity, `n` is
                      below 2^30 and the sum is below 2^32. Without the bound
                      on `n` it need not be: four times `n` is taken as 32
                      bits hold it.
     p8_grown_entry,  `push8_grown` and `resv_grown` say the new block holds
     rv_grown_entry   the elements as the ALLOCATOR's call left them. When
                      that call left the list's element bytes as they were,
                      they are the elements the list held on entry.
     cmp_val_ext      what the routine that orders two strings returns is
                      decided by the two length words and the bytes below
                      the shorter length: two memories that agree on those
                      give the same answer.

   NOT SAID: that the allocator answers a block of the size asked for, or
   leaves the list's bytes; that the length is no more than the capacity. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv GuardPartFuel GuardPartCmp
  GuardPartCopyRuns GuardPartGrow.
Import ListNotations.
Open Scope Z_scope.

(* ── twice the capacity, as the two routines compute it ── *)

Lemma s32_of : forall v, 0 <= v < M32 -> s32 v = if v <? H31 then v else v - M32.
Proof.
  intros v Hv. unfold s32. rewrite (Z.mod_small v M32) by lia.
  destruct (Z.ltb_spec v H31) as [H | H].
  - rewrite Z.mod_small by (unfold H31, M32 in *; lia). lia.
  - replace (v + H31) with (v - H31 + 1 * M32) by (unfold H31, M32; lia).
    rewrite Z.mod_add by (unfold M32; lia).
    rewrite Z.mod_small by (unfold H31, M32 in *; lia). unfold H31, M32. lia.
Qed.

(* Twice a capacity below 2^31; all ones for one that is not. *)
Lemma twice_is : forall cap, 0 <= cap < M32 ->
  u32 (if u32 (if s32 cap <? s32 0 then 1 else 0) =? 0 then shl32 cap 1 else 4294967295)
  = if cap <? H31 then 2 * cap else 4294967295.
Proof.
  intros cap Hc. rewrite (s32_of cap Hc). change (s32 0) with 0.
  destruct (Z.ltb_spec cap H31) as [H | H].
  - replace (cap <? 0) with false by (symmetry; apply Z.ltb_ge; lia).
    change (u32 0 =? 0) with true. cbv iota.
    unfold shl32. change (2 ^ (u32 1 mod 32)) with 2.
    assert (Uc : u32 cap = cap) by (unfold u32; apply Z.mod_small; exact Hc). rewrite Uc.
    unfold u32. rewrite Z.mod_mod by (unfold M32; lia).
    rewrite Z.mod_small by (unfold H31, M32 in *; lia). lia.
  - replace (cap - M32 <? 0) with true by (symmetry; apply Z.ltb_lt; lia).
    reflexivity.
Qed.

(* ── the sizes asked for ── *)

Theorem p8_asks : forall m l,
  p8_len m l <= p8_cap m l -> p8_len m l + 8 < M32 -> p8_len m l + 8 <= u32 (p8_newcap m l).
Proof.
  intros m l H1 H2.
  pose proof (word_range m (u32 l + 8)) as Rc. fold (p8_cap m l) in Rc.
  pose proof (word_range m (u32 l + 4)) as Rl. fold (p8_len m l) in Rl.
  pose proof (twice_is (p8_cap m l) Rc) as T. fold (p8_twice m l) in T.
  unfold p8_newcap, p8_small. change (u32 32) with 32. rewrite T.
  destruct (Z.ltb_spec (p8_cap m l) H31) as [H | H].
  - destruct (Z.ltb_spec (2 * p8_cap m l) 32) as [H3 | H3].
    + change (u32 32) with 32. lia.
    + rewrite T. replace (p8_cap m l <? H31) with true by (symmetry; apply Z.ltb_lt; exact H). lia.
  - change (4294967295 <? 32) with false. cbv iota. rewrite T.
    replace (p8_cap m l <? H31) with false by (symmetry; apply Z.ltb_ge; exact H). unfold M32 in H2. lia.
Qed.

Theorem rv_asks : forall m l n,
  rv_len m l <= rv_cap m l -> u32 n < 1073741824 -> rv_len m l + u32 n < M32 ->
  rv_len m l + u32 n <= u32 (rv_newcap m l n).
Proof.
  intros m l n H1 Hn H2.
  pose proof (word_range m (u32 l + 8)) as Rc. fold (rv_cap m l) in Rc.
  pose proof (word_range m (u32 l + 4)) as Rl. fold (rv_len m l) in Rl.
  pose proof (u32_range n) as Bn.
  pose proof (twice_is (rv_cap m l) Rc) as T. fold (rv_twice m l) in T.
  assert (E4 : u32 (shl32 n 2) = 4 * u32 n).
  { unfold shl32. change (2 ^ (u32 2 mod 32)) with 4. unfold u32 at 1.
    rewrite Z.mod_mod by (unfold M32; lia). rewrite Z.mod_small by (unfold M32; lia). lia. }
  unfold rv_newcap, rv_small. rewrite T, E4.
  destruct (Z.ltb_spec (rv_cap m l) H31) as [H | H].
  - destruct (Z.ltb_spec (2 * rv_cap m l) (4 * u32 n)) as [H3 | H3].
    + rewrite E4. lia.
    + rewrite T. replace (rv_cap m l <? H31) with true by (symmetry; apply Z.ltb_lt; exact H). lia.
  - replace (4294967295 <? 4 * u32 n) with false by (symmetry; apply Z.ltb_ge; lia).
    rewrite T. replace (rv_cap m l <? H31) with false by (symmetry; apply Z.ltb_ge; exact H).
    unfold M32 in H2. lia.
Qed.

(* ── the elements, as the list held them on entry ── *)

Theorem p8_grown_entry : forall m0 m1 l r len v M,
  p8_grown m1 l r len v M ->
  (forall i, 0 <= i < u32 len -> m1 (u32 l + 12 + i) = m0 (u32 l + 12 + i)) ->
  forall i, 0 <= i < u32 len -> mbyte M (u32 r + 12 + i) = mbyte m0 (u32 l + 12 + i).
Proof.
  intros m0 m1 l r len v M (Hc & _) Hk i Hi. rewrite (Hc i Hi). unfold mbyte. rewrite (Hk i Hi). reflexivity.
Qed.

Theorem rv_grown_entry : forall m0 m1 l r len M,
  rv_grown m1 l r len M ->
  (forall i, 0 <= i < u32 len -> m1 (u32 l + 12 + i) = m0 (u32 l + 12 + i)) ->
  forall i, 0 <= i < u32 len -> mbyte M (u32 r + 12 + i) = mbyte m0 (u32 l + 12 + i).
Proof.
  intros m0 m1 l r len M (Hc & _) Hk i Hi. rewrite (Hc i Hi). unfold mbyte. rewrite (Hk i Hi). reflexivity.
Qed.

(* ── what the order of two strings is decided by ── *)

Lemma scan_ext : forall m m' a b n j,
  (forall x, (j <= x < j + n)%nat -> same_at m a b x = same_at m' a b x) -> scan m a b n j = scan m' a b n j.
Proof.
  intros m m' a b. induction n as [|n IH]; intros j H; cbn [scan]; [reflexivity |].
  rewrite <- (H j ltac:(lia)).
  destruct (same_at m a b j); [apply IH; intros x Hx; apply H; lia | reflexivity].
Qed.

Theorem cmp_val_ext : forall m m' a b,
  slen m a = slen m' a -> slen m b = slen m' b ->
  (forall j, (j < cmp_n m a b)%nat ->
     sbyte m a (Z.of_nat j) = sbyte m' a (Z.of_nat j) /\ sbyte m b (Z.of_nat j) = sbyte m' b (Z.of_nat j)) ->
  cmp_val m a b = cmp_val m' a b.
Proof.
  intros m m' a b Ha Hb H.
  assert (En : cmp_n m' a b = cmp_n m a b) by (unfold cmp_n; rewrite Ha, Hb; reflexivity).
  assert (Es : forall x, (x < cmp_n m a b)%nat -> same_at m a b x = same_at m' a b x).
  { intros x Hx. unfold same_at. destruct (H x Hx) as [E1 E2]. rewrite E1, E2. reflexivity. }
  assert (Ed : cmp_d m' a b = cmp_d m a b).
  { unfold cmp_d. rewrite En. symmetry. apply scan_ext. intros x Hx. apply Es. lia. }
  unfold cmp_val. rewrite Ed, En, <- Ha, <- Hb.
  destruct (cmp_d m a b <? cmp_n m a b)%nat eqn:E; [| reflexivity].
  apply Nat.ltb_lt in E. destruct (H _ E) as [E1 E2]. rewrite E1, E2. reflexivity.
Qed.

Print Assumptions p8_asks.
Print Assumptions rv_asks.
Print Assumptions p8_grown_entry.
Print Assumptions rv_grown_entry.
Print Assumptions cmp_val_ext.
