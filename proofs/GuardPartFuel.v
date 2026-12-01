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

End Fuel.

Print Assumptions run_mono.
Print Assumptions run_one.
Print Assumptions loop_forward.
