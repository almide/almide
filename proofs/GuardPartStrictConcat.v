(* Almide trust spine — joining two strings, entered in frames: THE MODULE'S
   OWN EXECUTION is there.

   GuardPartConcatRuns.v exhibits an execution of the routine that follows
   its call of the allocator. Here the allocator is entered in its FRAME
   (the size asked, zeros, an empty stack), so the execution is an `exec_s`
   (GuardPartModBack.v): the kind that is the module's own.

     concat_quiet_strict  the routine, the allocator's run from its frame a
                          quiet one under the environment's table of
                          answers.
     concats_heap_strict  of a function the kernel's list answers `true`
                          for.
     module_concat_runs   so: with fuel enough, `mfun` (the module's own
                          execution) ends with the block returned, the two
                          strings' bytes in it one after the other, and no
                          byte changed but the block's and the allocator's
                          list heads.

   NOT SAID: more than GuardPartConcatRuns.v says of the routine; the
   allocator's premises (the heap's own invariant is not shown). *)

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
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictFull.
Import ListNotations.
Open Scope Z_scope.

Theorem concat_quiet_strict : forall uo bo (trees : Z -> option (list node)) Env fm c ta path loc mem glo ev r,
  trees fm = Some (concat_tree c) -> trees c = Some ta -> 0 <= c ->
  alloc_run_s uo bo ta (Env (ev :: path)) mem glo (asked loc mem) r ->
  exists Or fuel tr o s',
    exec_s uo bo trees Env 2 path fm Or fuel (mkC loc [] mem glo ev) tr o /\ outst o s'
    /\ alloc_answer uo bo ta Or ev mem glo (asked loc mem) /\ oval Or ev 0%nat = r
    /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (asked loc mem).
Proof.
  intros uo bo trees Env fm c ta path loc mem glo ev r Hf Hal Hc0
         (fa & tra & oa & sa & resta & Ra & Tma & Outa & Sa & Fra).
  set (Or := mkO (fun _ : nat => cmem sa) (fun _ : nat => cglo sa) (fun (_ _ : nat) => r)).
  destruct (concat_halts uo bo Or c loc mem glo ev) as (f & tr & s' & Hrun).
  exists Or, f, tr, (ONext s'), s'.
  split; [| split; [reflexivity | split; [| split; [reflexivity |]]]].
  3: { exists fa, tra, oa, sa. split; [exact Ra |]. split; [exact Outa |]. split; reflexivity. }
  2: { exists (Env (ev :: path)), fa, (mkC (floc 1 [asked loc mem]) [] mem glo 0%nat), tra, oa, sa.
       split; [exact Ra |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
       split; [exists r, resta; split; [exact Sa | exact Fra] |]. split; [exact Outa |].
       split; [reflexivity |]. split; [reflexivity |].
       exists resta. exact Sa. }
  cbn [exec_s]. exists (concat_tree c). split; [exact Hf |]. split; [exact Hrun |].
  split; [intros q0 y0 _ Hq0; destruct Hq0 |].
  intros q x np nr y' Hin Hy. rewrite concat_calls in Hin. cbn [In] in Hin.
  destruct Hin as [E | []]; injection E as <- <- <- <-.
  destruct (concat_call_only uo bo Or c f _ tr _ Hrun eq_refl y' Hy) as (Ys & Ym & Yg & Ye).
  cbn [cloc cmem cglo cev] in Ys, Ym, Yg, Ye.
  split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hc0 |].
  exists (Env (ev :: path)), fa, tra, oa, sa.
  split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
          exact (quiet_exec_at uo bo trees Env 0 c ta (ev :: path) fa _ tra oa Hal Ra Tma) |].
  split; [exact Outa |]. split; [rewrite Sa; cbn [length]; lia |].
  cbn [omem oglo oval Or]. split; [reflexivity |]. split; [reflexivity |].
  intros _. rewrite Sa. reflexivity.
Qed.

Print Assumptions concat_quiet_strict.

Theorem concats_heap_strict : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  exists ta, tab (module_trees wasm) c = Some ta /\
  forall uo bo Env path loc mem glo ev r,
    alloc_run_s uo bo ta (Env (ev :: path)) mem glo (asked loc mem) r ->
    exists Or fuel tr o s',
      exec_s uo bo (tab (module_trees wasm)) Env 2 path f Or fuel (mkC loc [] mem glo ev) tr o /\ outst o s'
      /\ alloc_answer uo bo ta Or ev mem glo (asked loc mem) /\ oval Or ev 0%nat = r
      /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (asked loc mem).
Proof.
  intros wasm fs f c H. unfold concats_heap in H.
  apply in_map_iff in H. destruct H as ([f' c'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (alloc_shape_at wasm c E2) as (A0 & ta & Ta & Aw).
  assert (T1 : tab (module_trees wasm) f = Some (concat_tree c)).
  { unfold concats_all in E1. cbv zeta in E1. cbn [map fst snd one_b] in E1.
    destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E1].
    apply tree_eqb_eq in E1. subst t. reflexivity. }
  exists ta. split; [exact Ta |].
  intros uo bo Env path loc mem glo ev r.
  exact (concat_quiet_strict uo bo (tab (module_trees wasm)) Env f c ta path loc mem glo ev r T1 Ta A0).
Qed.

Theorem module_concat_runs : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  exists ta, tab (module_trees wasm) c = Some ta /\
  forall uo bo tbl Env Tgt path loc mem glo ev r0,
    let a := u32 (loc 0) in
    let b := u32 (loc 1) in
    let la := u32 (len_a loc mem) in
    let lb := u32 (len_b loc mem) in
    let r := u32 r0 in
    alloc_run_s uo bo ta (Env (ev :: path)) mem glo (asked loc mem) r0 ->
    a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 -> 100 <= a -> 100 <= b ->
    (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r) ->
    (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r) ->
    exists tr s' F,
      (forall fuel, (F <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r0]
      /\ (forall i, 0 <= i < la -> mbyte (cmem s') (r + 12 + i) = mbyte mem (a + 12 + i))
      /\ (forall i, 0 <= i < lb -> mbyte (cmem s') (r + 12 + la + i) = mbyte mem (b + 12 + i))
      /\ (forall y, ~ (r <= y < r + 12 + la + lb) -> ~ (48 <= y < 100) -> cmem s' y = mem y).
Proof.
  intros wasm fs f c H.
  destruct (concats_heap_strict wasm fs f c H) as (ta & Ta & Runs).
  destruct (concats_heap_joined wasm fs f c H) as (ta' & Ta' & Joined).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Env Tgt path loc mem glo ev r0 a b la lb r Hq Ha Hb Hr Ha100 Hb100 HapA HapB.
  destruct (Runs uo bo Env path loc mem glo ev r0 Hq) as (Or & fuel & tr & o & s' & He & Hs' & Hans & Ov & _).
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Joined uo bo tbl 1%nat Or fuel (mkC loc [] mem glo ev) tr o Her eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hans Ha Hb Hr Ha100 Hb100 HapA HapB s' Hs').
  destruct R as (Sst & -> & R1 & R2 & R3).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 path f Or fuel _ tr _ s' He eq_refl)
    as (F & HF).
  exists tr, s', F.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 | exact R3].
Qed.

Print Assumptions concats_heap_strict.
Print Assumptions module_concat_runs.
