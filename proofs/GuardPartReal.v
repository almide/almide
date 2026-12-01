(* Almide trust spine — the heap's theorems, said of the operators the
   engines were run against: no premise on `i32.clz` is left.

   The reference run (GuardWasmRef.v) takes the meaning of the operators it
   has no table for as a parameter (`uo`, `bo`), and every theorem that
   follows the allocator asks of it `clz_means uo`: that operator 103 is the
   count of leading zeros (the allocator finds a size's class with it).
   GuardWasmRefDiff.v writes ONE such table out, `uo_real` and `bo_real` --
   the meanings the tests put against the engines (the bodies of the kept
   modules run by node and wasmtime, and scripts/probe-mod-follow.sh's runs
   of the module's own execution). Here:

     clz_real     `clz_means uo_real`: of that table the premise is a
                  theorem.
     module_calls_world_real, module_start_calls_world_real
                  GuardPartHeapWorld.v's two theorems of `uo_real` and
                  `bo_real`: from a world -- and from the module's start --
                  after any calls of the routines in any order, a world.
                  The statements ask nothing of the operators.

   NOT SAID: that an engine's `i32.clz` is `uo_real`'s. That is what the
   tests ran, on the states they ran: a test, no theorem. The theorems with
   `uo` and `bo` free stay as they are -- they say more (of every table
   whose operator 103 counts leading zeros). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat GuardPartRot GuardPartEval
  GuardPartRepos GuardPartBal GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardFreeRun GuardAllocRun GuardPartEvalTame
  GuardPartAllocTree GuardPartAllocRuns GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap
  GuardPartGrowHeap GuardPartMNewHeap GuardPartConcatHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartGrowRuns GuardPartConcatRuns GuardPartAsks GuardPartTree GuardPartTreeBal GuardPartTreeIns
  GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv GuardPartModExec GuardPartModBack GuardPartModMono
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictIns GuardPartStrictPut GuardPartStrictFull
  GuardPartDecEnd GuardPartStrictGrow GuardPartStrictConcat GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapPut GuardPartGloKept GuardPartHeapConcat GuardPartHeapGrow
  GuardPartHeapList GuardPartHeapSeq GuardPartHeapStart
  GuardPartHeapWorld GuardWasmRefDiff.
Import ListNotations.
Open Scope Z_scope.

Lemma clz_real : clz_means uo_real.
Proof.
  intros v Hv. unfold uo_real. change (103 =? 103) with true. cbv iota. unfold clz.
  assert (Ev : u32 v = v) by (unfold u32; apply Z.mod_small; lia).
  rewrite Ev. destruct (v =? 0) eqn:E; [apply Z.eqb_eq in E; lia | lia].
Qed.

Theorem module_calls_world_real : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
  forall tbl Env Tgt B mem glo os mem' glo' os',
    calls_from uo_real bo_real wasm tbl Env Tgt al gl B mem glo os mem' glo' os' ->
    forall L F, world B L F mem (u32 (glo gl)) os ->
    exists L' F', world B L' F' mem' (u32 (glo' gl)) os'.
Proof.
  intros wasm al ta gl Ta Hgl tbl Env Tgt.
  exact (module_calls_world wasm al ta gl Ta Hgl uo_real bo_real tbl Env Tgt clz_real).
Qed.

Theorem module_start_calls_world_real : forall wasm al,
  start_ok wasm al = true ->
  exists gl H0 segs, module_global wasm gl = Some H0 /\ module_segs wasm = Some segs /\
  forall tbl Env Tgt glo, glo gl = H0 ->
  forall mem' glo' os',
    calls_from uo_real bo_real wasm tbl Env Tgt al gl H0 (lay (fun _ => 0) segs) glo [] mem' glo' os' ->
    exists L' F', world H0 L' F' mem' (u32 (glo' gl)) os'.
Proof.
  intros wasm al Hs. destruct (module_start_calls_world wasm al Hs) as (gl & H0 & segs & Hg & Hsg & W).
  exists gl, H0, segs. split; [exact Hg |]. split; [exact Hsg |].
  intros tbl Env Tgt glo Eg mem' glo' os' Hc.
  exact (W uo_real bo_real tbl Env Tgt clz_real glo Eg mem' glo' os' Hc).
Qed.

Print Assumptions clz_real.
Print Assumptions module_calls_world_real.
Print Assumptions module_start_calls_world_real.
