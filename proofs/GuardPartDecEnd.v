(* Almide trust spine — the routine that takes one from a block's count:
   what its run ENDS in, exactly.

   GuardPartGrowRuns.v's `dec_runs` says there is a run of the routine's
   tree and which calls it comes to; GuardPartDec.v's `dec_ends` says the
   memory it ends in is one of three. Which of the three is not said by
   either, and the heap's invariant (GuardPartHeap.v) needs it: a block
   whose count is still above zero stays live, a block whose count comes
   to zero goes to the free routine.

     dec_runs_end   `dec_runs`, and the memory and the globals of the state
                    the run ends in: as they were when the block lies below
                    the floor (static data); what the call of the free
                    routine left when the count comes to zero; the count
                    word written, the globals as they were, otherwise.
     dec_end        that memory, the free routine's end written out
                    (GuardPartFreeRuns.v's `fr_mem`).

   NOT SAID: that the count is the count of references. *)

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
  GuardPartGrowRuns.
Import ListNotations.
Open Scope Z_scope.

Definition dec_end (uo : Z -> Z -> Z) (glo : Z -> Z) (g : Z) (mem : Z -> Z) (l : Z) : Z -> Z :=
  if rv_below glo g l then mem
  else if dc_last mem l then
    (if fr_tiny (dec_mem mem l) l then dec_mem mem l else fr_mem uo (dec_mem mem l) l)
  else dec_mem mem l.

Section DecEnd.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

Ltac dc_norm :=
  cbv beta iota zeta delta [evals eval1 dec_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst add32 sub32 mul32 shl32 word].

Ltac dc_nf c :=
  eval cbv beta iota zeta delta [evals eval1 dec_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst add32 sub32 mul32 shl32 word
    rv_below dc_left dc_none dc_last] in c.

Ltac dc_pick c E :=
  let c' := dc_nf c in
  match goal with
  | |- context [is0 (if c' then 1 else 0)] => destruct c' eqn:E
  end;
  [change (is0 1) with false | change (is0 0) with true]; dc_norm.

Theorem dec_runs_end : forall O g ex fr loc stk mem glo ev,
  rv_below glo g (loc 0) = true \/ dc_none mem (loc 0) = false ->
  forall f, (wts (dec_tree g ex fr) < f)%nat ->
  exists tr o s',
    run uo bo O f (dec_tree g ex fr) (mkC loc stk mem glo ev) = (tr, o) /\ outst o s'
    /\ calls_at tr 28 = []
    /\ (if rv_below glo g (loc 0) then calls_at tr 46 = []
        else if dc_last mem (loc 0) then
          map cstk (calls_at tr 46) = [[loc 0]] /\ map cmem (calls_at tr 46) = [dec_mem mem (loc 0)]
          /\ map cev (calls_at tr 46) = [ev] /\ map cglo (calls_at tr 46) = [glo]
        else calls_at tr 46 = [])
    /\ cmem s' = (if rv_below glo g (loc 0) then mem
                  else if dc_last mem (loc 0) then omem O ev else dec_mem mem (loc 0))
    /\ cglo s' = (if rv_below glo g (loc 0) then glo
                  else if dc_last mem (loc 0) then oglo O ev else glo).
Proof.
  intros O g ex fr loc stk mem glo ev Hlive f Hf.
  rewrite (evals_run uo bo O f (dec_tree g ex fr) _ (eq_refl : loopfree (dec_tree g ex fr) = true) Hf).
  dc_norm.
  dc_pick (rv_below glo g (loc 0)) E1.
  - assert (X1 : rv_below glo g (loc 0) = true) by exact E1.
    eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
    rewrite X1. split; [reflexivity |]. split; [reflexivity |]. split; reflexivity.
  - assert (X1 : rv_below glo g (loc 0) = false) by exact E1.
    dc_pick (dc_none mem (loc 0)) E2.
    + exfalso. assert (X2 : dc_none mem (loc 0) = true) by exact E2.
      destruct Hlive as [H | H]; [rewrite X1 in H | rewrite X2 in H]; discriminate H.
    + dc_pick (dc_last mem (loc 0)) E3.
      * assert (X3 : dc_last mem (loc 0) = true) by exact E3.
        eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
        rewrite X1, X3. split; [reflexivity |].
        split; [| split; reflexivity].
        split; [reflexivity |]. split; [| split; reflexivity].
        cbv beta delta [dec_mem sub32 word]. reflexivity.
      * assert (X3 : dc_last mem (loc 0) = false) by exact E3.
        eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
        rewrite X1, X3. split; [reflexivity |]. split; [reflexivity |].
        split; [| reflexivity].
        cbv beta delta [dec_mem sub32 word]. reflexivity.
Qed.

End DecEnd.

Print Assumptions dec_runs_end.
