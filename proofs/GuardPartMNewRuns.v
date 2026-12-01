(* Almide trust spine — making an empty keyed table: THERE IS an execution
   that follows its call of the allocator, and the table it ends with.

   GuardPartMNewHeap.v says what any execution leaves when the allocator's
   answer is the end of a quiet run. Here such an execution is shown to be
   there:

     mnew_runs_heap   the routine, from an empty stack, asked for room for at
                      least one entry, when SOME run of the allocator's tree
                      from the memory and the globals entered, the size the
                      routine asks in its first local, comes to no call, no
                      growing of memory and no loop and ends with `r` on its
                      stack (GuardPartPutFullRuns.v's `quiet_alloc`: whichever
                      path), and a table of that room at `r` lies in the
                      address space: there is an execution that follows its
                      call -- that run of the allocator's own tree -- and ends
                      with `r` returned, one answer taken, `tab_room 0` there
                      (an empty table with room), its room what was asked, and
                      NO BYTE of the memory entered changed but the table's
                      block, the twelve bytes of its header and the list
                      heads at 48..99.
     mnews_heap_runs  of a module's function: a row `true` of
                      GuardPartMNewHeap.v's list `mnews_heap`.
     mnews_heap_bump  the same with the allocator's run SHOWN to be there
                      (GuardPartAllocRuns.v: the size has a class whose free
                      list is empty, the class's block from the frontier does
                      not wrap and ends within memory of `msz` pages; `r` the
                      frontier).

   NOT SAID: that the block the allocator answers is apart from every live
   block; that the allocator's run off a class's list is there; that the
   block the class gives is as large as the size asked (it is: the class's
   block is the size rounded up -- but that is the allocator's arithmetic,
   not shown here). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns.
Import ListNotations.
Open Scope Z_scope.

Section Runs.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable fm al : Z.
Variable rho : nat -> nat.
Hypothesis Hm : trees fm = Some (repos rho (mnew_tree al)).
Hypothesis Him : forall p q, In p (poss (mnew_tree al)) -> In q (poss (mnew_tree al)) -> rho p = rho q -> p = q.

Variable ta : list node.
Hypothesis Hal : trees al = Some ta.
Hypothesis Hal0 : 0 <= al.
Hypothesis Haw : alloc_writes ta.

Theorem mnew_runs_heap : forall loc mem glo ev r,
  let cap := loc 0 in
  quiet_alloc uo bo ta mem glo (mn_size cap) r ->
  1 <= u32 cap -> arr_fits (u32 cap) r ->
  exists d Or fuel tr s',
    exec_r uo bo trees tbl (S d) fm Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S ev
    /\ tab_room 0 r (cmem s') /\ ms_cap (cmem s') r = u32 cap
    /\ (forall a, ~ inblock (u32 cap) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
          cmem s' a = mem a).
Proof using Hm Him Hal Hal0 Haw.
  intros loc mem glo ev r cap
         (O1 & fa & s0 & tra & oa & sa & resta & Ra & Em0 & Eg0 & El0 & Tma & Outa & Sa) Hcap HB.
  set (A := cmem sa).
  set (gA := cglo sa).
  assert (HA : forall x, ~ (48 <= x < 100) -> ~ (u32 r <= x < u32 r + 12) -> A x = mem x).
  { destruct (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) as (r' & rest' & Sst' & Fr).
    rewrite Sa in Sst'. injection Sst' as <- _.
    intros x H1 H2. unfold A. rewrite (Fr x H1 H2). rewrite Em0. reflexivity. }
  (* the answer: the end of that run *)
  set (Or := mkO (fun _ : nat => A) (fun _ : nat => gA) (fun (_ _ : nat) => r)).
  destruct (mnew_halts uo bo Or al (mkC loc [] mem glo ev) eq_refl 23%nat ltac:(lia)) as (tr0 & s' & Hrun).
  pose proof (mnew_ends uo bo Or al 23%nat _ tr0 _ Hrun eq_refl s' eq_refl) as P.
  cbn [cloc cmem cglo cev] in P. unfold mnew_post in P. cbv zeta in P. cbn [omem oglo oval Or] in P.
  destruct P as (S1 & M1 & E1 & _ & Sst & Sm & _ & Sev).
  pose proof (mnew_glo uo bo Or al 23%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)) as G1. cbn [cglo] in G1.
  destruct (new_tab_room A r cap Hcap HB) as (TR & Ecap & Fr).
  exists 1%nat, Or, 23%nat, (map (rl rho) tr0), s'.
  split; [| split; [exact Sst | split; [exact Sev |]]].
  - apply (exec_r_repos_back uo bo trees tbl rho (mnew_tree al) 1%nat fm Or 23%nat _ tr0 (ONext s') Hm eq_refl Him).
    + intros q x np nr Hin. rewrite mnew_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E | []]; injection E as <- _ _ _; apply has_in; reflexivity.
    + exact Hrun.
    + intros q x np nr y' Hin Hy. rewrite mnew_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E | []]; injection E as <- <- <- <-.
      destruct (only_call tr0 11%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 11%nat y' _ Hy G1) as Yg.
      split; [rewrite Ys; cbn [length]; lia |].
      left. split; [exact Hal0 |].
      exists O1, fa, s0, tra, oa, sa.
      split; [| split; [| split; [exact Outa |]]].
      * destruct fa as [| fa']; [cbn [run] in Ra; injection Ra as _ <-; destruct Outa |].
        cbn [exec_r]. exists ta. split; [exact Hal |]. split; [exact Ra |].
        intros q0 x0 np0 nr0 y0 Hc0' Hy0. exfalso. exact (Tma q0 y0 Hy0 (calls_wild ta q0 x0 np0 nr0 Hc0')).
      * unfold entered. rewrite Ym, Yg, Ys.
        split; [exact Em0 | split; [exact Eg0 |]].
        intros i Hi. destruct i as [| i]; [exact El0 | lia].
      * unfold handed_back. cbn [omem oglo oval Or].
        split; [reflexivity | split; [reflexivity |]].
        intros _. exists resta. exact Sa.
  - assert (Sm' : cmem s' = mn_mem A r cap) by exact Sm.
    rewrite Sm'. split; [exact TR |]. split; [exact Ecap |].
    intros a Ha H1 H2. rewrite (Fr a Ha). apply HA; assumption.
Qed.

End Runs.

Print Assumptions mnew_runs_heap.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Theorem mnews_heap_runs : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl loc mem glo ev r,
    let cap := loc 0 in
    quiet_alloc uo bo ta mem glo (mn_size cap) r ->
    1 <= u32 cap -> arr_fits (u32 cap) r ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S ev
      /\ tab_room 0 r (cmem s') /\ ms_cap (cmem s') r = u32 cap
      /\ (forall a, ~ inblock (u32 cap) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
            cmem s' a = mem a).
Proof.
  intros wasm cs f al H. unfold mnews_heap in H.
  apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (alloc_shape_at wasm al E2) as (A0 & ta & Ta & Aw).
  assert (Hw : In ((f, al), true) (mnews_all wasm [(f, al)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold mnews_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([f' al'] & E & _). injection E as -> -> E.
  destruct (same_upto_inj wasm _ f E) as (_ & rho & T1 & Him).
  exists ta. split; [exact Ta |]. intros uo bo tbl.
  exact (mnew_runs_heap uo bo (tab (module_trees wasm)) tbl f al rho T1 Him ta Ta A0 Aw).
Qed.

Print Assumptions mnews_heap_runs.

(* The allocator's run shown to be there: a class's block from the frontier. *)
Theorem mnews_heap_bump : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  exists gl,
  forall uo bo tbl loc mem glo ev msz,
    let cap := loc 0 in
    let n := mn_size cap in
    let sz := al_sz n in
    let p := glo gl in
    al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
    al_wrap uo p sz = false -> al_short uo msz p sz = false ->
    1 <= u32 cap -> arr_fits (u32 cap) p ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [p] /\ cev s' = S ev
      /\ tab_room 0 p (cmem s') /\ ms_cap (cmem s') p = u32 cap
      /\ (forall a, ~ inblock (u32 cap) p a -> ~ (u32 p <= a < u32 p + 12) -> ~ (48 <= a < 100) ->
            cmem s' a = mem a).
Proof.
  intros wasm cs f al H.
  destruct (mnews_heap_runs wasm cs f al H) as (ta & Ta & Runs).
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { unfold mnews_heap in H. apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
    apply andb_true_iff in E. exact (proj2 E). }
  destruct (alloc_shape_bump wasm al Ea) as (ta' & gl & Fa & Ta' & Hbump).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists gl. intros uo bo tbl loc mem glo ev msz cap n sz p Hov Hcl Hh Hwr Hsh Hcap HB.
  set (O1 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => msz)).
  set (loc_a := fun i : Z => if i =? 0 then n else 0).
  destruct (Hbump uo bo O1 loc_a [] mem glo 0%nat Hov Hcl Hh Hwr Hsh (S Fa) ltac:(lia))
    as (tra & sa & Ra & Tma & Sa & _).
  apply (Runs uo bo tbl loc mem glo ev p); try assumption.
  exists O1, (S Fa), (mkC loc_a [] mem glo 0%nat), tra, (ONext sa), sa, [].
  split; [exact Ra |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
  split; [exact Tma |]. split; [reflexivity | exact Sa].
Qed.

Print Assumptions mnews_heap_bump.
