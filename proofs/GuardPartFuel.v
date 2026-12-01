(* Almide trust spine — more fuel changes nothing a run did not stop for.

   GuardWasmRef.v's `run` takes fuel. A run that did not end for want of it
   is the same run with any more of it (`run_mono`): so, of a tree and a
   state, there is at most ONE trace and one way of ending that is not
   "out of fuel" (`run_one`), whatever fuel each of two runs was given. A
   routine with a loop can then be followed forwards -- its body by
   GuardPartEval.v's `evals`, its rounds by induction -- to the run it has,
   and that run is every run's. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef GuardPartEval.
Import ListNotations.
Open Scope Z_scope.

Section Fuel.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Theorem run_mono : forall f ns s tr o,
  run uo bo O f ns s = (tr, o) -> o <> OFuel -> forall k, run uo bo O (f + k) ns s = (tr, o).
Proof.
  induction f as [|f IH]; intros ns s tr o E Ho k.
  - cbn [run] in E. injection E as <- <-. contradiction Ho. reflexivity.
  - change (S f + k)%nat with (S (f + k)). destruct ns as [|n r]; [cbn [run] in E |- *; exact E |].
    cbn [run] in E |- *.
    assert (H1 : forall t1 o1, node_run uo bo O (run uo bo O f) n s = (t1, o1) -> o1 <> OFuel ->
                               node_run uo bo O (run uo bo O (f + k)) n s = (t1, o1)).
    { intros t1 o1 En Ho1.
      destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                     | p | p | p x np nr | p np nr wm]; try exact En.
      - cbn [node_run] in En |- *.
        destruct (run uo bo O f body (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
        rewrite (IH body _ t o' Eb ltac:(intros ->; apply Ho1; reflexivity) k). reflexivity.
      - cbn [node_run] in En |- *.
        destruct (run uo bo O f body (with_stk s [])) as [t o'] eqn:Eb.
        destruct o' as [s1 | [|l] s1 | s1 | |].
        + injection En as <- <-. rewrite (IH body _ t _ Eb ltac:(discriminate) k). reflexivity.
        + destruct (run uo bo O f [NLoop p res body] (with_stk s1 (cstk s))) as [t' o''] eqn:El.
          injection En as <- <-.
          rewrite (IH body _ t _ Eb ltac:(discriminate) k). rewrite (IH _ _ t' o'' El Ho1 k). reflexivity.
        + injection En as <- <-. rewrite (IH body _ t _ Eb ltac:(discriminate) k). reflexivity.
        + injection En as <- <-. rewrite (IH body _ t _ Eb ltac:(discriminate) k). reflexivity.
        + injection En as <- <-. rewrite (IH body _ t _ Eb ltac:(discriminate) k). reflexivity.
        + injection En as <- <-. contradiction Ho1. reflexivity.
      - cbn [node_run] in En |- *. destruct (cstk s) as [|c st]; [exact En |].
        destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t o'] eqn:Eb.
        injection En as <- <-.
        rewrite (IH _ _ t o' Eb ltac:(intros ->; apply Ho1; reflexivity) k). reflexivity. }
    destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:En.
    destruct o1 as [s' | l s' | s' | |].
    + destruct (run uo bo O f r s') as [t2 o2] eqn:E2. injection E as <- <-.
      rewrite (H1 t1 (ONext s') eq_refl ltac:(discriminate)).
      rewrite (IH r s' t2 o2 E2 Ho k). reflexivity.
    + injection E as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate)). reflexivity.
    + injection E as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate)). reflexivity.
    + injection E as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate)). reflexivity.
    + injection E as <- <-. contradiction Ho. reflexivity.
Qed.

Corollary run_le : forall f f' ns s tr o,
  run uo bo O f ns s = (tr, o) -> o <> OFuel -> (f <= f')%nat -> run uo bo O f' ns s = (tr, o).
Proof.
  intros f f' ns s tr o E Ho Hf. replace f' with (f + (f' - f))%nat by lia. exact (run_mono f ns s tr o E Ho _).
Qed.

(* Two runs of a tree from a state, neither stopped for want of fuel: the
   same trace and the same end. *)
Theorem run_one : forall f1 f2 ns s tr1 o1 tr2 o2,
  run uo bo O f1 ns s = (tr1, o1) -> o1 <> OFuel ->
  run uo bo O f2 ns s = (tr2, o2) -> o2 <> OFuel ->
  tr1 = tr2 /\ o1 = o2.
Proof.
  intros f1 f2 ns s tr1 o1 tr2 o2 E1 H1 E2 H2.
  destruct (Nat.le_ge_cases f1 f2) as [L | L].
  - pose proof (run_le f1 f2 ns s tr1 o1 E1 H1 L) as E. rewrite E2 in E. injection E as <- <-. split; reflexivity.
  - pose proof (run_le f2 f1 ns s tr2 o2 E2 H2 L) as E. rewrite E1 in E. injection E as <- <-. split; reflexivity.
Qed.

(* ── a loop followed forwards ── *)

(* One round of a loop: its body ends otherwise than by branching back, and
   the loop ends as the body did; or it branches back, and the loop ends as
   the loop does from there. *)
Lemma loop_exit : forall f pos res body s t o,
  run uo bo O (S f) body (with_stk s []) = (t, o) -> (forall s1, o <> OBr 0 s1) ->
  exists tr, run uo bo O (S (S f)) [NLoop pos res body] s = (tr, leave res (cstk s) o).
Proof.
  intros f pos res body s t o Eb Hnb.
  change (run uo bo O (S (S f)) [NLoop pos res body] s)
    with (let '(t1, o1) := node_run uo bo O (run uo bo O (S f)) (NLoop pos res body) s in
          match o1 with
          | ONext s' => let '(t2, o2) := run uo bo O (S f) [] s' in (t1 ++ t2, o2)
          | _ => (t1, o1)
          end).
  cbn [node_run]. rewrite Eb.
  destruct o as [s1 | [|l] s1 | s1 | |]; try (exfalso; exact (Hnb s1 eq_refl));
    cbv beta iota; destruct (leave res (cstk s) _) as [s2 | l2 s2 | s2 | |]; eexists; reflexivity.
Qed.

Lemma loop_back : forall f pos res body s t s1 t' o',
  run uo bo O (S f) body (with_stk s []) = (t, OBr 0 s1) ->
  run uo bo O (S f) [NLoop pos res body] (with_stk s1 (cstk s)) = (t', o') ->
  exists tr, run uo bo O (S (S f)) [NLoop pos res body] s = (tr, o').
Proof.
  intros f pos res body s t s1 t' o' Eb El.
  change (run uo bo O (S (S f)) [NLoop pos res body] s)
    with (let '(t1, o1) := node_run uo bo O (run uo bo O (S f)) (NLoop pos res body) s in
          match o1 with
          | ONext s' => let '(t2, o2) := run uo bo O (S f) [] s' in (t1 ++ t2, o2)
          | _ => (t1, o1)
          end).
  cbn [node_run]. rewrite Eb. cbv beta iota. rewrite El. cbv beta iota.
  destruct o' as [s2 | l2 s2 | s2 | |]; eexists; reflexivity.
Qed.

(* A loop whose body holds no loop, and a count of the rounds left: with none
   left the body ends otherwise than by branching back; with one more left it
   branches back to a state with one fewer. Then the loop HAS a run that does
   not stop for want of fuel, and it ends as the last round's body did. *)
Theorem loop_forward : forall pos res body (I : nat -> cst -> Prop) (P : outcome -> Prop),
  loopfree body = true ->
  (forall s, I 0%nat s ->
     exists t o, evals uo bo O body (with_stk s []) = (t, o)
                 /\ (forall s1, o <> OBr 0 s1) /\ o <> OFuel /\ P (leave res (cstk s) o)) ->
  (forall k s, I (S k) s ->
     exists t s1, evals uo bo O body (with_stk s []) = (t, OBr 0 s1) /\ I k (with_stk s1 (cstk s))) ->
  forall k s, I k s ->
  exists f tr o, run uo bo O f [NLoop pos res body] s = (tr, o) /\ P o /\ o <> OFuel.
Proof.
  intros pos res body I P Hl H0 HS. induction k as [|k IH]; intros s Hi.
  - destruct (H0 s Hi) as (t & o & Eb & Hnb & Hnf & Hp).
    rewrite <- (evals_run uo bo O (S (wts body)) body _ Hl ltac:(lia)) in Eb.
    destruct (loop_exit (wts body) pos res body s t o Eb Hnb) as (tr & E).
    exists (S (S (wts body))), tr, (leave res (cstk s) o).
    split; [exact E | split; [exact Hp | intros Hc; apply leave_fuel in Hc; exact (Hnf Hc)]].
  - destruct (HS k s Hi) as (t & s1 & Eb & Hi').
    destruct (IH _ Hi') as (f' & tr' & o' & Er & Hp & Hnf).
    pose (F := Nat.max f' (wts body)).
    rewrite <- (evals_run uo bo O (S F) body _ Hl ltac:(unfold F; lia)) in Eb.
    pose proof (run_le f' (S F) _ _ tr' o' Er Hnf ltac:(unfold F; lia)) as Er'.
    destruct (loop_back F pos res body s t s1 tr' o' Eb Er') as (tr & E).
    exists (S (S F)), tr, o'. split; [exact E | split; [exact Hp | exact Hnf]].
Qed.

(* ── a list followed forwards, piece by piece ── *)

(* An instruction that holds no loop runs as `eval1` computes, given fuel
   for it. *)
Lemma eval1_run : forall f n s,
  loopfree1 n = true -> (wt1 n <= f)%nat -> node_run uo bo O (run uo bo O f) n s = eval1 uo bo O n s.
Proof.
  intros f n s Hn Hw.
  destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                 | p | p | p x np nr | p np nr wm]; try reflexivity.
  - rewrite eval1_block. cbn [node_run]. cbn [wt1] in Hw.
    change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) body)
      with (wts body) in Hw.
    rewrite (evals_run uo bo O f body _ Hn ltac:(lia)). reflexivity.
  - discriminate Hn.
  - rewrite eval1_if. cbn [node_run]. destruct (cstk s) as [|c st]; [reflexivity |].
    cbn [loopfree1] in Hn. apply andb_true_iff in Hn. destruct Hn as [Ht He]. cbn [wt1] in Hw.
    change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) thn)
      with (wts thn) in Hw.
    change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) els)
      with (wts els) in Hw.
    unfold is0. destruct (u32 c =? 0).
    + rewrite (evals_run uo bo O f els _ He ltac:(lia)). reflexivity.
    + rewrite (evals_run uo bo O f thn _ Ht ltac:(lia)). reflexivity.
Qed.

(* A piece that holds no loop and comes to its end, then the rest: the run of
   the whole ends as the rest's run does. *)
Theorem run_free_then : forall pre rest s t1 s1 f t2 o2,
  loopfree pre = true -> evals uo bo O pre s = (t1, ONext s1) ->
  run uo bo O f rest s1 = (t2, o2) -> o2 <> OFuel ->
  exists F tr, run uo bo O F (pre ++ rest) s = (tr, o2).
Proof.
  induction pre as [|n r IH]; intros rest s t1 s1 f t2 o2 Hl Ev Er Ho.
  - cbn [evals] in Ev. injection Ev as _ <-. exists f, t2. exact Er.
  - cbn [loopfree] in Hl. apply andb_true_iff in Hl. destruct Hl as [Hn Hr].
    cbn [evals] in Ev. destruct (eval1 uo bo O n s) as [ta oa] eqn:En.
    destruct oa as [sa | l sa | sa | |]; try discriminate Ev.
    destruct (evals uo bo O r sa) as [tb ob] eqn:Eb. injection Ev as _ ->.
    destruct (IH rest sa tb s1 f t2 o2 Hr Eb Er Ho) as (F & tr & E).
    pose (G := Nat.max F (wt1 n)).
    exists (S G). eexists. cbn [app run].
    rewrite (eval1_run G n s Hn ltac:(unfold G; lia)). rewrite En.
    rewrite (run_le F G _ _ tr o2 E Ho ltac:(unfold G; lia)). reflexivity.
Qed.

(* A piece that holds no loop and ends before its end (a return, a branch out,
   a trap): the run of the whole ends there. *)
Theorem run_free_stop : forall pre rest s t1 o1,
  loopfree pre = true -> evals uo bo O pre s = (t1, o1) ->
  (forall s1, o1 <> ONext s1) -> o1 <> OFuel ->
  exists F, run uo bo O F (pre ++ rest) s = (t1, o1).
Proof.
  induction pre as [|n r IH]; intros rest s t1 o1 Hl Ev Hn1 Ho.
  - cbn [evals] in Ev. injection Ev as _ <-. exfalso. exact (Hn1 s eq_refl).
  - cbn [loopfree] in Hl. apply andb_true_iff in Hl. destruct Hl as [Hn Hr].
    cbn [evals] in Ev. destruct (eval1 uo bo O n s) as [ta oa] eqn:En.
    destruct oa as [sa | l sa | sa | |].
    + destruct (evals uo bo O r sa) as [tb ob] eqn:Eb. injection Ev as <- <-.
      destruct (IH rest sa tb ob Hr Eb Hn1 Ho) as (F & E).
      pose (G := Nat.max F (wt1 n)).
      exists (S G). cbn [app run].
      rewrite (eval1_run G n s Hn ltac:(unfold G; lia)). rewrite En.
      rewrite (run_le F G _ _ tb ob E Ho ltac:(unfold G; lia)). reflexivity.
    + injection Ev as <- <-. exists (S (wt1 n)). cbn [app run].
      rewrite (eval1_run (wt1 n) n s Hn ltac:(lia)). rewrite En. reflexivity.
    + injection Ev as <- <-. exists (S (wt1 n)). cbn [app run].
      rewrite (eval1_run (wt1 n) n s Hn ltac:(lia)). rewrite En. reflexivity.
    + injection Ev as <- <-. exists (S (wt1 n)). cbn [app run].
      rewrite (eval1_run (wt1 n) n s Hn ltac:(lia)). rewrite En. reflexivity.
    + injection Ev as <- <-. exfalso. exact (Ho eq_refl).
Qed.

(* A block whose body's run is known, then the rest. *)
Theorem run_block_then : forall pos res body rest s f t o,
  run uo bo O f body (with_stk s []) = (t, o) -> o <> OFuel ->
  (forall s1, leave res (cstk s) o = ONext s1 ->
     exists f' t2 o2, run uo bo O f' rest s1 = (t2, o2) /\ o2 <> OFuel) ->
  exists F tr o', run uo bo O F (NBlock pos res body :: rest) s = (tr, o') /\ o' <> OFuel
    /\ match leave res (cstk s) o with
       | ONext s1 => exists f' t2, run uo bo O f' rest s1 = (t2, o')
       | o1 => o' = o1
       end.
Proof.
  intros pos res body rest s f t o Eb Ho Hrest.
  assert (Hl : leave res (cstk s) o <> OFuel) by (intros Hc; apply leave_fuel in Hc; exact (Ho Hc)).
  destruct (leave res (cstk s) o) as [s1 | l s1 | s1 | |] eqn:El.
  - destruct (Hrest s1 eq_refl) as (f' & t2 & o2 & Er & Ho2).
    pose (G := Nat.max f f').
    exists (S G). eexists. exists o2. split; [| split; [exact Ho2 | exists f', t2; exact Er]].
    cbn [run node_run]. rewrite (run_le f G _ _ t o Eb Ho ltac:(unfold G; lia)). rewrite El.
    rewrite (run_le f' G _ _ t2 o2 Er Ho2 ltac:(unfold G; lia)). reflexivity.
  - exists (S f). eexists. exists (OBr l s1). split; [| split; [discriminate | reflexivity]].
    cbn [run node_run]. rewrite Eb, El. reflexivity.
  - exists (S f). eexists. exists (ORet s1). split; [| split; [discriminate | reflexivity]].
    cbn [run node_run]. rewrite Eb, El. reflexivity.
  - exists (S f). eexists. exists OTrap. split; [| split; [discriminate | reflexivity]].
    cbn [run node_run]. rewrite Eb, El. reflexivity.
  - exfalso. exact (Hl eq_refl).
Qed.

(* An `if` whose chosen arm's run is known, then the rest. *)
Theorem run_if_then : forall pos res he thn els rest loc c st mem glo ev f t o,
  run uo bo O f (if u32 c =? 0 then els else thn) (mkC loc [] mem glo ev) = (t, o) -> o <> OFuel ->
  (forall s1, leave res st o = ONext s1 ->
     exists f' t2 o2, run uo bo O f' rest s1 = (t2, o2) /\ o2 <> OFuel) ->
  exists F tr o', run uo bo O F (NIf pos res he thn els :: rest) (mkC loc (c :: st) mem glo ev) = (tr, o')
    /\ o' <> OFuel
    /\ match leave res st o with
       | ONext s1 => exists f' t2, run uo bo O f' rest s1 = (t2, o')
       | o1 => o' = o1
       end.
Proof.
  intros pos res he thn els rest loc c st mem glo ev f t o Eb Ho Hrest.
  assert (Hl : leave res st o <> OFuel) by (intros Hc; apply leave_fuel in Hc; exact (Ho Hc)).
  destruct (leave res st o) as [s1 | l s1 | s1 | |] eqn:El.
  - destruct (Hrest s1 eq_refl) as (f' & t2 & o2 & Er & Ho2).
    pose (G := Nat.max f f').
    exists (S G). eexists. exists o2. split; [| split; [exact Ho2 | exists f', t2; exact Er]].
    cbn [run node_run cstk].
    change (with_stk (mkC loc (c :: st) mem glo ev) []) with (mkC loc [] mem glo ev). rewrite (run_le f G _ _ t o Eb Ho ltac:(unfold G; lia)). rewrite El.
    rewrite (run_le f' G _ _ t2 o2 Er Ho2 ltac:(unfold G; lia)). reflexivity.
  - exists (S f). eexists. exists (OBr l s1). split; [| split; [discriminate | reflexivity]].
    cbn [run node_run cstk].
    change (with_stk (mkC loc (c :: st) mem glo ev) []) with (mkC loc [] mem glo ev). rewrite Eb, El. reflexivity.
  - exists (S f). eexists. exists (ORet s1). split; [| split; [discriminate | reflexivity]].
    cbn [run node_run cstk].
    change (with_stk (mkC loc (c :: st) mem glo ev) []) with (mkC loc [] mem glo ev). rewrite Eb, El. reflexivity.
  - exists (S f). eexists. exists OTrap. split; [| split; [discriminate | reflexivity]].
    cbn [run node_run cstk].
    change (with_stk (mkC loc (c :: st) mem glo ev) []) with (mkC loc [] mem glo ev). rewrite Eb, El. reflexivity.
  - exfalso. exact (Hl eq_refl).
Qed.

End Fuel.

Print Assumptions run_mono.
Print Assumptions run_one.
Print Assumptions loop_forward.
Print Assumptions run_free_then.
Print Assumptions run_free_stop.
Print Assumptions run_block_then.
Print Assumptions run_if_then.
