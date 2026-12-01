(* Almide trust spine — a tree that HAS a loop, run without fuel as far as
   the run keeps off the loops.

   GuardPartEval.v's `evals` computes a list's run by recursion on the list;
   its two theorems (`run_evals`, `evals_run`) are of trees with no `loop`.
   The allocator and the free routine each have one, on a path of their own
   (the walk of the large free list). `evals` reads a `loop` as a trap AT THE
   LOOP'S OWN BYTE, so what it computes shows whether it came to one:

     loops           the bytes at which a tree's `loop`s stand.
     evals_run_tame  what `evals` computes for a list, when no event of it
                     stands at a loop's byte, IS the run of the list with
                     more fuel than the list has instructions.
     loops_wild      a loop's byte is among GuardAllocRun.v's `wild` bytes
                     (so a trace that keeps off the wild bytes keeps off the
                     loops).

   With it a run of the allocator's tree, or of the free routine's, on a
   path that comes to no loop is THERE (not only described if it is there):
   `evals` is computed on that path and the theorem turns it into `run`. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval.
Import ListNotations.
Open Scope Z_scope.

Fixpoint loops1 (n : node) : list nat :=
  let all := fix go (b : list node) : list nat :=
               match b with [] => [] | x :: r => loops1 x ++ go r end in
  match n with
  | NBlock _ _ body => all body
  | NLoop p _ _ => [p]
  | NIf _ _ _ thn els => all thn ++ all els
  | _ => []
  end.

Fixpoint loops (b : list node) : list nat :=
  match b with [] => [] | x :: r => loops1 x ++ loops r end.

Lemma loops1_block : forall p res body, loops1 (NBlock p res body) = loops body.
Proof. reflexivity. Qed.

Lemma loops1_if : forall p res he thn els, loops1 (NIf p res he thn els) = loops thn ++ loops els.
Proof. reflexivity. Qed.

Section Tame.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition off_loops (b : list node) (tr : trace) : Prop := forall q y, In (q, y) tr -> ~ In q (loops b).

Theorem evals_run_tame : forall f b s tr o,
  (wts b < f)%nat -> evals uo bo O b s = (tr, o) -> off_loops b tr -> run uo bo O f b s = (tr, o).
Proof.
  induction f as [|f IH]; intros b s tr o Hw E Hno; [lia |].
  destruct b as [|n r]; [exact E |].
  cbn [wts] in Hw. cbn [run]. cbn [evals] in E.
  assert (W1 : (1 <= wt1 n)%nat) by (destruct n; cbn [wt1]; lia).
  assert (H1 : forall t1 o1, eval1 uo bo O n s = (t1, o1) ->
                 (forall q y, In (q, y) t1 -> ~ In q (loops1 n)) ->
                 node_run uo bo O (run uo bo O f) n s = (t1, o1)).
  { intros t1 o1 En Hn1.
    destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                   | p | p | p x np nr | p np nr wm]; try exact En.
    - rewrite eval1_block in En. cbn [node_run]. cbn [wt1] in Hw.
      change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) body)
        with (wts body) in Hw.
      destruct (evals uo bo O body (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
      rewrite (IH body _ t o' ltac:(lia) Eb
                 ltac:(intros q y Hq; rewrite <- loops1_block with (p := p) (res := res);
                       apply (Hn1 q y); right; exact Hq)).
      reflexivity.
    - (* a loop: `evals` stands at its byte *)
      exfalso. cbn [eval1] in En. injection En as <- _.
      apply (Hn1 p s); [left; reflexivity | cbn [loops1]; left; reflexivity].
    - rewrite eval1_if in En. cbn [node_run]. destruct (cstk s) as [|c st]; [exact En |].
      cbn [wt1] in Hw.
      change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) thn)
        with (wts thn) in Hw.
      change ((fix go (b : list node) : nat := match b with [] => 0%nat | x :: r0 => (wt1 x + go r0)%nat end) els)
        with (wts els) in Hw.
      unfold is0 in En. destruct (u32 c =? 0).
      + destruct (evals uo bo O els (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
        rewrite (IH els _ t o' ltac:(lia) Eb
                   ltac:(intros q y Hq Hl; apply (Hn1 q y); [right; exact Hq |];
                         rewrite loops1_if; apply in_or_app; right; exact Hl)).
        reflexivity.
      + destruct (evals uo bo O thn (with_stk s [])) as [t o'] eqn:Eb. injection En as <- <-.
        rewrite (IH thn _ t o' ltac:(lia) Eb
                   ltac:(intros q y Hq Hl; apply (Hn1 q y); [right; exact Hq |];
                         rewrite loops1_if; apply in_or_app; left; exact Hl)).
        reflexivity. }
  destruct (eval1 uo bo O n s) as [t1 o1] eqn:En.
  destruct o1 as [s' | l s' | s' | |].
  - destruct (evals uo bo O r s') as [t2 o2] eqn:E2. injection E as <- <-.
    rewrite (H1 t1 (ONext s') eq_refl
               ltac:(intros q y Hq Hl; apply (Hno q y); [apply in_or_app; left; exact Hq |];
                     cbn [loops]; apply in_or_app; left; exact Hl)).
    rewrite (IH r s' t2 o2 ltac:(lia) E2
               ltac:(intros q y Hq Hl; apply (Hno q y); [apply in_or_app; right; exact Hq |];
                     cbn [loops]; apply in_or_app; right; exact Hl)).
    reflexivity.
  - injection E as <- <-.
    rewrite (H1 t1 _ eq_refl ltac:(intros q y Hq Hl; apply (Hno q y); [exact Hq |];
                                  cbn [loops]; apply in_or_app; left; exact Hl)). reflexivity.
  - injection E as <- <-.
    rewrite (H1 t1 _ eq_refl ltac:(intros q y Hq Hl; apply (Hno q y); [exact Hq |];
                                  cbn [loops]; apply in_or_app; left; exact Hl)). reflexivity.
  - injection E as <- <-.
    rewrite (H1 t1 _ eq_refl ltac:(intros q y Hq Hl; apply (Hno q y); [exact Hq |];
                                  cbn [loops]; apply in_or_app; left; exact Hl)). reflexivity.
  - injection E as <- <-.
    rewrite (H1 t1 _ eq_refl ltac:(intros q y Hq Hl; apply (Hno q y); [exact Hq |];
                                  cbn [loops]; apply in_or_app; left; exact Hl)). reflexivity.
Qed.

End Tame.

Print Assumptions evals_run_tame.

(* ── a loop's byte is a wild byte ── *)

Lemma loops_wild_all : forall b,
  Forall (fun n => forall q, In q (loops1 n) -> In q (wild1 n)) b ->
  forall q, In q (loops b) -> In q (flat_map wild1 b).
Proof.
  intros b H. induction H as [|n r Hn _ IH]; intros q Hq; [destruct Hq |].
  cbn [loops] in Hq. cbn [flat_map]. apply in_app_or in Hq. apply in_or_app.
  destruct Hq as [Hq | Hq]; [left; exact (Hn q Hq) | right; exact (IH q Hq)].
Qed.

Lemma loops1_wild : forall n q, In q (loops1 n) -> In q (wild1 n).
Proof.
  apply (each_node (fun n => forall q, In q (loops1 n) -> In q (wild1 n))).
  - intros p res body H q Hq. rewrite loops1_block in Hq. cbn [wild1]. exact (loops_wild_all body H q Hq).
  - intros p res body H q Hq. cbn [loops1] in Hq. cbn [wild1]. destruct Hq as [<- | []]. left. reflexivity.
  - intros p res he thn els Ht He q Hq. rewrite loops1_if in Hq. cbn [wild1].
    apply in_app_or in Hq. apply in_or_app.
    destruct Hq as [Hq | Hq]; [left; exact (loops_wild_all thn Ht q Hq) | right; exact (loops_wild_all els He q Hq)].
  - intros n. destruct n; try exact I; intros q Hq; destruct Hq.
Qed.

Theorem loops_wild : forall b q, In q (loops b) -> In q (wild b).
Proof.
  intros b q Hq. unfold wild. apply loops_wild_all; [| exact Hq].
  apply Forall_forall. intros n _. exact (loops1_wild n).
Qed.

Print Assumptions loops_wild.
