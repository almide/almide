(* Almide trust spine — the routine that makes an empty table, on a heap in
   the invariant: the module's own execution is there, the table it answers
   is a live block of its own, and the heap is left in the invariant.

   GuardPartStrictNew.v's `module_mnew_runs` takes as premises that the
   allocator's run from its frame is a quiet one answering `r` and that the
   table at `r` fits the address space. Here both come from the heap's
   invariant (GuardPartHeap.v, GuardPartHeapAlloc.v):

     run_same_end     two runs of one tree from one state under one table of
                      answers that end in a state end in the same state.
     alloc_end_to     so the answer `alloc_end` speaks of (the end of the
                      run from the frame) is the end `alloc_to` names.
     module_mnew_heap of a module's function the kernel's list answers
                      `true` for, on a heap in the invariant, the room asked
                      at least one and its size a 32-bit number of a size
                      class: with fuel enough the module's own execution
                      ends with a table of that room at a block `r` of a
                      class `c` -- the table invariant holds of it, the
                      table lies inside the block, the block lies apart
                      from every block that was live, no byte of a block
                      that was live has changed, and the heap is in the
                      invariant with the block live.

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
   not otherwise; a room whose size has no class (past 65536
   bytes). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartAllocPop GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow
  GuardPartTreeInv GuardPartModExec GuardPartModBack GuardPartStrictNew GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc.
Import ListNotations.
Open Scope Z_scope.

Lemma run_same_end : forall uo bo O t s f1 tr1 o1 s1 f2 tr2 o2 s2,
  run uo bo O f1 t s = (tr1, o1) -> outst o1 s1 ->
  run uo bo O f2 t s = (tr2, o2) -> outst o2 s2 -> s1 = s2.
Proof.
  intros uo bo O t s f1 tr1 o1 s1 f2 tr2 o2 s2 R1 Out1 R2 Out2.
  assert (N1 : o1 <> OFuel) by (intros ->; exact Out1).
  assert (N2 : o2 <> OFuel) by (intros ->; exact Out2).
  pose proof (run_mono uo bo O f1 t s tr1 o1 R1 N1 f2) as X1.
  pose proof (run_mono uo bo O f2 t s tr2 o2 R2 N2 f1) as X2.
  rewrite Nat.add_comm in X2. rewrite X1 in X2. injection X2 as _ Eo. subst o2.
  destruct o1; cbn [outst] in Out1, Out2; try contradiction; congruence.
Qed.

Lemma alloc_end_to : forall uo bo ta O1 Or e mem glo n r A gA,
  alloc_end uo bo ta O1 Or e mem glo n -> alloc_to uo bo ta O1 mem glo n r A gA ->
  omem Or e = A /\ oglo Or e = gA.
Proof.
  intros uo bo ta O1 Or e mem glo n r A gA (f1 & tr1 & o1 & s1 & R1 & Out1 & Em & Eg)
         (f2 & tr2 & o2 & s2 & rest & R2 & _ & Out2 & _ & EA & EgA & _).
  pose proof (run_same_end uo bo O1 ta _ f1 tr1 o1 s1 f2 tr2 o2 s2 R1 Out1 R2 Out2) as E. subst s2.
  rewrite Em, Eg. split; [exact EA | exact EgA].
Qed.

Theorem module_mnew_heap : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo tbl Env Tgt B L F path loc mem glo ev, clz_means uo ->
    heap_inv B L F mem (u32 (glo gl)) ->
    1 <= u32 (loc 0) -> 24 + 16 * (u32 (loc 0) + 1) < M32 ->
    al_over (mn_size (loc 0)) = false -> al_classed uo (al_sz (mn_size (loc 0))) = true ->
    (al_head uo mem (al_sz (mn_size (loc 0))) = 0 ->
       al_wrap uo (glo gl) (al_sz (mn_size (loc 0))) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (mn_size (loc 0)))) ->
    exists c r tr s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r] /\ tab_inv 0 r (cmem s') /\ ms_cap (cmem s') r = u32 (loc 0)
      /\ 0 <= c < 13 /\ 36 + 16 * (u32 (loc 0) + 1) <= bsz c
      /\ bsz c <= 2 * (39 + 16 * (u32 (loc 0) + 1))
      /\ heap_inv B (fun x => x = (u32 r, c) \/ L x) F' (cmem s') (u32 (cglo s' gl))
      /\ (forall b, L b -> off (u32 r, c) b)
      /\ (forall b a, L b -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ (counted L mem -> counted (fun x => x = (u32 r, c) \/ L x) (cmem s'))
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al H.
  pose proof H as H0. unfold mnews_heap in H0.
  apply in_map_iff in H0. destruct H0 as ([f' al'] & E & _). injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (alloc_shape_at wasm al E2) as (A0 & ta & Ta & Aw).
  destruct (alloc_heap_run wasm al E2) as (ta' & gl & Ta' & Hgl & Hrun).
  rewrite Ta in Ta'. injection Ta' as <-.
  assert (Hw : In ((f, al), true) (mnews_all wasm [(f, al)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold mnews_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([f' al'] & E & _). injection E as -> -> E.
  destruct (same_upto_inj wasm _ f E) as (_ & rho & T1 & Him).
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo tbl Env Tgt B L F path loc mem glo ev Hclz Inv Hcap Hsz Hov Hcl Hroom.
  destruct (Hrun uo bo (Env (ev :: path)) B L F mem glo (mn_size (loc 0)) Hclz Inv Hov Hcl Hroom)
    as (c & r & A & gA & F' & Hto & Hc & Hn & Hup & Inv1 & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA).
  pose proof (bsz_range c Hc) as Bc. pose proof (u32_in r) as Rr.
  assert (Usz : u32 (mn_size (loc 0)) = 24 + 16 * (u32 (loc 0) + 1))
    by (unfold mn_size; apply size_is; exact Hsz).
  assert (HB : arr_fits (u32 (loc 0)) r) by (unfold arr_fits; lia).
  destruct (mnew_runs_strict uo bo (tab (module_trees wasm)) Env f al rho T1 Him ta Ta A0 Aw
              path loc mem glo ev r (alloc_to_quiet _ _ _ _ _ _ _ _ _ _ Hto) Hcap HB)
    as (Or & fuel & tr & s' & He & Sst & _ & TInv & Ecap & Fr & Hend & Sm & Sg).
  destruct (alloc_end_to _ _ _ _ _ _ _ _ _ _ _ _ Hend Hto) as [EA EgA].
  rewrite EA in Sm. rewrite EgA in Sg.
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  exists c, r, tr, s', Fu, F'.
  split; [exact HF |]. split; [exact Sst |]. split; [exact TInv |]. split; [exact Ecap |].
  split; [exact Hc |]. split; [lia |]. split; [lia |].
  split.
  { rewrite Sg.
    apply (heap_inside B (fun x => x = (u32 r, c) \/ L x) F' A (cmem s') (u32 (gA gl)) (u32 r, c) Inv1
             (or_introl eq_refl)).
    intros x H1 H2. unfold bend in H2. cbn [fst snd] in H1, H2.
    rewrite Sm. unfold mn_mem. rewrite stored_out by lia. rewrite stored_out by lia.
    apply filled_out. rewrite (add32_small r 12) by lia. change (u32 40) with 40. lia. }
  split; [exact Hlive |].
  assert (Hkeep : forall b a, L b -> fst b <= a < bend b -> cmem s' a = mem a).
  { intros b a Hb Ha.
    pose proof Inv as (HB0 & _ & _ & Hin & _).
    destruct (Hin b (or_introl Hb)) as (_ & Bb & _).
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob. unfold bend in Ha.
    apply Fr; [unfold inblock; lia | lia | lia]. }
  split; [exact Hkeep |].
  split.
  { intros Hcn. apply (counted_new B L F mem (u32 (glo gl)) (cmem s') (u32 r) c Inv Hcn); [| exact Hkeep].
    rewrite <- Hone. apply word_ext. intros x Hx. rewrite Sm. unfold mn_mem.
    rewrite stored_out by lia. rewrite stored_out by lia.
    apply filled_out. rewrite (add32_small r 12) by lia. change (u32 40) with 40. lia. }
  intros x Hx Nh.
  pose proof Inv1 as (_ & _ & _ & Hib1 & _).
  destruct (Hib1 (u32 r, c) (or_introl (or_introl eq_refl))) as (_ & Br & _). cbn [fst] in Br.
  rewrite <- (HfrA x Nh ltac:(lia)). rewrite Sm. unfold mn_mem.
  rewrite stored_out by lia. rewrite stored_out by lia.
  apply filled_out. rewrite (add32_small r 12) by lia. change (u32 40) with 40. lia.
Qed.

Print Assumptions run_same_end.
Print Assumptions alloc_end_to.
Print Assumptions module_mnew_heap.
