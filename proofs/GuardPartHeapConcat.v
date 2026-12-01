(* Almide trust spine — the routine that joins two strings, on a heap in the
   invariant: the module's own execution is there, the string it answers is
   a live block of its own, and the heap is left in the invariant.

   GuardPartStrictConcat.v's `module_concat_runs` takes as premises that the
   allocator's run from its frame is a quiet one and that the block it
   answers lies apart from the two strings, in the address space. Here each
   of the two strings is `readable` on a heap in GuardPartHeap.v's invariant
   -- a live block that holds its length, OR BYTES UNDER THE HEAP'S BASE (a
   static string of the module's data, at or above address 100) -- and
   those premises come from the invariant:

     readable, readable_at
                        the two kinds of string, and what either gives: it
                        lies at or above 100, ends at or under the frontier,
                        and a block apart from every live block and at or
                        above the base lies apart from it.

     concat_glo         every run of the routine's tree that ends in a state
                        ends with the globals its one call left (after the
                        call it comes to no call and no `global.set`:
                        GuardPartGloKept.v).
     module_concat_heap of a module's function the kernel's list answers
                        `true` for: with fuel enough the module's own
                        execution ends with the block the allocator
                        answered -- the first string's bytes and then the
                        second's in it, a live block of a class that holds
                        them, apart from every block that was live -- no
                        byte of a block that was live changed, the heap
                        in the invariant with the block live, and the
                        block's length word the two lengths together. (That
                        the two lengths together do not wrap is no premise:
                        the size asked would then be all ones, which the
                        premise "the size has a class" refuses.)

   Each theorem names the frontier's global as the first one the allocator's
   tree reads (so two of them speak of one global: GuardPartHeapSeq.v),
   bounds the answered block's class from above (its block is at most twice
   the size asked and fifteen), and carries the live blocks' counts
   (GuardPartHeapCount.v): at least one before, at least one after, the
   answered block's count one.

   Each theorem also says what the run leaves UNDER the heap's base: no byte
   there is written but the thirteen heads (addresses 48 to 99) -- so the
   module's data, and the word at address 12 where the list of the blocks
   past the thirteen classes starts, are as they were.

   NOT SAID: the path that grows memory is followed under a premise on the
   environment's answers (`al_room`, GuardPartHeapAlloc.v: the growing of
   memory does not fail and hands back the memory it was come to with), and
   not otherwise; two strings whose joined length
   has no size class (past 65524 bytes). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartPutFullRuns
  GuardPartGrowRuns GuardPartConcat GuardPartConcatHeap GuardPartConcatRuns GuardPartModExec GuardPartModBack
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictFull GuardPartStrictConcat GuardPartGloKept
  GuardPartHeap GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapNew.
Import ListNotations.
Open Scope Z_scope.

Lemma concat_glo : forall uo bo O c f s tr o,
  run uo bo O f (concat_tree c) s = (tr, o) -> cstk s = [] ->
  forall s', outst o s' -> cglo s' = oglo O (cev s).
Proof.
  intros uo bo O c f [loc stk mem glo ev] tr o E Hs s' Hs'. cbn [cstk] in Hs. subst stk. cbn [cev].
  unfold concat_tree in E.
  destruct (seg_end uo bo O GuardPartConcat.segH _ f _ tr o E) as [[-> | ->] | (sH & fH & tH & Hp & E1)];
    try (destruct Hs').
  rewrite GuardPartConcat.segH_steps in Hp. injection Hp as <-.
  destruct fH as [|fH]; [cbn [run] in E1; injection E1 as _ <-; destruct Hs' |].
  apply GuardPartConcat.run_call in E1. destruct E1 as (t1 & E1).
  pose proof (fun Hq => glo_kept uo bo O fH _ _ t1 o Hq E1 s' Hs') as K. exact (K eq_refl).
Qed.

(* A string the routine may be given: a live block that holds its length,
   or bytes UNDER the heap's base (the module's static data). *)
Definition readable (B : Z) (L : blk -> Prop) (m : Z -> Z) (l : Z) : Prop :=
  (exists c, L (u32 l, c) /\ 12 + word m (u32 l + 4) <= bsz c)
  \/ (100 <= u32 l /\ u32 l + 12 + word m (u32 l + 4) <= B).

Lemma readable_at : forall B L F m p l, heap_inv B L F m p -> readable B L m l ->
  100 <= u32 l /\ u32 l + 12 + word m (u32 l + 4) <= p
  /\ forall r c, (forall b, L b -> off (r, c) b) -> B <= r ->
       r + bsz c <= u32 l \/ u32 l + 12 + word m (u32 l + 4) <= r.
Proof.
  intros B L F m p l (HB & Hp1 & _ & Hib & _) [(c0 & Hl & Hfit) | [H100 Hend]].
  - destruct (Hib (u32 l, c0) (or_introl Hl)) as (_ & Bl & El). unfold bend in El. cbn [fst snd] in Bl, El.
    split; [lia |]. split; [lia |].
    intros r c Hoff _. pose proof (Hoff _ Hl) as O. unfold off, bend in O. cbn [fst snd] in O. lia.
  - split; [exact H100 |]. split; [lia |]. intros r c _ Hr. right. lia.
Qed.

Theorem module_concat_heap : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  exists ta gl, tab (module_trees wasm) c = Some ta /\ first_gget ta = Some gl /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F path loc mem glo ev,
    heap_inv B L F mem (u32 (glo gl)) ->
    readable B L mem (loc 0) -> readable B L mem (loc 1) ->
    al_over (asked loc mem) = false -> al_classed uo (al_sz (asked loc mem)) = true ->
    (al_head uo mem (al_sz (asked loc mem)) = 0 ->
       al_wrap uo (glo gl) (al_sz (asked loc mem)) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (asked loc mem))) ->
    exists c2 r0 tr s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r0]
      /\ (forall i, 0 <= i < u32 (len_a loc mem) ->
            mbyte (cmem s') (u32 r0 + 12 + i) = mbyte mem (u32 (loc 0) + 12 + i))
      /\ (forall i, 0 <= i < u32 (len_b loc mem) ->
            mbyte (cmem s') (u32 r0 + 12 + u32 (len_a loc mem) + i) = mbyte mem (u32 (loc 1) + 12 + i))
      /\ 0 <= c2 < 13 /\ 12 + u32 (len_a loc mem) + u32 (len_b loc mem) <= bsz c2
      /\ bsz c2 <= 2 * (u32 (len_a loc mem) + u32 (len_b loc mem) + 15)
      /\ heap_inv B (fun x => x = (u32 r0, c2) \/ L x) F' (cmem s') (u32 (cglo s' gl))
      /\ (forall b0, L b0 -> off (u32 r0, c2) b0)
      /\ (forall b0 y, L b0 -> fst b0 <= y < bend b0 -> cmem s' y = mem y)
      /\ (counted L mem -> counted (fun x => x = (u32 r0, c2) \/ L x) (cmem s'))
      /\ word (cmem s') (u32 r0 + 4) = u32 (len_a loc mem) + u32 (len_b loc mem)
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm fs f c H.
  destruct (concats_heap_strict wasm fs f c H) as (ta & Ta & Runs).
  destruct (concats_heap_joined wasm fs f c H) as (ta' & Ta' & Joined).
  rewrite Ta in Ta'. injection Ta' as <-.
  pose proof H as H0. unfold concats_heap in H0.
  apply in_map_iff in H0. destruct H0 as ([f' c'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  assert (T1 : tab (module_trees wasm) f = Some (concat_tree c)).
  { unfold concats_all in E1. cbv zeta in E1. cbn [map fst snd one_b] in E1.
    destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E1].
    apply tree_eqb_eq in E1. subst t. reflexivity. }
  destruct (alloc_heap_run wasm c E2) as (ta' & gl & Ta' & Hgl & Hrun).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo tbl Env Tgt Hclz B L F path loc mem glo ev Inv Ra Rb Hov Hcl Hrm.
  pose proof (u32_in (len_a loc mem)) as Rla. pose proof (u32_in (len_b loc mem)) as Rlb.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & _).
  assert (Ua : word mem (u32 (loc 0) + 4) = u32 (len_a loc mem))
    by (symmetry; exact (word_u32 mem (u32 (loc 0) + 4))).
  assert (Ub : word mem (u32 (loc 1) + 4) = u32 (len_b loc mem))
    by (symmetry; exact (word_u32 mem (u32 (loc 1) + 4))).
  destruct (readable_at B L F mem _ (loc 0) Inv Ra) as (Ha100 & Hap & Hda).
  destruct (readable_at B L F mem _ (loc 1) Inv Rb) as (Hb100 & Hbp & Hdb).
  rewrite Ua in Hap, Hda. rewrite Ub in Hbp, Hdb.
  (* the two lengths together do not wrap: the size asked would be all ones, past every class *)
  assert (Hsum : u32 (len_a loc mem) + u32 (len_b loc mem) < M32).
  { destruct (Z.ltb_spec (u32 (len_a loc mem) + u32 (len_b loc mem)) M32) as [Hlt | Hge]; [exact Hlt | exfalso].
    assert (Et : (u32 (len_a loc mem) + u32 (len_b loc mem)) mod M32
                 = u32 (len_a loc mem) + u32 (len_b loc mem) - M32).
    { symmetry. apply (Z.mod_unique_pos _ M32 1); lia. }
    assert (E : asked loc mem = 4294967295).
    { unfold asked. cbv zeta. rewrite Et.
      rewrite (u32_id (u32 (len_a loc mem) + u32 (len_b loc mem) - M32)) by lia.
      replace (u32 (len_a loc mem) + u32 (len_b loc mem) - M32 <? u32 (len_a loc mem)) with true
        by (symmetry; apply Z.ltb_lt; lia).
      reflexivity. }
    rewrite E in Hov. vm_compute in Hov. discriminate Hov. }
  assert (Eas : asked loc mem = u32 (len_a loc mem) + u32 (len_b loc mem)).
  { unfold asked. cbv zeta.
    rewrite (Z.mod_small (u32 (len_a loc mem) + u32 (len_b loc mem)) M32) by lia.
    rewrite (u32_id (u32 (len_a loc mem) + u32 (len_b loc mem))) by lia.
    destruct (u32 (len_a loc mem) + u32 (len_b loc mem) <? u32 (len_a loc mem)) eqn:Et;
      [apply Z.ltb_lt in Et; lia |]. reflexivity. }
  assert (Uas : u32 (asked loc mem) = u32 (len_a loc mem) + u32 (len_b loc mem))
    by (rewrite Eas; apply u32_id; lia).
  destruct (Hrun uo bo (Env (ev :: path)) B L F mem glo (asked loc mem) Hclz Inv Hov Hcl Hrm)
    as (c2 & r0 & A & gA & F1 & Hto & Hc2 & Hn & Hup & Inv1 & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA).
  pose proof (bsz_range c2 Hc2) as Bc2. pose proof (u32_in r0) as Rr.
  pose proof Inv1 as (_ & _ & _ & Hib1 & _).
  destruct (Hib1 (u32 r0, c2) (or_introl (or_introl eq_refl))) as (_ & Br0 & _). cbn [fst] in Br0.
  pose proof (Hda (u32 r0) c2 Hlive Br0) as Oa. pose proof (Hdb (u32 r0) c2 Hlive Br0) as Ob.
  destruct (Runs uo bo Env path loc mem glo ev r0 (alloc_to_quiet _ _ _ _ _ _ _ _ _ _ Hto))
    as (Or & fuel & tr & o & s' & He & Hs' & Hans & Ov & Hend).
  destruct (alloc_end_to _ _ _ _ _ _ _ _ _ _ _ _ Hend Hto) as [EA EgA].
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Joined uo bo tbl 1%nat Or fuel (mkC loc [] mem glo ev) tr o Her eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hans ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia) s' Hs').
  destruct R as (Sst & -> & R1 & R2 & R3).
  (* the routine's own run: what it leaves outside the bytes it joins, and the globals *)
  cbn [exec_r] in Her. destruct Her as (tree & Ht & Hrun0 & _). rewrite T1 in Ht. injection Ht as <-.
  destruct (concat_ends uo bo Or c fuel (mkC loc [] mem glo ev) tr (ONext s') Hrun0 eq_refl
              (u32 (loc 0)) (u32 (loc 1)) (u32 (len_a loc mem)) (u32 (len_b loc mem)) (u32 r0)
              eq_refl eq_refl eq_refl eq_refl ltac:(cbn [cev]; rewrite Ov; reflexivity)
              ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia) s' eq_refl)
    as ((_ & _ & J3) & _ & _).
  pose proof (concat_glo uo bo Or c fuel (mkC loc [] mem glo ev) tr (ONext s') Hrun0 eq_refl s' eq_refl) as Sg.
  cbn [cev cmem] in J3, Sg. rewrite EA in J3. rewrite EgA in Sg.
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  exists c2, r0, tr, s', Fu, F1.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 |].
  split; [exact Hc2 |]. split; [lia |]. split; [lia |].
  split.
  { rewrite Sg.
    apply (heap_inside B (fun x => x = (u32 r0, c2) \/ L x) F1 A (cmem s') (u32 (gA gl)) (u32 r0, c2) Inv1
             (or_introl eq_refl)).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply J3. lia. }
  split; [exact Hlive |].
  assert (Hkeep : forall b0 y, L b0 -> fst b0 <= y < bend b0 -> cmem s' y = mem y).
  { intros b0 y Hb0 Hy.
    destruct (Hib b0 (or_introl Hb0)) as (_ & Bb0 & _).
    pose proof (Hlive b0 Hb0) as O0. unfold off, bend in O0. cbn [fst snd] in O0. unfold bend in Hy.
    apply R3; lia. }
  split; [exact Hkeep |].
  split.
  { intros Hcn. apply (counted_new B L F mem (u32 (glo gl)) (cmem s') (u32 r0) c2 Inv Hcn); [| exact Hkeep].
    rewrite <- Hone. apply word_ext. intros x Hx. apply J3. lia. }
  split; [rewrite <- Uas, <- HlenA; apply word_ext; intros x Hx; apply J3; lia |].
  intros x Hx Nh. apply R3; lia.
Qed.

Print Assumptions concat_glo.
Print Assumptions readable_at.
Print Assumptions module_concat_heap.
