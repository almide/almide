(* Almide trust spine — the module's own execution that ends in a state ends
   so with more fuel and more depth.

   GuardPartModExec.v's `mfun` takes two bounds: `fuel`, the instructions a
   run may come to (the same number handed to every function it calls), and
   `d`, how deep calls may go. A callee out of either answers nothing, and
   the call is then a trap: so `mfun` with more of either may answer
   otherwise -- when what it answered was a trap or `out of fuel`. When it
   ENDED IN A STATE it does not:

     mrun_mono   a run of `mrun` that ends neither out of fuel nor in a trap
                 is the run with more fuel, under any handler that answers
                 every call the first one answered, the same.
     mfun_mono   so `mfun` that ends neither out of fuel nor in a trap is
                 `mfun` with more fuel and more depth.
     mfun_same   two answers of `mfun` for one function from one state,
                 at whatever fuel and depth, neither out of fuel nor a trap:
                 the same trace and the same end.
     mfun_ends   so a statement "with fuel enough, `mfun` at depth `d` ends
                 with trace `tr` in state `s'`" (the form of every
                 `module_*_runs` and `module_*_heap` theorem) says of EVERY
                 answer of `mfun` for that function from that state that is
                 neither out of fuel nor a trap: it is that trace and that
                 state.

   NOT SAID: anything of an answer that is a trap (with more fuel or depth
   it may be a state: the trap may be a callee's want of fuel). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec.
Import ListNotations.
Open Scope Z_scope.

Section MMono.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable E : orc.

(* `H'` answers every call `H` answers, the same. *)
Definition hsub (H H' : node -> cst -> option ans) : Prop :=
  forall n y a, H n y = Some a -> H' n y = Some a.

Theorem mrun_mono : forall H H', hsub H H' -> forall f ns s tr o,
  mrun uo bo E H f ns s = (tr, o) -> o <> OFuel -> o <> OTrap ->
  forall k, mrun uo bo E H' (f + k) ns s = (tr, o).
Proof.
  intros H H' Hs. induction f as [|f IH]; intros ns s tr o Em Ho Ht k.
  - cbn [mrun] in Em. injection Em as <- <-. contradiction Ho. reflexivity.
  - change (S f + k)%nat with (S (f + k)). destruct ns as [|n r]; [cbn [mrun] in Em |- *; exact Em |].
    cbn [mrun] in Em |- *.
    assert (H1 : forall t1 o1, mnode uo bo E H (mrun uo bo E H f) n s = (t1, o1) -> o1 <> OFuel -> o1 <> OTrap ->
                               mnode uo bo E H' (mrun uo bo E H' (f + k)) n s = (t1, o1)).
    { intros t1 o1 En Ho1 Ht1.
      destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                     | p | p | p x np nr | p np nr wm]; try exact En.
      - cbn [mnode node_run] in En |- *.
        destruct (mrun uo bo E H f body (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
        rewrite (IH body _ t o' Eb ltac:(intros ->; apply Ho1; reflexivity)
                    ltac:(intros ->; apply Ht1; reflexivity) k). reflexivity.
      - cbn [mnode node_run] in En |- *.
        destruct (mrun uo bo E H f body (with_stk s [])) as [t o'] eqn:Eb.
        destruct o' as [s1 | [|l] s1 | s1 | |].
        + injection En as <- <-.
          rewrite (IH body _ t _ Eb ltac:(discriminate) ltac:(discriminate) k). reflexivity.
        + destruct (mrun uo bo E H f [NLoop p res body] (with_stk s1 (cstk s))) as [t' o''] eqn:El.
          injection En as <- <-.
          rewrite (IH body _ t _ Eb ltac:(discriminate) ltac:(discriminate) k).
          rewrite (IH _ _ t' o'' El Ho1 Ht1 k). reflexivity.
        + injection En as <- <-.
          rewrite (IH body _ t _ Eb ltac:(discriminate) ltac:(discriminate) k). reflexivity.
        + injection En as <- <-.
          rewrite (IH body _ t _ Eb ltac:(discriminate) ltac:(discriminate) k). reflexivity.
        + injection En as <- <-. contradiction Ht1. reflexivity.
        + injection En as <- <-. contradiction Ho1. reflexivity.
      - cbn [mnode node_run] in En |- *. destruct (cstk s) as [|c st]; [exact En |].
        destruct (mrun uo bo E H f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t o'] eqn:Eb.
        injection En as <- <-.
        rewrite (IH _ _ t o' Eb ltac:(intros ->; apply Ho1; reflexivity)
                    ltac:(intros ->; apply Ht1; reflexivity) k). reflexivity.
      - cbn [mnode] in En |- *. destruct (H (NCall p x np nr) s) as [a|] eqn:Eh.
        + rewrite (Hs _ _ a Eh). exact En.
        + injection En as <- <-. contradiction Ht1. reflexivity. }
    destruct (mnode uo bo E H (mrun uo bo E H f) n s) as [t1 o1] eqn:En.
    destruct o1 as [s' | l s' | s' | |].
    + destruct (mrun uo bo E H f r s') as [t2 o2] eqn:E2. injection Em as <- <-.
      rewrite (H1 t1 (ONext s') eq_refl ltac:(discriminate) ltac:(discriminate)).
      rewrite (IH r s' t2 o2 E2 Ho Ht k). reflexivity.
    + injection Em as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate) ltac:(discriminate)). reflexivity.
    + injection Em as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate) ltac:(discriminate)). reflexivity.
    + injection Em as <- <-. contradiction Ht. reflexivity.
    + injection Em as <- <-. contradiction Ho. reflexivity.
Qed.

End MMono.

Print Assumptions mrun_mono.

Section FMono.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.

Lemma ended_not : forall o sf, end_state o = Some sf -> o <> OFuel /\ o <> OTrap.
Proof. intros o sf H. split; intros ->; discriminate H. Qed.

Theorem mfun_mono : forall d fuel path f s0 tr o,
  mfun uo bo trees tbl Env Tgt d fuel path f s0 = Some (tr, o) -> o <> OFuel -> o <> OTrap ->
  forall j k, mfun uo bo trees tbl Env Tgt (d + j) (fuel + k) path f s0 = Some (tr, o).
Proof.
  induction d as [|d IH]; intros fuel path f s0 tr o Em Ho Ht j k; [discriminate Em |].
  change (S d + j)%nat with (S (d + j)). cbn [mfun] in Em |- *.
  destruct (trees f) as [tree|]; [| discriminate Em].
  injection Em as Em. f_equal.
  refine (mrun_mono uo bo (Env path) _ _ _ fuel tree s0 tr o Em Ho Ht k).
  intros n y a Ha.
  destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d0
                 | p | p | p x np nr | p np nr wm]; try discriminate Ha.
  destruct (0 <=? x).
  - destruct (trees x) as [tx|]; [| exact Ha].
    unfold hand in Ha |- *.
    destruct (mfun uo bo trees tbl Env Tgt d fuel (cev y :: path) x (frame np y)) as [[tr' o']|] eqn:Ef;
      [| discriminate Ha].
    destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
    destruct (ended_not o' sf' Ee) as [N1 N2].
    rewrite (IH fuel _ _ _ tr' o' Ef N1 N2 j k). rewrite Ee. exact Ha.
  - destruct (existsb (Z.eqb (Tgt path (cev y))) tbl); [| discriminate Ha].
    unfold hand in Ha |- *.
    destruct (mfun uo bo trees tbl Env Tgt d fuel (cev y :: path) (Tgt path (cev y))
                (frame (np - 1) (with_stk y (tl (cstk y))))) as [[tr' o']|] eqn:Ef; [| discriminate Ha].
    destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
    destruct (ended_not o' sf' Ee) as [N1 N2].
    rewrite (IH fuel _ _ _ tr' o' Ef N1 N2 j k). rewrite Ee. exact Ha.
Qed.

Theorem mfun_same : forall d1 fuel1 d2 fuel2 path f s0 tr1 o1 tr2 o2,
  mfun uo bo trees tbl Env Tgt d1 fuel1 path f s0 = Some (tr1, o1) -> o1 <> OFuel -> o1 <> OTrap ->
  mfun uo bo trees tbl Env Tgt d2 fuel2 path f s0 = Some (tr2, o2) -> o2 <> OFuel -> o2 <> OTrap ->
  tr1 = tr2 /\ o1 = o2.
Proof.
  intros d1 fuel1 d2 fuel2 path f s0 tr1 o1 tr2 o2 E1 A1 B1 E2 A2 B2.
  pose proof (mfun_mono d1 fuel1 path f s0 tr1 o1 E1 A1 B1 d2 fuel2) as X1.
  pose proof (mfun_mono d2 fuel2 path f s0 tr2 o2 E2 A2 B2 d1 fuel1) as X2.
  rewrite (Nat.add_comm d2 d1), (Nat.add_comm fuel2 fuel1) in X2. rewrite X1 in X2.
  injection X2 as <- <-. split; reflexivity.
Qed.

Theorem mfun_ends : forall d Fu path f s0 tr s',
  (forall fuel, (Fu <= fuel)%nat -> mfun uo bo trees tbl Env Tgt d fuel path f s0 = Some (tr, ONext s')) ->
  forall d0 fuel0 tr0 o0,
    mfun uo bo trees tbl Env Tgt d0 fuel0 path f s0 = Some (tr0, o0) -> o0 <> OFuel -> o0 <> OTrap ->
    tr0 = tr /\ o0 = ONext s'.
Proof.
  intros d Fu path f s0 tr s' Hall d0 fuel0 tr0 o0 E0 A0 B0.
  exact (mfun_same d0 fuel0 d Fu path f s0 tr0 o0 tr (ONext s') E0 A0 B0 (Hall Fu (Nat.le_refl Fu))
           ltac:(discriminate) ltac:(discriminate)).
Qed.

End FMono.

Print Assumptions mfun_mono.
Print Assumptions mfun_same.
Print Assumptions mfun_ends.
