(* Almide trust spine — what EVERY STEP of a run keeps, the run keeps.

   The theorems of the routines say where a run ENDS. To say of code that is
   none of the routines that it keeps something -- the heap's invariant, or
   "every address touched lies inside memory" -- one needs it of every step
   the run takes, whatever the tree: a block, a loop that turns any number
   of times, an `if`. Here, of GuardWasmRef.v's run of any tree:

     within      the instructions of a tree: those of its list, and those of
                 the bodies of the blocks, loops and `if`s among them.
     run_keeps   `P` is said of a memory and the globals. When `P` holds of
                 the state a run starts in, and at every instruction the run
                 comes to (an event of its trace) the step that instruction
                 takes keeps `P` -- an instruction that is not control; a
                 call (the memory and the globals the call leaves); an
                 instruction the reference run asks the environment of that
                 may write memory -- then `P` holds of the state at EVERY
                 event, and of the state the run ends in (at its end, in a
                 branch or in a `return`).
     pstep1_mem, pstep1_glo
                 an instruction that is not control changes memory only when
                 it is a store, a copy or a fill, and the globals only when
                 it is a `global.set`: the steps a user of `run_keeps` has
                 something to show of.

   The premise is of the instructions AT THE EVENTS: the user shows a store
   keeps `P` in the states the run really comes to it in (where a rule on
   the path to it says where it writes), not in every state.

   NOT SAID: anything of what `P` is; a run that stops for want of fuel or
   in a trap (it has no state at its end; the events it came to are
   covered). *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmFrame.
Import ListNotations.
Open Scope Z_scope.

(* The lists an instruction holds. *)
Definition kids (n : node) : list node :=
  match n with
  | NBlock _ _ body => body
  | NLoop _ _ body => body
  | NIf _ _ _ thn els => thn ++ els
  | _ => []
  end.

Inductive within (ns : list node) : node -> Prop :=
  | WTop : forall n, In n ns -> within ns n
  | WKid : forall n c, within ns n -> In c (kids n) -> within ns c.

Section RunInv.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Variable P : (Z -> Z) -> (Z -> Z) -> Prop.

(* The instructions asked of, and the states they are asked in. *)
Variable N : node -> Prop.
Variable T : nat -> cst -> Prop.

Hypothesis Hkids : forall n c, N n -> In c (kids n) -> N c.
Hypothesis Hplain : forall pos i x x', N (NPlain pos i) -> T pos x -> P (cmem x) (cglo x) ->
  pstep1 uo bo i x = Some x' -> P (cmem x') (cglo x').
Hypothesis Hcall : forall pos f np nr x, N (NCall pos f np nr) -> T pos x -> P (cmem x) (cglo x) ->
  P (omem O (cev x)) (oglo O (cev x)).
Hypothesis Hother : forall pos np nr x, N (NOther pos np nr true) -> T pos x -> P (cmem x) (cglo x) ->
  P (omem O (cev x)) (cglo x).

Definition kept (t : trace) (o : outcome) : Prop :=
  (forall p x, In (p, x) t -> P (cmem x) (cglo x)) /\ (forall s', outst o s' -> P (cmem s') (cglo s')).

Definition list_keeps (f : nat) : Prop :=
  forall ns s t o, run uo bo O f ns s = (t, o) ->
  (forall n, In n ns -> N n) -> (forall p x, In (p, x) t -> T p x) -> P (cmem s) (cglo s) -> kept t o.

Definition node_keeps (f : nat) : Prop :=
  forall n s t o, node_run uo bo O (run uo bo O f) n s = (t, o) ->
  N n -> (forall p x, In (p, x) t -> T p x) -> P (cmem s) (cglo s) -> kept t o.

Lemma one_event : forall (pos : nat) (s : cst) (p : nat) (x : cst), In (p, x) [(pos, s)] -> x = s.
Proof. intros pos s p x [E | []]. injection E as _ <-. reflexivity. Qed.

Lemma node_keeps_step : forall f, list_keeps f -> node_keeps f.
Proof using Hkids Hplain Hcall Hother.
  intros f IH n s t o E Hn Ht Hs.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E.
  - (* not control *)
    injection E as <- <-. split.
    + intros p x Hx. rewrite (one_event pos s p x Hx). exact Hs.
    + intros s' Ho. destruct (pstep1 uo bo i s) as [s2|] eqn:Ei; cbn [outst] in Ho; [| contradiction].
      subst s2. exact (Hplain pos i s s' Hn (Ht pos s (or_introl eq_refl)) Hs Ei).
  - (* block *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb. injection E as <- <-.
    destruct (IH body (with_stk s []) tb ob Eb (fun c Hc => Hkids _ c Hn Hc)
                (fun p x Hx => Ht p x (or_intror Hx)) Hs) as [Kt Ko].
    split.
    + intros p x [Ex | Hx]; [injection Ex as _ <-; exact Hs | exact (Kt p x Hx)].
    + intros s' Ho. destruct (leave_outst res (cstk s) ob s' Ho) as (sb & Hsb & _ & Em & Eg).
      rewrite Em, Eg. exact (Ko sb Hsb).
  - (* loop *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb.
    assert (Kb : kept tb ob -> forall p x, In (p, x) ((pos, s) :: tb) -> P (cmem x) (cglo x)).
    { intros [Kt _] p x [Ex | Hx]; [injection Ex as _ <-; exact Hs | exact (Kt p x Hx)]. }
    destruct ob as [sb | [|l] sb | sb | |].
    + injection E as <- <-.
      pose proof (IH body (with_stk s []) tb _ Eb (fun c Hc => Hkids _ c Hn Hc)
                    (fun p x Hx => Ht p x (or_intror Hx)) Hs) as K.
      split; [exact (Kb K) |].
      intros s' Ho. destruct (leave_outst res (cstk s) (ONext sb) s' Ho) as (sb' & Hsb & _ & Em & Eg).
      rewrite Em, Eg. exact (proj2 K sb' Hsb).
    + (* a branch to the loop: its body again *)
      destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:El.
      injection E as <- <-.
      pose proof (IH body (with_stk s []) tb _ Eb (fun c Hc => Hkids _ c Hn Hc)
                    (fun p x Hx => Ht p x (or_intror (in_or_app _ _ _ (or_introl Hx)))) Hs) as K.
      pose proof (IH [NLoop pos res body] (with_stk sb (cstk s)) t' o' El
                    (fun c Hc => match Hc with or_introl E0 => eq_ind _ N Hn _ E0 | or_intror F => match F with end end)
                    (fun p x Hx => Ht p x (or_intror (in_or_app _ _ _ (or_intror Hx))))
                    (proj2 K sb eq_refl)) as K'.
      split.
      * intros p x [Ex | Hx]; [injection Ex as _ <-; exact Hs |].
        apply in_app_or in Hx. destruct Hx as [Hx | Hx]; [exact (proj1 K p x Hx) | exact (proj1 K' p x Hx)].
      * exact (proj2 K').
    + injection E as <- <-.
      pose proof (IH body (with_stk s []) tb _ Eb (fun c Hc => Hkids _ c Hn Hc)
                    (fun p x Hx => Ht p x (or_intror Hx)) Hs) as K.
      split; [exact (Kb K) |].
      intros s' Ho. destruct (leave_outst res (cstk s) (OBr (S l) sb) s' Ho) as (sb' & Hsb & _ & Em & Eg).
      rewrite Em, Eg. exact (proj2 K sb' Hsb).
    + injection E as <- <-.
      pose proof (IH body (with_stk s []) tb _ Eb (fun c Hc => Hkids _ c Hn Hc)
                    (fun p x Hx => Ht p x (or_intror Hx)) Hs) as K.
      split; [exact (Kb K) |].
      intros s' Ho. destruct (leave_outst res (cstk s) (ORet sb) s' Ho) as (sb' & Hsb & _ & Em & Eg).
      rewrite Em, Eg. exact (proj2 K sb' Hsb).
    + injection E as <- <-.
      pose proof (IH body (with_stk s []) tb _ Eb (fun c Hc => Hkids _ c Hn Hc)
                    (fun p x Hx => Ht p x (or_intror Hx)) Hs) as K.
      split; [exact (Kb K) | intros s' Ho; destruct Ho].
    + injection E as <- <-.
      pose proof (IH body (with_stk s []) tb _ Eb (fun c Hc => Hkids _ c Hn Hc)
                    (fun p x Hx => Ht p x (or_intror Hx)) Hs) as K.
      split; [exact (Kb K) | intros s' Ho; destruct Ho].
  - (* if *)
    destruct (cstk s) as [|c st] eqn:Es.
    + injection E as <- <-. split; [| intros s' Ho; destruct Ho].
      intros p x Hx. rewrite (one_event pos s p x Hx). exact Hs.
    + destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob] eqn:Eb.
      injection E as <- <-.
      assert (Hin : forall k, In k (if u32 c =? 0 then els else thn) -> N k).
      { intros k Hk. apply (Hkids _ k Hn). cbn [kids]. apply in_or_app.
        destruct (u32 c =? 0); [right | left]; exact Hk. }
      destruct (IH _ (with_stk s []) tb ob Eb Hin (fun p x Hx => Ht p x (or_intror Hx)) Hs) as [Kt Ko].
      split.
      * intros p x [Ex | Hx]; [injection Ex as _ <-; exact Hs | exact (Kt p x Hx)].
      * intros s' Ho. destruct (leave_outst res st ob s' Ho) as (sb & Hsb & _ & Em & Eg).
        rewrite Em, Eg. exact (Ko sb Hsb).
  - (* br *)
    injection E as <- <-. split.
    + intros p x Hx. rewrite (one_event pos s p x Hx). exact Hs.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* br_if *)
    destruct (cstk s) as [|c st]; injection E as <- <-; (split; [intros p x Hx; rewrite (one_event pos s p x Hx); exact Hs |]).
    + intros s' Ho. destruct Ho.
    + intros s' Ho. destruct (u32 c =? 0); cbn [outst] in Ho; subst s'; exact Hs.
  - (* br_table *)
    destruct (cstk s) as [|c st]; injection E as <- <-; (split; [intros p x Hx; rewrite (one_event pos s p x Hx); exact Hs |]).
    + intros s' Ho. destruct Ho.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* return *)
    injection E as <- <-. split.
    + intros p x Hx. rewrite (one_event pos s p x Hx). exact Hs.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* unreachable *)
    injection E as <- <-. split; [| intros s' Ho; destruct Ho].
    intros p x Hx. rewrite (one_event pos s p x Hx). exact Hs.
  - (* a call *)
    injection E as <- <-. split.
    + intros p x Hx. rewrite (one_event pos s p x Hx). exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. cbn [cmem cglo]. exact (Hcall pos fx np nr s Hn (Ht pos s (or_introl eq_refl)) Hs).
  - (* an instruction the environment answers *)
    injection E as <- <-. split.
    + intros p x Hx. rewrite (one_event pos s p x Hx). exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. cbn [cmem cglo]. destruct wm; [| exact Hs].
      exact (Hother pos np nr s Hn (Ht pos s (or_introl eq_refl)) Hs).
Qed.

Theorem run_keeps : forall f, list_keeps f.
Proof using Hkids Hplain Hcall Hother.
  induction f as [|f IH]; intros ns s t o Hr Hn Ht Hs; cbn [run] in Hr.
  - injection Hr as <- <-. split; [intros p x [] | intros s' Ho; destruct Ho].
  - destruct ns as [|n r].
    + injection Hr as <- <-. split; [intros p x [] | intros s' Ho; cbn [outst] in Ho; subst s'; exact Hs].
    + destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct o1 as [s2 | l s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as <- <-.
        destruct (node_keeps_step f IH n s t1 (ONext s2) E1 (Hn n (or_introl eq_refl))
                    (fun p x Hx => Ht p x (in_or_app _ _ _ (or_introl Hx))) Hs) as [K1 K1o].
        destruct (IH r s2 t2 o2 E2 (fun k Hk => Hn k (or_intror Hk))
                    (fun p x Hx => Ht p x (in_or_app _ _ _ (or_intror Hx))) (K1o s2 eq_refl)) as [K2 K2o].
        split; [| exact K2o].
        intros p x Hx. apply in_app_or in Hx. destruct Hx as [Hx | Hx]; [exact (K1 p x Hx) | exact (K2 p x Hx)].
      * injection Hr as <- <-.
        exact (node_keeps_step f IH n s t1 _ E1 (Hn n (or_introl eq_refl)) Ht Hs).
      * injection Hr as <- <-.
        exact (node_keeps_step f IH n s t1 _ E1 (Hn n (or_introl eq_refl)) Ht Hs).
      * injection Hr as <- <-.
        exact (node_keeps_step f IH n s t1 _ E1 (Hn n (or_introl eq_refl)) Ht Hs).
      * injection Hr as <- <-.
        exact (node_keeps_step f IH n s t1 _ E1 (Hn n (or_introl eq_refl)) Ht Hs).
Qed.

End RunInv.

(* Of a tree's own instructions, at the run's own events. *)
Theorem run_keeps_all : forall uo bo O (P : (Z -> Z) -> (Z -> Z) -> Prop) fuel ns s tr o,
  run uo bo O fuel ns s = (tr, o) -> P (cmem s) (cglo s) ->
  (forall pos i x x', within ns (NPlain pos i) -> In (pos, x) tr -> P (cmem x) (cglo x) ->
     pstep1 uo bo i x = Some x' -> P (cmem x') (cglo x')) ->
  (forall pos f np nr x, within ns (NCall pos f np nr) -> In (pos, x) tr -> P (cmem x) (cglo x) ->
     P (omem O (cev x)) (oglo O (cev x))) ->
  (forall pos np nr x, within ns (NOther pos np nr true) -> In (pos, x) tr -> P (cmem x) (cglo x) ->
     P (omem O (cev x)) (cglo x)) ->
  (forall p x, In (p, x) tr -> P (cmem x) (cglo x)) /\ (forall s', outst o s' -> P (cmem s') (cglo s')).
Proof.
  intros uo bo O P fuel ns s tr o Hr Hs Hp Hc Ho.
  exact (run_keeps uo bo O P (within ns) (fun p x => In (p, x) tr)
           (fun n c Hn Hk => WKid ns n c Hn Hk) Hp Hc Ho fuel ns s tr o Hr
           (fun n Hn => WTop ns n Hn) (fun p x Hx => Hx) Hs).
Qed.

(* Which instructions that are not control change memory, and which the
   globals. *)
Lemma pstep1_mem : forall uo bo i s s', pstep1 uo bo i s = Some s' ->
  match i with QStore _ _ | QCopy | QFill => True | _ => cmem s' = cmem s end.
Proof.
  intros uo bo i s s' H. pose proof (pstep1_framed uo bo i s s' ([], false, false) H) as F.
  destruct i; cbn [wplain framed] in F; try exact I; exact (proj1 (proj2 F) eq_refl).
Qed.

Lemma pstep1_glo : forall uo bo i s s', pstep1 uo bo i s = Some s' ->
  match i with QGSet _ => True | _ => cglo s' = cglo s end.
Proof.
  intros uo bo i s s' H. pose proof (pstep1_framed uo bo i s s' ([], false, false) H) as F.
  destruct i; cbn [wplain framed] in F; try exact I; exact (proj2 (proj2 F) eq_refl).
Qed.

Print Assumptions run_keeps.
Print Assumptions run_keeps_all.
Print Assumptions pstep1_mem.
Print Assumptions pstep1_glo.
