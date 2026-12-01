(* Almide trust spine — the keyed table's theorems, of the module's own
   execution.

   GuardPartModExec.v: when the module's own execution of a function
   (`mfun`: a call RUNS the function called, from a frame of the operands,
   zeros and an empty stack) ends in a state, it is an execution that
   follows its calls. So what is shown of EVERY such execution holds of it.
   Two of the table's theorems, said so:

     module_mnew_made    the module's own execution of the routine that
                         makes an empty table, from an empty stack, when it
                         ends: `tree_tab 0` at the block it returns.
     module_put_room_keeps
                         the module's own execution of a put, from an empty
                         stack on a `tree_tab c` with room, when it ends:
                         `tree_tab (c + 1)` at the same address, the room
                         word as it was.

   That no two instructions of a function start at the same byte (`NoDup
   (poss t)` of each tree: what GuardPartModExec.v's `mfun_exec` asks) is no
   premise: a tree read from a module has it (`module_trees_nodup`).

   NOT SAID here: that the module's own execution ends, and the put that
   grows the table -- both are shown since (GuardPartStrictPut.v's
   `module_put_room_runs`, GuardPartStrictFull.v's `module_put_full_runs`). *)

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
  GuardPartModExec.
Import ListNotations.
Open Scope Z_scope.

(* A tree a module's function is read into has its instructions at
   increasing bytes (GuardFunction.v's `module_tree` keeps no other). *)
Lemma module_trees_nodup : forall wasm g t, tab (module_trees wasm) g = Some t -> NoDup (poss t).
Proof.
  intros wasm g t H. apply incb_nodup. apply tab_in in H. apply module_trees_sound in H.
  unfold module_tree in H. cbv zeta in H.
  destruct (module_sections wasm); [| discriminate H].
  destruct (body_at (code_of (sections_of wasm)) g); [| discriminate H].
  destruct (tree_of _ _ _ _) as [t0|]; [| discriminate H].
  destruct (incb (poss t0)) eqn:E; [| discriminate H].
  injection H as <-. exact E.
Qed.

Theorem module_mnew_made : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  forall uo bo tbl Env Tgt d fuel path s tr o sf,
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f s = Some (tr, o) -> outst o sf ->
    cstk s = [] ->
    forall r, cstk sf = [r] -> u32 r + 52 <= M32 -> tree_tab 0 r (cmem sf).
Proof.
  intros wasm cs f al H uo bo tbl Env Tgt d fuel path s tr o sf Em Hsf Hs r Hr HB.
  pose proof (module_trees_nodup wasm) as Hnd.
  unfold mnews_heap in H.
  apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 _].
  assert (Hw : In ((f, al), true) (mnews_all wasm [(f, al)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold mnews_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([f' al'] & E & _). injection E as -> -> E.
  destruct (same_upto_at wasm _ f E) as (_ & rho & T1).
  destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt Hnd d fuel path f s tr o sf Em Hsf) as (Or & He).
  destruct d as [|d]; [destruct He |].
  exact (mnew_tree_made uo bo (tab (module_trees wasm)) tbl rho f al d Or fuel s tr o T1 He Hs sf Hsf r Hr HB).
Qed.

Theorem module_put_room_keeps : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl Env Tgt d fuel path s tr o sf,
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f s = Some (tr, o) -> outst o sf ->
    cstk s = [] ->
    forall c, tree_tab c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
    ms_room (cmem s) (cloc s 0) = true ->
    tree_tab (c + 1) (cloc s 0) (cmem sf) /\ ms_cap (cmem sf) (cloc s 0) = ms_cap (cmem s) (cloc s 0)
    /\ cstk sf = [cloc s 0].
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl Env Tgt d fuel path s tr o sf Em Hsf Hs c HT HB Hr.
  pose proof (module_trees_nodup wasm) as Hnd.
  destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt Hnd d fuel path f s tr o sf Em Hsf) as (Or & He).
  destruct d as [|d]; [destruct He |].
  exact (msets_string_room_keeps wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d Or fuel s tr o He Hs sf Hsf
           c HT HB Hr).
Qed.

Print Assumptions module_trees_nodup.
Print Assumptions module_mnew_made.
Print Assumptions module_put_room_keeps.
