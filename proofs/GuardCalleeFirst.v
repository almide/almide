(* Almide trust spine — a call of a function that hands back its first
   operand, in the caller.

   The rules that read one function (GuardPathAdequate.v's walk, the release
   and acquire rules on it) take the value a call of another function leaves
   for an unknown one: the reference run answers every call from an oracle.
   A caller that passes a block to a function and then releases what the
   function returned is refused by them, although the function may do
   nothing but return the block it was passed (GuardReturnsFirst.v says
   that of the callee's own tree).

     `tfirst D tree`  the tree with every call of a function in `D` read as
                      a call that takes one operand less and leaves nothing:
                      the first operand stays on the stack where the result
                      would be.

     `first_same`     a run of `tree` in which each such call came with its
                      operands and was answered with the first of them IS
                      the run of `tfirst D tree`: the same states, the same
                      outcome.

   So whatever a rule says of every run of `tfirst D tree` it says of those
   runs of `tree` (`first_runs`).

   What it does NOT say. `answers` is a PREMISE about the run of the caller:
   the oracle's answer at each call of a function in `D`. Nothing here ties
   that answer to a run of the callee; GuardReturnsFirst.v is about the
   callee's own runs and the two meet only in an account of an execution
   through the calls that hands the callee's result back (GuardCompose.v's
   `exec` hands back memory alone). The premise also asks that the call came
   with its operands: a run that comes to such a call with fewer is not one
   `first_same` speaks of (no validated body has one; validation is not
   proved in this development). The reference run is this development's own
   definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate.
Import ListNotations.
Open Scope Z_scope.

Lemma skipn_nth_cons : forall (l : list Z) (n : nat) (d : Z),
  (n < length l)%nat -> skipn n l = nth n l d :: skipn (S n) l.
Proof.
  induction l as [|a l IH]; intros n d Hn; cbn [length] in Hn; [lia |].
  destruct n as [|n]; [reflexivity |].
  cbn [skipn nth]. apply IH. lia.
Qed.

Section First.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The functions that hand back their first operand. *)
Variable D : list Z.

(* A call the rewriting touches: of a function in `D`, with an operand and
   one result. *)
Definition firsts (x : Z) (np nr : nat) : bool :=
  existsb (Z.eqb x) D && Nat.eqb nr 1 && (1 <=? np)%nat.

Fixpoint tfirst1 (n : node) : node :=
  match n with
  | NCall pos x np nr => if firsts x np nr then NCall pos x (pred np) 0 else n
  | NBlock pos res body => NBlock pos res (map tfirst1 body)
  | NLoop pos res body => NLoop pos res (map tfirst1 body)
  | NIf pos res he thn els => NIf pos res he (map tfirst1 thn) (map tfirst1 els)
  | _ => n
  end.

Definition tfirst (ns : list node) : list node := map tfirst1 ns.

(* The calls it touches: the byte, and how many operands the call takes. *)
Fixpoint dcalls1 (n : node) : list (nat * nat) :=
  match n with
  | NCall pos x np nr => if firsts x np nr then [(pos, np)] else []
  | NBlock _ _ body => flat_map dcalls1 body
  | NLoop _ _ body => flat_map dcalls1 body
  | NIf _ _ _ thn els => flat_map dcalls1 thn ++ flat_map dcalls1 els
  | _ => []
  end.

Definition dcalls (ns : list node) : list (nat * nat) := flat_map dcalls1 ns.

Lemma tfirst1_block : forall pos res body, tfirst1 (NBlock pos res body) = NBlock pos res (tfirst body).
Proof. reflexivity. Qed.

Lemma tfirst1_loop : forall pos res body, tfirst1 (NLoop pos res body) = NLoop pos res (tfirst body).
Proof. reflexivity. Qed.

Lemma tfirst1_if : forall pos res he thn els,
  tfirst1 (NIf pos res he thn els) = NIf pos res he (tfirst thn) (tfirst els).
Proof. reflexivity. Qed.

Lemma tfirst1_call : forall pos x np nr,
  tfirst1 (NCall pos x np nr) = if firsts x np nr then NCall pos x (pred np) 0 else NCall pos x np nr.
Proof. reflexivity. Qed.

Lemma tfirst_cons : forall n r, tfirst (n :: r) = tfirst1 n :: tfirst r.
Proof. reflexivity. Qed.

Lemma tfirst_loop_one : forall pos res body,
  tfirst [NLoop pos res body] = [NLoop pos res (tfirst body)].
Proof. reflexivity. Qed.

Lemma dcalls_first : forall n r e, In e (dcalls1 n) -> In e (dcalls (n :: r)).
Proof. intros n r e H. unfold dcalls. cbn [flat_map]. apply in_or_app. left. exact H. Qed.

Lemma dcalls_rest : forall n r e, In e (dcalls r) -> In e (dcalls (n :: r)).
Proof. intros n r e H. unfold dcalls in *. cbn [flat_map]. apply in_or_app. right. exact H. Qed.

Lemma dcalls_one : forall n e, In e (dcalls [n]) -> In e (dcalls1 n).
Proof. intros n e H. unfold dcalls in H. cbn [flat_map] in H. rewrite app_nil_r in H. exact H. Qed.

(* The call the run is at came with its `np` operands, and the oracle's
   answer is the first of them (the deepest on the stack). *)
Definition answered (y : cst) (np : nat) : Prop :=
  (np <= length (cstk y))%nat /\ oval O (cev y) 0%nat = nth (pred np) (cstk y) 0.

Definition answers (ds : list (nat * nat)) (t : trace) : Prop :=
  forall pos np y, In (pos, np) ds -> In (pos, y) t -> answered y np.

Definition list_first (f : nat) : Prop :=
  forall ns s tr o, run uo bo O f ns s = (tr, o) -> answers (dcalls ns) tr ->
  run uo bo O f (tfirst ns) s = (tr, o).

Definition node_first (f : nat) : Prop :=
  forall n s tr o, node_run uo bo O (run uo bo O f) n s = (tr, o) -> answers (dcalls1 n) tr ->
  node_run uo bo O (run uo bo O f) (tfirst1 n) s = (tr, o).

Lemma node_first_step : forall f, list_first f -> node_first f.
Proof.
  intros f IH n s tr o E Ha.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; try exact E.
  - (* a block *)
    rewrite tfirst1_block. cbn [node_run] in E |- *.
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb.
    assert (Hb : answers (dcalls body) t).
    { injection E as <- _. intros q np y Hd Hy. apply (Ha q np y); [exact Hd | right; exact Hy]. }
    rewrite (IH body (with_stk s []) t ob Eb Hb). exact E.
  - (* a loop *)
    rewrite tfirst1_loop. cbn [node_run] in E |- *.
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb.
    assert (Hpre : exists rest0, tr = (pos, s) :: t ++ rest0).
    { destruct ob as [s1 | [|l] s1 | s1 | |]; try (injection E as <- _; exists []; rewrite app_nil_r; reflexivity).
      destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t' o'].
      injection E as <- _. exists t'. reflexivity. }
    assert (Hb : answers (dcalls body) t).
    { destruct Hpre as [rest0 ->]. intros q np y Hd Hy. apply (Ha q np y); [exact Hd |].
      right. apply in_or_app. left. exact Hy. }
    rewrite (IH body (with_stk s []) t ob Eb Hb).
    destruct ob as [s1 | [|l] s1 | s1 | |]; try exact E.
    destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t' o'] eqn:E2.
    assert (H2 : answers (dcalls [NLoop pos res body]) t').
    { injection E as <- _. intros q np y Hd Hy. apply (Ha q np y); [exact (dcalls_one _ _ Hd) |].
      right. apply in_or_app. right. exact Hy. }
    rewrite <- tfirst_loop_one.
    rewrite (IH [NLoop pos res body] (with_stk s1 (cstk s)) t' o' E2 H2). exact E.
  - (* an if *)
    rewrite tfirst1_if. cbn [node_run] in E |- *.
    destruct (cstk s) as [|c st]; [exact E |].
    match type of E with context [if ?b then _ else _] => destruct b end.
    + destruct (run uo bo O f els (with_stk s [])) as [t ob] eqn:Eb.
      assert (Hb : answers (dcalls els) t).
      { injection E as <- _. intros q np y Hd Hy. apply (Ha q np y); [| right; exact Hy].
        cbn [dcalls1]. apply in_or_app. right. exact Hd. }
      rewrite (IH els (with_stk s []) t ob Eb Hb). exact E.
    + destruct (run uo bo O f thn (with_stk s [])) as [t ob] eqn:Eb.
      assert (Hb : answers (dcalls thn) t).
      { injection E as <- _. intros q np y Hd Hy. apply (Ha q np y); [| right; exact Hy].
        cbn [dcalls1]. apply in_or_app. left. exact Hd. }
      rewrite (IH thn (with_stk s []) t ob Eb Hb). exact E.
  - (* a call *)
    rewrite tfirst1_call. cbn [dcalls1] in Ha.
    destruct (firsts fx np nr) eqn:Ef; [| exact E].
    unfold firsts in Ef. apply andb_prop in Ef. destruct Ef as [Ef Hnp].
    apply andb_prop in Ef. destruct Ef as [_ Hnr].
    apply Nat.eqb_eq in Hnr. subst nr. apply Nat.leb_le in Hnp.
    cbn [node_run] in E |- *.
    assert (Htr : tr = [(pos, s)]) by (injection E as <- _; reflexivity).
    destruct (Ha pos np s (or_introl eq_refl)) as [Hl Ea]; [rewrite Htr; left; reflexivity |].
    assert (El : (np <=? length (cstk s))%nat = true) by (apply Nat.leb_le; exact Hl).
    assert (El2 : (pred np <=? length (cstk s))%nat = true) by (apply Nat.leb_le; lia).
    rewrite El in E. rewrite El2. rewrite <- E.
    unfold results. cbn [seq map app]. rewrite Ea.
    rewrite (skipn_nth_cons (cstk s) (pred np) 0) by lia.
    replace (S (pred np)) with np by lia. reflexivity.
Qed.

Theorem first_fuel : forall f, list_first f.
Proof.
  induction f as [|f IH]; intros ns s tr o Hr Ha; [exact Hr |].
  destruct ns as [|n r]; [exact Hr |].
  rewrite tfirst_cons. cbn [run] in Hr |- *.
  destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
  assert (Hpre : exists rest0, tr = t1 ++ rest0).
  { destruct o1 as [s2 | lb s2 | s2 | |]; try (injection Hr as <- _; exists []; rewrite app_nil_r; reflexivity).
    destruct (run uo bo O f r s2) as [t2 o2]. injection Hr as <- _. exists t2. reflexivity. }
  assert (H1 : answers (dcalls1 n) t1).
  { destruct Hpre as [rest0 ->]. intros q np y Hd Hy. apply (Ha q np y); [exact (dcalls_first n r _ Hd) |].
    apply in_or_app. left. exact Hy. }
  rewrite (node_first_step f IH n s t1 o1 E1 H1).
  destruct o1 as [s2 | lb s2 | s2 | |]; try exact Hr.
  destruct (run uo bo O f r s2) as [t2 o2] eqn:E2.
  assert (H2 : answers (dcalls r) t2).
  { injection Hr as <- _. intros q np y Hd Hy. apply (Ha q np y); [exact (dcalls_rest n r _ Hd) |].
    apply in_or_app. right. exact Hy. }
  rewrite (IH r s2 t2 o2 E2 H2). exact Hr.
Qed.

End First.

(* A run of the tree in which every call of a function in `D` came with its
   operands and was answered with the first of them is the run of the
   rewritten tree. *)
Theorem first_same : forall uo bo O D fuel tree s tr o,
  run uo bo O fuel tree s = (tr, o) ->
  answers O (dcalls D tree) tr ->
  run uo bo O fuel (tfirst D tree) s = (tr, o).
Proof.
  intros uo bo O D fuel tree s tr o Hr Ha. exact (first_fuel uo bo O D fuel tree s tr o Hr Ha).
Qed.

Print Assumptions first_same.

(* What holds of every run of the rewritten tree holds of those runs of the
   tree. *)
Corollary first_runs : forall D tree (Q : (Z -> Z -> Z) -> (Z -> Z -> Z -> Z) -> orc -> nat -> cst -> trace -> outcome -> Prop),
  (forall uo bo O fuel s tr o, run uo bo O fuel (tfirst D tree) s = (tr, o) -> Q uo bo O fuel s tr o) ->
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) -> answers O (dcalls D tree) tr -> Q uo bo O fuel s tr o.
Proof.
  intros D tree Q H uo bo O fuel s tr o Hr Ha.
  exact (H uo bo O fuel s tr o (first_same uo bo O D fuel tree s tr o Hr Ha)).
Qed.

(* The rewriting keeps every instruction at its byte. *)
Section EachNode.

Variable Pn : node -> Prop.
Hypothesis Hblock : forall p res body, Forall Pn body -> Pn (NBlock p res body).
Hypothesis Hloop : forall p res body, Forall Pn body -> Pn (NLoop p res body).
Hypothesis Hif : forall p res he thn els, Forall Pn thn -> Forall Pn els -> Pn (NIf p res he thn els).
Hypothesis Hleaf : forall n,
  match n with NBlock _ _ _ | NLoop _ _ _ | NIf _ _ _ _ _ => True | _ => Pn n end.

Fixpoint each_node (n : node) : Pn n :=
  let all := fix go (b : list node) : Forall Pn b :=
               match b with
               | [] => Forall_nil Pn
               | x :: r => Forall_cons x (each_node x) (go r)
               end in
  match n with
  | NBlock p res body => Hblock p res body (all body)
  | NLoop p res body => Hloop p res body (all body)
  | NIf p res he thn els => Hif p res he thn els (all thn) (all els)
  | NPlain p i => Hleaf (NPlain p i)
  | NBr p l => Hleaf (NBr p l)
  | NBrIf p l => Hleaf (NBrIf p l)
  | NBrTable p ls d => Hleaf (NBrTable p ls d)
  | NReturn p => Hleaf (NReturn p)
  | NUnreachable p => Hleaf (NUnreachable p)
  | NCall p x np nr => Hleaf (NCall p x np nr)
  | NOther p np nr wm => Hleaf (NOther p np nr wm)
  end.

End EachNode.

Lemma tfirst_poss_all : forall D b,
  Forall (fun n => poss1 (tfirst1 D n) = poss1 n) b -> poss (tfirst D b) = poss b.
Proof.
  intros D b H. induction H as [|n r Hn _ IH]; [reflexivity |].
  rewrite tfirst_cons. unfold poss in *. cbn [flat_map]. rewrite Hn, IH. reflexivity.
Qed.

Lemma tfirst1_poss : forall D n, poss1 (tfirst1 D n) = poss1 n.
Proof.
  intros D. apply each_node.
  - intros p res body H. rewrite tfirst1_block. cbn [poss1]. f_equal. exact (tfirst_poss_all D body H).
  - intros p res body H. rewrite tfirst1_loop. cbn [poss1]. f_equal. exact (tfirst_poss_all D body H).
  - intros p res he thn els Ht He. rewrite tfirst1_if. cbn [poss1]. f_equal.
    change (flat_map poss1 (tfirst D thn)) with (poss (tfirst D thn)).
    change (flat_map poss1 (tfirst D els)) with (poss (tfirst D els)).
    rewrite (tfirst_poss_all D thn Ht), (tfirst_poss_all D els He). reflexivity.
  - intros n. destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                            | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; try exact I; try reflexivity.
    rewrite tfirst1_call. destruct (firsts D fx np nr); reflexivity.
Qed.

Theorem tfirst_poss : forall D tree, poss (tfirst D tree) = poss tree.
Proof.
  intros D tree. apply tfirst_poss_all. apply Forall_forall. intros n _. exact (tfirst1_poss D n).
Qed.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* `local.get 6 ; i32.const 8 ; call 51 ; local.set 22`, function 51 taking
   two operands and leaving one. Rewritten, the call takes one and leaves
   none. *)
Example ex_caller : tfirst [51]
  [ NPlain 0 (QGet 6); NPlain 2 (QConst 8); NCall 4 51 2 1; NPlain 6 (QSet 22) ]
  = [ NPlain 0 (QGet 6); NPlain 2 (QConst 8); NCall 4 51 1 0; NPlain 6 (QSet 22) ].
Proof. vm_compute. reflexivity. Qed.

(* A call of a function that is not in the list stays. *)
Example ex_caller_other : tfirst [51]
  [ NPlain 0 (QGet 6); NCall 2 50 1 1 ] = [ NPlain 0 (QGet 6); NCall 2 50 1 1 ].
Proof. vm_compute. reflexivity. Qed.

(* A call of a function in the list that leaves nothing stays. *)
Example ex_caller_void : tfirst [51]
  [ NPlain 0 (QGet 6); NCall 2 51 1 0 ] = [ NPlain 0 (QGet 6); NCall 2 51 1 0 ].
Proof. vm_compute. reflexivity. Qed.
