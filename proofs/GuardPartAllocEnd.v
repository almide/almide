(* GuardPartAllocEnd.v -- WHAT THE ALLOCATOR LEAVES IN THE FRONTIER'S GLOBAL.

   GuardPartHeapAlloc.v's `alloc_heap_run_g` says a run of a module's
   allocator from a heap in the invariant is there and leaves the invariant
   with SOME frontier (`heap_inv ... (u32 (gA gl))`): which, it does not say.
   Its proof gives the globals outright -- on the path that takes a block off
   a class's list they are the globals the run was entered with, on the path
   that takes it at the frontier the frontier's global is `al_end`, the old
   frontier plus the block. This file states that:

     alloc_heap_run_e   `alloc_heap_run_g`, and
                            gA gl = glo gl
                         \/ (al_head uo mem (al_sz n) = 0
                             /\ gA gl = al_end uo (glo gl) (al_sz n)).

   The proof is `alloc_heap_run_g`'s, line for line, with that conjunct shown
   at the end of each of its two cases (scratch tool make_alloc_end.py reads
   it off GuardPartHeapAlloc.v). GuardPartEnd.v carries it along a function's
   execution: a frontier that starts at or under a bound, and every block
   taken at the frontier ending at or under it, ends at or under it.

   NOT SAID: that `al_end` is within the memory an engine gives the module --
   that is the allocator's own premise at the call (`al_room`'s first case:
   the pages the environment told hold the block), and GuardPartEnd.v's
   theorem asks it. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns GuardPartAllocGrow
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartAllocPop GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow
  GuardPartTreeInv GuardPartModExec GuardPartModBack GuardPartStrictNew GuardPartAllocGl GuardPartHeap GuardPartHeapAlloc.
Import ListNotations.
Open Scope Z_scope.

Theorem alloc_heap_run_e : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo O1 B L F mem glo n, clz_means uo ->
    heap_inv B L F mem (u32 (glo gl)) -> al_over n = false -> al_classed uo (al_sz n) = true ->
    (al_head uo mem (al_sz n) = 0 ->
       al_wrap uo (glo gl) (al_sz n) = false
       /\ al_room uo O1 mem (glo gl) (al_sz n)) ->
    exists c r A gA F',
      alloc_to uo bo ta O1 mem glo n r A gA
      /\ 0 <= c < 13 /\ u32 n + 12 <= bsz c /\ bsz c <= 2 * (u32 n + 15)
      /\ heap_inv B (fun x => x = (u32 r, c) \/ L x) F' A (u32 (gA gl))
      /\ (forall b, L b -> off (u32 r, c) b) /\ 100 <= u32 r /\ u32 r + bsz c < M32
      /\ word A (u32 r) = 1
      /\ word A (u32 r + 4) = u32 n /\ word A (u32 r + 8) = bsz c - 12
      /\ (forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> A z = mem z)
      /\ (forall x, x <> gl -> gA x = glo x)
      /\ (gA gl = glo gl \/ (al_head uo mem (al_sz n) = 0 /\ gA gl = al_end uo (glo gl) (al_sz n))).
Proof.
  intros wasm al Ea.
  destruct (alloc_shape_bump_gl wasm al Ea) as (ta & gl & Fb & Ta & Hgl & Hbump).
  destruct (alloc_shape_pop wasm al Ea) as (ta' & Fp & Ta' & Hpop).
  rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_at wasm al Ea) as (_ & ta' & Ta' & Aw). rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_grow wasm al Ea) as (ta' & gl' & Fg & Ta' & Hgl' & Hgrow).
  rewrite Ta in Ta'. injection Ta' as <-. rewrite Hgl in Hgl'. injection Hgl' as <-.
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo O1 B L F mem glo n Hclz Inv Hov Hcl Hroom.
  destruct (alloc_step_heap uo B L F mem glo gl n Hclz Inv Hov Hcl) as (c & Hc & Hn & Hup & Hemp & Hne).
  exists c.
  destruct (F c) as [| a rest] eqn:EF.
  - destruct (Hemp eq_refl) as [Eh Step]. destruct (Hroom Eh) as [Hw Hrm].
    destruct (Step Hw) as (Inv' & Hlive & H100 & Hfit & Hone & Hlen & Hfr).
    exists (glo gl), (al_mem uo mem (glo gl) n (al_sz n)), (upd_loc glo gl (al_end uo (glo gl) (al_sz n))), F.
    split.
    { destruct (al_short uo (oval O1 0%nat 0%nat) (glo gl) (al_sz n)) eqn:Hs.
      { (* memory is grown, and handed back as it was *)
        destruct Hrm as [Hf | [Hok Hkeep]]; [rewrite Hs in Hf; discriminate Hf |].
        destruct (Hgrow uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Eh Hw Hs Hok Hkeep (S Fg) ltac:(lia))
          as (tr & s' & Hrun & Nc & Sst & Sm & Sg & _).
        exists (S Fg), tr, (ONext s'), s', []. split; [exact Hrun |]. split; [exact Nc |].
        split; [reflexivity |]. split; [exact Sst |]. split; [exact Sm |]. split; [exact Sg |].
        intros z H1 H2. unfold al_mem. rewrite !stored_out by lia. reflexivity. }
      destruct (Hbump uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Eh Hw Hs (S Fb) ltac:(lia))
        as (tr & s' & Hrun & Tm & Sst & Sm & Sg & _).
      destruct (Aw uo bo O1 (S Fb) _ tr (ONext s') Hrun Tm s' eq_refl) as (r' & rest' & Sst' & Fr).
      rewrite Sst in Sst'. injection Sst' as Er _. subst r'.
      exists (S Fb), tr, (ONext s'), s', []. split; [exact Hrun |].
      split; [intros q x np nr y Hcq Hy; exact (Tm q y Hy (calls_wild ta q x np nr Hcq)) |].
      split; [reflexivity |]. split; [exact Sst |]. split; [exact Sm |]. split; [exact Sg |].
      intros z H1 H2. exact (eq_trans (f_equal (fun m => m z) (eq_sym Sm)) (Fr z H1 H2)). }
    split; [exact Hc |]. split; [exact Hn |]. split; [exact Hup |].
    split; [unfold upd_loc; rewrite Z.eqb_refl; exact Inv' |].
    split; [exact Hlive |]. split; [exact H100 |]. split; [exact Hfit |].
    split; [exact Hone |]. split; [exact Hlen |].
    split; [destruct Inv' as (_ & _ & _ & _ & _ & _ & _ & I8); exact (I8 (u32 (glo gl), c) (or_introl eq_refl)) |].
    split; [intros z _ H2; exact (Hfr z H2) |].
    split; [intros x Hx; unfold upd_loc; destruct (gl =? x) eqn:Ex;
            [apply Z.eqb_eq in Ex; subst x; contradiction | reflexivity] |].
    right. split; [exact Eh |]. unfold upd_loc. rewrite Z.eqb_refl. reflexivity.
  - destruct (Hne a rest eq_refl) as (Eh & Hz & Ua & Inv' & Hlive & H100 & Hfit & Hone & Hlen & Hfr).
    assert (Hz' : is0 (al_head uo mem (al_sz n)) = false) by (rewrite Eh; exact Hz).
    destruct (Hpop uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Hz' (S Fp) ltac:(lia))
      as (tr & s' & Hrun & Tm & Sst & Sm & Sg & _).
    exists a, (al_pop_mem uo mem n (al_sz n)), glo, (fset F c rest).
    split.
    { destruct (Aw uo bo O1 (S Fp) _ tr (ORet s') Hrun Tm s' eq_refl) as (r' & rest' & Sst' & Fr).
      rewrite Sst in Sst'. injection Sst' as Er _. subst r'.
      exists (S Fp), tr, (ORet s'), s', []. split; [exact Hrun |].
      split; [intros q x np nr y Hcq Hy; exact (Tm q y Hy (calls_wild ta q x np nr Hcq)) |].
      split; [reflexivity |]. split; [exact (eq_trans Sst (f_equal (fun h => [h]) Eh)) |].
      split; [exact Sm |]. split; [exact Sg |].
      intros z H1 H2. rewrite <- Eh in H2. exact (eq_trans (f_equal (fun m => m z) (eq_sym Sm)) (Fr z H1 H2)). }
    split; [exact Hc |]. split; [exact Hn |]. split; [exact Hup |].
    rewrite Ua. split; [exact Inv' |]. split; [exact Hlive |]. split; [exact H100 |]. split; [exact Hfit |].
    split; [exact Hone |]. split; [exact Hlen |].
    split; [destruct Inv' as (_ & _ & _ & _ & _ & _ & _ & I8); exact (I8 (a, c) (or_introl eq_refl)) |].
    split; [exact Hfr |]. split; [intros x _; reflexivity | left; reflexivity].
Qed.

Print Assumptions alloc_heap_run_e.
