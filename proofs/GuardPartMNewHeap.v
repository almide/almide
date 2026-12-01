(* Almide trust spine — making an empty keyed table, its call of the
   allocator followed into the allocator's own run: the memory the routine
   ENDS with, from the memory it was entered with.

   GuardPartMNew.v and GuardPartTabRoom.v's `new_tab_room` say what the
   routine leaves in the memory THE ALLOCATOR'S CALL LEFT: the allocator may
   answer anything and change anything. Here the call is a run of the
   allocator's own tree (GuardPartHeapCalls.v's `call_alloc`):

     mnew_glo        the globals at the routine's call of the allocator are
                     those it was entered with.
     mnew_heap       the routine, from an empty stack, asked for room for at
                     least one entry, in an execution that follows its call,
                     when the allocator's tree is one `alloc_writes` holds of,
                     a run of it from the memory, the globals and the size of
                     this call comes to no call, no growing of memory and no
                     loop, and the block answered, `r`, lies in the address
                     space for that room:
                     ends with `tab_room 0 r` (an empty table with room),
                     `r` returned, its room what was asked -- and NO BYTE
                     differs from the memory entered but the table's block,
                     the twelve bytes of the block's header and the list
                     heads at 48..99.
     mnews_heap wasm cs
                     ONE LIST the kernel computes, per candidate (the routine
                     and the allocator it calls): `true` when `mnews_all`
                     answers `true` AND GuardPartAllocTree.v's `alloc_shape`
                     answers `true` for the allocator.
     mnews_heap_made `mnew_heap` from one row `true` of that list.

   NOT SAID: that the block answered is free, or as large as the size asked
   (the table's block is `inblock`: the bytes the table's own words say it
   has; that the allocator gave that many is the allocator's contract); that
   the allocator's run is one `alloc_writes` speaks of; that there is such an
   execution; anything when the room asked is 0. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns GuardPartInsState
  GuardPartPutSame GuardPartInsStr GuardPartAllocTree GuardPartHeapCalls.
Import ListNotations.
Open Scope Z_scope.

Lemma mnew_calls : forall al, calls (mnew_tree al) = [(11%nat, al, 1%nat, 1%nat)].
Proof. reflexivity. Qed.

Section Glo.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac mn_norm :=
  cbv beta iota zeta delta [evals eval1 mnew_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mnew_post mn_size mn_mem add32 sub32 mul32 shl32 word].

Lemma mnew_glo : forall al f s tr o,
  run uo bo O f (mnew_tree al) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  map cglo (calls_at tr 11) = [cglo s].
Proof.
  intros al f [loc stk mem glo ev] tr o E Hs Ho. cbn [cstk] in Hs. subst stk.
  pose proof (run_evals uo bo O f (mnew_tree al) _ tr o
                (eq_refl : loopfree (mnew_tree al) = true) E Ho) as Ev.
  clear E Ho. cbn [cglo]. revert Ev. mn_norm.
  intros Ev. apply pair_equal_spec in Ev. destruct Ev as [<- _]. mn_norm. reflexivity.
Qed.

End Glo.

Section Heap.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Theorem mnew_heap : forall rho fm al ta d Or fuel s tr o,
  trees fm = Some (repos rho (mnew_tree al)) ->
  trees al = Some ta -> 0 <= al -> alloc_writes ta ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  let cap := cloc s 0 in
  let r := oval Or (cev s) 0%nat in
  (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
     cloc s0 0 = mn_size cap -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
  1 <= u32 cap -> arr_fits (u32 cap) r ->
  tab_room 0 r (cmem s') /\ cstk s' = [r] /\ ms_cap (cmem s') r = u32 cap
  /\ (forall a, ~ inblock (u32 cap) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
        cmem s' a = cmem s a).
Proof.
  intros rho fm al ta d Or fuel s tr1 o Hm Hal Hal0 Haw He Hs s' Hs' cap r Htame Hcap HB.
  destruct (exec_r_repos uo bo trees tbl rho (mnew_tree al) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & Hcalls).
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (mnew_ends uo bo Or al fuel s tr o Hrun Hs s' Hs') as P.
  unfold mnew_post in P. cbv zeta in P. fold cap r in P.
  destruct P as (S1 & M1 & E1 & _ & Hstk & Hmem & _).
  pose proof (mnew_glo uo bo Or al fuel s tr o Hrun Hs Ho) as G1.
  destruct (calls_at_one tr 11 _ _ _ _ S1 M1 G1 E1) as (y1 & I1 & Y1s & Y1m & Y1g & Y1e).
  pose proof (call_alloc uo bo trees tbl d Or al ta y1 _ [] Hal Hal0 Haw Y1s
                ltac:(rewrite Y1m, Y1g; exact Htame)
                (Hcalls 11%nat al 1%nat 1%nat y1 ltac:(rewrite mnew_calls; cbn [In]; tauto) I1)) as HA.
  rewrite Y1e, Y1m in HA. fold r in HA.
  destruct (new_tab_room (omem Or (cev s)) r cap Hcap HB) as (TR & Ecap & Fr).
  rewrite Hmem. split; [exact TR |]. split; [exact Hstk |]. split; [exact Ecap |].
  intros a Ha H1 H2. rewrite (Fr a Ha). apply HA; assumption.
Qed.

End Heap.

Print Assumptions mnew_glo.
Print Assumptions mnew_heap.

(* ══ ONE LIST ══════════════════════════════════════════════════════════ *)

Definition mnews_heap (wasm : list Z) (cs : list ncand) : list (ncand * bool) :=
  map (fun c => match c with
                | (f, al) => (c, one_b (mnews_all wasm [c]) && alloc_shape (module_trees wasm) al)
                end) cs.

Theorem mnews_heap_made : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let cap := cloc s 0 in
    let r := oval Or (cev s) 0%nat in
    (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
       cloc s0 0 = mn_size cap -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
    1 <= u32 cap -> arr_fits (u32 cap) r ->
    tab_room 0 r (cmem s') /\ cstk s' = [r] /\ ms_cap (cmem s') r = u32 cap
    /\ (forall a, ~ inblock (u32 cap) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
          cmem s' a = cmem s a).
Proof.
  intros wasm cs f al H. unfold mnews_heap in H.
  apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (alloc_shape_at wasm al E2) as (A0 & ta & Ta & Aw).
  assert (Hw : In ((f, al), true) (mnews_all wasm [(f, al)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold mnews_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([f' al'] & E & _). injection E as -> -> E.
  destruct (same_upto_at wasm _ f E) as (_ & rho & T1).
  exists ta. split; [exact Ta |].
  intros uo bo tbl d Or fuel s tr o He Hs s' Hs'.
  exact (mnew_heap uo bo (tab (module_trees wasm)) tbl rho f al ta d Or fuel s tr o T1 Ta A0 Aw He Hs s' Hs').
Qed.

Print Assumptions mnews_heap_made.
