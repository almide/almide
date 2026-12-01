(* Almide trust spine — a run that comes to no call and to no `global.set`
   leaves the globals as they were.

   The reference run (GuardWasmRef.v) changes the globals in two places: at
   a call (they become what the table of answers says the call left) and at
   `global.set`. A tree with neither -- loops, branches and `memory.size`
   allowed -- ends, however it ends, with the globals it was entered with.

     gq ns        no `global.set` and no call anywhere in the list.
     glo_kept     the run of such a list, ending in a state (at its end, in
                  a branch or in a return): the state's globals are the
                  globals it began with.

   Used where a routine's theorem does not follow the globals through its
   own loops (the routine that joins two strings, after its one call).

   NOT SAID: anything of memory or of the locals. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame.
Import ListNotations.
Open Scope Z_scope.

Definition gset (i : plain) : bool := match i with QGSet _ => true | _ => false end.

Fixpoint gq1 (n : node) : bool :=
  match n with
  | NPlain _ i => negb (gset i)
  | NBlock _ _ body => forallb gq1 body
  | NLoop _ _ body => forallb gq1 body
  | NIf _ _ _ thn els => forallb gq1 thn && forallb gq1 els
  | NCall _ _ _ _ => false
  | _ => true
  end.

Definition gq (ns : list node) : bool := forallb gq1 ns.

Lemma pstep1_glo : forall uo bo i s s',
  gset i = false -> pstep1 uo bo i s = Some s' -> cglo s' = cglo s.
Proof.
  intros uo bo i s s' Hg E.
  destruct i; try discriminate Hg; cbv beta iota zeta delta [pstep1] in E;
    repeat match type of E with
           | context [match ?x with _ => _ end] => destruct x
           end;
    try discriminate E; injection E as <-; reflexivity.
Qed.

Lemma leave_glo : forall res outer o s',
  outst (leave res outer o) s' -> exists s1, outst o s1 /\ cglo s' = cglo s1.
Proof.
  intros res outer o s' H. destruct o as [s1 | l s1 | s1 | |]; cbn [leave] in H.
  - unfold leave_at in H. destruct (arity res <=? length (cstk s1))%nat; [| destruct H].
    cbn [outst] in H. subst s'. exists s1. split; reflexivity.
  - destruct l as [| l].
    + unfold leave_at in H. destruct (arity res <=? length (cstk s1))%nat; [| destruct H].
      cbn [outst] in H. subst s'. exists s1. split; reflexivity.
    + cbn [outst] in H. subst s'. exists s1. split; reflexivity.
  - cbn [outst] in H. subst s'. exists s1. split; reflexivity.
  - destruct H.
  - destruct H.
Qed.

Section Kept.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Theorem glo_kept : forall fuel ns s tr o,
  gq ns = true -> run uo bo O fuel ns s = (tr, o) -> forall s', outst o s' -> cglo s' = cglo s.
Proof.
  induction fuel as [| f IH]; intros ns s tr o Hq E s' Hs'.
  - cbn [run] in E. injection E as _ <-. destruct Hs'.
  - destruct ns as [| n r]; cbn [run] in E.
    + injection E as _ <-. cbn [outst] in Hs'. subst s'. reflexivity.
    + unfold gq in Hq. cbn [forallb] in Hq. apply andb_true_iff in Hq. destruct Hq as [Hn Hr].
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:En.
      assert (Step : forall s1, outst o1 s1 -> cglo s1 = cglo s).
      { intros s1 H1.
        destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d
                      | pos | pos | pos x np nr | pos np nr wm]; unfold node_run in En.
        - injection En as _ <-. cbn [gq1] in Hn. apply negb_true_iff in Hn.
          destruct (pstep1 uo bo i s) as [s2 |] eqn:Ep; [| destruct H1].
          cbn [outst] in H1. subst s1. exact (pstep1_glo uo bo i s s2 Hn Ep).
        - cbn [gq1] in Hn.
          destruct (run uo bo O f body (with_stk s [])) as [t o2] eqn:Eb in En. injection En as _ <-.
          destruct (leave_glo _ _ _ _ H1) as (s2 & H2 & Eg). rewrite Eg.
          exact (IH body (with_stk s []) t o2 Hn Eb s2 H2).
        - cbn [gq1] in Hn.
          destruct (run uo bo O f body (with_stk s [])) as [t o2] eqn:Eb in En.
          assert (Lv : forall o3, ((pos, s) :: t, leave res (cstk s) o2) = (t1, o1) -> o3 = o2 -> cglo s1 = cglo s).
          { intros o3 E3 _. injection E3 as _ <-.
            destruct (leave_glo _ _ _ _ H1) as (s2 & H2 & Eg). rewrite Eg.
            exact (IH body (with_stk s []) t o2 Hn Eb s2 H2). }
          destruct o2 as [s2 | l s2 | s2 | |]; try exact (Lv _ En eq_refl).
          destruct l as [| l]; [| exact (Lv _ En eq_refl)].
          destruct (run uo bo O f [NLoop pos res body] (with_stk s2 (cstk s))) as [t' o'] eqn:El in En.
          injection En as _ <-.
          assert (Hl : gq [NLoop pos res body] = true) by (unfold gq; cbn [forallb gq1]; rewrite Hn; reflexivity).
          rewrite (IH _ _ _ _ Hl El s1 H1). cbn [with_stk cglo].
          exact (IH body (with_stk s []) t (OBr 0 s2) Hn Eb s2 eq_refl).
        - cbn [gq1] in Hn. apply andb_true_iff in Hn. destruct Hn as [Ht He].
          destruct (cstk s) as [| c st]; [injection En as _ <-; destruct H1 |].
          destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t o2] eqn:Eb in En.
          injection En as _ <-.
          destruct (leave_glo _ _ _ _ H1) as (s2 & H2 & Eg). rewrite Eg.
          assert (Hb : gq (if u32 c =? 0 then els else thn) = true) by (destruct (u32 c =? 0); assumption).
          exact (IH _ (with_stk s []) t o2 Hb Eb s2 H2).
        - injection En as _ <-. cbn [outst] in H1. subst s1. reflexivity.
        - destruct (cstk s) as [| c st]; [injection En as _ <-; destruct H1 |].
          injection En as _ <-. destruct (u32 c =? 0); cbn [outst] in H1; subst s1; reflexivity.
        - destruct (cstk s) as [| c st]; [injection En as _ <-; destruct H1 |].
          injection En as _ <-. cbn [outst] in H1. subst s1. reflexivity.
        - injection En as _ <-. cbn [outst] in H1. subst s1. reflexivity.
        - injection En as _ <-. destruct H1.
        - cbn [gq1] in Hn. discriminate Hn.
        - injection En as _ <-. destruct (np <=? length (cstk s))%nat; [| destruct H1].
          cbn [outst] in H1. subst s1. reflexivity. }
      destruct o1 as [s1 | l s1 | s1 | |].
      * destruct (run uo bo O f r s1) as [t2 o2] eqn:Er in E. injection E as _ <-.
        rewrite (IH r s1 t2 o2 Hr Er s' Hs'). exact (Step s1 eq_refl).
      * injection E as _ <-. exact (Step s' Hs').
      * injection E as _ <-. exact (Step s' Hs').
      * injection E as _ <-. destruct Hs'.
      * injection E as _ <-. destruct Hs'.
Qed.

End Kept.

Print Assumptions glo_kept.
