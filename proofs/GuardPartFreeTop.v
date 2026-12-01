(* Almide trust spine — the free routine keeps off the large list for a
   block of ANY of the thirteen size classes, the top one too.

   GuardFreeRun.v's `small_class` and `free_small_block` say so when the
   block's capacity word is at most 65520. The bound was narrower than the
   routine: it rounds the capacity word and twelve up to four, and a block of
   the top class (65536 bytes) has the capacity word 65524, which rounds to
   65536 -- the class the routine's count of leading zeros still names 12.
   So a table or a list in a block of the top class was outside every
   theorem that frees one. Here the same two statements with the bound the
   routine has:

     land_low2             `x & 0xFFFFFFFC` is `x` less its remainder by four.
     small_class_top       `i32.clz` the count of leading zeros and the
                           capacity word at most 65524: the routine's test
                           for "past the thirteen classes" answers no.
     free_small_block_top  so no run of the routine's tree from such a block
                           comes to the large list's branch.

   NOT SAID: a capacity word past 65524 (65525 rounds to 65540, class 13:
   the large list's path, which no theorem here follows). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun.
Import ListNotations.
Open Scope Z_scope.

Lemma land_low2 : forall x, 0 <= x < M32 -> Z.land x 4294967292 = x - x mod 4.
Proof.
  intros x Hx.
  assert (E0 : Z.land (Z.land x 4294967292) (Z.land x 3) = 0).
  { rewrite <- Z.land_assoc. rewrite (Z.land_comm x 3). rewrite (Z.land_assoc 4294967292 3 x).
    change (Z.land 4294967292 3) with 0. rewrite Z.land_0_l. apply Z.land_0_r. }
  assert (E1 : Z.land x 4294967292 + Z.land x 3 = x).
  { rewrite (Z.add_nocarry_lxor _ _ E0). rewrite (Z.lxor_lor _ _ E0). rewrite <- Z.land_lor_distr_r.
    change (Z.lor 4294967292 3) with (Z.ones 32). rewrite Z.land_ones by lia.
    apply Z.mod_small. change (2 ^ 32) with M32. exact Hx. }
  assert (E2 : Z.land x 3 = x mod 4).
  { change 3 with (Z.ones 2). rewrite Z.land_ones by lia. reflexivity. }
  lia.
Qed.

Lemma small_class_top : forall uo bo cap,
  clz_means uo ->
  0 <= cap <= 65524 ->
  (u32 (bsem bo BLtU32 (bsem bo BAnd32 (bsem bo BAdd32 cap 15) 4294967292) 16) =? 0) = true ->
  (u32 (bsem bo BGeU32
          (bsem bo BSub32 28
             (usem uo (UOther 103)
                (bsem bo BSub32 (bsem bo BAnd32 (bsem bo BAdd32 cap 15) 4294967292) 1)))
          13) =? 0) = true.
Proof.
  intros uo bo cap Hclz Hcap H16. cbn [bsem usem] in *.
  assert (Ha : u32 ((u32 cap + u32 15) mod M32) = cap + 15).
  { unfold u32, M32. rewrite (Z.mod_small cap) by lia. change (15 mod 4294967296) with 15.
    rewrite (Z.mod_small (cap + 15)) by lia. rewrite (Z.mod_small (cap + 15)) by lia. reflexivity. }
  rewrite Ha in *. change (u32 4294967292) with 4294967292 in *.
  set (T := Z.land (cap + 15) 4294967292) in *.
  assert (ET : T = (cap + 15) - (cap + 15) mod 4).
  { subst T. apply land_low2. unfold M32. lia. }
  pose proof (Z.mod_pos_bound (cap + 15) 4 ltac:(lia)) as Hm.
  pose proof (Z.div_mod (cap + 15) 4 ltac:(lia)) as Dm.
  assert (HT0 : 0 <= T) by lia.
  assert (HTle : T <= 65536).
  { pose proof (Z.div_le_mono (cap + 15) 65539 4 ltac:(lia) ltac:(lia)) as Hd.
    change (65539 / 4) with 16384 in Hd. lia. }
  assert (HT16 : 16 <= u32 T).
  { destruct (u32 T <? u32 16) eqn:E; [vm_compute in H16; discriminate H16 |].
    apply Z.ltb_ge in E. change (u32 16) with 16 in E. exact E. }
  assert (HuT : u32 T = T). { unfold u32, M32. apply Z.mod_small. lia. }
  rewrite HuT in *. change (u32 1) with 1. change (u32 28) with 28. change (u32 13) with 13.
  rewrite (Z.mod_small (T - 1)) by (unfold M32; lia).
  rewrite (Hclz (T - 1)) by (unfold M32; lia).
  assert (HL : 3 <= Z.log2 (T - 1) <= 15).
  { split.
    - replace 3 with (Z.log2 15) by reflexivity. apply Z.log2_le_mono. lia.
    - replace 15 with (Z.log2 65535) by reflexivity. apply Z.log2_le_mono. lia. }
  set (L := Z.log2 (T - 1)) in *.
  replace (u32 (31 - L)) with (31 - L) by (unfold u32, M32; rewrite Z.mod_small; lia).
  replace ((28 - (31 - L)) mod M32) with (L - 3) by (unfold M32; rewrite Z.mod_small; lia).
  replace (u32 (L - 3)) with (L - 3) by (unfold u32, M32; rewrite Z.mod_small; lia).
  replace (L - 3 <? 13) with true by (symmetry; apply Z.ltb_lt; lia).
  reflexivity.
Qed.

Theorem free_small_block_top : forall uo bo O fuel s tr o,
  clz_means uo ->
  mload (cmem s) 40 (u32 (cloc s 0) + 8) <= 65524 ->
  run uo bo O fuel free_tree s = (tr, o) ->
  forall y, ~ In (free_large, y) tr.
Proof.
  intros uo bo O fuel s tr o Hclz Hcap. revert tr o.
  change (NV uo bo O fuel free_tree s). unfold free_tree.
  pose proof (mload32_range (cmem s) (u32 (cloc s 0) + 8)) as Hr.
  do 10 nstep.
  nfuel.
  eapply NV_if_ret;
    [ cbn [cstk]; reflexivity | reflexivity | reflexivity
    | intros Hc1; unfold with_stk; cbn [cloc cstk cmem cglo cev] ].
  do 10 nstep.
  nfuel.
  eapply NV_if_not;
    [ cbn [cstk]; reflexivity
    | exact (small_class_top uo bo _ Hclz (conj (proj1 Hr) Hcap) Hc1)
    | reflexivity
    | unfold with_stk; cbn [cloc cstk cmem cglo cev] ].
  do 13 nstep.
  apply NV_nil.
Qed.

Print Assumptions land_low2.
Print Assumptions small_class_top.
Print Assumptions free_small_block_top.
