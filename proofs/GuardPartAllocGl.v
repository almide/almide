(* Almide trust spine — the global the allocator keeps its frontier in is
   read off its tree: the first global the tree's own list reads.

   GuardPartAllocRuns.v's `alloc_shape_bump` says THERE IS a global `gl`
   the run from the frontier reads and moves. Two theorems that each say
   "there is" cannot be put end to end: nothing says the two globals are
   one. Here the same run is given with the global named:

     alloc_base_parts_gl  `alloc_base_parts`, and the global is
                          `first_gget` of the tree read.
     alloc_shape_bump_gl  `alloc_shape_bump`, and the global is `first_gget`
                          of the module's own tree of the function.

   So any two uses of it for one function of one module speak of one
   global.

   NOT SAID: more than `alloc_shape_bump` of the run. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns.
Import ListNotations.
Open Scope Z_scope.

Lemma alloc_base_parts_gl : forall t T0, alloc_base t = Some T0 ->
  exists p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl,
    T0 = alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                    (exit_of p3 q3 m3 x3 np3 nr3 r3) gl
    /\ high (exit_of p1 q1 m1 x1 np1 nr1 r1) /\ high (exit_of p2 q2 m2 x2 np2 nr2 r2)
    /\ high (exit_of p3 q3 m3 x3 np3 nr3 r3)
    /\ first_gget t = Some gl.
Proof.
  intros t T0 H. unfold alloc_base in H.
  destruct (then_of (nth_error t 9)) as [X1|]; [| discriminate H].
  destruct (then_of (nth_error t 44)) as [X2|]; [| discriminate H].
  destruct (then_of (nth_error t 50)) as [B|]; [| discriminate H].
  destruct (first_gget t) as [gl|] eqn:Eg; [| discriminate H].
  destruct (exit_up X1) as [Y1|] eqn:E1; [| discriminate H].
  destruct (exit_up X2) as [Y2|] eqn:E2; [| discriminate H].
  destruct (then_of (nth_error B 25)) as [X3|]; [| discriminate H].
  destruct (exit_up X3) as [Y3|] eqn:E3; [| discriminate H].
  injection H as <-.
  destruct (exit_up_high X1 Y1 E1) as ((p1 & q1 & m1 & x1 & np1 & nr1 & r1 & ->) & H1).
  destruct (exit_up_high X2 Y2 E2) as ((p2 & q2 & m2 & x2 & np2 & nr2 & r2 & ->) & H2).
  destruct (exit_up_high X3 Y3 E3) as ((p3 & q3 & m3 & x3 & np3 & nr3 & r3 & ->) & H3).
  exists p1, q1, m1, x1, np1, nr1, r1, p2, q2, m2, x2, np2, nr2, r2, p3, q3, m3, x3, np3, nr3, r3, gl.
  split; [reflexivity |]. split; [exact H1 |]. split; [exact H2 |]. split; [exact H3 | reflexivity].
Qed.

Theorem alloc_shape_bump_gl : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl F,
    tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl
    /\ forall uo bo O loc stk mem glo ev,
       let n := loc 0 in
       let sz := al_sz n in
       let p := glo gl in
       al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
       al_wrap uo p sz = false -> al_short uo (oval O ev 0%nat) p sz = false ->
       forall f, (F < f)%nat ->
       exists tr s',
         run uo bo O f ta (mkC loc stk mem glo ev) = (tr, ONext s')
         /\ (forall q y, In (q, y) tr -> ~ In q (wild ta))
         /\ cstk s' = p :: stk /\ cmem s' = al_mem uo mem p n sz
         /\ cglo s' = upd_loc glo gl (al_end uo p sz) /\ cev s' = S ev.
Proof.
  intros wasm al H. unfold alloc_shape in H.
  destruct (tab (module_trees wasm) al) as [t|] eqn:Et; [| discriminate H].
  destruct (alloc_base t) as [T0|] eqn:Eb; [| discriminate H].
  destruct (same_upto_inj wasm T0 al H) as (_ & rho & Er & Hinj). rewrite Et in Er.
  destruct (alloc_base_parts_gl t T0 Eb)
    as (p1 & q1 & m1 & x1 & np1 & nr1 & r1 & p2 & q2 & m2 & x2 & np2 & nr2 & r2 & p3 & q3 & m3 & x3 & np3 & nr3 & r3
        & gl & ET & H1 & H2 & H3 & Eg).
  exists (repos rho T0), gl, (wts T0). split; [exact Er |].
  split; [injection Er as <-; exact Eg |].
  intros uo bo O loc stk mem glo ev n sz p Hov Hcl Hh Hwr Hsh f Hf.
  subst T0.
  destruct (alloc_bump_runs uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3
              gl loc stk mem glo ev H1 H2 H3 Hov Hcl Hh Hwr Hsh f Hf) as (tr & s' & Hrun & Tm & Props).
  exists (map (rl rho) tr), s'. split; [rewrite run_repos; rewrite Hrun; reflexivity |].
  split; [| exact Props].
  exact (tame_repos rho _ tr Hinj (fun q y Hq => trace_poss uo bo O f _ _ tr _ Hrun q y Hq) Tm).
Qed.

Print Assumptions alloc_base_parts_gl.
Print Assumptions alloc_shape_bump_gl.
