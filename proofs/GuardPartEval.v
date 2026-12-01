(* Almide trust spine — a tree without a loop, run without fuel.

   GuardWasmRef.v's `run` takes fuel, so that it is a function though a loop
   may go on. A tree that holds no `loop` needs none: `evals` follows it by
   its structure, and is the same function of the state as `run` is whenever
   `run` did not stop for want of fuel (`run_evals`), and whenever `run` is
   given more fuel than the tree has instructions (`evals_run`).

   So of a routine without a loop, what EVERY run does -- the state it ends
   in, the trap it ends in, what stands at each of its calls -- is what
   `evals` computes of its tree, and can be read off by computation. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef.
Import ListNotations.
Open Scope Z_scope.

Section Eval.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The test of an `if`, under a name of its own: a proof that follows a tree
   by computation leaves it folded, and decides it case by case. *)
Definition is0 (c : Z) : bool := u32 c =? 0.

(* What stands in for the run of a body in the instructions that have none. *)
Definition no_body : list node -> cst -> trace * outcome := fun _ _ => ([], OTrap).

Fixpoint eval1 (n : node) (s : cst) : trace * outcome :=
  let evs := fix go (b : list node) (s : cst) : trace * outcome :=
               match b with
               | [] => ([], ONext s)
               | x :: r =>
                   let '(t1, o1) := eval1 x s in
                   match o1 with
                   | ONext s' => let '(t2, o2) := go r s' in (t1 ++ t2, o2)
                   | _ => (t1, o1)
                   end
               end in
  match n with
  | NBlock pos res body =>
      let '(t, o) := evs body (with_stk s []) in ((pos, s) :: t, leave res (cstk s) o)
  | NLoop pos res body => ([(pos, s)], OTrap)
  | NIf pos res _ thn els =>
      match cstk s with
      | c :: st =>
          if is0 c
          then (let '(t, o) := evs els (with_stk s []) in ((pos, s) :: t, leave res st o))
          else (let '(t, o) := evs thn (with_stk s []) in ((pos, s) :: t, leave res st o))
      | [] => ([(pos, s)], OTrap)
      end
  | _ => node_run uo bo O no_body n s
  end.

Fixpoint evals (b : list node) (s : cst) : trace * outcome :=
  match b with
  | [] => ([], ONext s)
  | x :: r =>
      let '(t1, o1) := eval1 x s in
      match o1 with
      | ONext s' => let '(t2, o2) := evals r s' in (t1 ++ t2, o2)
      | _ => (t1, o1)
      end
  end.

Lemma eval1_block : forall pos res body s,
  eval1 (NBlock pos res body) s
  = (let '(t, o) := evals body (with_stk s []) in ((pos, s) :: t, leave res (cstk s) o)).
Proof. reflexivity. Qed.

Lemma eval1_if : forall pos res he thn els s,
  eval1 (NIf pos res he thn els) s
  = match cstk s with
    | c :: st =>
        if is0 c
        then (let '(t, o) := evals els (with_stk s []) in ((pos, s) :: t, leave res st o))
        else (let '(t, o) := evals thn (with_stk s []) in ((pos, s) :: t, leave res st o))
    | [] => ([(pos, s)], OTrap)
    end.
Proof. reflexivity. Qed.

(* No `loop` in it; and how many instructions it has. *)
Fixpoint loopfree1 (n : node) : bool :=
  let all := fix go (b : list node) : bool :=
               match b with [] => true | x :: r => loopfree1 x && go r end in
  match n with
  | NBlock _ _ body => all body
  | NLoop _ _ _ => false
  | NIf _ _ _ thn els => all thn && all els
  | _ => true
  end.

Fixpoint loopfree (b : list node) : bool :=
  match b with [] => true | x :: r => loopfree1 x && loopfree r end.

Fixpoint wt1 (n : node) : nat :=
  let sum := fix go (b : list node) : nat :=
               match b with [] => 0%nat | x :: r => (wt1 x + go r)%nat end in
  match n with
  | NBlock _ _ body => S (sum body)
  | NLoop _ _ body => S (sum body)
  | NIf _ _ _ thn els => S (sum thn + sum els)
  | _ => 1%nat
  end.

Fixpoint wts (b : list node) : nat :=
  match b with [] => 0%nat | x :: r => (wt1 x + wts r)%nat end.

Lemma leave_fuel : forall res outer o, leave res outer o = OFuel -> o = OFuel.
Proof.
  intros res outer o H. destruct o as [s1 | [|l] s1 | s1 | |]; cbn [leave] in H; try discriminate H;
    try reflexivity; unfold leave_at in H; destruct (arity res <=? length (cstk s1))%nat; discriminate H.
Qed.

(* A run that did not stop for want of fuel is what `evals` computes. *)
Theorem run_evals : forall f b s tr o,
  loopfree b = true -> run uo bo O f b s = (tr, o) -> o <> OFuel -> evals b s = (tr, o).
Proof.
  induction f as [|f IH]; intros b s tr o Hl E Ho.
  - cbn [run] in E. injection E as <- <-. contradiction Ho. reflexivity.
  - destruct b as [|n r]; [cbn [run] in E; exact E |].
    cbn [loopfree] in Hl. apply andb_true_iff in Hl. destruct Hl as [Hn Hr].
    cbn [run] in E. cbn [evals].
    assert (H1 : forall t1 o1, node_run uo bo O (run uo bo O f) n s = (t1, o1) -> o1 <> OFuel -> eval1 n s = (t1, o1)).
    { intros t1 o1 En Ho1. destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                                          | p | p | p x np nr | p np nr wm]; try exact En.
      - rewrite eval1_block. cbn [node_run] in En.
        destruct (run uo bo O f body (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
        rewrite (IH body _ t o' Hn Eb ltac:(intros ->; apply Ho1; reflexivity)). reflexivity.
      - discriminate Hn.
      - rewrite eval1_if. cbn [node_run] in En. destruct (cstk s) as [|c st]; [exact En |].
        cbn [loopfree1] in Hn. apply andb_true_iff in Hn. destruct Hn as [Ht He].
        unfold is0. destruct (u32 c =? 0).
        + destruct (run uo bo O f els (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
          rewrite (IH els _ t o' He Eb ltac:(intros ->; apply Ho1; reflexivity)). reflexivity.
        + destruct (run uo bo O f thn (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
          rewrite (IH thn _ t o' Ht Eb ltac:(intros ->; apply Ho1; reflexivity)). reflexivity. }
    destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:En.
    destruct o1 as [s' | l s' | s' | |].
    + destruct (run uo bo O f r s') as [t2 o2] eqn:E2. injection E as <- <-.
      rewrite (H1 t1 (ONext s') eq_refl ltac:(discriminate)).
      rewrite (IH r s' t2 o2 Hr E2 Ho). reflexivity.
    + injection E as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate)). reflexivity.
    + injection E as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate)). reflexivity.
    + injection E as <- <-. rewrite (H1 t1 _ eq_refl ltac:(discriminate)). reflexivity.
    + injection E as <- <-. contradiction Ho. reflexivity.
Qed.

(* With more fuel than the tree has instructions, `run` is `evals`. *)
Theorem evals_run : forall f b s,
  loopfree b = true -> (wts b < f)%nat -> run uo bo O f b s = evals b s.
Proof.
  induction f as [|f IH]; intros b s Hl Hw; [lia |].
  destruct b as [|n r]; [reflexivity |].
  cbn [loopfree] in Hl. apply andb_true_iff in Hl. destruct Hl as [Hn Hr].
  cbn [wts] in Hw. cbn [run evals].
  assert (H1 : node_run uo bo O (run uo bo O f) n s = eval1 n s).
  { destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                   | p | p | p x np nr | p np nr wm]; try reflexivity.
    - rewrite eval1_block. cbn [node_run]. cbn [wt1] in Hw.
      change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) body)
        with (wts body) in Hw.
      rewrite (IH body _ Hn ltac:(lia)). reflexivity.
    - discriminate Hn.
    - rewrite eval1_if. cbn [node_run]. destruct (cstk s) as [|c st]; [reflexivity |].
      cbn [loopfree1] in Hn. apply andb_true_iff in Hn. destruct Hn as [Ht He]. cbn [wt1] in Hw.
      change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) thn)
        with (wts thn) in Hw.
      change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) els)
        with (wts els) in Hw.
      unfold is0. destruct (u32 c =? 0).
      + rewrite (IH els _ He ltac:(lia)). reflexivity.
      + rewrite (IH thn _ Ht ltac:(lia)). reflexivity. }
  rewrite H1. destruct (eval1 n s) as [t1 o1]. destruct o1 as [s' | l s' | s' | |]; try reflexivity.
  assert (W1 : (1 <= wt1 n)%nat) by (destruct n; cbn [wt1]; lia).
  rewrite (IH r s' Hr ltac:(lia)). reflexivity.
Qed.

End Eval.

(* 32-bit arithmetic as the reference run computes it, under names. *)
Definition add32 (a b : Z) : Z := (u32 a + u32 b) mod M32.
Definition sub32 (a b : Z) : Z := (u32 a - u32 b) mod M32.
Definition mul32 (a b : Z) : Z := (u32 a * u32 b) mod M32.
Definition shl32 (a b : Z) : Z := (u32 a * 2 ^ (u32 b mod 32)) mod M32.

(* The states that stand at the instruction at byte `q` in a trace, in order. *)
Definition calls_at (tr : trace) (q : nat) : list cst :=
  map snd (filter (fun e => Nat.eqb (fst e) q) tr).

Print Assumptions run_evals.
Print Assumptions evals_run.
