(* Almide trust spine — the routine that appends eight bytes to a full list,
   on a heap in the invariant: the module's own execution is there, the new
   list is a live block of its own, the old list stays live or goes to its
   class's list as its count says, and the heap is left in the invariant.

   GuardPartStrictGrow.v's `module_push8_runs` takes as premises the
   geometry of the block the allocator answers and that the old list's
   capacity word is small. Here the old list is a live block of a heap in
   GuardPartHeap.v's invariant that it lies inside:

     newcap_room        the capacity the routine asks for (twice the old, at
                        least 32) holds the old list's bytes and eight more.
     module_push8_heap  of a module's function the kernel's list answers
                        `true` for: with fuel enough the module's own
                        execution ends with the block the allocator
                        answered -- the old list's bytes, the eight bytes
                        and the new length in it, a live block of a class
                        that holds them, apart from every block that was
                        live -- every byte of every other block that was
                        live as it was, and the heap in the invariant with
                        the live blocks named: the new one and those that
                        were, less the old list EXACTLY WHEN it lies at or
                        above the floor the releasing routine tests and its
                        count was one (`list_gone`, `after_list`). When the
                        old list stays, every byte of it past its count
                        word is as it was, and its count word is as it was
                        (under the floor) or one less.

     rv_newcap_fits     asked for fewer than 2^30 bytes of room, the capacity
                        it asks the allocator for holds the list and that
                        room (`module_resv_heap`'s last line: the block
                        answered has the room asked for). From 2^30 on the
                        routine's shift wraps and NOTHING IS SAID of the room.
     rv_newcap_room     the capacity the routine that keeps room asks for
                        (four times the bytes wanted, at least twice the
                        old) holds the old list's bytes.
     module_resv_heap   the same of the routine that keeps room for more
                        bytes in a list that is short of them (the old
                        list's count asked to be one, as the routine itself
                        asks before it gives the list up).

     module_push8_room_heap
                        the path the routine takes when the list HAS room
                        for the eight bytes (it calls nothing): the module's
                        own execution returns the list, the value written
                        past its last element (its eight bytes said, and
                        the elements before them as they were) and its
                        length eight more,
                        both inside the list's block; the heap in the
                        invariant with the same blocks live, every other
                        live block's bytes as they were, the counts kept.
                        No premise on the allocator, on `i32.clz` or on the
                        environment: only the heap's invariant, the list a
                        live block and its length inside it.

     module_resv_room_heap
                        the same of the routine that keeps room, when the
                        list has it: the module's own execution returns the
                        list and leaves the memory and the globals as they
                        were (no premise on the heap at all); and on a heap
                        in the invariant the bytes asked for lie past the
                        list's last element inside its block.

   Both take the live blocks' count words at least one (GuardPartHeapCount.v)
   and leave them so: the old list is not refused for a count of zero, and
   it stays live only with a count still at least one. The floor's global
   is named in the statement (`gd`): the global the releasing routine reads;
   nothing here says it is the heap's base.
   Both name the frontier's global as the first one the allocator's tree
   reads and bound the answered block's class from above.

   The old list may be a block of any of the thirteen classes. (Of the top
   class the two theorems here say nothing that can happen: a full list
   whose capacity word is 65,524 asks a block past the classes, and the
   allocator's premise fails. GuardPartFreeTop.v's wider bound is used by
   GuardPartHeapDrop.v's `module_dec_heap`.)

     module_push8_static_heap, module_resv_static_heap
                        the two routines handed a STATIC list -- one in the
                        module's data: under the heap's base (its header and
                        its bytes, and four bytes past the header), its
                        length not more than its capacity word, and under
                        the floor(s) the routines test. The module's own
                        execution ends with a new live block holding the
                        list's bytes (and the eight appended); the heap is
                        in the invariant with that block added and NONE
                        taken away; every live block's bytes are as they
                        were; and under the heap's base nothing changes but
                        the thirteen heads -- the static list is whole. The
                        floor's global may be the frontier's own or another
                        (the allocator leaves every other global as it was:
                        GuardPartHeapAlloc.v's `alloc_heap_run_g`), and it is
                        NAMED: the first global the releasing routine's tree
                        reads (GuardPartStrictGrow.v's `floor_of`).

   Each theorem also says what the run leaves UNDER the heap's base: no byte
   there is written but the thirteen heads (addresses 48 to 99) -- so the
   module's data, and the word at address 12 where the list of the blocks
   past the thirteen classes starts, are as they were.

   NOT SAID: the path that grows memory is followed under a premise on the
   environment's answers (`al_room`, GuardPartHeapAlloc.v: the growing of
   memory does not fail and hands back the memory it was come to with), and
   not otherwise; that the count is the count of references (who else
   holds the old list, and that they hold it only while it stays). *)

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
  GuardPartGrowRuns GuardPartAsks GuardPartDecEnd GuardPartModExec GuardPartModBack GuardPartStrictNew
  GuardPartStrictBal GuardPartStrictFull GuardPartStrictGrow GuardPartHeap GuardPartHeapCount GuardPartHeapAlloc
  GuardPartHeapNew.
Import ListNotations.
Open Scope Z_scope.

(* The old list is given back by the routine: it lies at or above the floor
   the releasing routine tests (the global `g`) and its count was one. *)
Definition list_gone (G : Z -> Z) (g : Z) (m : Z -> Z) (l : Z) : bool := negb (rv_below G g l) && dc_last m l.

(* The blocks live after the routine: the new one and those that were, less
   the old list when it is given back. *)
Definition after_list (L : blk -> Prop) (new old : blk) (gone : bool) : blk -> Prop :=
  fun x => (x = new \/ L x) /\ (gone = true -> x <> old).

(* The invariant of a heap is the invariant of it with fewer blocks named
   live. *)
Lemma heap_less : forall B (L L' : blk -> Prop) F m p,
  (forall x, L' x -> L x) -> heap_inv B L F m p -> heap_inv B L' F m p.
Proof.
  intros B L L' F m p Hs (H1 & H2 & H3 & H4 & H5 & H6 & H7 & H8).
  assert (Ho : forall b, occ L' F b -> occ L F b)
    by (intros b [Hb | Hb]; [left; apply Hs; exact Hb | right; exact Hb]).
  split; [exact H1 |]. split; [exact H2 |]. split; [exact H3 |].
  split; [intros b Hb; exact (H4 b (Ho b Hb)) |].
  split; [intros b b' Hb Hb'; exact (H5 b b' (Ho b Hb) (Ho b' Hb')) |].
  split; [intros b Hb; exact (H6 b (Hs b Hb)) |].
  split; [exact H7 |]. intros b Hb. exact (H8 b (Hs b Hb)).
Qed.

Lemma word_stored : forall m a v, word (mstore m 4 (a + 0) v) a = u32 v.
Proof. intros m a v. replace (a + 0) with a by lia. unfold word. rewrite word_at. reflexivity. Qed.

Lemma newcap_room : forall m l cap, p8_cap m l = cap -> 0 <= cap <= 65524 ->
  forall len, len <= cap -> len + 8 <= u32 (p8_newcap m l).
Proof.
  intros m l cap Ecap Hcap len Hlen.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  pose proof (GuardPartAsks.twice_is cap ltac:(lia)) as T.
  replace (cap <? H31) with true in T by (symmetry; apply Z.ltb_lt; unfold H31; lia).
  assert (Tw : u32 (p8_twice m l) = 2 * cap) by (unfold p8_twice; rewrite Ecap; exact T).
  unfold p8_newcap, p8_small. rewrite Tw. change (u32 32) with 32.
  destruct (2 * cap <? 32) eqn:Es.
  - apply Z.ltb_lt in Es. change (u32 32) with 32. lia.
  - apply Z.ltb_ge in Es. rewrite Tw. lia.
Qed.

Theorem module_push8_heap : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta gl gd, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\ floor_of wasm dc gd /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F cl path loc mem glo ev,
    heap_inv B L F mem (u32 (glo gl)) -> L (u32 (loc 0), cl) ->
    12 + u32 (p8_len mem (loc 0)) <= bsz cl ->
    p8_full mem (loc 0) = true -> counted L mem ->
    al_over (p8_newcap mem (loc 0)) = false -> al_classed uo (al_sz (p8_newcap mem (loc 0))) = true ->
    (al_head uo mem (al_sz (p8_newcap mem (loc 0))) = 0 ->
       al_wrap uo (glo gl) (al_sz (p8_newcap mem (loc 0))) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (p8_newcap mem (loc 0)))) ->
    exists c2 r d tr s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r]
      /\ (forall i, 0 <= i < u32 (p8_len mem (loc 0)) ->
            mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 (loc 0) + 12 + i))
      /\ (forall j, 0 <= j < 8 ->
            mbyte (cmem s') (u32 r + 12 + u32 (p8_len mem (loc 0)) + j) = (loc 1 / 256 ^ j) mod 256)
      /\ word (cmem s') (u32 r + 4) = (u32 (p8_len mem (loc 0)) + 8) mod M32
      /\ 0 <= c2 < 13 /\ 12 + u32 (p8_len mem (loc 0)) + 8 <= bsz c2
      /\ bsz c2 <= 2 * (u32 (p8_newcap mem (loc 0)) + 15)
      /\ heap_inv B (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone (cglo s') gd mem (loc 0))) F'
                  (cmem s') (u32 (cglo s' gl))
      /\ (list_gone (cglo s') gd mem (loc 0) = false ->
            (forall a, u32 (loc 0) + 4 <= a < u32 (loc 0) + bsz cl -> cmem s' a = mem a)
            /\ word (cmem s') (u32 (loc 0))
               = (if rv_below (cglo s') gd (loc 0) then word mem (u32 (loc 0)) else u32 (dc_left mem (loc 0))))
      /\ (forall b, L b -> off (u32 r, c2) b)
      /\ (forall b a, L b -> b <> (u32 (loc 0), cl) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ counted (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone (cglo s') gd mem (loc 0))) (cmem s')
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al cp dc H.
  destruct (push8s_heap_strict wasm cs f al cp dc H) as (ta & gd & Ta & Fl & Runs).
  destruct (push8s_heap_grown wasm cs f al cp dc H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { pose proof H as H0. unfold push8s_heap in H0. apply in_map_iff in H0.
    destruct H0 as ([[[f' al'] cp'] dc'] & E & _). injection E as -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (alloc_heap_run wasm al Ea) as (ta' & gl & Ta' & Hgl & Hrun).
  rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_at wasm al Ea) as (_ & ta' & Ta' & Aw).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta, gl, gd. split; [exact Ta |]. split; [exact Hgl |]. split; [exact Fl |].
  intros uo bo tbl Env Tgt Hclz B L F cl path loc mem glo ev Inv Hl Hfits Hfull Hcn Hov Hcl Hrm.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  destruct (counted_dec mem (loc 0) (Hcn (u32 (loc 0), cl) Hl)) as [Hcnt _].
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
  destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hcl0 & Bl & El).
  unfold bend in El. cbn [fst snd] in Hcl0, Bl, El.
  pose proof (bsz_range cl Hcl0) as Bcl.
  pose proof (Hcapw (u32 (loc 0), cl) Hl) as Ecw. cbn [fst snd] in Ecw.
  pose proof (u32_in (p8_len mem (loc 0))) as Rlen. pose proof (u32_in (loc 0)) as Rl.
  assert (Ecap : p8_cap mem (loc 0) = bsz cl - 12) by exact Ecw.
  pose proof (newcap_room mem (loc 0) (bsz cl - 12) Ecap ltac:(lia) (u32 (p8_len mem (loc 0))) ltac:(lia))
    as Hnc.
  destruct (Hrun uo bo (Env (ev :: path)) B L F mem glo (p8_newcap mem (loc 0)) Hclz Inv Hov Hcl Hrm)
    as (c2 & r & A & gA & F1 & Hto & Hc2 & Hn & Hup & Inv1 & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA).
  pose proof (bsz_range c2 Hc2) as Bc2. pose proof (u32_in r) as Rr.
  pose proof (Hlive (u32 (loc 0), cl) Hl) as Ol. unfold off, bend in Ol. cbn [fst snd] in Ol.
  assert (Hcap65 : p8_cap mem (loc 0) <= 65524) by (rewrite Ecap; lia).
  destruct (Runs uo bo Env Hclz path loc mem glo ev r Hfull (alloc_to_quiet _ _ _ _ _ _ _ _ _ _ Hto)
              ltac:(lia) ltac:(lia) H100 ltac:(lia) ltac:(lia) Hcap65 (or_intror Hcnt))
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov & Hend & Hgood & Edec & Smm & Sgg).
  destruct (alloc_end_to _ _ _ _ _ _ _ _ _ _ _ _ Hend Hto) as [EA EgA].
  rewrite EA in Hgood. rewrite EgA in Edec, Sgg.
  pose proof (answer_frame uo bo ta Or ev mem glo _ Aw Hans) as HA. rewrite Ov, EA in HA.
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hfull Hans ltac:(lia) ltac:(lia) H100 ltac:(lia) ltac:(lia) Hcap65).
  destruct R as (_ & _ & R1 & R2 & R3 & R4).
  (* the heap after the allocator, after the routine's own writes, after the old list is given up *)
  destruct Hgood as [_ Hout].
  assert (Ual : u32 (add32 r (p8_len mem (loc 0))) = u32 r + u32 (p8_len mem (loc 0))).
  { unfold add32. rewrite u32_id by (apply Z.mod_pos_bound; lia). apply Z.mod_small. lia. }
  assert (HM3 : forall x, ~ (u32 r + 4 <= x < u32 r + 8) -> ~ (u32 r + 12 <= x < u32 r + bsz c2) ->
                  p8_put (omem Or (S ev)) r (p8_len mem (loc 0)) (loc 1) x = A x).
  { intros x X1 X2. unfold p8_put. rewrite stored_out by lia. rewrite stored_out by (rewrite Ual; lia).
    apply Hout. lia. }
  assert (Inv2 : heap_inv B (fun x => x = (u32 r, c2) \/ L x) F1
                   (p8_put (omem Or (S ev)) r (p8_len mem (loc 0)) (loc 1)) (u32 (gA gl))).
  { apply (heap_inside B (fun x => x = (u32 r, c2) \/ L x) F1 A _ (u32 (gA gl)) (u32 r, c2) Inv1
             (or_introl eq_refl)).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply HM3; lia. }
  assert (Ll : (fun x => x = (u32 r, c2) \/ L x) (u32 (loc 0), cl)) by (right; exact Hl).
  assert (InvD : heap_inv B (fun x => x = (u32 r, c2) \/ L x) F1
                   (dec_mem (p8_put (omem Or (S ev)) r (p8_len mem (loc 0)) (loc 1)) (loc 0)) (u32 (gA gl))).
  { apply (heap_inside B (fun x => x = (u32 r, c2) \/ L x) F1 _ _ (u32 (gA gl)) (u32 (loc 0), cl) Inv2 Ll).
    intros x X1 X2. cbn [fst snd] in X1. unfold dec_mem. apply stored_out. lia. }
  assert (Ne : (u32 r, c2) <> (u32 (loc 0), cl)) by (intros E; injection E as E1' E2'; lia).
  assert (Efin : cmem s' = dec_end uo gA gd (p8_put (omem Or (S ev)) r (p8_len mem (loc 0)) (loc 1)) (loc 0))
    by (rewrite Smm; exact Edec).
  set (M3 := p8_put (omem Or (S ev)) r (p8_len mem (loc 0)) (loc 1)) in *.
  pose proof Inv2 as (_ & _ & _ & Hin2 & Hoff2 & _).
  assert (C1 : word M3 (u32 r) = 1).
  { rewrite <- Hone. apply word_ext. intros x Hx. apply HM3; lia. }
  assert (CntM3 : counted (fun x => x = (u32 r, c2) \/ L x) M3).
  { intros b [-> | Hb]; [cbn [fst]; rewrite C1; lia |].
    destruct (Hib b (or_introl Hb)) as (Cb & Bb & _). pose proof (bsz_range (snd b) Cb) as Sb.
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    rewrite (word_ext M3 mem (fst b)); [exact (Hcn b Hb) |].
    intros x Hx. rewrite HM3 by lia. apply HA; lia. }
  assert (Away : forall b, (b = (u32 r, c2) \/ L b) -> b <> (u32 (loc 0), cl) ->
            fst b + 4 <= u32 (loc 0) \/ u32 (loc 0) + bsz cl <= fst b).
  { intros b Hb Nb. destruct (Hin2 b (or_introl Hb)) as (Cb & _ & _).
    pose proof (bsz_range (snd b) Cb) as Sb.
    destruct (Hoff2 b (u32 (loc 0), cl) (or_introl Hb) (or_introl Ll)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. lia. }
  assert (EM3 : forall a, u32 (loc 0) <= a < u32 (loc 0) + bsz cl -> M3 a = mem a).
  { intros a Ha. first [rewrite HM3 by lia | rewrite HM2 by lia]. apply HA; lia. }
  assert (Edl0 : dc_left M3 (loc 0) = dc_left mem (loc 0)).
  { unfold dc_left. rewrite (word_ext M3 mem (u32 (loc 0) + 0)); [reflexivity |].
    intros x Hx. apply EM3. lia. }
  assert (Hheap : exists F',
            heap_inv B (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone gA gd mem (loc 0))) F'
                     (cmem s') (u32 (gA gl))
            /\ counted (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone gA gd mem (loc 0))) (cmem s')
            /\ (list_gone gA gd mem (loc 0) = false ->
                  (forall a, u32 (loc 0) + 4 <= a < u32 (loc 0) + bsz cl -> cmem s' a = mem a)
                  /\ word (cmem s') (u32 (loc 0))
                     = (if rv_below gA gd (loc 0) then word mem (u32 (loc 0)) else u32 (dc_left mem (loc 0))))).
  { unfold dec_end in Efin. unfold list_gone, dc_last. rewrite <- Edl0. fold (dc_last M3 (loc 0)).
    destruct (rv_below gA gd (loc 0)).
    - cbn [negb andb]. exists F1. rewrite Efin.
      split; [apply heap_less with (L := fun x => x = (u32 r, c2) \/ L x);
              [intros x Hx; exact (proj1 Hx) | exact Inv2] |].
      split; [intros b Hb; exact (CntM3 b (proj1 Hb)) |].
      intros _. split; [intros a Ha; apply EM3; lia |].
      apply word_ext. intros x Hx. apply EM3. lia.
    - cbn [negb andb]. destruct (dc_last M3 (loc 0)) eqn:Edl.
      + destruct (free_step_heap uo B (fun x => x = (u32 r, c2) \/ L x) F1 _ (u32 (gA gl)) (loc 0) cl
                    Hclz InvD Ll) as (Etiny & Inv3 & EcwD & _).
        rewrite Etiny in Efin.
        destruct (fr_mem_is uo (dec_mem M3 (loc 0)) (loc 0) cl Hclz Hcl0 EcwD) as [_ Efm].
        exists (fset F1 cl (u32 (loc 0) :: F1 cl)). rewrite Efin.
        split; [apply heap_less with (L := fun x => (x = (u32 r, c2) \/ L x) /\ x <> (u32 (loc 0), cl));
                [intros x Hx; exact (conj (proj1 Hx) (proj2 Hx eq_refl)) | exact Inv3] |].
        split; [| intros Ef; discriminate Ef].
        intros b [Hb Nb']. pose proof (Nb' eq_refl) as Nb. pose proof (Away b Hb Nb) as Aw'.
        destruct (Hin2 b (or_introl Hb)) as (_ & Bb & _).
        rewrite (word_ext (fr_mem uo (dec_mem M3 (loc 0)) (loc 0)) M3 (fst b)); [exact (CntM3 b Hb) |].
        intros x Hx. rewrite Efm. unfold free_mem, hslot, dec_mem.
        rewrite stored_out by lia. rewrite stored_out by lia. apply stored_out. lia.
      + exists F1. rewrite Efin.
        split; [apply heap_less with (L := fun x => x = (u32 r, c2) \/ L x);
                [intros x Hx; exact (proj1 Hx) | exact InvD] |].
        split.
        { intros b [Hb _].
          destruct (Hoff2 b (u32 (loc 0), cl) (or_introl Hb) (or_introl Ll)) as [E | O].
          * subst b. cbn [fst]. exact (proj2 (counted_dec M3 (loc 0) (CntM3 _ Ll)) Edl).
          * assert (Nb : b <> (u32 (loc 0), cl)).
            { intros E. subst b. unfold off, bend in O. cbn [fst snd] in O. lia. }
            pose proof (Away b Hb Nb) as Aw'. unfold dec_mem. rewrite word_keep by lia. exact (CntM3 b Hb). }
        intros _. split.
        { intros a Ha. unfold dec_mem. rewrite stored_out by lia. apply EM3. lia. }
        unfold dec_mem. rewrite word_stored. reflexivity. }
  destruct Hheap as (F' & InvF & CntF & Hstay).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  exists c2, r, (S (S d)), tr, s', Fu, F'.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
  split; [exact Hc2 |]. split; [lia |]. split; [exact Hup |].
  split; [rewrite Sgg; exact InvF |].
  split; [rewrite Sgg; exact Hstay |]. split; [exact Hlive |].
  split.
  { intros b a Hb Nb Ha.
    destruct (Hib b (or_introl Hb)) as (_ & Bb & _).
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. unfold bend in Ha.
    apply R4; lia. }
  split; [rewrite Sgg; exact CntF |].
  intros x Hx Nh.
  pose proof Inv1 as (_ & _ & _ & Hib1 & _).
  destruct (Hib1 (u32 r, c2) (or_introl (or_introl eq_refl))) as (_ & Br & _). cbn [fst] in Br.
  apply R4; lia.
Qed.

(* ══ A STATIC LIST ══════════════════════════════════════════════════════ *)

(* The same routine handed a list that is NOT a block of the heap: a full
   list in the module's data, under the heap's base and under the floor the
   releasing routine tests (what a list literal is). The routine takes a
   block, copies the list there and appends; the releasing routine, called
   on the static list, touches nothing. So the heap gains one live block and
   loses none, and NO byte under the heap's base changes but the thirteen
   heads -- the static list itself stays as it was, whole. *)
Theorem module_push8_static_heap : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta gl gd, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\ floor_of wasm dc gd /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F path loc mem glo ev,
    heap_inv B L F mem (u32 (glo gl)) -> counted L mem ->
    100 <= u32 (loc 0) -> u32 (loc 0) + 16 <= B -> u32 (loc 0) + 12 + u32 (p8_len mem (loc 0)) <= B ->
    rv_below glo gd (loc 0) = true ->
    p8_full mem (loc 0) = true ->
    u32 (p8_len mem (loc 0)) <= p8_cap mem (loc 0) -> p8_cap mem (loc 0) <= 65524 ->
    al_over (p8_newcap mem (loc 0)) = false -> al_classed uo (al_sz (p8_newcap mem (loc 0))) = true ->
    (al_head uo mem (al_sz (p8_newcap mem (loc 0))) = 0 ->
       al_wrap uo (glo gl) (al_sz (p8_newcap mem (loc 0))) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (p8_newcap mem (loc 0)))) ->
    exists c2 r d tr s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r]
      /\ (forall i, 0 <= i < u32 (p8_len mem (loc 0)) ->
            mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 (loc 0) + 12 + i))
      /\ (forall j, 0 <= j < 8 ->
            mbyte (cmem s') (u32 r + 12 + u32 (p8_len mem (loc 0)) + j) = (loc 1 / 256 ^ j) mod 256)
      /\ word (cmem s') (u32 r + 4) = (u32 (p8_len mem (loc 0)) + 8) mod M32
      /\ 0 <= c2 < 13 /\ 12 + u32 (p8_len mem (loc 0)) + 8 <= bsz c2
      /\ bsz c2 <= 2 * (u32 (p8_newcap mem (loc 0)) + 15)
      /\ heap_inv B (fun x => x = (u32 r, c2) \/ L x) F' (cmem s') (u32 (cglo s' gl))
      /\ (forall b, L b -> off (u32 r, c2) b)
      /\ (forall b a, L b -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ counted (fun x => x = (u32 r, c2) \/ L x) (cmem s')
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al cp dc H.
  destruct (push8s_heap_strict wasm cs f al cp dc H) as (ta & gd & Ta & Fl & Runs).
  destruct (push8s_heap_grown wasm cs f al cp dc H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { pose proof H as H0. unfold push8s_heap in H0. apply in_map_iff in H0.
    destruct H0 as ([[[f' al'] cp'] dc'] & E & _). injection E as -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (alloc_heap_run_g wasm al Ea) as (ta' & gl & Ta' & Hgl & Hrun).
  rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_at wasm al Ea) as (_ & ta' & Ta' & Aw).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta, gl, gd. split; [exact Ta |]. split; [exact Hgl |]. split; [exact Fl |].
  intros uo bo tbl Env Tgt Hclz B L F path loc mem glo ev Inv Hcn Hl100 Hl16 Hstat Hbelow Hfull Hlencap Hcap65
         Hov Hcl Hrm.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
  pose proof (u32_in (p8_len mem (loc 0))) as Rlen. pose proof (u32_in (loc 0)) as Rl.
  pose proof (newcap_room mem (loc 0) (p8_cap mem (loc 0)) eq_refl ltac:(lia) (u32 (p8_len mem (loc 0))) Hlencap)
    as Hnc.
  destruct (Hrun uo bo (Env (ev :: path)) B L F mem glo (p8_newcap mem (loc 0)) Hclz Inv Hov Hcl Hrm)
    as (c2 & r & A & gA & F1 & Hto & Hc2 & Hn & Hup & Inv1 & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA
        & Hglo).
  pose proof (bsz_range c2 Hc2) as Bc2. pose proof (u32_in r) as Rr.
  pose proof Inv1 as (_ & Hp1' & _ & Hib1 & _).
  destruct (Hib1 (u32 r, c2) (or_introl (or_introl eq_refl))) as (_ & Br & _). cbn [fst] in Br.
  (* the static list is under the floor when the allocator has answered *)
  assert (HbA : rv_below gA gd (loc 0) = true).
  { unfold rv_below in Hbelow |- *. apply Z.ltb_lt in Hbelow. apply Z.ltb_lt.
    destruct (Z.eq_dec gd gl) as [E | Ng]; [rewrite E; lia | rewrite (Hglo gd Ng); exact Hbelow]. }
  assert (Hu : under_then uo bo ta (Env (ev :: path)) mem glo (p8_newcap mem (loc 0)) gd (loc 0)).
  { intros fa tra oa sa Ra Outa.
    pose proof Hto as (f2 & tr2 & o2 & s2 & rest2 & R2 & _ & Out2 & _ & _ & EgA' & _).
    pose proof (run_same_end uo bo _ ta _ fa tra oa sa f2 tr2 o2 s2 Ra Outa R2 Out2) as E. subst s2.
    rewrite EgA'. exact HbA. }
  destruct (Runs uo bo Env Hclz path loc mem glo ev r Hfull (alloc_to_quiet _ _ _ _ _ _ _ _ _ _ Hto)
              ltac:(lia) ltac:(lia) H100 Hl100 ltac:(lia) Hcap65 (or_introl Hu))
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov & Hend & Hgood & Edec & Smm & Sgg).
  destruct (alloc_end_to _ _ _ _ _ _ _ _ _ _ _ _ Hend Hto) as [EA EgA].
  rewrite EA in Hgood. rewrite EgA in Edec, Sgg.
  pose proof (answer_frame uo bo ta Or ev mem glo _ Aw Hans) as HA. rewrite Ov, EA in HA.
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hfull Hans ltac:(lia) ltac:(lia) H100 Hl100 ltac:(lia) Hcap65).
  destruct R as (_ & _ & R1 & R2 & R3 & _).
  destruct Hgood as [_ Hout].
  assert (Ual : u32 (add32 r (p8_len mem (loc 0))) = u32 r + u32 (p8_len mem (loc 0))).
  { unfold add32. rewrite u32_id by (apply Z.mod_pos_bound; lia). apply Z.mod_small. lia. }
  set (M3 := p8_put (omem Or (S ev)) r (p8_len mem (loc 0)) (loc 1)) in *.
  assert (HM3 : forall x, ~ (u32 r + 4 <= x < u32 r + 8) -> ~ (u32 r + 12 <= x < u32 r + bsz c2) -> M3 x = A x).
  { intros x X1 X2. unfold M3, p8_put. rewrite stored_out by lia. rewrite stored_out by (rewrite Ual; lia).
    apply Hout. lia. }
  (* the releasing routine, on a list under the floor, leaves the memory as it came to it *)
  assert (Efin : cmem s' = M3).
  { rewrite Smm, Edec. unfold dec_end. rewrite HbA. reflexivity. }
  assert (Inv2 : heap_inv B (fun x => x = (u32 r, c2) \/ L x) F1 M3 (u32 (gA gl))).
  { apply (heap_inside B (fun x => x = (u32 r, c2) \/ L x) F1 A _ (u32 (gA gl)) (u32 r, c2) Inv1
             (or_introl eq_refl)).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply HM3; lia. }
  assert (C1 : word M3 (u32 r) = 1).
  { rewrite <- Hone. apply word_ext. intros x Hx. apply HM3; lia. }
  assert (Same : forall b a, L b -> fst b <= a < bend b -> M3 a = mem a).
  { intros b a Hb Ha.
    destruct (Hib b (or_introl Hb)) as (Cb & Bb & _). pose proof (bsz_range (snd b) Cb) as Sb.
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob, Ha. cbn [fst snd] in Ob.
    rewrite HM3 by lia. apply HA; lia. }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  exists c2, r, (S (S d)), tr, s', Fu, F1.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
  split; [exact Hc2 |]. split; [lia |]. split; [exact Hup |].
  split; [rewrite Sgg, Efin; exact Inv2 |]. split; [exact Hlive |].
  split; [intros b a Hb Ha; rewrite Efin; exact (Same b a Hb Ha) |].
  split.
  { rewrite Efin. intros b [-> | Hb]; [cbn [fst]; rewrite C1; lia |].
    destruct (Hib b (or_introl Hb)) as (Cb & _ & _). pose proof (bsz_range (snd b) Cb) as Sb.
    rewrite (word_ext M3 mem (fst b)); [exact (Hcn b Hb) |].
    intros x Hx. apply (Same b x Hb). unfold bend. lia. }
  intros x Hx Nh. rewrite Efin. rewrite HM3 by lia. apply HA; lia.
Qed.

Lemma rv_newcap_room : forall m l n cap, rv_cap m l = cap -> 0 <= cap <= 65524 ->
  cap <= u32 (rv_newcap m l n).
Proof.
  intros m l n cap Ecap Hcap.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  pose proof (GuardPartAsks.twice_is cap ltac:(lia)) as T.
  replace (cap <? H31) with true in T by (symmetry; apply Z.ltb_lt; unfold H31; lia).
  assert (Tw : u32 (rv_twice m l) = 2 * cap) by (unfold rv_twice; rewrite Ecap; exact T).
  unfold rv_newcap, rv_small. rewrite Tw.
  destruct (2 * cap <? u32 (shl32 n 2)) eqn:Es.
  - apply Z.ltb_lt in Es. lia.
  - rewrite Tw. lia.
Qed.

(* And it holds what was asked for, when that is below 2^30 (the routine
   shifts the number asked two bits left in 32: from 2^30 on that wraps, and
   the capacity it asks the allocator for can be less than the room asked). *)
Lemma rv_newcap_fits : forall m l n cap, rv_cap m l = cap -> 0 <= cap <= 65524 ->
  u32 (rv_len m l) <= cap -> u32 n < 1073741824 ->
  u32 (rv_len m l) + u32 n <= u32 (rv_newcap m l n).
Proof.
  intros m l n cap Ecap Hcap Hlen Hn.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  pose proof (GuardPartAsks.twice_is cap ltac:(lia)) as T.
  replace (cap <? H31) with true in T by (symmetry; apply Z.ltb_lt; unfold H31; lia).
  assert (Tw : u32 (rv_twice m l) = 2 * cap) by (unfold rv_twice; rewrite Ecap; exact T).
  assert (S4 : u32 (shl32 n 2) = 4 * u32 n).
  { unfold shl32. change (2 ^ (u32 2 mod 32)) with 4. pose proof (u32_in n) as Rn.
    unfold u32 at 1. rewrite Z.mod_mod by (rewrite EM; lia). rewrite Z.mod_small by lia. lia. }
  unfold rv_newcap, rv_small. rewrite Tw, S4.
  destruct (2 * cap <? 4 * u32 n) eqn:Es.
  - apply Z.ltb_lt in Es. rewrite S4. lia.
  - apply Z.ltb_ge in Es. rewrite Tw. lia.
Qed.

Theorem module_resv_heap : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta gl gd, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\ floor_of wasm dc gd /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F cl path loc mem glo ev,
    heap_inv B L F mem (u32 (glo gl)) -> L (u32 (loc 0), cl) ->
    12 + u32 (rv_len mem (loc 0)) <= bsz cl ->
    rv_short mem (loc 0) (loc 1) = true -> rv_shared mem (loc 0) = false -> counted L mem ->
    al_over (rv_newcap mem (loc 0) (loc 1)) = false ->
    al_classed uo (al_sz (rv_newcap mem (loc 0) (loc 1))) = true ->
    (al_head uo mem (al_sz (rv_newcap mem (loc 0) (loc 1))) = 0 ->
       al_wrap uo (glo gl) (al_sz (rv_newcap mem (loc 0) (loc 1))) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (rv_newcap mem (loc 0) (loc 1)))) ->
    exists c2 r d tr s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r]
      /\ (forall i, 0 <= i < u32 (rv_len mem (loc 0)) ->
            mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 (loc 0) + 12 + i))
      /\ word (cmem s') (u32 r + 4) = u32 (rv_len mem (loc 0))
      /\ 0 <= c2 < 13 /\ 12 + u32 (rv_len mem (loc 0)) <= bsz c2
      /\ bsz c2 <= 2 * (u32 (rv_newcap mem (loc 0) (loc 1)) + 15)
      /\ heap_inv B (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone (cglo s') gd mem (loc 0))) F'
                  (cmem s') (u32 (cglo s' gl))
      /\ (list_gone (cglo s') gd mem (loc 0) = false ->
            (forall a, u32 (loc 0) + 4 <= a < u32 (loc 0) + bsz cl -> cmem s' a = mem a)
            /\ word (cmem s') (u32 (loc 0))
               = (if rv_below (cglo s') gd (loc 0) then word mem (u32 (loc 0)) else u32 (dc_left mem (loc 0))))
      /\ (forall b, L b -> off (u32 r, c2) b)
      /\ (forall b a, L b -> b <> (u32 (loc 0), cl) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ counted (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone (cglo s') gd mem (loc 0))) (cmem s')
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x)
      /\ (u32 (loc 1) < 1073741824 -> 12 + u32 (rv_len mem (loc 0)) + u32 (loc 1) <= bsz c2).
Proof.
  intros wasm cs f al cp ex dc g H.
  destruct (resvs_heap_strict wasm cs f al cp ex dc g H) as (ta & gd & Ta & Fl & Runs).
  destruct (resvs_heap_grown wasm cs f al cp ex dc g H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { pose proof H as H0. unfold resvs_heap in H0. apply in_map_iff in H0.
    destruct H0 as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _). injection E as -> -> -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (alloc_heap_run wasm al Ea) as (ta' & gl & Ta' & Hgl & Hrun).
  rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_at wasm al Ea) as (_ & ta' & Ta' & Aw).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta, gl, gd. split; [exact Ta |]. split; [exact Hgl |]. split; [exact Fl |].
  intros uo bo tbl Env Tgt Hclz B L F cl path loc mem glo ev Inv Hl Hfits Hshort Hsh Hcn Hov Hcl Hrm.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  destruct (counted_dec mem (loc 0) (Hcn (u32 (loc 0), cl) Hl)) as [Hcnt _].
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
  destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hcl0 & Bl & El).
  unfold bend in El. cbn [fst snd] in Hcl0, Bl, El.
  pose proof (bsz_range cl Hcl0) as Bcl.
  pose proof (Hcapw (u32 (loc 0), cl) Hl) as Ecw. cbn [fst snd] in Ecw.
  pose proof (u32_in (rv_len mem (loc 0))) as Rlen. pose proof (u32_in (loc 0)) as Rl.
  assert (Ecap : rv_cap mem (loc 0) = bsz cl - 12) by exact Ecw.
  pose proof (rv_newcap_room mem (loc 0) (loc 1) (bsz cl - 12) Ecap ltac:(lia)) as Hnc.
  destruct (Hrun uo bo (Env (ev :: path)) B L F mem glo (rv_newcap mem (loc 0) (loc 1)) Hclz Inv Hov Hcl Hrm)
    as (c2 & r & A & gA & F1 & Hto & Hc2 & Hn & Hup & Inv1 & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA).
  pose proof (bsz_range c2 Hc2) as Bc2. pose proof (u32_in r) as Rr.
  pose proof (Hlive (u32 (loc 0), cl) Hl) as Ol. unfold off, bend in Ol. cbn [fst snd] in Ol.
  assert (Hcap65 : rv_cap mem (loc 0) <= 65524) by (rewrite Ecap; lia).
  destruct (Runs uo bo Env Hclz path loc mem glo ev r Hshort (alloc_to_quiet _ _ _ _ _ _ _ _ _ _ Hto)
              ltac:(lia) ltac:(lia) H100 ltac:(lia) ltac:(lia) Hcap65 (or_intror Hsh) (or_intror Hcnt))
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov & Hend & Hgood & Edec & Smm & Sgg).
  destruct (alloc_end_to _ _ _ _ _ _ _ _ _ _ _ _ Hend Hto) as [EA EgA].
  rewrite EA in Hgood. rewrite EgA in Edec, Sgg.
  pose proof (answer_frame uo bo ta Or ev mem glo _ Aw Hans) as HA. rewrite Ov, EA in HA.
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hshort Hans ltac:(lia) ltac:(lia) H100 ltac:(lia) ltac:(lia) Hcap65).
  destruct R as (_ & _ & R1 & R2 & R4).
  (* the heap after the allocator, after the routine's own writes, after the old list is given up *)
  destruct Hgood as [_ Hout]. rewrite (add32_small r 12) in Hout by lia.
  assert (HM2 : forall x, ~ (u32 r + 4 <= x < u32 r + 8) -> ~ (u32 r + 12 <= x < u32 r + bsz c2) ->
                  mstore (omem Or (S ev)) 4 (u32 r + 4) (rv_len mem (loc 0)) x = A x).
  { intros x X1 X2. rewrite stored_out by lia. apply Hout. lia. }
  assert (Inv2 : heap_inv B (fun x => x = (u32 r, c2) \/ L x) F1
                   (mstore (omem Or (S ev)) 4 (u32 r + 4) (rv_len mem (loc 0))) (u32 (gA gl))).
  { apply (heap_inside B (fun x => x = (u32 r, c2) \/ L x) F1 A _ (u32 (gA gl)) (u32 r, c2) Inv1
             (or_introl eq_refl)).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply HM2; lia. }
  assert (Ll : (fun x => x = (u32 r, c2) \/ L x) (u32 (loc 0), cl)) by (right; exact Hl).
  assert (InvD : heap_inv B (fun x => x = (u32 r, c2) \/ L x) F1
                   (dec_mem (mstore (omem Or (S ev)) 4 (u32 r + 4) (rv_len mem (loc 0))) (loc 0)) (u32 (gA gl))).
  { apply (heap_inside B (fun x => x = (u32 r, c2) \/ L x) F1 _ _ (u32 (gA gl)) (u32 (loc 0), cl) Inv2 Ll).
    intros x X1 X2. cbn [fst snd] in X1. unfold dec_mem. apply stored_out. lia. }
  assert (Ne : (u32 r, c2) <> (u32 (loc 0), cl)) by (intros E; injection E as E1' E2'; lia).
  assert (Efin : cmem s' = dec_end uo gA gd (mstore (omem Or (S ev)) 4 (u32 r + 4) (rv_len mem (loc 0))) (loc 0))
    by (rewrite Smm; exact Edec).
  set (M3 := mstore (omem Or (S ev)) 4 (u32 r + 4) (rv_len mem (loc 0))) in *.
  pose proof Inv2 as (_ & _ & _ & Hin2 & Hoff2 & _).
  assert (C1 : word M3 (u32 r) = 1).
  { rewrite <- Hone. apply word_ext. intros x Hx. apply HM2; lia. }
  assert (CntM3 : counted (fun x => x = (u32 r, c2) \/ L x) M3).
  { intros b [-> | Hb]; [cbn [fst]; rewrite C1; lia |].
    destruct (Hib b (or_introl Hb)) as (Cb & Bb & _). pose proof (bsz_range (snd b) Cb) as Sb.
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    rewrite (word_ext M3 mem (fst b)); [exact (Hcn b Hb) |].
    intros x Hx. rewrite HM2 by lia. apply HA; lia. }
  assert (Away : forall b, (b = (u32 r, c2) \/ L b) -> b <> (u32 (loc 0), cl) ->
            fst b + 4 <= u32 (loc 0) \/ u32 (loc 0) + bsz cl <= fst b).
  { intros b Hb Nb. destruct (Hin2 b (or_introl Hb)) as (Cb & _ & _).
    pose proof (bsz_range (snd b) Cb) as Sb.
    destruct (Hoff2 b (u32 (loc 0), cl) (or_introl Hb) (or_introl Ll)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. lia. }
  assert (EM3 : forall a, u32 (loc 0) <= a < u32 (loc 0) + bsz cl -> M3 a = mem a).
  { intros a Ha. first [rewrite HM3 by lia | rewrite HM2 by lia]. apply HA; lia. }
  assert (Edl0 : dc_left M3 (loc 0) = dc_left mem (loc 0)).
  { unfold dc_left. rewrite (word_ext M3 mem (u32 (loc 0) + 0)); [reflexivity |].
    intros x Hx. apply EM3. lia. }
  assert (Hheap : exists F',
            heap_inv B (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone gA gd mem (loc 0))) F'
                     (cmem s') (u32 (gA gl))
            /\ counted (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone gA gd mem (loc 0))) (cmem s')
            /\ (list_gone gA gd mem (loc 0) = false ->
                  (forall a, u32 (loc 0) + 4 <= a < u32 (loc 0) + bsz cl -> cmem s' a = mem a)
                  /\ word (cmem s') (u32 (loc 0))
                     = (if rv_below gA gd (loc 0) then word mem (u32 (loc 0)) else u32 (dc_left mem (loc 0))))).
  { unfold dec_end in Efin. unfold list_gone, dc_last. rewrite <- Edl0. fold (dc_last M3 (loc 0)).
    destruct (rv_below gA gd (loc 0)).
    - cbn [negb andb]. exists F1. rewrite Efin.
      split; [apply heap_less with (L := fun x => x = (u32 r, c2) \/ L x);
              [intros x Hx; exact (proj1 Hx) | exact Inv2] |].
      split; [intros b Hb; exact (CntM3 b (proj1 Hb)) |].
      intros _. split; [intros a Ha; apply EM3; lia |].
      apply word_ext. intros x Hx. apply EM3. lia.
    - cbn [negb andb]. destruct (dc_last M3 (loc 0)) eqn:Edl.
      + destruct (free_step_heap uo B (fun x => x = (u32 r, c2) \/ L x) F1 _ (u32 (gA gl)) (loc 0) cl
                    Hclz InvD Ll) as (Etiny & Inv3 & EcwD & _).
        rewrite Etiny in Efin.
        destruct (fr_mem_is uo (dec_mem M3 (loc 0)) (loc 0) cl Hclz Hcl0 EcwD) as [_ Efm].
        exists (fset F1 cl (u32 (loc 0) :: F1 cl)). rewrite Efin.
        split; [apply heap_less with (L := fun x => (x = (u32 r, c2) \/ L x) /\ x <> (u32 (loc 0), cl));
                [intros x Hx; exact (conj (proj1 Hx) (proj2 Hx eq_refl)) | exact Inv3] |].
        split; [| intros Ef; discriminate Ef].
        intros b [Hb Nb']. pose proof (Nb' eq_refl) as Nb. pose proof (Away b Hb Nb) as Aw'.
        destruct (Hin2 b (or_introl Hb)) as (_ & Bb & _).
        rewrite (word_ext (fr_mem uo (dec_mem M3 (loc 0)) (loc 0)) M3 (fst b)); [exact (CntM3 b Hb) |].
        intros x Hx. rewrite Efm. unfold free_mem, hslot, dec_mem.
        rewrite stored_out by lia. rewrite stored_out by lia. apply stored_out. lia.
      + exists F1. rewrite Efin.
        split; [apply heap_less with (L := fun x => x = (u32 r, c2) \/ L x);
                [intros x Hx; exact (proj1 Hx) | exact InvD] |].
        split.
        { intros b [Hb _].
          destruct (Hoff2 b (u32 (loc 0), cl) (or_introl Hb) (or_introl Ll)) as [E | O].
          * subst b. cbn [fst]. exact (proj2 (counted_dec M3 (loc 0) (CntM3 _ Ll)) Edl).
          * assert (Nb : b <> (u32 (loc 0), cl)).
            { intros E. subst b. unfold off, bend in O. cbn [fst snd] in O. lia. }
            pose proof (Away b Hb Nb) as Aw'. unfold dec_mem. rewrite word_keep by lia. exact (CntM3 b Hb). }
        intros _. split.
        { intros a Ha. unfold dec_mem. rewrite stored_out by lia. apply EM3. lia. }
        unfold dec_mem. rewrite word_stored. reflexivity. }
  destruct Hheap as (F' & InvF & CntF & Hstay).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  exists c2, r, (S (S d)), tr, s', Fu, F'.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 |].
  split; [exact Hc2 |]. split; [lia |]. split; [exact Hup |].
  split; [rewrite Sgg; exact InvF |].
  split; [rewrite Sgg; exact Hstay |]. split; [exact Hlive |].
  split.
  { intros b a Hb Nb Ha.
    destruct (Hib b (or_introl Hb)) as (_ & Bb & _).
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. unfold bend in Ha.
    apply R4; lia. }
  split; [rewrite Sgg; exact CntF |].
  split.
  { intros x Hx Nh.
    pose proof Inv1 as (_ & _ & _ & Hib1 & _).
    destruct (Hib1 (u32 r, c2) (or_introl (or_introl eq_refl))) as (_ & Br & _). cbn [fst] in Br.
    apply R4; lia. }
  intros Hasked.
  pose proof (rv_newcap_fits mem (loc 0) (loc 1) (bsz cl - 12) Ecap ltac:(lia) ltac:(lia) Hasked) as Hf.
  lia.
Qed.

(* ══ THE PATH WITH ROOM ════════════════════════════════════════════════ *)

(* The routine that keeps room, handed a STATIC list short of the room asked
   for: under the heap's base, under the floor that routine tests (the
   global `g`: it then gives the list up whatever its count word holds) and
   under the floor the releasing routine tests (`gd`: that routine touches
   nothing). The heap gains one live block and loses none; no byte under the
   heap's base changes but the thirteen heads. *)
Theorem module_resv_static_heap : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta gl gd, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\ floor_of wasm dc gd /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F path loc mem glo ev,
    heap_inv B L F mem (u32 (glo gl)) -> counted L mem ->
    100 <= u32 (loc 0) -> u32 (loc 0) + 16 <= B -> u32 (loc 0) + 12 + u32 (rv_len mem (loc 0)) <= B ->
    rv_below glo g (loc 0) = true -> rv_below glo gd (loc 0) = true ->
    rv_short mem (loc 0) (loc 1) = true ->
    u32 (rv_len mem (loc 0)) <= rv_cap mem (loc 0) -> rv_cap mem (loc 0) <= 65524 ->
    al_over (rv_newcap mem (loc 0) (loc 1)) = false ->
    al_classed uo (al_sz (rv_newcap mem (loc 0) (loc 1))) = true ->
    (al_head uo mem (al_sz (rv_newcap mem (loc 0) (loc 1))) = 0 ->
       al_wrap uo (glo gl) (al_sz (rv_newcap mem (loc 0) (loc 1))) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (rv_newcap mem (loc 0) (loc 1)))) ->
    exists c2 r d tr s' Fu F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r]
      /\ (forall i, 0 <= i < u32 (rv_len mem (loc 0)) ->
            mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 (loc 0) + 12 + i))
      /\ word (cmem s') (u32 r + 4) = u32 (rv_len mem (loc 0))
      /\ 0 <= c2 < 13 /\ 12 + u32 (rv_len mem (loc 0)) <= bsz c2
      /\ bsz c2 <= 2 * (u32 (rv_newcap mem (loc 0) (loc 1)) + 15)
      /\ heap_inv B (fun x => x = (u32 r, c2) \/ L x) F' (cmem s') (u32 (cglo s' gl))
      /\ (forall b, L b -> off (u32 r, c2) b)
      /\ (forall b a, L b -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ counted (fun x => x = (u32 r, c2) \/ L x) (cmem s')
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al cp ex dc g H.
  destruct (resvs_heap_strict wasm cs f al cp ex dc g H) as (ta & gd & Ta & Fl & Runs).
  destruct (resvs_heap_grown wasm cs f al cp ex dc g H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { pose proof H as H0. unfold resvs_heap in H0. apply in_map_iff in H0.
    destruct H0 as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _). injection E as -> -> -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (alloc_heap_run_g wasm al Ea) as (ta' & gl & Ta' & Hgl & Hrun).
  rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_at wasm al Ea) as (_ & ta' & Ta' & Aw).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta, gl, gd. split; [exact Ta |]. split; [exact Hgl |]. split; [exact Fl |].
  intros uo bo tbl Env Tgt Hclz B L F path loc mem glo ev Inv Hcn Hl100 Hl16 Hstat Hbelow Hbelowd Hshort Hlencap
         Hcap65 Hov Hcl Hrm.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
  pose proof (u32_in (rv_len mem (loc 0))) as Rlen. pose proof (u32_in (loc 0)) as Rl.
  pose proof (rv_newcap_room mem (loc 0) (loc 1) (rv_cap mem (loc 0)) eq_refl ltac:(lia)) as Hnc.
  destruct (Hrun uo bo (Env (ev :: path)) B L F mem glo (rv_newcap mem (loc 0) (loc 1)) Hclz Inv Hov Hcl Hrm)
    as (c2 & r & A & gA & F1 & Hto & Hc2 & Hn & Hup & Inv1 & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA
        & Hglo).
  pose proof (bsz_range c2 Hc2) as Bc2. pose proof (u32_in r) as Rr.
  pose proof Inv1 as (_ & Hp1' & _ & Hib1 & _).
  destruct (Hib1 (u32 r, c2) (or_introl (or_introl eq_refl))) as (_ & Br & _). cbn [fst] in Br.
  (* the static list is under both floors when the allocator has answered *)
  assert (Under : forall g0, rv_below glo g0 (loc 0) = true -> rv_below gA g0 (loc 0) = true).
  { intros g0 Hb. unfold rv_below in Hb |- *. apply Z.ltb_lt in Hb. apply Z.ltb_lt.
    destruct (Z.eq_dec g0 gl) as [E | Ng]; [rewrite E; lia | rewrite (Hglo g0 Ng); exact Hb]. }
  assert (Hu : forall g0, rv_below glo g0 (loc 0) = true ->
            under_then uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem (loc 0) (loc 1)) g0 (loc 0)).
  { intros g0 Hb fa tra oa sa Ra Outa.
    pose proof Hto as (f2 & tr2 & o2 & s2 & rest2 & R2 & _ & Out2 & _ & _ & EgA' & _).
    pose proof (run_same_end uo bo _ ta _ fa tra oa sa f2 tr2 o2 s2 Ra Outa R2 Out2) as E. subst s2.
    rewrite EgA'. exact (Under g0 Hb). }
  destruct (Runs uo bo Env Hclz path loc mem glo ev r Hshort (alloc_to_quiet _ _ _ _ _ _ _ _ _ _ Hto)
              ltac:(lia) ltac:(lia) H100 Hl100 ltac:(lia) Hcap65 (or_introl (Hu g Hbelow)) (or_introl (Hu gd Hbelowd)))
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov & Hend & Hgood & Edec & Smm & Sgg).
  destruct (alloc_end_to _ _ _ _ _ _ _ _ _ _ _ _ Hend Hto) as [EA EgA].
  rewrite EA in Hgood. rewrite EgA in Edec, Sgg.
  pose proof (answer_frame uo bo ta Or ev mem glo _ Aw Hans) as HA. rewrite Ov, EA in HA.
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hshort Hans ltac:(lia) ltac:(lia) H100 Hl100 ltac:(lia) Hcap65).
  destruct R as (_ & _ & R1 & R2 & _).
  destruct Hgood as [_ Hout]. rewrite (add32_small r 12) in Hout by lia.
  set (M3 := mstore (omem Or (S ev)) 4 (u32 r + 4) (rv_len mem (loc 0))) in *.
  assert (HM2 : forall x, ~ (u32 r + 4 <= x < u32 r + 8) -> ~ (u32 r + 12 <= x < u32 r + bsz c2) -> M3 x = A x).
  { intros x X1 X2. unfold M3. rewrite stored_out by lia. apply Hout. lia. }
  assert (Efin : cmem s' = M3).
  { rewrite Smm, Edec. unfold dec_end. rewrite (Under gd Hbelowd). reflexivity. }
  assert (Inv2 : heap_inv B (fun x => x = (u32 r, c2) \/ L x) F1 M3 (u32 (gA gl))).
  { apply (heap_inside B (fun x => x = (u32 r, c2) \/ L x) F1 A _ (u32 (gA gl)) (u32 r, c2) Inv1
             (or_introl eq_refl)).
    intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply HM2; lia. }
  assert (C1 : word M3 (u32 r) = 1).
  { rewrite <- Hone. apply word_ext. intros x Hx. apply HM2; lia. }
  assert (Same : forall b a, L b -> fst b <= a < bend b -> M3 a = mem a).
  { intros b a Hb Ha.
    destruct (Hib b (or_introl Hb)) as (Cb & Bb & _). pose proof (bsz_range (snd b) Cb) as Sb.
    pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob, Ha. cbn [fst snd] in Ob.
    rewrite HM2 by lia. apply HA; lia. }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f Or fuel _ tr _ s' He eq_refl)
    as (Fu & HF).
  exists c2, r, (S (S d)), tr, s', Fu, F1.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 |].
  split; [exact Hc2 |]. split; [lia |]. split; [exact Hup |].
  split; [rewrite Sgg, Efin; exact Inv2 |]. split; [exact Hlive |].
  split; [intros b a Hb Ha; rewrite Efin; exact (Same b a Hb Ha) |].
  split.
  { rewrite Efin. intros b [-> | Hb]; [cbn [fst]; rewrite C1; lia |].
    destruct (Hib b (or_introl Hb)) as (Cb & _ & _). pose proof (bsz_range (snd b) Cb) as Sb.
    rewrite (word_ext M3 mem (fst b)); [exact (Hcn b Hb) |].
    intros x Hx. apply (Same b x Hb). unfold bend. lia. }
  intros x Hx Nh. rewrite Efin. rewrite HM2 by lia. apply HA; lia.
Qed.

Lemma mbyte_stored : forall m w a v j, 0 <= j < w -> mbyte (mstore m w a v) (a + j) = (v / 256 ^ j) mod 256.
Proof.
  intros m w a v j Hj. unfold mbyte, mstore.
  replace ((a <=? a + j) && (a + j <? a + w)) with true
    by (symmetry; apply andb_true_iff; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace (a + j - a) with j by lia. apply Z.mod_mod. lia.
Qed.

Lemma no_calls_at : forall (tr : trace) q y, calls_at tr q = [] -> ~ In (q, y) tr.
Proof.
  intros tr q y H Hin. assert (X : In y (calls_at tr q)).
  { unfold calls_at. apply in_map_iff. exists (q, y). split; [reflexivity |]. apply filter_In.
    split; [exact Hin | cbn [fst]; apply Nat.eqb_refl]. }
  rewrite H in X. destruct X.
Qed.

(* The routine that appends eight bytes, on a list that has room for them:
   it calls nothing, writes the value past the last element and the new
   length, and returns the list. On a heap in the invariant, the list a
   live block that holds its length: the module's own execution is that,
   both writes lie inside the list's block, and the heap is in the
   invariant as it was -- the same blocks live, the lists the same. *)
Theorem module_push8_room_heap : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_all wasm cs) ->
  forall uo bo tbl Env Tgt B L F p cl path loc mem glo ev,
    heap_inv B L F mem p -> L (u32 (loc 0), cl) -> 12 + u32 (p8_len mem (loc 0)) <= bsz cl ->
    p8_full mem (loc 0) = false ->
    exists tr s' Fu,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1 fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ORet s'))
      /\ cstk s' = [loc 0] /\ cglo s' = glo
      /\ cmem s' = p8_put mem (loc 0) (p8_len mem (loc 0)) (loc 1)
      /\ (forall i, 0 <= i < u32 (p8_len mem (loc 0)) ->
            mbyte (cmem s') (u32 (loc 0) + 12 + i) = mbyte mem (u32 (loc 0) + 12 + i))
      /\ (forall j, 0 <= j < 8 ->
            mbyte (cmem s') (u32 (loc 0) + 12 + u32 (p8_len mem (loc 0)) + j) = (loc 1 / 256 ^ j) mod 256)
      /\ word (cmem s') (u32 (loc 0) + 4) = u32 (p8_len mem (loc 0)) + 8
      /\ 12 + (u32 (p8_len mem (loc 0)) + 8) <= bsz cl
      /\ heap_inv B L F (cmem s') p
      /\ (forall b a, L b -> b <> (u32 (loc 0), cl) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ (counted L mem -> counted L (cmem s'))
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al cp dc H.
  assert (T1 : tab (module_trees wasm) f = Some (push8_tree al cp dc)).
  { unfold push8s_all in H. cbv zeta in H. apply in_map_iff in H.
    destruct H as ([[[f' al'] cp'] dc'] & E & _). injection E as -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. destruct E as [_ E].
    destruct (tab (module_trees wasm) f) as [t|]; [| discriminate E].
    apply tree_eqb_eq in E. subst t. reflexivity. }
  intros uo bo tbl Env Tgt B L F p cl path loc mem glo ev Inv Hl Hfits Hroom.
  destruct (push8_halts uo bo (Env path) al cp dc (mkC loc [] mem glo ev) eq_refl 64%nat ltac:(lia))
    as (tr & s' & [Hrun | Hrun]).
  - pose proof (push8_ends uo bo (Env path) al cp dc 64%nat _ tr _ Hrun eq_refl s' eq_refl) as P.
    unfold push8_post in P. cbv zeta in P. cbn [cloc cmem cglo cev] in P. rewrite Hroom in P.
    destruct P as (Eo & _). discriminate Eo.
  - pose proof (push8_ends uo bo (Env path) al cp dc 64%nat _ tr _ Hrun eq_refl s' eq_refl) as P.
    unfold push8_post in P. cbv zeta in P. cbn [cloc cmem cglo cev] in P. rewrite Hroom in P.
    destruct P as (_ & Sst & Sm & Sg & _ & C1 & C2 & C3).
    assert (He : exec_s uo bo (tab (module_trees wasm)) Env 1 path f (Env path) 64%nat (mkC loc [] mem glo ev)
                   tr (ORet s')).
    { cbn [exec_s]. exists (push8_tree al cp dc). split; [exact T1 |]. split; [exact Hrun |].
      split; [intros q y _ _; apply agree_refl |].
      intros q x np nr y Hc Hy. exfalso. rewrite push8_calls in Hc. cbn [In] in Hc.
      destruct Hc as [E | [E | [E | []]]]; injection E as <- _ _ _;
        [exact (no_calls_at tr _ y C1 Hy) | exact (no_calls_at tr _ y C2 Hy) | exact (no_calls_at tr _ y C3 Hy)]. }
    destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f (Env path) 64%nat _ tr _ s' He
                eq_refl) as (Fu & HF).
    exists tr, s', Fu. split; [exact HF |]. split; [exact Sst |]. split; [exact Sg |]. split; [exact Sm |].
    pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
    destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hcl0 & Bl & El).
    unfold bend in El. cbn [fst snd] in Hcl0, Bl, El.
    pose proof (bsz_range cl Hcl0) as Bcl.
    pose proof (Hcapw (u32 (loc 0), cl) Hl) as Ecw. cbn [fst snd] in Ecw.
    pose proof (u32_in (p8_len mem (loc 0))) as Rlen. pose proof (u32_in (loc 0)) as Rl.
    pose proof (eq_refl : M32 = 4294967296) as EM.
    assert (Esub : u32 (sub32 (bsz cl - 12) (p8_len mem (loc 0))) = bsz cl - 12 - u32 (p8_len mem (loc 0))).
    { unfold sub32. rewrite (u32_id (bsz cl - 12)) by lia.
      rewrite (Z.mod_small (bsz cl - 12 - u32 (p8_len mem (loc 0)))) by lia. apply u32_id. lia. }
    assert (Hlen8 : u32 (p8_len mem (loc 0)) + 8 <= bsz cl - 12).
    { unfold p8_full, p8_cap in Hroom. rewrite Ecw, Esub in Hroom. apply Z.ltb_ge in Hroom.
      change (u32 8) with 8 in Hroom. lia. }
    assert (Ual : u32 (add32 (loc 0) (p8_len mem (loc 0))) = u32 (loc 0) + u32 (p8_len mem (loc 0))).
    { unfold add32. rewrite u32_id by (apply Z.mod_pos_bound; lia). apply Z.mod_small. lia. }
    assert (Out : forall x, ~ (u32 (loc 0) + 4 <= x < u32 (loc 0) + 8) ->
                    ~ (u32 (loc 0) + 12 <= x < u32 (loc 0) + bsz cl) -> cmem s' x = mem x).
    { intros x X1 X2. rewrite Sm. unfold p8_put. rewrite stored_out by lia.
      rewrite stored_out by (rewrite Ual; lia). reflexivity. }
    split.
    { intros i Hi. rewrite Sm. unfold p8_put. rewrite mbyte_mstore_other by lia.
      rewrite mbyte_mstore_other by (rewrite Ual; lia). reflexivity. }
    split.
    { intros j Hj. rewrite Sm. unfold p8_put. rewrite mbyte_mstore_other by lia.
      replace (u32 (loc 0) + 12 + u32 (p8_len mem (loc 0)) + j)
        with (u32 (add32 (loc 0) (p8_len mem (loc 0))) + 12 + j) by (rewrite Ual; lia).
      apply mbyte_stored. lia. }
    split.
    { rewrite Sm. unfold p8_put. rewrite word_set_u32. unfold add32. change (u32 8) with 8.
      rewrite u32_id by (apply Z.mod_pos_bound; lia). apply Z.mod_small. lia. }
    split; [lia |].
    split.
    { apply (heap_inside B L F mem _ p (u32 (loc 0), cl) Inv Hl).
      intros x X1 X2. unfold bend in X2. cbn [fst snd] in X1, X2. apply Out; lia. }
    assert (Away : forall b a, L b -> b <> (u32 (loc 0), cl) -> fst b <= a < bend b -> cmem s' a = mem a).
    { intros b a Hb Nb Ha.
      destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
      unfold off, bend in O. cbn [fst snd] in O. unfold bend in Ha. apply Out; lia. }
    split; [exact Away |].
    split.
    { intros Hcn b Hb.
      destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O].
      + subst b. cbn [fst]. rewrite (word_ext (cmem s') mem (u32 (loc 0))); [exact (Hcn _ Hl) |].
        intros x Hx. apply Out; lia.
      + assert (Nb : b <> (u32 (loc 0), cl)).
        { intros E. subst b. unfold off, bend in O. cbn [fst snd] in O. lia. }
        destruct (Hib b (or_introl Hb)) as (Cb & _ & _). pose proof (bsz_range (snd b) Cb) as Sb.
        rewrite (word_ext (cmem s') mem (fst b)); [exact (Hcn b Hb) |].
        intros x Hx. apply (Away b x Hb Nb). unfold bend. lia. }
    intros x Hx Nh. apply Out; lia.
Qed.

(* The routine that keeps room for more, on a list that has it: it calls
   nothing and writes nothing, and returns the list. So the module's own
   execution is that from ANY state -- no premise on the heap -- and on a
   heap in the invariant, the list a live block that holds its length, the
   bytes asked for lie past its last element inside its block. *)
Theorem module_resv_room_heap : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_all wasm cs) ->
  forall uo bo tbl Env Tgt path loc mem glo ev,
    rv_short mem (loc 0) (loc 1) = false ->
    exists tr s' Fu,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1 fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ORet s'))
      /\ cstk s' = [loc 0] /\ cglo s' = glo /\ cmem s' = mem
      /\ (forall B L F p cl, heap_inv B L F mem p -> L (u32 (loc 0), cl) ->
            12 + u32 (rv_len mem (loc 0)) <= bsz cl ->
            12 + u32 (rv_len mem (loc 0)) + u32 (loc 1) <= bsz cl).
Proof.
  intros wasm cs f al cp ex dc g H.
  assert (T1 : tab (module_trees wasm) f = Some (resv_tree al cp ex dc g)).
  { unfold resvs_all in H. cbv zeta in H. apply in_map_iff in H.
    destruct H as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _). injection E as -> -> -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. destruct E as [_ E].
    destruct (tab (module_trees wasm) f) as [t|]; [| discriminate E].
    apply tree_eqb_eq in E. subst t. reflexivity. }
  intros uo bo tbl Env Tgt path loc mem glo ev Hroom.
  destruct (resv_halts uo bo (Env path) al cp ex dc g (mkC loc [] mem glo ev) eq_refl 63%nat ltac:(lia))
    as (tr & o & Hrun & Ho).
  pose proof (resv_ends uo bo (Env path) al cp ex dc g 63%nat _ tr o Hrun eq_refl Ho) as P.
  unfold resv_post in P. cbv zeta in P. cbn [cloc cmem cglo cev] in P. rewrite Hroom in P.
  destruct P as (C1 & C2 & C3 & C4 & s' & -> & Sst & Sm & Sg & _).
  assert (He : exec_s uo bo (tab (module_trees wasm)) Env 1 path f (Env path) 63%nat (mkC loc [] mem glo ev)
                 tr (ORet s')).
  { cbn [exec_s]. exists (resv_tree al cp ex dc g). split; [exact T1 |]. split; [exact Hrun |].
    split; [intros q y _ _; apply agree_refl |].
    intros q x np nr y Hc Hy. exfalso. rewrite resv_calls in Hc. cbn [In] in Hc.
    destruct Hc as [E | [E | [E | [E | []]]]]; injection E as <- _ _ _;
      [exact (no_calls_at tr _ y C1 Hy) | exact (no_calls_at tr _ y C2 Hy) | exact (no_calls_at tr _ y C3 Hy)
      | exact (no_calls_at tr _ y C4 Hy)]. }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f (Env path) 63%nat _ tr _ s' He
              eq_refl) as (Fu & HF).
  exists tr, s', Fu. split; [exact HF |]. split; [exact Sst |]. split; [exact Sg |]. split; [exact Sm |].
  intros B L F p cl Inv Hl Hfits.
  pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
  destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hcl0 & Bl & El).
  unfold bend in El. cbn [fst snd] in Hcl0, Bl, El.
  pose proof (bsz_range cl Hcl0) as Bcl.
  pose proof (Hcapw (u32 (loc 0), cl) Hl) as Ecw. cbn [fst snd] in Ecw.
  pose proof (u32_in (rv_len mem (loc 0))) as Rlen. pose proof (u32_in (loc 0)) as Rl.
  pose proof (u32_in (loc 1)) as Rn.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  assert (Esub : u32 (sub32 (bsz cl - 12) (rv_len mem (loc 0))) = bsz cl - 12 - u32 (rv_len mem (loc 0))).
  { unfold sub32. rewrite (u32_id (bsz cl - 12)) by lia.
    rewrite (Z.mod_small (bsz cl - 12 - u32 (rv_len mem (loc 0)))) by lia. apply u32_id. lia. }
  unfold rv_short, rv_cap in Hroom. rewrite Ecw, Esub in Hroom. apply Z.ltb_ge in Hroom. lia.
Qed.

Print Assumptions newcap_room.
Print Assumptions module_push8_heap.
Print Assumptions module_push8_static_heap.
Print Assumptions rv_newcap_room.
Print Assumptions rv_newcap_fits.
Print Assumptions module_resv_heap.
Print Assumptions module_resv_static_heap.
Print Assumptions mbyte_stored.
Print Assumptions module_push8_room_heap.
Print Assumptions module_resv_room_heap.
