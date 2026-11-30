(* Almide trust spine — an execution through the calls that hands back the
   callee's result and its globals, and what it makes of two premises.

   GuardCalleeFirst.v and GuardGlobalLocal.v are about one function's run
   under a PREMISE on the oracle's answers: at the calls of some functions
   the answer is the call's first operand (`answers`); at every call global
   `g` is left as the call found it (`keeps`). GuardReturnsFirst.v says of a
   callee's own runs that they leave local 0's first value on the stack.
   Nothing there joins the two.

   Here they are joined, in this file's own account of a call:

     `exec_r`  an execution of function `f`, calls nested at most `d` deep:
               a run of its tree in which every call the run comes to came
               with its operands and is
                 of a function accounted for: an execution of that function,
                   one level less deep, entered with the memory and globals
                   the call was come to and the operands in its first
                   locals, and ended in a state whose memory and globals
                   are what the caller goes on with and whose top of stack
                   is the result the caller is given; or
                 through the table: the same of a function the table holds
                   (without the operands and the result); or
                 of a function not accounted for (an import): it leaves
                   every global as it found it.

     `exec_r_answers`  in such an execution of `f`, the calls of the
                       functions in `D` -- each accounted for, with a tree
                       `returns_first_ok` accepts -- are answered with their
                       first operand: `answers` holds, and so the execution
                       is a run of `tfirst D tree` (`first_exec_run`).

     `exec_r_quiet`    when every function accounted for is listed in `reb`
                       or has a tree that assigns `g` nowhere and calls no
                       listed function (`quiet_tree`), an execution of a
                       function that is not listed leaves global `g` as it
                       found it, in every state and at its end.

     `exec_r_keeps`    so in an execution of any function whose own calls
                       are of no listed function (`no_rebind_call`), every
                       call leaves `g` as it found it: `keeps` holds, and
                       the execution goes as the run of `tglob g L tree`
                       (`global_exec_run`).

   What it does NOT say. `exec_r` is this file's own account of a call, not
   a semantics of the module: that a module's execution is one is not
   proved. An execution in which a call does not return, or comes to a call
   with fewer operands than the call takes, is not one. That an import
   leaves the module's globals is a clause of the account, not a theorem.
   `trees` and `tbl` are whatever they are given as: that they are a
   module's functions and what its element segments hold is not said here.
   The reference run is this development's own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE CALLS OF A TREE ═══════════════════════════════════════════════ *)

(* The byte, the function called (a negative number for a call through the
   table), how many operands the call takes and how many values it leaves. *)
Fixpoint calls1 (n : node) : list (nat * Z * nat * nat) :=
  match n with
  | NCall p x np nr => [(p, x, np, nr)]
  | NBlock _ _ body => flat_map calls1 body
  | NLoop _ _ body => flat_map calls1 body
  | NIf _ _ _ thn els => flat_map calls1 thn ++ flat_map calls1 els
  | _ => []
  end.

Definition calls (ns : list node) : list (nat * Z * nat * nat) := flat_map calls1 ns.

Lemma dcalls_calls_all : forall D b,
  Forall (fun n => forall pos np, In (pos, np) (dcalls1 D n) ->
                   exists x, In (pos, x, np, 1%nat) (calls1 n) /\ In x D /\ (1 <= np)%nat) b ->
  forall pos np, In (pos, np) (flat_map (dcalls1 D) b) ->
  exists x, In (pos, x, np, 1%nat) (flat_map calls1 b) /\ In x D /\ (1 <= np)%nat.
Proof.
  intros D b H. induction H as [|n r Hn _ IH]; intros pos np Hin; cbn [flat_map] in *; [contradiction |].
  apply in_app_or in Hin. destruct Hin as [Hin | Hin].
  - destruct (Hn pos np Hin) as (x & Hx & HD & Hnp). exists x.
    split; [apply in_or_app; left; exact Hx | split; assumption].
  - destruct (IH pos np Hin) as (x & Hx & HD & Hnp). exists x.
    split; [apply in_or_app; right; exact Hx | split; assumption].
Qed.

Lemma dcalls1_calls : forall D n pos np,
  In (pos, np) (dcalls1 D n) -> exists x, In (pos, x, np, 1%nat) (calls1 n) /\ In x D /\ (1 <= np)%nat.
Proof.
  intros D.
  apply (each_node (fun n => forall pos np, In (pos, np) (dcalls1 D n) ->
                             exists x, In (pos, x, np, 1%nat) (calls1 n) /\ In x D /\ (1 <= np)%nat)).
  - intros p res body H pos np Hin. cbn [dcalls1 calls1] in *. exact (dcalls_calls_all D body H pos np Hin).
  - intros p res body H pos np Hin. cbn [dcalls1 calls1] in *. exact (dcalls_calls_all D body H pos np Hin).
  - intros p res he thn els Ht He pos np Hin. cbn [dcalls1 calls1] in *.
    apply in_app_or in Hin. destruct Hin as [Hin | Hin].
    + destruct (dcalls_calls_all D thn Ht pos np Hin) as (x & Hx & HD & Hnp). exists x.
      split; [apply in_or_app; left; exact Hx | split; assumption].
    + destruct (dcalls_calls_all D els He pos np Hin) as (x & Hx & HD & Hnp). exists x.
      split; [apply in_or_app; right; exact Hx | split; assumption].
  - intros n. destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                            | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; try exact I;
      try (intros pos0 np0 Hin; cbn [dcalls1] in Hin; contradiction).
    intros pos0 np0 Hin. cbn [dcalls1] in Hin. destruct (firsts D fx np nr) eqn:Ef; [| contradiction].
    destruct Hin as [Hin | []]. injection Hin as <- <-.
    unfold firsts in Ef. apply andb_prop in Ef. destruct Ef as [Ef Hnp].
    apply andb_prop in Ef. destruct Ef as [HD Hnr].
    apply Nat.eqb_eq in Hnr. subst nr. apply Nat.leb_le in Hnp.
    apply existsb_exists in HD. destruct HD as (x0 & Hx0 & He). apply Z.eqb_eq in He. subst x0.
    exists fx. split; [left; reflexivity | split; assumption].
Qed.

Lemma dcalls_calls : forall D tree pos np,
  In (pos, np) (dcalls D tree) -> exists x, In (pos, x, np, 1%nat) (calls tree) /\ In x D /\ (1 <= np)%nat.
Proof.
  intros D tree. apply dcalls_calls_all. apply Forall_forall. intros n _. exact (dcalls1_calls D n).
Qed.

Lemma cposs_calls_all : forall b,
  Forall (fun n => forall q, In q (cposs1 n) -> exists x np nr, In (q, x, np, nr) (calls1 n)) b ->
  forall q, In q (flat_map cposs1 b) -> exists x np nr, In (q, x, np, nr) (flat_map calls1 b).
Proof.
  intros b H. induction H as [|n r Hn _ IH]; intros q Hin; cbn [flat_map] in *; [contradiction |].
  apply in_app_or in Hin. destruct Hin as [Hin | Hin].
  - destruct (Hn q Hin) as (x & np & nr & Hx). exists x, np, nr. apply in_or_app. left. exact Hx.
  - destruct (IH q Hin) as (x & np & nr & Hx). exists x, np, nr. apply in_or_app. right. exact Hx.
Qed.

Lemma cposs1_calls : forall n q, In q (cposs1 n) -> exists x np nr, In (q, x, np, nr) (calls1 n).
Proof.
  apply (each_node (fun n => forall q, In q (cposs1 n) -> exists x np nr, In (q, x, np, nr) (calls1 n))).
  - intros p res body H q Hin. cbn [cposs1 calls1] in *. exact (cposs_calls_all body H q Hin).
  - intros p res body H q Hin. cbn [cposs1 calls1] in *. exact (cposs_calls_all body H q Hin).
  - intros p res he thn els Ht He q Hin. cbn [cposs1 calls1] in *.
    apply in_app_or in Hin. destruct Hin as [Hin | Hin].
    + destruct (cposs_calls_all thn Ht q Hin) as (x & np & nr & Hx). exists x, np, nr. apply in_or_app. left. exact Hx.
    + destruct (cposs_calls_all els He q Hin) as (x & np & nr & Hx). exists x, np, nr. apply in_or_app. right. exact Hx.
  - intros n. destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                            | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; try exact I;
      try (intros q Hin; cbn [cposs1] in Hin; contradiction).
    intros q Hin. cbn [cposs1] in Hin. destruct Hin as [<- | []].
    exists fx, np, nr. left. reflexivity.
Qed.

Lemma cposs_calls : forall tree q, In q (cposs tree) -> exists x np nr, In (q, x, np, nr) (calls tree).
Proof.
  intros tree. apply cposs_calls_all. apply Forall_forall. intros n _. exact (cposs1_calls n).
Qed.

(* ══ A GLOBAL NO INSTRUCTION ASSIGNS AND NO CALL CHANGES ═══════════════ *)

Definition gsets (g : Z) (i : plain) : bool :=
  match i with
  | QGSet h => h =? g
  | _ => false
  end.

Lemma pstep1_glo : forall uo bo g i s s',
  pstep1 uo bo i s = Some s' -> gsets g i = false -> cglo s' g = cglo s g.
Proof.
  intros uo bo g i s s' E Hs.
  destruct i as [ | x | x | x | h | h | z | z | op | op | op off | op off | | | | ]; cbn [pstep1] in E;
    cbn [gsets] in Hs.
  all: try (injection E as <-; reflexivity).
  all: destruct (cstk s) as [|v1 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; cbn [cglo]; unfold upd_loc; rewrite Hs; reflexivity).
  all: try (injection E as <-; reflexivity).
  all: destruct st as [|v2 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; reflexivity).
  all: destruct st as [|v3 st]; [discriminate E |]; injection E as <-; reflexivity.
Qed.

Section GKept.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.
Variable g : Z.
Variable v0 : Z.

Definition gholds (y : cst) : Prop := cglo y g = v0.

Definition list_gk (f : nat) : Prop :=
  forall ns s t o, run uo bo O f ns s = (t, o) -> gholds s ->
  (forall q i, In (q, i) (plains ns) -> gsets g i = false) ->
  keeps O g (cposs ns) t ->
  (forall q y, In (q, y) t -> gholds y) /\ (forall s', outst o s' -> gholds s').

Definition node_gk (f : nat) : Prop :=
  forall n s t o, node_run uo bo O (run uo bo O f) n s = (t, o) -> gholds s ->
  (forall q i, In (q, i) (plains1 n) -> gsets g i = false) ->
  keeps O g (cposs1 n) t ->
  (forall q y, In (q, y) t -> gholds y) /\ (forall s', outst o s' -> gholds s').

Lemma gholds_leave : forall res outer o,
  (forall sf, outst o sf -> gholds sf) -> forall sf, outst (leave res outer o) sf -> gholds sf.
Proof.
  intros res outer o H sf Ho.
  destruct o as [s1 | [|l] s1 | s1 | |]; cbn [leave] in Ho.
  - unfold leave_at in Ho. destruct (_ <=? _)%nat; cbn [outst] in Ho; [| contradiction].
    subst sf. exact (H s1 eq_refl).
  - unfold leave_at in Ho. destruct (_ <=? _)%nat; cbn [outst] in Ho; [| contradiction].
    subst sf. exact (H s1 eq_refl).
  - cbn [outst] in Ho. subst sf. exact (H s1 eq_refl).
  - cbn [outst] in Ho. subst sf. exact (H s1 eq_refl).
  - cbn [outst] in Ho. contradiction.
  - cbn [outst] in Ho. contradiction.
Qed.

Lemma node_gk_step : forall f, list_gk f -> node_gk f.
Proof.
  intros f IH n s tr o E Hs Hm Hc.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E.
  - (* not control *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (pstep1 uo bo i s) as [s1|] eqn:Ei; cbn [outst] in Ho; [| contradiction].
      subst s1. unfold gholds. rewrite (pstep1_glo uo bo g i s s' Ei (Hm pos i (or_introl eq_refl))). exact Hs.
  - (* a block *)
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb. injection E as <- <-.
    destruct (IH body (with_stk s []) t ob Eb Hs Hm (fun q y Hq Hy => Hc q y Hq (or_intror Hy))) as [Ht Ho].
    split.
    + intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (Ht q y Hy)].
    + exact (gholds_leave res (cstk s) ob Ho).
  - (* a loop *)
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb.
    assert (Hpre : exists rest0, tr = (pos, s) :: t ++ rest0).
    { destruct ob as [s1 | [|l] s1 | s1 | |]; try (injection E as <- _; exists []; rewrite app_nil_r; reflexivity).
      destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2].
      injection E as <- _. exists t2. reflexivity. }
    assert (Hcb : keeps O g (cposs body) t).
    { destruct Hpre as [rest0 ->]. intros q y Hq Hy. apply (Hc q y Hq). right. apply in_or_app. left. exact Hy. }
    destruct (IH body (with_stk s []) t ob Eb Hs Hm Hcb) as [Ht Ho].
    destruct ob as [s1 | [|l] s1 | s1 | |].
    2: { destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2] eqn:E2.
         injection E as <- <-.
         assert (Hc2 : keeps O g (cposs [NLoop pos res body]) t2).
         { intros q y Hq Hy. apply (Hc q y (cposs_one _ _ Hq)). right. apply in_or_app. right. exact Hy. }
         destruct (IH [NLoop pos res body] (with_stk s1 (cstk s)) t2 o2 E2 (Ho s1 eq_refl)
                     (fun q i Hi => Hm q i (plains_one _ _ Hi)) Hc2) as [Ht2 Ho2].
         split; [| exact Ho2].
         intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs |].
         apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (Ht q y Hy) | exact (Ht2 q y Hy)]. }
    all: injection E as <- <-;
      (split; [intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (Ht q y Hy)]
              | exact (gholds_leave res (cstk s) _ Ho)]).
  - (* an if *)
    destruct (cstk s) as [|c st] eqn:Ek.
    + injection E as <- <-.
      split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs | intros s' Ho; cbn [outst] in Ho; contradiction].
    + destruct (u32 c =? 0).
      * destruct (run uo bo O f els (with_stk s [])) as [t ob] eqn:Eb. injection E as <- <-.
        destruct (IH els (with_stk s []) t ob Eb Hs
                    (fun q i Hi => Hm q i (in_or_app _ _ _ (or_intror Hi)))
                    (fun q y Hq Hy => Hc q y (in_or_app _ _ _ (or_intror Hq)) (or_intror Hy))) as [Ht Ho].
        split; [intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (Ht q y Hy)]
               | exact (gholds_leave res st ob Ho)].
      * destruct (run uo bo O f thn (with_stk s [])) as [t ob] eqn:Eb. injection E as <- <-.
        destruct (IH thn (with_stk s []) t ob Eb Hs
                    (fun q i Hi => Hm q i (in_or_app _ _ _ (or_introl Hi)))
                    (fun q y Hq Hy => Hc q y (in_or_app _ _ _ (or_introl Hq)) (or_intror Hy))) as [Ht Ho].
        split; [intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (Ht q y Hy)]
               | exact (gholds_leave res st ob Ho)].
  - (* br *)
    injection E as <- <-.
    split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs | intros s' Ho; cbn [outst] in Ho; subst s'; exact Hs].
  - (* br_if *)
    destruct (cstk s) as [|c st] eqn:Ek.
    + injection E as <- <-.
      split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs | intros s' Ho; cbn [outst] in Ho; contradiction].
    + injection E as <- <-. split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs |].
      intros s' Ho. destruct (u32 c =? 0); cbn [outst] in Ho; subst s'; exact Hs.
  - (* br_table *)
    destruct (cstk s) as [|c st] eqn:Ek.
    + injection E as <- <-.
      split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs | intros s' Ho; cbn [outst] in Ho; contradiction].
    + injection E as <- <-. split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs |].
      intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* return *)
    injection E as <- <-.
    split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs | intros s' Ho; cbn [outst] in Ho; subst s'; exact Hs].
  - (* unreachable *)
    injection E as <- <-.
    split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs | intros s' Ho; cbn [outst] in Ho; contradiction].
  - (* a call *)
    assert (Hk : oglo O (cev s) g = cglo s g).
    { apply (Hc pos s); [left; reflexivity |]. injection E as <- _. left. reflexivity. }
    injection E as <- <-. split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs |].
    intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
    subst s'. unfold gholds. cbn [cglo]. rewrite Hk. exact Hs.
  - (* another instruction *)
    injection E as <- <-. split; [intros q y [Eq | []]; injection Eq as _ <-; exact Hs |].
    intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
    subst s'. exact Hs.
Qed.

Theorem gk_fuel : forall f, list_gk f.
Proof.
  induction f as [|f IH]; intros ns s t o Hr Hs Hm Hc; cbn [run] in Hr.
  - injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; contradiction].
  - destruct ns as [|n r].
    + injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; subst s'; exact Hs].
    + destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      assert (Hpre : exists rest0, t = t1 ++ rest0).
      { destruct o1 as [s2 | lb s2 | s2 | |]; try (injection Hr as <- _; exists []; rewrite app_nil_r; reflexivity).
        destruct (run uo bo O f r s2) as [t2 o2]. injection Hr as <- _. exists t2. reflexivity. }
      assert (Hc1 : keeps O g (cposs1 n) t1).
      { destruct Hpre as [rest0 ->]. intros q y Hq Hy. apply (Hc q y (cposs_first n r q Hq)).
        apply in_or_app. left. exact Hy. }
      destruct (node_gk_step f IH n s t1 o1 E1 Hs (fun q i Hi => Hm q i (plains_first n r _ Hi)) Hc1) as [He1 Ho1].
      destruct o1 as [s2 | lb s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as <- <-.
        assert (Hc2 : keeps O g (cposs r) t2).
        { intros q y Hq Hy. apply (Hc q y (cposs_rest n r q Hq)). apply in_or_app. right. exact Hy. }
        destruct (IH r s2 t2 o2 E2 (Ho1 s2 eq_refl) (fun q i Hi => Hm q i (plains_rest n r _ Hi)) Hc2) as [He2 Ho2].
        split; [| exact Ho2].
        intros q y Hy. apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (He1 q y Hy) | exact (He2 q y Hy)].
      * injection Hr as <- <-. split; [exact He1 | exact Ho1].
      * injection Hr as <- <-. split; [exact He1 | exact Ho1].
      * injection Hr as <- <-. split; [exact He1 | exact Ho1].
      * injection Hr as <- <-. split; [exact He1 | exact Ho1].
Qed.

End GKept.

(* No instruction of the tree assigns global `g`. *)
Definition no_gset (g : Z) (tree : list node) : bool :=
  forallb (fun e => negb (gsets g (snd e))) (plains tree).

(* A run of a tree that assigns `g` nowhere, in which every call left `g` as
   it found it, holds `g` as it was in every state and at its end. *)
Theorem run_keeps_global : forall uo bo O g fuel tree s tr o,
  run uo bo O fuel tree s = (tr, o) ->
  no_gset g tree = true ->
  keeps O g (cposs tree) tr ->
  (forall q y, In (q, y) tr -> cglo y g = cglo s g) /\ (forall s', outst o s' -> cglo s' g = cglo s g).
Proof.
  intros uo bo O g fuel tree s tr o Hr Hn Hc.
  apply (gk_fuel uo bo O g (cglo s g) fuel tree s tr o Hr eq_refl); [| exact Hc].
  intros q i Hi. unfold no_gset in Hn. rewrite forallb_forall in Hn.
  specialize (Hn (q, i) Hi). cbn [snd] in Hn. apply negb_true_iff in Hn. exact Hn.
Qed.

(* ══ THROUGH THE CALLS ═════════════════════════════════════════════════ *)

Section ExecR.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

(* The functions accounted for, each with its tree; the functions the
   element segments hold. *)
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* The callee is entered with the memory and the globals the call was come
   to, and the call's operands in its first locals. *)
Definition entered (np : nat) (y s' : cst) : Prop :=
  cmem s' = cmem y /\ cglo s' = cglo y
  /\ forall i, (i < np)%nat -> cloc s' (Z.of_nat i) = nth (np - 1 - i) (cstk y) 0.

(* The caller goes on with the memory and the globals the callee ended in,
   and the result is the top of the callee's stack. *)
Definition handed_back (Or : orc) (nr : nat) (y sf : cst) : Prop :=
  omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf
  /\ (nr = 1%nat -> exists rest, cstk sf = oval Or (cev y) 0%nat :: rest).

Fixpoint exec_r (d : nat) (f : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome) : Prop :=
  match d with
  | 0%nat => False
  | S d' =>
      exists tree,
        trees f = Some tree
        /\ run uo bo Or fuel tree s = (tr, o)
        /\ forall q x np nr y, In (q, x, np, nr) (calls tree) -> In (q, y) tr ->
             (np <= length (cstk y))%nat
             /\ ((0 <= x
                  /\ exists O' fuel' s' tr' o' sf,
                       exec_r d' x O' fuel' s' tr' o'
                       /\ entered np y s' /\ outst o' sf /\ handed_back Or nr y sf)
                 \/ (x < 0
                     /\ exists t O' fuel' s' tr' o' sf,
                          In t tbl /\ exec_r d' t O' fuel' s' tr' o'
                          /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                          /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
                 \/ (0 <= x /\ trees x = None /\ oglo Or (cev y) = cglo y))
  end.

(* ── the calls of the functions that hand back their first parameter ── *)

Theorem exec_r_answers : forall D d f Or fuel s tr o tree,
  exec_r d f Or fuel s tr o ->
  trees f = Some tree ->
  (forall x, In x D -> 0 <= x /\ exists t, trees x = Some t /\ returns_first_ok t = true) ->
  answers Or (dcalls D tree) tr.
Proof.
  intros D d f Or fuel s tr o tree H Ht HD.
  destruct d as [|d]; [contradiction |]. cbn [exec_r] in H.
  destruct H as (tree0 & Ht0 & Hr & Hcalls). rewrite Ht in Ht0. injection Ht0 as <-.
  intros pos np y Hd Hy.
  destruct (dcalls_calls D tree pos np Hd) as (x & Hin & HxD & Hnp).
  destruct (Hcalls pos x np 1%nat y Hin Hy) as [Hlen Hcase].
  split; [exact Hlen |].
  destruct (HD x HxD) as (Hx0 & t & Htx & Hok).
  destruct Hcase as [(_ & O' & fuel' & s' & tr' & o' & sf & Hex & (_ & _ & Hp) & Hout & (_ & _ & Hres))
                    | [(Hneg & _) | (_ & Hnone & _)]].
  - destruct (Hres eq_refl) as [rest Hsf].
    destruct d as [|d']; [contradiction |]. cbn [exec_r] in Hex.
    destruct Hex as (tx & Htx' & Hrx & _). rewrite Htx in Htx'. injection Htx' as <-.
    destruct (returns_first uo bo O' fuel' t s' tr' o' sf Hok Hrx Hout) as [rest' Hsf'].
    rewrite Hsf in Hsf'. injection Hsf' as Hv _.
    rewrite Hv. change 0 with (Z.of_nat 0). rewrite (Hp 0%nat ltac:(lia)).
    replace (np - 1 - 0)%nat with (pred np) by lia. reflexivity.
  - lia.
  - rewrite Htx in Hnone. discriminate Hnone.
Qed.

(* Such an execution is a run of the tree with those calls rewritten. *)
Corollary first_exec_run : forall D d f Or fuel s tr o tree,
  exec_r d f Or fuel s tr o ->
  trees f = Some tree ->
  (forall x, In x D -> 0 <= x /\ exists t, trees x = Some t /\ returns_first_ok t = true) ->
  run uo bo Or fuel (tfirst D tree) s = (tr, o).
Proof.
  intros D d f Or fuel s tr o tree H Ht HD.
  pose proof (exec_r_answers D d f Or fuel s tr o tree H Ht HD) as Ha.
  destruct d as [|d]; [contradiction |]. cbn [exec_r] in H.
  destruct H as (tree0 & Ht0 & Hr & _). rewrite Ht in Ht0. injection Ht0 as <-.
  exact (first_same uo bo Or D fuel tree s tr o Hr Ha).
Qed.

(* ── a global only the listed functions assign ── *)

Variable g : Z.
Variable reb : list Z.
Variable ind : bool.

(* A call that is not one that may assign `g`: of a function that is not
   listed; through the table, when the table holds no listed function. *)
Definition call_quiet (c : nat * Z * nat * nat) : bool :=
  let '(_, x, _, _) := c in
  if x <? 0 then negb ind else negb (existsb (Z.eqb x) reb).

Definition no_rebind_call (tree : list node) : bool := forallb call_quiet (calls tree).

Definition quiet_tree (tree : list node) : bool := no_gset g tree && no_rebind_call tree.

(* Every function accounted for is listed or quiet, and the table holds a
   listed function only when `ind` says so. *)
Hypothesis Hclosed : forall x t, trees x = Some t -> In x reb \/ quiet_tree t = true.
Hypothesis Htbl : ind = false -> forall t, In t tbl -> ~ In t reb.

Lemma not_listed : forall x, existsb (Z.eqb x) reb = false -> ~ In x reb.
Proof.
  intros x H Hin. assert (E : existsb (Z.eqb x) reb = true).
  { apply existsb_exists. exists x. split; [exact Hin | apply Z.eqb_refl]. }
  rewrite E in H. discriminate H.
Qed.

(* When executions one level less deep of functions that are not listed
   leave `g`, the calls of a tree none of whose calls may assign `g` do. *)
Lemma calls_keep : forall d,
  (forall f Or fuel s tr o, exec_r d f Or fuel s tr o -> ~ In f reb ->
     forall sf, outst o sf -> cglo sf g = cglo s g) ->
  forall f Or fuel s tr o tree,
    exec_r (S d) f Or fuel s tr o -> trees f = Some tree -> no_rebind_call tree = true ->
    keeps Or g (cposs tree) tr.
Proof.
  intros d IH f Or fuel s tr o tree H Ht Hq. cbn [exec_r] in H.
  destruct H as (tree0 & Ht0 & Hr & Hcalls). rewrite Ht in Ht0. injection Ht0 as <-.
  intros q y Hin Hy.
  destruct (cposs_calls tree q Hin) as (x & np & nr & Hc).
  unfold no_rebind_call in Hq. rewrite forallb_forall in Hq. specialize (Hq _ Hc). cbn [call_quiet] in Hq.
  destruct (Hcalls q x np nr y Hc Hy) as [_ Hcase].
  destruct Hcase as [(Hx0 & O' & fuel' & s' & tr' & o' & sf & Hex & (_ & Hg & _) & Hout & (_ & Hgb & _))
                    | [(Hneg & t & O' & fuel' & s' & tr' & o' & sf & Htin & Hex & _ & Hg & Hout & _ & Hgb)
                      | (_ & _ & Hsame)]].
  - assert (E : (x <? 0) = false) by (apply Z.ltb_ge; exact Hx0). rewrite E in Hq.
    apply negb_true_iff in Hq.
    rewrite Hgb, (IH x O' fuel' s' tr' o' Hex (not_listed x Hq) sf Hout), Hg. reflexivity.
  - assert (E : (x <? 0) = true) by (apply Z.ltb_lt; exact Hneg). rewrite E in Hq.
    apply negb_true_iff in Hq.
    rewrite Hgb, (IH t O' fuel' s' tr' o' Hex (Htbl Hq t Htin) sf Hout), Hg. reflexivity.
  - rewrite Hsame. reflexivity.
Qed.

(* An execution of a function that is not listed leaves `g` as it found it. *)
Theorem exec_r_quiet : forall d f Or fuel s tr o,
  exec_r d f Or fuel s tr o -> ~ In f reb ->
  (forall q y, In (q, y) tr -> cglo y g = cglo s g) /\ (forall sf, outst o sf -> cglo sf g = cglo s g).
Proof.
  induction d as [|d IH]; intros f Or fuel s tr o H Hnot; [contradiction |].
  pose proof H as H'. cbn [exec_r] in H. destruct H as (tree & Ht & Hr & _).
  destruct (Hclosed f tree Ht) as [Hl | Hq]; [contradiction |].
  unfold quiet_tree in Hq. apply andb_prop in Hq. destruct Hq as [Hng Hnr].
  apply (run_keeps_global uo bo Or g fuel tree s tr o Hr Hng).
  apply (calls_keep d (fun f0 Or0 fuel0 s0 tr0 o0 He Hn => proj2 (IH f0 Or0 fuel0 s0 tr0 o0 He Hn))
           f Or fuel s tr o tree H' Ht Hnr).
Qed.

(* In an execution of a function none of whose own calls may assign `g`
   (the function itself may), every call leaves `g` as it found it. *)
Theorem exec_r_keeps : forall d f Or fuel s tr o tree,
  exec_r d f Or fuel s tr o -> trees f = Some tree -> no_rebind_call tree = true ->
  keeps Or g (cposs tree) tr.
Proof.
  intros d f Or fuel s tr o tree H Ht Hq.
  destruct d as [|d]; [contradiction |].
  exact (calls_keep d (fun f0 Or0 fuel0 s0 tr0 o0 He Hn => proj2 (exec_r_quiet d f0 Or0 fuel0 s0 tr0 o0 He Hn))
           f Or fuel s tr o tree H Ht Hq).
Qed.

(* Such an execution goes as the run of the tree with `g` read as a local no
   instruction of it names. *)
Corollary global_exec_run : forall L d f Or fuel s tr o tree,
  exec_r d f Or fuel s tr o -> trees f = Some tree -> no_rebind_call tree = true ->
  fresh L tree = true ->
  exists tr' o',
    run uo bo Or fuel (tglob g L tree) (with_local g L s) = (tr', o') /\ trel g L tr tr' /\ orel g L o o'.
Proof.
  intros L d f Or fuel s tr o tree H Ht Hq Hf.
  pose proof (exec_r_keeps d f Or fuel s tr o tree H Ht Hq) as Hk.
  destruct d as [|d]; [contradiction |]. cbn [exec_r] in H.
  destruct H as (tree0 & Ht0 & Hr & _). rewrite Ht in Ht0. injection Ht0 as <-.
  exact (global_local_run uo bo Or g L fuel tree s (with_local g L s) tr o Hr (rel_with_local g L s) Hf Hk).
Qed.

End ExecR.

Print Assumptions exec_r_answers.
Print Assumptions first_exec_run.
Print Assumptions exec_r_quiet.
Print Assumptions exec_r_keeps.
Print Assumptions global_exec_run.
