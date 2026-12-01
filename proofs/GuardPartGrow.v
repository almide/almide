(* Almide trust spine — a list that is out of room: the elements are in the
   new block.

   GuardPartPush8.v (adding an eight-byte value) and GuardPartResv.v (making
   room) say of a list that is out of room which calls are made, on what, in
   what memory -- with each call answering anything. Here the call of the
   COPYING routine is followed into that routine's own run
   (GuardCalleeExec.v's `exec_r`; GuardPartCopyRuns.v's `copy_ends_on`), so
   that the memory after it is no longer whatever the call answered:

     call_copy      a call of the copying routine, in an execution that
                    follows its calls, with the two ranges in the address
                    space and apart, leaves the destination's bytes the
                    source's and every other byte as it was.
     push8_grown    out of room, the memory the routine hands on when it
                    gives the old block up holds, in the block the allocator
                    answered: from +12 the old block's elements, after them
                    the eight bytes of the value, at +4 the length eight
                    more -- and every other byte is as the allocator left it.
     resv_grown     the same of the routine that makes room: the elements,
                    and the length at +4.

   PREMISES, about the block `r` the allocator answered: with its header and
   the room asked for it lies in the address space, and its elements do not
   overlap the old block's. (That the allocator answers such a block is not
   said here -- GuardPartConcat.v has the same premise.)

   NOT SAID: what the allocator's call left of the OLD block (the elements
   copied are the old block's as the memory stood AFTER that call); what the
   call that gives the old block up does; that `l` is a list. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartBalExec GuardPartPush8 GuardPartResv GuardPartFuel GuardPartCopyRuns.
Import ListNotations.
Open Scope Z_scope.

(* ── the state at a call, without the globals ── *)

Lemma calls_at_one3 : forall tr q st M k,
  map cstk (calls_at tr q) = [st] -> map cmem (calls_at tr q) = [M] -> map cev (calls_at tr q) = [k] ->
  exists y, In (q, y) tr /\ cstk y = st /\ cmem y = M /\ cev y = k.
Proof.
  intros tr q st M k H1 H2 H4. pose proof (calls_at_in tr q) as Hin.
  destruct (calls_at tr q) as [|y [|z r]]; try discriminate H1.
  cbn [map] in H1, H2, H4. injection H1 as H1. injection H2 as H2. injection H4 as H4.
  exists y. split; [apply Hin; left; reflexivity | repeat split; assumption].
Qed.

(* ── the numbers ── *)

Lemma u32_range : forall x, 0 <= u32 x < M32.
Proof. intros x. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

Lemma add32_small : forall x k, 0 <= k -> u32 x + k < M32 -> u32 (add32 x k) = u32 x + k.
Proof.
  intros x k Hk H. pose proof (u32_range x) as B. unfold add32.
  assert (Ek : u32 k = k) by (unfold u32; apply Z.mod_small; lia).
  rewrite Ek. unfold u32 at 1. rewrite Z.mod_mod by (unfold M32; lia). apply Z.mod_small. lia.
Qed.

Lemma add32_two : forall x y, u32 x + u32 y < M32 -> u32 (add32 x y) = u32 x + u32 y.
Proof.
  intros x y H. pose proof (u32_range x) as B. pose proof (u32_range y) as By. unfold add32.
  unfold u32 at 1. rewrite Z.mod_mod by (unfold M32; lia). apply Z.mod_small. lia.
Qed.

(* ── what the new block holds ── *)

(* After adding a value: the elements, the value's eight bytes (low byte
   first), the length; every other byte as in `m1`. *)
Definition p8_grown (m1 : Z -> Z) (l r len v : Z) (M : Z -> Z) : Prop :=
  (forall i, 0 <= i < u32 len -> mbyte M (u32 r + 12 + i) = mbyte m1 (u32 l + 12 + i))
  /\ (forall j, 0 <= j < 8 -> mbyte M (u32 r + 12 + u32 len + j) = (v / 256 ^ j) mod 256)
  /\ word M (u32 r + 4) = (u32 len + 8) mod M32
  /\ (forall a, ~ (u32 r + 12 <= a < u32 r + 12 + u32 len + 8) -> ~ (u32 r + 4 <= a < u32 r + 8) -> M a = m1 a).

(* After making room: the elements, the length; every other byte as in `m1`. *)
Definition rv_grown (m1 : Z -> Z) (l r len : Z) (M : Z -> Z) : Prop :=
  (forall i, 0 <= i < u32 len -> mbyte M (u32 r + 12 + i) = mbyte m1 (u32 l + 12 + i))
  /\ word M (u32 r + 4) = u32 len
  /\ (forall a, ~ (u32 r + 12 <= a < u32 r + 12 + u32 len) -> ~ (u32 r + 4 <= a < u32 r + 8) -> M a = m1 a).

Lemma p8_put_grown : forall m1 m2 l r len v,
  u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 ->
  good m1 (u32 (add32 r 12)) (u32 (add32 l 12)) (u32 len) m2 ->
  p8_grown m1 l r len v (p8_put m2 r len v).
Proof.
  intros m1 m2 l r len v Hfit Hsrc [Hc Ho].
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  rewrite (add32_small r 12 ltac:(lia) ltac:(lia)) in Hc, Ho.
  rewrite (add32_small l 12 ltac:(lia) ltac:(lia)) in Hc.
  unfold p8_grown, p8_put. rewrite (add32_two r len ltac:(lia)).
  split; [| split; [| split]].
  - intros i Hi. rewrite mbyte_mstore_other by lia. rewrite mbyte_mstore_other by lia. exact (Hc i Hi).
  - intros j Hj. rewrite mbyte_mstore_other by lia. unfold mbyte, mstore.
    replace ((u32 r + u32 len + 12 <=? u32 r + 12 + u32 len + j) && (u32 r + 12 + u32 len + j <? u32 r + u32 len + 12 + 8))
      with true by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
    replace (u32 r + 12 + u32 len + j - (u32 r + u32 len + 12)) with j by lia.
    rewrite Z.mod_mod by lia. reflexivity.
  - unfold word. rewrite word_at. unfold add32. change (u32 8) with 8.
    rewrite Z.mod_mod by (unfold M32; lia). reflexivity.
  - intros a H1 H2. rewrite stored_out by lia. rewrite stored_out by lia. apply Ho. lia.
Qed.

Lemma rv_put_grown : forall m1 m2 l r len,
  u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 ->
  good m1 (u32 (add32 r 12)) (u32 (add32 l 12)) (u32 len) m2 ->
  rv_grown m1 l r len (mstore m2 4 (u32 r + 4) len).
Proof.
  intros m1 m2 l r len Hfit Hsrc [Hc Ho].
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  destruct (Z.eq_dec (u32 len) 0) as [E0 | E0].
  - (* no element: the copy changed nothing, wherever the block starts *)
    unfold rv_grown. split; [| split].
    + intros i Hi. lia.
    + unfold word. rewrite word_at. reflexivity.
    + intros a H1 H2. rewrite stored_out by lia. apply Ho. lia.
  - rewrite (add32_small r 12 ltac:(lia) ltac:(lia)) in Hc, Ho.
    rewrite (add32_small l 12 ltac:(lia) ltac:(lia)) in Hc.
    unfold rv_grown. split; [| split].
    + intros i Hi. rewrite mbyte_mstore_other by lia. exact (Hc i Hi).
    + unfold word. rewrite word_at. reflexivity.
    + intros a H1 H2. rewrite stored_out by lia. apply Ho. lia.
Qed.

Lemma push8_calls : forall al cp dc,
  calls (push8_tree al cp dc) = [(77%nat, al, 1%nat, 1%nat); (93%nat, cp, 3%nat, 0%nat); (117%nat, dc, 1%nat, 0%nat)].
Proof. reflexivity. Qed.

Lemma resv_calls : forall al cp ex dc g,
  calls (resv_tree al cp ex dc g)
  = [(63%nat, al, 1%nat, 1%nat); (79%nat, cp, 3%nat, 0%nat); (106%nat, ex, 1%nat, 0%nat); (112%nat, dc, 1%nat, 0%nat)].
Proof. reflexivity. Qed.

Section Grown.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* A call of the copying routine, in an execution that follows its calls, on
   the stack `n :: s0 :: d0 :: _` (the count on top, the source, the
   destination): what the call leaves is what the routine's theorem says of
   the memory the call was come to. *)
Lemma call_copy : forall d Or c y n s0 d0 rest,
  trees c = Some copy_tree -> 0 <= c ->
  cstk y = n :: s0 :: d0 :: rest ->
  u32 d0 + u32 n <= M32 -> u32 s0 + u32 n < M32 ->
  (u32 d0 + u32 n <= u32 s0 \/ u32 s0 + u32 n <= u32 d0) ->
  ((3 <= length (cstk y))%nat
   /\ ((0 <= c
        /\ exists O' fuel' s' tr' o' sf,
             exec_r uo bo trees tbl (S d) c O' fuel' s' tr' o'
             /\ entered 3 y s' /\ outst o' sf /\ handed_back Or 0 y sf)
       \/ (c < 0
           /\ exists t0 O' fuel' s' tr' o' sf,
                In t0 tbl /\ exec_r uo bo trees tbl (S d) t0 O' fuel' s' tr' o'
                /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
       \/ (0 <= c /\ trees c = None /\ oglo Or (cev y) = cglo y))) ->
  good (cmem y) (u32 d0) (u32 s0) (u32 n) (omem Or (cev y)) /\ oglo Or (cev y) = cglo y.
Proof.
  intros d Or c y n s0 d0 rest Hc Hc0 Hy Hd Hs Hap [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s' & tr' & o' & sf & He & Hent & Hsf & Hback).
    cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & _). rewrite Hc in Ht. injection Ht as <-.
    destruct Hent as (Em & Eg & El). destruct Hback as (Bm & Bg & _).
    pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
    pose proof (El 2%nat ltac:(lia)) as L2.
    rewrite Hy in L0, L1, L2. cbn [nth Nat.sub] in L0, L1, L2.
    change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1. change (Z.of_nat 2) with 2 in L2.
    assert (Ho : o' <> OFuel) by (intros ->; exact Hsf).
    destruct (copy_ends_on uo bo O' fuel' s' tr' o' Hrun Ho
                ltac:(rewrite L0, L2; exact Hd) ltac:(rewrite L1, L2; exact Hs)
                ltac:(rewrite L0, L1, L2; exact Hap)) as (s1 & -> & _ & Rg & _ & Rm).
    cbn [outst] in Hsf. subst sf. rewrite L0, L1, L2, Em in Rm.
    split; [rewrite Bm; exact Rm | rewrite Bg, Rg; exact Eg].
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hc in Hn. discriminate Hn.
Qed.

(* Adding a value to a list that is out of room, in an execution that
   follows the call of the copying routine: the memory the routine hands on
   at its last call (`push8_post`: the one at 117) holds the grown list in
   the allocator's block. *)
Theorem push8_grown : forall f al cp dc d Or fuel s tr o,
  trees f = Some (push8_tree al cp dc) -> trees cp = Some copy_tree -> 0 <= cp ->
  exec_r uo bo trees tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  let l := cloc s 0 in
  let len := p8_len (cmem s) l in
  let r := oval Or (cev s) 0%nat in
  p8_full (cmem s) l = true ->
  u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 ->
  (u32 r + 12 + u32 len <= u32 l + 12 \/ u32 l + 12 + u32 len <= u32 r + 12) ->
  map cmem (calls_at tr 117) = [p8_put (omem Or (S (cev s))) r len (cloc s 1)]
  /\ p8_grown (omem Or (cev s)) l r len (cloc s 1) (p8_put (omem Or (S (cev s))) r len (cloc s 1))
  /\ o = ONext s' /\ cstk s' = [r].
Proof.
  intros f al cp dc d Or fuel s tr o Hf Hcp Hcp0 He Hs s' Hs' l len r Hfull Hfit Hsrc Hap.
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & Hcalls). rewrite Hf in Ht. injection Ht as <-.
  pose proof (push8_ends uo bo Or al cp dc fuel s tr o Hrun Hs s' Hs') as P.
  unfold push8_post in P. cbv zeta in P. fold l in P. rewrite Hfull in P. fold len r in P.
  destruct P as (_ & _ & _ & S2 & M2 & E2 & _ & M3 & _ & Ho & Hst & _).
  destruct (calls_at_one3 tr 93 _ _ _ S2 M2 E2) as (y & Iy & Ys & Ym & Ye).
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  destruct (call_copy d Or cp y _ _ _ [] Hcp Hcp0 Ys
              ltac:(rewrite (add32_small r 12) by lia; lia)
              ltac:(rewrite (add32_small l 12) by lia; lia)
              ltac:(rewrite (add32_small r 12), (add32_small l 12) by lia; lia)
              (Hcalls 93%nat cp 3%nat 0%nat y ltac:(rewrite push8_calls; cbn [In]; tauto) Iy)) as (G & _).
  rewrite Ym, Ye in G.
  split; [exact M3 |]. split; [exact (p8_put_grown _ _ l r len _ Hfit Hsrc G) |]. split; assumption.
Qed.

(* Making room in a list that has none, in an execution that follows the
   call of the copying routine: the memory after the length is written
   (`resv_post`'s `M2`: the one handed on at the next call, whichever it is)
   holds the list in the allocator's block. *)
Theorem resv_grown : forall f al cp ex dc g d Or fuel s tr o,
  trees f = Some (resv_tree al cp ex dc g) -> trees cp = Some copy_tree -> 0 <= cp ->
  exec_r uo bo trees tbl (S (S d)) f Or fuel s tr o -> cstk s = [] -> o <> OFuel ->
  let l := cloc s 0 in
  let len := rv_len (cmem s) l in
  let r := oval Or (cev s) 0%nat in
  rv_short (cmem s) l (cloc s 1) = true ->
  u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 ->
  (u32 r + 12 + u32 len <= u32 l + 12 \/ u32 l + 12 + u32 len <= u32 r + 12) ->
  rv_grown (omem Or (cev s)) l r len (mstore (omem Or (S (cev s))) 4 (u32 r + 4) len).
Proof.
  intros f al cp ex dc g d Or fuel s tr o Hf Hcp Hcp0 He Hs Ho l len r Hshort Hfit Hsrc Hap.
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & Hcalls). rewrite Hf in Ht. injection Ht as <-.
  pose proof (resv_ends uo bo Or al cp ex dc g fuel s tr o Hrun Hs Ho) as P.
  unfold resv_post in P. cbv zeta in P. fold l in P. rewrite Hshort in P. fold len r in P.
  destruct P as (_ & _ & _ & S2 & M2 & E2 & _).
  destruct (calls_at_one3 tr 79 _ _ _ S2 M2 E2) as (y & Iy & Ys & Ym & Ye).
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  destruct (Z.eq_dec (u32 len) 0) as [E0 | E0].
  - (* no element: nothing to copy; the copying routine is still followed *)
    destruct (call_copy d Or cp y _ _ _ [] Hcp Hcp0 Ys
                ltac:(pose proof (u32_range (add32 r 12)); lia)
                ltac:(pose proof (u32_range (add32 l 12)); lia)
                ltac:(lia)
                (Hcalls 79%nat cp 3%nat 0%nat y ltac:(rewrite resv_calls; cbn [In]; tauto) Iy)) as (G & _).
    rewrite Ym, Ye in G. exact (rv_put_grown _ _ l r len Hfit Hsrc G).
  - destruct (call_copy d Or cp y _ _ _ [] Hcp Hcp0 Ys
                ltac:(rewrite (add32_small r 12) by lia; lia)
                ltac:(rewrite (add32_small l 12) by lia; lia)
                ltac:(rewrite (add32_small r 12), (add32_small l 12) by lia; lia)
                (Hcalls 79%nat cp 3%nat 0%nat y ltac:(rewrite resv_calls; cbn [In]; tauto) Iy)) as (G & _).
    rewrite Ym, Ye in G. exact (rv_put_grown _ _ l r len Hfit Hsrc G).
Qed.

End Grown.

Print Assumptions push8_grown.
Print Assumptions resv_grown.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Of a function the list `push8s_all` answers `true` for (its tree is the
   routine's, the function it has copy the elements is the copying routine,
   and both indices are direct calls'): in an execution of the module -- its
   trees the ones the kernel reads from its bytes -- that follows calls two
   deep. *)
Theorem push8s_all_grown : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_all wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let l := cloc s 0 in
    let len := p8_len (cmem s) l in
    let r := oval Or (cev s) 0%nat in
    p8_full (cmem s) l = true ->
    u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 ->
    (u32 r + 12 + u32 len <= u32 l + 12 \/ u32 l + 12 + u32 len <= u32 r + 12) ->
    map cmem (calls_at tr 117) = [p8_put (omem Or (S (cev s))) r len (cloc s 1)]
    /\ p8_grown (omem Or (cev s)) l r len (cloc s 1) (p8_put (omem Or (S (cev s))) r len (cloc s 1))
    /\ o = ONext s' /\ cstk s' = [r].
Proof.
  intros wasm cs f al cp dc H uo bo tbl d Or fuel s tr o He Hs s' Hs'.
  unfold push8s_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[f' al'] cp'] dc'] & E & _).
  injection E as -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (tab_at wasm f _ E1) as [_ T1]. destruct (tab_at wasm cp _ E2) as [Hc0 T2].
  exact (push8_grown uo bo (tab (module_trees wasm)) tbl f al cp dc d Or fuel s tr o T1 T2 Hc0 He Hs s' Hs').
Qed.

Theorem resvs_all_grown : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_all wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel s tr o -> cstk s = [] -> o <> OFuel ->
    let l := cloc s 0 in
    let len := rv_len (cmem s) l in
    let r := oval Or (cev s) 0%nat in
    rv_short (cmem s) l (cloc s 1) = true ->
    u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 ->
    (u32 r + 12 + u32 len <= u32 l + 12 \/ u32 l + 12 + u32 len <= u32 r + 12) ->
    rv_grown (omem Or (cev s)) l r len (mstore (omem Or (S (cev s))) 4 (u32 r + 4) len).
Proof.
  intros wasm cs f al cp ex dc g H uo bo tbl d Or fuel s tr o He Hs Ho.
  unfold resvs_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
  injection E as -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (tab_at wasm f _ E1) as [_ T1]. destruct (tab_at wasm cp _ E2) as [Hc0 T2].
  exact (resv_grown uo bo (tab (module_trees wasm)) tbl f al cp ex dc g d Or fuel s tr o T1 T2 Hc0 He Hs Ho).
Qed.

Print Assumptions push8s_all_grown.
Print Assumptions resvs_all_grown.
