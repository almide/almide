(* Almide trust spine — the routine that puts a key in a table, on a heap in
   the invariant: both its paths leave the heap in the invariant, and no
   byte of another live block changes.

   GuardPartStrictPut.v and GuardPartStrictFull.v show the module's own
   execution of the routine is there, the second with the geometry of the
   block the allocator answers as PREMISES. Here the table is a live block
   of a heap in GuardPartHeap.v's invariant that the table lies inside:

     module_put_room_heap  the table has room: the module's own execution
                           ends with the table invariant one key on, the
                           heap in the invariant as it was (the routine
                           writes inside the table's block, off its
                           capacity word), and every byte of every other
                           live block as it was.
     module_put_full_heap  the table is full: the module's own execution
                           ends with a table of twice the room at a block
                           the allocator answered -- a live block of a
                           class that holds it, apart from every block that
                           was live -- the old table's block on its class's
                           list and no longer live, the heap in the
                           invariant, and every byte of every other block
                           that was live as it was.

   Each theorem names the frontier's global as the first one the allocator's
   tree reads (so two of them speak of one global: GuardPartHeapSeq.v),
   bounds the answered block's class from above (its block is at most twice
   the size asked and fifteen), and carries the live blocks' counts
   (GuardPartHeapCount.v): at least one before, at least one after, the
   answered block's count one.

   The old table may be a block of any of the thirteen classes, the top one
   too (GuardPartFreeTop.v).

   The put that grows the table gives the old table's block back WITHOUT
   READING ITS COUNT WORD (the tree calls the free routine on it outright):
   the statement names it no longer live, and is true whatever the count
   was. That nobody else holds the old table -- its count one -- is the
   callers' to keep, and no theorem here says they do.

   Each theorem also says what the run leaves UNDER the heap's base: no byte
   there is written but the thirteen heads (addresses 48 to 99) -- so the
   module's data, and the word at address 12 where the list of the blocks
   past the thirteen classes starts, are as they were.

   NOT SAID: the path that grows memory is followed under a premise on the
   environment's answers (`al_room`, GuardPartHeapAlloc.v: the growing of
   memory does not fail and hands back the memory it was come to with), and
   not otherwise; a new table past a size class
   (65536 bytes). *)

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
  GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv
  GuardPartModExec GuardPartModBack GuardPartStrictNew GuardPartStrictBal GuardPartStrictIns GuardPartStrictPut
  GuardPartStrictFull GuardPartHeap GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapNew.
Import ListNotations.
Open Scope Z_scope.

Theorem module_put_room_heap : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl Env Tgt B L F p ct path mem c loc glo ev,
    heap_inv B L F mem p -> L (u32 (loc 0), ct) -> 36 + 16 * (ms_cap mem (loc 0) + 1) <= bsz ct ->
    tab_inv c (loc 0) mem -> ms_room mem (loc 0) = true ->
    exists d tr s' Fu,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [loc 0] /\ cglo s' = glo
      /\ tab_inv (c + 1) (loc 0) (cmem s')
      /\ ms_cap (cmem s') (loc 0) = ms_cap mem (loc 0)
      /\ heap_inv B L F (cmem s') p
      /\ (forall b a, L b -> b <> (u32 (loc 0), ct) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ (counted L mem -> counted L (cmem s'))
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl Env Tgt B L F p ct path mem c loc glo ev
         Inv Hl Hfits (HT & Hle & H1 & HB) Hr.
  pose proof HT as HT0. destruct HT0 as (_ & _ & _ & _ & _ & _ & Cn).
  destruct (room_count c _ _ Cn Hr) as [Hc0 Hc1].
  destruct (tree_tab_ok _ _ HB c mem ltac:(lia) HT) as [Tok Rk].
  assert (TR : tab_room c (loc 0) mem) by (split; [exact Tok | lia]).
  destruct (msets_string_room_strict wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo Env path mem c
              (fun j => Z.to_nat (fld mem (loc 0) j 48)) loc glo ev TR HB Hr Rk)
    as (d & Or & fuel & tr & s' & He & Es & Eg & _).
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  destruct d as [| d]; [destruct Her |].
  destruct (msets_string_room_keeps wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d Or fuel _ tr _ Her
              eq_refl s' eq_refl c HT HB Hr) as (T1 & K1 & _).
  pose proof (msets_whole_room wasm cs f al dc ins cmp bal ra rb H uo bo tbl d Or fuel _ tr _ Her eq_refl
                s' eq_refl c TR HB) as R.
  cbn [cmem cloc] in R, K1. rewrite Hr in R. destruct R as (_ & _ & Fr).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  pose proof Inv as (HB0 & _ & _ & Hib & Hoff & _).
  destruct (Hib (u32 (loc 0), ct) (or_introl Hl)) as (Hct & Bt & _). cbn [fst snd] in Hct, Bt.
  exists (S d), tr, s', Fu. split; [exact HF |]. split; [exact Es |]. split; [exact Eg |].
  split; [split; [exact T1 |]; rewrite K1; split; [exact Hc1 | split; [exact H1 | exact HB]] |].
  split; [exact K1 |].
  split.
  - apply (heap_inside B L F mem (cmem s') p (u32 (loc 0), ct) Inv Hl).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply Fr. unfold inblock. lia.
  - split.
    + intros b a Hb Ne Ha.
      destruct (Hib b (or_introl Hb)) as (_ & Bb & _).
      destruct (Hoff b (u32 (loc 0), ct) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
      unfold off, bend in O. cbn [fst snd] in O. unfold bend in Ha. apply Fr. unfold inblock. lia.
    + split.
      { intros Hcn b Hb.
        destruct (Hib b (or_introl Hb)) as (Cb & Bb & _). pose proof (bsz_range (snd b) Cb) as Sb.
        rewrite (word_ext (cmem s') mem (fst b)); [exact (Hcn b Hb) |].
        intros x Hx. apply Fr. unfold inblock.
        destruct (Hoff b (u32 (loc 0), ct) (or_introl Hb) (or_introl Hl)) as [E | O].
        * subst b. cbn [fst] in Hx. lia.
        * unfold off, bend in O. cbn [fst snd] in O. lia. }
      intros x Hx Nh. apply Fr. unfold inblock. lia.
Qed.

Theorem module_put_full_heap : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F ct t mem c path loc glo ev,
    heap_inv B L F mem (u32 (glo gl)) -> L (u32 t, ct) -> 36 + 16 * (c + 1) <= bsz ct ->
    tab_inv c t mem -> loc 0 = t -> ms_room mem t = false ->
    al_over (ms_size mem t) = false -> al_classed uo (al_sz (ms_size mem t)) = true ->
    (al_head uo mem (al_sz (ms_size mem t)) = 0 ->
       al_wrap uo (glo gl) (al_sz (ms_size mem t)) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (ms_size mem t))) ->
    exists c2 r d tr s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r] /\ tab_inv (c + 1) r (cmem s') /\ ms_cap (cmem s') r = 2 * c
      /\ 0 <= c2 < 13 /\ 36 + 16 * (2 * c + 1) <= bsz c2 /\ bsz c2 <= 2 * (39 + 16 * (2 * c + 1))
      /\ heap_inv B (fun x => (x = (u32 r, c2) \/ L x) /\ x <> (u32 t, ct)) F' (cmem s') (u32 (cglo s' gl))
      /\ (forall b, L b -> off (u32 r, c2) b)
      /\ (forall b a, L b -> b <> (u32 t, ct) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ (counted L mem -> counted (fun x => (x = (u32 r, c2) \/ L x) /\ x <> (u32 t, ct)) (cmem s'))
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm.
  destruct (msets_heap_full_strict wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta & Ta & Full).
  destruct (msets_heap_grow_tree wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta' & Ta' & Grow).
  rewrite Ta in Ta'. injection Ta' as <-.
  pose proof H as H0. unfold msets_heap in H0. apply in_map_iff in H0.
  destruct H0 as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  assert (Hw : In ((f, al, dc, ins, cmp, bal, ra, rb), true)
                  (msets_whole wasm [(f, al, dc, ins, cmp, bal, ra, rb)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  destruct (heap_parts_at wasm al dc E2) as (_ & _ & _ & ta' & Ta' & Aw).
  rewrite Ta in Ta'. injection Ta' as <-.
  assert (Ea : alloc_shape (module_trees wasm) al = true)
    by (unfold heap_parts in E2; apply andb_true_iff in E2; exact (proj1 E2)).
  destruct (alloc_heap_run wasm al Ea) as (ta' & gl & Ta' & Hgl & Hrun).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo tbl Env Tgt Hclz B L F ct t mem c path loc glo ev Inv Hl Hfits TInv Ht Hroom Hov Hcl Hrm.
  destruct (full_count c t mem TInv Hroom) as [Ecap C1].
  pose proof TInv as (HT & _ & _ & HB). rewrite Ecap in HB.
  destruct (tree_tab_ok c t HB c mem ltac:(lia) HT) as [Tok Rk].
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
  destruct (Hib (u32 t, ct) (or_introl Hl)) as (Hct0 & Bt & Et). unfold bend in Et. cbn [fst snd] in Hct0, Bt, Et.
  pose proof (bsz_range ct Hct0) as Bct.
  pose proof (Hcapw (u32 t, ct) Hl) as Ecw. cbn [fst snd] in Ecw.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  assert (Usz : u32 (ms_size mem t) = 24 + 16 * (2 * c + 1)).
  { apply (ms_size_block mem t 0 c Ecap ltac:(lia)). unfold arr_fits. change (u32 0) with 0. lia. }
  destruct (Hrun uo bo (Env (ev :: path)) B L F mem glo (ms_size mem t) Hclz Inv Hov Hcl Hrm)
    as (c2 & r & A & gA & F1 & Hto & Hc2 & Hn & Hup & Inv1 & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA).
  pose proof (bsz_range c2 Hc2) as Bc2. pose proof (u32_in r) as Rr. pose proof (u32_in t) as Rt.
  assert (Fp : arr_fits (2 * c) r) by (unfold arr_fits; lia).
  pose proof (Hlive (u32 t, ct) Hl) as Ot. unfold off, bend in Ot. cbn [fst snd] in Ot.
  assert (Hab : u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) by lia.
  assert (Hcapw' : word mem (u32 t + 8) <= 65524) by (rewrite Ecw; lia).
  assert (Ht100 : 100 <= u32 t) by lia.
  destruct (Full uo bo Env Hclz t mem c (fun j => Z.to_nat (fld mem t j 48)) path loc glo ev r
              Tok Ecap HB Rk Ht Hroom (alloc_to_quiet _ _ _ _ _ _ _ _ _ _ Hto) Fp H100 Ht100 Hab Hcapw')
    as (d & Or & fuel & tr & s' & He & Sst & _ & Hans & Ov & Hend & Efree & Sgl).
  destruct (alloc_end_to _ _ _ _ _ _ _ _ _ _ _ _ Hend Hto) as [EA EgA].
  rewrite EA in Efree. rewrite EgA in Sgl.
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  destruct d as [| d]; [destruct Her |].
  pose proof (Grow uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl c) as R.
  cbn [cloc cmem cglo cev] in R. rewrite Ht, Ov in R.
  specialize (R HT Ecap C1 HB Hroom Hans Fp H100 Ht100 Hab Hcapw').
  destruct R as (T1 & Ecap' & _ & Fr).
  (* the heap after the allocator, after the copy, after the free routine *)
  assert (Frc : arr_fits c r) by (unfold arr_fits in *; lia).
  assert (HG : forall x, ~ (u32 r + 12 <= x < u32 r + 36 + 16 * (c + 1)) -> ms_grown A mem t r x = A x)
    by (intros x Hx; exact (grown_out A mem t r c x Ecap Frc ltac:(lia) Hx)).
  assert (Inv2 : heap_inv B (fun x => x = (u32 r, c2) \/ L x) F1 (ms_grown A mem t r) (u32 (gA gl))).
  { apply (heap_inside B (fun x => x = (u32 r, c2) \/ L x) F1 A (ms_grown A mem t r) (u32 (gA gl)) (u32 r, c2)
             Inv1 (or_introl eq_refl)).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply HG. lia. }
  destruct (free_step_heap uo B (fun x => x = (u32 r, c2) \/ L x) F1 (ms_grown A mem t r) (u32 (gA gl)) t ct
              Hclz Inv2 (or_intror Hl)) as (Etiny & Inv3 & EcwG & _).
  rewrite Etiny in Efree.
  destruct (fr_mem_is uo (ms_grown A mem t r) t ct Hclz Hct0 EcwG) as [_ Efm].
  assert (HFm : forall x, ~ (u32 t + 12 <= x < u32 t + 16) -> ~ (48 <= x < 100) ->
                  fr_mem uo (ms_grown A mem t r) t x = ms_grown A mem t r x).
  { intros x X1 X2. rewrite Efm. unfold free_mem, hslot.
    rewrite stored_out by lia. rewrite stored_out by lia. reflexivity. }
  (* the routine's end, outside the new table, is the free routine's *)
  pose proof (answer_frame uo bo ta Or ev mem glo _ Aw Hans) as HA. rewrite Ov, EA in HA.
  assert (TR : tab_room c t mem) by (split; [exact Tok | lia]).
  pose proof (msets_whole_room wasm _ f al dc ins cmp bal ra rb Hw uo bo tbl d Or fuel _ tr _ Her eq_refl
                s' eq_refl c) as R2.
  cbn [cmem cloc cev] in R2. rewrite Ht in R2.
  specialize (R2 TR ltac:(rewrite Ecap; exact HB)). rewrite Hroom in R2.
  destruct R2 as (_ & R2). rewrite Ov, EA, Efree in R2.
  destruct (R2 Fp ltac:(intros x Hx; unfold inblock in Hx; apply HA; lia)
               ltac:(intros x Hx; unfold inblock in Hx; apply HFm; lia)) as (_ & _ & _ & Fr2 & _).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  assert (Ne : (u32 r, c2) <> (u32 t, ct)) by (intros E; injection E as E1' E2'; lia).
  exists c2, r, (S d), tr, s', Fu, (fset F1 ct (u32 t :: F1 ct)).
  split; [exact HF |]. split; [exact Sst |].
  split; [split; [exact T1 |]; rewrite Ecap'; split; [lia | split; [lia | exact Fp]] |].
  split; [exact Ecap' |]. split; [exact Hc2 |]. split; [lia |]. split; [lia |].
  split.
  { rewrite Sgl.
    apply (heap_inside B (fun x => (x = (u32 r, c2) \/ L x) /\ x <> (u32 t, ct)) (fset F1 ct (u32 t :: F1 ct))
             (fr_mem uo (ms_grown A mem t r) t) (cmem s') (u32 (gA gl)) (u32 r, c2) Inv3
             (conj (or_introl eq_refl) Ne)).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply Fr2. unfold inblock. lia. }
  split; [exact Hlive |].
  assert (Hkeep : forall b a, L b -> b <> (u32 t, ct) -> fst b <= a < bend b -> cmem s' a = mem a).
  { intros b a Hb Nb Ha.
    destruct (Hib b (or_introl Hb)) as (_ & Bb & _).
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    destruct (Hoff b (u32 t, ct) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. unfold bend in Ha.
    apply Fr; [unfold inblock; lia | lia | lia | lia]. }
  split; [exact Hkeep |].
  split.
  { intros Hcn b [[-> | Hb] Nb].
    - cbn [fst].
      assert (Ecw1 : word (cmem s') (u32 r) = word A (u32 r)).
      { apply word_ext. intros x Hx.
        rewrite Fr2 by (unfold inblock; lia). rewrite HFm by lia. apply HG. lia. }
      rewrite Ecw1, Hone. lia.
    - rewrite (kept_count B L F mem (u32 (glo gl)) (cmem s') b Inv Hb (fun a Ha => Hkeep b a Hb Nb Ha)).
      exact (Hcn b Hb). }
  intros x Hx Nh.
  pose proof Inv1 as (_ & _ & _ & Hib1 & _).
  destruct (Hib1 (u32 r, c2) (or_introl (or_introl eq_refl))) as (_ & Br & _). cbn [fst] in Br.
  apply Fr; [unfold inblock; lia | lia | lia | lia].
Qed.

Print Assumptions module_put_room_heap.
Print Assumptions module_put_full_heap.
