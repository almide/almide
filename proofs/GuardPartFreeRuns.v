(* Almide trust spine — the free routine gives a block of a size class back:
   THERE IS such a run, and what it ends in.

   GuardFreeRun.v says where a run of the free routine's tree writes if it
   keeps off the large list's branch, and GuardPartFreeTop.v that it does
   when the block's capacity word is at most 65524 -- a block of any of the
   thirteen classes (`i32.clz` the count of leading zeros).
   That there is a run that ENDS was not said: the tree has a loop (the walk
   of the large list). Here the two paths that come to no loop are followed
   forwards (GuardPartEvalTame.v):

     fr_round m l        the block's capacity word, with twelve for the
                         header, rounded up to four;
     fr_tiny m l         that is under 16 (the routine returns at once);
     fr_mem uo m l       what the routine writes otherwise: the head of the
                         class's list at the block's first payload word, the
                         block at the head.

     free_classed        `i32.clz` the count of leading zeros, the capacity
                         word at most 65524, not under 16: the size has a
                         class (GuardPartFreeTop.v's `small_class_top`).
     free_small_evals    under those two premises `evals` of the tree ends in
                         a state -- memory as it was when the size is under
                         16, `fr_mem` otherwise; the globals and the count of
                         answers as they were -- and stands nowhere at the
                         loop's byte (49).
     free_small_runs     so with more fuel than the tree has instructions the
                         RUN of the tree is that.

   NOT SAID: the large list's path; that the block is one the allocator gave
   (the capacity word is read as it stands). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardPartFreeTop GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns.
Import ListNotations.
Open Scope Z_scope.

Definition fr_round (m : Z -> Z) (l : Z) : Z := Z.land (u32 (add32 (mle m 4 (u32 l + 8)) 15)) (u32 4294967292).
Definition fr_tiny (m : Z -> Z) (l : Z) : bool := u32 (fr_round m l) <? u32 16.
Definition fr_mem (uo : Z -> Z -> Z) (m : Z -> Z) (l : Z) : Z -> Z :=
  mstore (mstore m 4 (u32 l + 12) (mle m 4 (u32 (al_slot uo (fr_round m l)) + 0)))
         4 (u32 (al_slot uo (fr_round m l)) + 0) l.

Lemma free_classed : forall uo (bo : Z -> Z -> Z -> Z) m l,
  clz_means uo -> mle m 4 (u32 l + 8) <= 65524 -> fr_tiny m l = false ->
  al_classed uo (fr_round m l) = true.
Proof.
  intros uo bo m l Hclz Hcap Ht.
  pose proof (mload32_range m (u32 l + 8)) as Hr.
  pose proof (small_class_top uo bo (mle m 4 (u32 l + 8)) Hclz (conj (proj1 Hr) Hcap)) as S.
  cbn [bsem usem] in S.
  unfold fr_tiny, fr_round, add32 in Ht. rewrite Ht in S. specialize (S eq_refl).
  match type of S with
  | (u32 (if ?c then 0 else 1) =? 0) = true => destruct c eqn:E; [| discriminate S]
  end.
  exact E.
Qed.

Section Free.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac fr_norm :=
  cbv beta iota zeta delta [evals eval1 free_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst].

Ltac fr_nf c :=
  eval cbv beta iota zeta delta [evals eval1 free_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst
    fr_round fr_tiny al_cls al_classed al_slot add32 sub32 mul32 shl32] in c.

Ltac fr_pick c H :=
  let c' := fr_nf c in
  match goal with
  | |- context [is0 (if c' then _ else _)] =>
      let E := fresh "E" in
      destruct c' eqn:E;
      [ try (exfalso; assert (X : c = true) by exact E; rewrite X in H; discriminate H)
      | try (exfalso; assert (X : c = false) by exact E; rewrite X in H; discriminate H) ]
  end;
  try change (is0 1) with false; try change (is0 0) with true; fr_norm.

Definition off49 (tr : trace) : bool := forallb (fun e => negb (Nat.eqb (fst e) 49)) tr.

Theorem free_small_evals : forall loc stk mem glo ev,
  clz_means uo -> mle mem 4 (u32 (loc 0) + 8) <= 65524 ->
  exists tr o s',
    evals uo bo O free_tree (mkC loc stk mem glo ev) = (tr, o) /\ outst o s'
    /\ off49 tr = true
    /\ cmem s' = (if fr_tiny mem (loc 0) then mem else fr_mem uo mem (loc 0))
    /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros loc stk mem glo ev Hclz Hcap.
  destruct (fr_tiny mem (loc 0)) eqn:Et.
  - set (P := fun (tr : trace) (s' : cst) => off49 tr = true /\ cmem s' = mem /\ cglo s' = glo /\ cev s' = ev).
    change (exists tr o s', evals uo bo O free_tree (mkC loc stk mem glo ev) = (tr, o) /\ outst o s' /\ P tr s').
    fr_norm.
    fr_pick (fr_tiny mem (loc 0)) Et.
    eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
    unfold P. cbn [cmem cglo cev]. repeat split; reflexivity.
  - pose proof (free_classed uo bo mem (loc 0) Hclz Hcap Et) as Hcl.
    set (P := fun (tr : trace) (s' : cst) =>
                off49 tr = true /\ cmem s' = fr_mem uo mem (loc 0) /\ cglo s' = glo /\ cev s' = ev).
    change (exists tr o s', evals uo bo O free_tree (mkC loc stk mem glo ev) = (tr, o) /\ outst o s' /\ P tr s').
    fr_norm.
    fr_pick (fr_tiny mem (loc 0)) Et.
    fr_pick (al_classed uo (fr_round mem (loc 0))) Hcl.
    eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
    unfold P. cbn [cmem cglo cev]. split; [reflexivity |]. split; [| split; reflexivity].
    cbv beta delta [fr_mem al_slot al_cls fr_round add32 sub32 shl32]. reflexivity.
Qed.

Lemma loops_free : loops free_tree = [49%nat].
Proof. reflexivity. Qed.

Theorem free_small_runs : forall loc stk mem glo ev,
  clz_means uo -> mle mem 4 (u32 (loc 0) + 8) <= 65524 ->
  forall f, (wts free_tree < f)%nat ->
  exists tr o s',
    run uo bo O f free_tree (mkC loc stk mem glo ev) = (tr, o) /\ outst o s'
    /\ cmem s' = (if fr_tiny mem (loc 0) then mem else fr_mem uo mem (loc 0))
    /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros loc stk mem glo ev Hclz Hcap f Hf.
  destruct (free_small_evals loc stk mem glo ev Hclz Hcap) as (tr & o & s' & E & Ho & H49 & Props).
  exists tr, o, s'. split; [| split; [exact Ho | exact Props]].
  apply evals_run_tame; [exact Hf | exact E |].
  intros q y Hq Hl. rewrite loops_free in Hl. destruct Hl as [<- | []].
  unfold off49 in H49. rewrite forallb_forall in H49. specialize (H49 (49%nat, y) Hq). discriminate H49.
Qed.

End Free.

Print Assumptions free_classed.
Print Assumptions free_small_evals.
Print Assumptions free_small_runs.
