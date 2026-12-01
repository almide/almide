(* Almide trust spine — a block GIVEN UP, on a heap in the invariant: the
   routine that takes one from a block's count and frees it at zero.

   GuardPartHeapGrow.v follows that routine where the two list routines call
   it on the list they leave. Here it is called by itself -- what code does
   when it lets go of a reference -- on a live block of a heap in
   GuardPartHeap.v's invariant whose counts are at least one:

     module_dec_heap   of a module's function `dec_shape` answers `true`
                       for: with fuel enough the module's own execution ends
                       in a state, the globals as they were, and
                         - when the block lies under the floor the routine
                           tests (the global `gd`: the first its tree
                           reads), nothing is written;
                         - else when its count was one, the block is on its
                           class's free list and NO LONGER LIVE;
                         - else its count is one less (still at least one)
                           and it stays live, every byte past its count word
                           as it was.
                       The heap is in the invariant with exactly those
                       blocks live (`list_gone`), their counts at least
                       one; every byte of every OTHER live block is as it
                       was; under the heap's base nothing is written but
                       the thirteen heads; and THE FREE LISTS ARE NAMED:
                       as they were, but that a block given up is put first
                       on its class's list (the statement's last line).

     module_dec_below  the same routine handed an address UNDER ITS FLOOR
                       (static data), from any state: it ends in a state
                       with memory and the globals as they were.

   NOT SAID: that the caller held a reference to give up (the count is a
   number in the block's first word; who holds the block is no statement
   here); a block past the thirteen classes; a block whose count word is
   zero (the routine traps: the premise `counted` rules it out). *)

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
  GuardPartGrowRuns GuardPartAsks GuardPartDecEnd GuardPartModExec GuardPartModBack GuardPartModMono
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictFull GuardPartStrictGrow GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapGrow.
Import ListNotations.
Open Scope Z_scope.

Lemma outst_ends : forall o s, outst o s -> end_state o = Some s.
Proof. intros o s H. destruct o; cbn [outst] in H; try contradiction; subst; reflexivity. Qed.

Theorem module_dec_heap : forall wasm dc,
  dec_shape (module_trees wasm) dc = true ->
  exists gd, floor_of wasm dc gd /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F cl p path loc mem glo ev,
    heap_inv B L F mem p -> counted L mem -> L (u32 (loc 0), cl) ->
    exists d tr o s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path dc (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cglo s' = glo
      /\ heap_inv B (fun x => L x /\ (list_gone glo gd mem (loc 0) = true -> x <> (u32 (loc 0), cl))) F' (cmem s') p
      /\ counted (fun x => L x /\ (list_gone glo gd mem (loc 0) = true -> x <> (u32 (loc 0), cl))) (cmem s')
      /\ (list_gone glo gd mem (loc 0) = false ->
            (forall a, u32 (loc 0) + 4 <= a < u32 (loc 0) + bsz cl -> cmem s' a = mem a)
            /\ word (cmem s') (u32 (loc 0))
               = (if rv_below glo gd (loc 0) then word mem (u32 (loc 0)) else u32 (dc_left mem (loc 0))))
      /\ (forall b a, L b -> b <> (u32 (loc 0), cl) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x)
      /\ F' = (if list_gone glo gd mem (loc 0) then fset F cl (u32 (loc 0) :: F cl) else F).
Proof.
  intros wasm dc Hd.
  destruct (dec_shape_inj wasm dc Hd) as (D0 & rhod & gd & exd & fr & Td & Hid & F0 & Tf).
  exists gd. split; [exists (repos rhod (dec_tree gd exd fr)); split; [exact Td | reflexivity] |].
  intros uo bo tbl Env Tgt Hclz B L F cl p path loc mem glo ev Inv Hcn Hl.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  destruct (counted_dec mem (loc 0) (Hcn (u32 (loc 0), cl) Hl)) as [Hcnt Hst1].
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
  destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hcl0 & Bl & El).
  unfold bend in El. cbn [fst snd] in Hcl0, Bl, El.
  pose proof (bsz_range cl Hcl0) as Bcl.
  pose proof (Hcapw (u32 (loc 0), cl) Hl) as Ecw. cbn [fst snd] in Ecw.
  pose proof (u32_in (loc 0)) as Rl.
  destruct (dec_exec_s uo bo (tab (module_trees wasm)) Env dc gd exd fr rhod Td Hid Tf F0 Hclz 0%nat path loc mem glo ev
              (or_intror Hcnt) ltac:(rewrite Ecw; lia))
    as (Od & fd & trd & od & sd & Exd & Outd & Emd & Egd).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path dc Od fd _ trd od sd Exd Outd) as (Fu & HF).
  assert (InvD : heap_inv B L F (dec_mem mem (loc 0)) p).
  { apply (heap_inside B L F mem _ p (u32 (loc 0), cl) Inv Hl).
    intros x X1 X2. cbn [fst snd] in X1. unfold dec_mem. apply stored_out. lia. }
  assert (Away : forall b, L b -> b <> (u32 (loc 0), cl) ->
            fst b + 4 <= u32 (loc 0) \/ u32 (loc 0) + bsz cl <= fst b).
  { intros b Hb Nb. destruct (Hib b (or_introl Hb)) as (Cb & _ & _). pose proof (bsz_range (snd b) Cb) as Sb.
    destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. lia. }
  assert (Hheap : exists F',
            heap_inv B (fun x => L x /\ (list_gone glo gd mem (loc 0) = true -> x <> (u32 (loc 0), cl))) F' (cmem sd) p
            /\ counted (fun x => L x /\ (list_gone glo gd mem (loc 0) = true -> x <> (u32 (loc 0), cl))) (cmem sd)
            /\ (list_gone glo gd mem (loc 0) = false ->
                  (forall a, u32 (loc 0) + 4 <= a < u32 (loc 0) + bsz cl -> cmem sd a = mem a)
                  /\ word (cmem sd) (u32 (loc 0))
                     = (if rv_below glo gd (loc 0) then word mem (u32 (loc 0)) else u32 (dc_left mem (loc 0))))
            /\ (forall b a, L b -> b <> (u32 (loc 0), cl) -> fst b <= a < bend b -> cmem sd a = mem a)
            /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem sd x = mem x)
            /\ F' = (if list_gone glo gd mem (loc 0) then fset F cl (u32 (loc 0) :: F cl) else F)).
  { rewrite Emd. unfold dec_end, list_gone.
    destruct (rv_below glo gd (loc 0)).
    - cbn [negb andb]. exists F.
      split; [apply heap_less with (L := L); [intros x Hx; exact (proj1 Hx) | exact Inv] |].
      split; [intros b Hb; exact (Hcn b (proj1 Hb)) |].
      split; [intros _; split; [intros a Ha; reflexivity | reflexivity] |].
      split; [intros b a _ _ _; reflexivity |]. split; [intros x _ _; reflexivity | reflexivity].
    - cbn [negb andb]. destruct (dc_last mem (loc 0)) eqn:Edl.
      + destruct (free_step_heap uo B L F _ p (loc 0) cl Hclz InvD Hl) as (Etiny & Inv3 & EcwD & _).
        rewrite Etiny.
        destruct (fr_mem_is uo (dec_mem mem (loc 0)) (loc 0) cl Hclz Hcl0 EcwD) as [_ Efm].
        exists (fset F cl (u32 (loc 0) :: F cl)).
        split; [apply heap_less with (L := fun x => L x /\ x <> (u32 (loc 0), cl));
                [intros x Hx; exact (conj (proj1 Hx) (proj2 Hx eq_refl)) | exact Inv3] |].
        split.
        { intros b [Hb Nb']. pose proof (Nb' eq_refl) as Nb. pose proof (Away b Hb Nb) as Aw'.
          destruct (Hib b (or_introl Hb)) as (_ & Bb & _).
          rewrite (word_ext (fr_mem uo (dec_mem mem (loc 0)) (loc 0)) mem (fst b)); [exact (Hcn b Hb) |].
          intros x Hx. rewrite Efm. unfold free_mem, hslot, dec_mem.
          rewrite stored_out by lia. rewrite stored_out by lia. apply stored_out. lia. }
        split; [intros Ef; discriminate Ef |].
        split.
        { intros b a Hb Nb Ha. pose proof (Away b Hb Nb) as Aw'.
          destruct (Hib b (or_introl Hb)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
          destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
          unfold off, bend in O, Ha. cbn [fst snd] in O.
          rewrite Efm. unfold free_mem, hslot, dec_mem.
          rewrite stored_out by lia. rewrite stored_out by lia. apply stored_out. lia. }
        split; [| reflexivity].
        intros x Hx Nh. rewrite Efm. unfold free_mem, hslot, dec_mem.
        rewrite stored_out by lia. rewrite stored_out by lia. apply stored_out. lia.
      + exists F.
        split; [apply heap_less with (L := L); [intros x Hx; exact (proj1 Hx) | exact InvD] |].
        split.
        { intros b [Hb _].
          destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O].
          * subst b. cbn [fst]. exact (Hst1 eq_refl).
          * assert (Nb : b <> (u32 (loc 0), cl)).
            { intros E. subst b. unfold off, bend in O. cbn [fst snd] in O. lia. }
            pose proof (Away b Hb Nb) as Aw'. unfold dec_mem. rewrite word_keep by lia. exact (Hcn b Hb). }
        split.
        { intros _. split.
          - intros a Ha. unfold dec_mem. apply stored_out. lia.
          - unfold dec_mem. rewrite word_stored. reflexivity. }
        split.
        { intros b a Hb Nb Ha. pose proof (Away b Hb Nb) as Aw'.
          destruct (Hib b (or_introl Hb)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
          destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
          unfold off, bend in O, Ha. cbn [fst snd] in O. unfold dec_mem. apply stored_out. lia. }
        split; [| reflexivity].
        intros x Hx Nh. unfold dec_mem. apply stored_out. lia. }
  destruct Hheap as (F' & InvF & CntF & Hstay & Hkeep & Hlow & EF).
  exists 2%nat, trd, od, sd, Fu, F'.
  split; [exact HF |]. split; [exact (outst_ends od sd Outd) |]. split; [exact Egd |].
  split; [exact InvF |]. split; [exact CntF |]. split; [exact Hstay |]. split; [exact Hkeep |].
  split; [exact Hlow | exact EF].
Qed.

(* The same routine handed an address UNDER ITS FLOOR -- static data: a
   string of the module's text, a list of its data -- from ANY state: with
   fuel enough the module's own execution ends in a state, and memory and
   the globals are as they were. Nothing is asked of the heap, of the word
   the address holds, or of `i32.clz`: the routine returns at its first
   test. *)
Theorem module_dec_below : forall wasm dc,
  dec_shape (module_trees wasm) dc = true ->
  exists gd, floor_of wasm dc gd /\
  forall uo bo tbl Env Tgt path loc mem glo ev,
    rv_below glo gd (loc 0) = true ->
    exists d tr o s' Fu,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path dc (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cglo s' = glo /\ cmem s' = mem.
Proof.
  intros wasm dc Hd.
  destruct (dec_shape_inj wasm dc Hd) as (D0 & rhod & gd & exd & fr & Td & Hid & F0 & Tf).
  exists gd. split; [exists (repos rhod (dec_tree gd exd fr)); split; [exact Td | reflexivity] |].
  intros uo bo tbl Env Tgt path loc mem glo ev Hb.
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  destruct (dec_runs_end uo bo O0 gd exd fr loc [] mem glo ev (or_introl Hb) (S (wts (dec_tree gd exd fr)))
              ltac:(lia)) as (tr0 & o & s' & Hrun & Outd & C28 & Cs & Em & Eg).
  rewrite Hb in Cs, Em, Eg.
  assert (Ex : exec_s uo bo (tab (module_trees wasm)) Env 1%nat path dc O0 (S (wts (dec_tree gd exd fr)))
                 (mkC loc [] mem glo ev) (map (rl rhod) tr0) o).
  { apply (exec_s_back uo bo (tab (module_trees wasm)) Env rhod (dec_tree gd exd fr) 0%nat path dc O0 _ _ tr0 o Td
             eq_refl eq_refl Hid).
    - intros q x np nr Hin. rewrite dec_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E | [E | []]]; injection E as <- _ _ _; apply has_in; reflexivity.
    - exact Hrun.
    - intros q x np nr y' Hin Hy. rewrite dec_calls in Hin. cbn [In] in Hin. exfalso.
      destruct Hin as [E | [E | []]]; injection E as <- _ _ _.
      + pose proof (in_calls_at tr0 28%nat y' Hy) as I. rewrite C28 in I. destruct I.
      + pose proof (in_calls_at tr0 46%nat y' Hy) as I. rewrite Cs in I. destruct I. }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path dc O0 _ _ _ o s' Ex Outd) as (Fu & HF).
  exists 1%nat, (map (rl rhod) tr0), o, s', Fu.
  split; [exact HF |]. split; [exact (outst_ends o s' Outd) |]. split; [exact Eg | exact Em].
Qed.

Print Assumptions module_dec_heap.
Print Assumptions module_dec_below.
