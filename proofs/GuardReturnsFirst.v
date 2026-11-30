(* Almide trust spine — a function that hands back its first parameter.

   The callee's half of GuardCalleeFirst.v, read off the function's tree:

     `returns_first_ok`  no instruction of the tree assigns local 0; every
                         `return`, and the end of the body, comes right
                         after `local.get 0`; no branch leaves the body.

     `returns_first`     then every run of the tree that ends leaves, on top
                         of its stack, what local 0 held when the run
                         started.

   What it does NOT say. It reads the tree's shape: a function that returns
   its first parameter by another route (a copy in another local, a branch
   out of the body, a block that leaves the value) is refused, not told.
   It says what is on top of the stack when the run ends, which is the
   function's result when the function has one result (the signature is not
   read here). Whether the run ends is not said. The reference run is this
   development's own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites.
Import ListNotations.
Open Scope Z_scope.

Section Chain.

Variable A : Type.
Variable f : bool -> A -> bool.
Variable g : A -> bool.

(* `f` of every element, told whether `g` held of the one before it. *)
Fixpoint chain (pg : bool) (l : list A) : bool :=
  match l with
  | [] => true
  | m :: r => f pg m && chain (g m) r
  end.

(* `g` of the last element (`pg` for none). *)
Fixpoint last_is (pg : bool) (l : list A) : bool :=
  match l with
  | [] => pg
  | m :: r => last_is (g m) r
  end.

End Chain.

Arguments chain {A} f g pg l.
Arguments last_is {A} g pg l.

Definition is_get0 (n : node) : bool :=
  match n with
  | NPlain _ (QGet x) => x =? 0
  | _ => false
  end.

(* Under `d` enclosing blocks of the body: every `return` comes right after
   `local.get 0` (`pg`), and no branch leaves the body. *)
Fixpoint exits1 (d : nat) (pg : bool) (n : node) : bool :=
  match n with
  | NReturn _ => pg
  | NBr _ l => (l <? d)%nat
  | NBrIf _ l => (l <? d)%nat
  | NBrTable _ ls dflt => forallb (fun l => (l <? d)%nat) ls && (dflt <? d)%nat
  | NBlock _ _ body => chain (exits1 (S d)) is_get0 false body
  | NLoop _ _ body => chain (exits1 (S d)) is_get0 false body
  | NIf _ _ _ thn els => chain (exits1 (S d)) is_get0 false thn && chain (exits1 (S d)) is_get0 false els
  | _ => true
  end.

Definition exits (d : nat) (pg : bool) (ns : list node) : bool := chain (exits1 d) is_get0 pg ns.

(* The instruction assigns local 0. *)
Definition sets0 (i : plain) : bool :=
  match i with
  | QSet x => x =? 0
  | QTee x => x =? 0
  | _ => false
  end.

Definition keeps0 (ns : list node) : bool :=
  forallb (fun e => negb (sets0 (snd e))) (plains ns).

Definition returns_first_ok (tree : list node) : bool :=
  keeps0 tree && exits 0 false tree && last_is is_get0 false tree.

Lemma pstep1_keeps0 : forall uo bo i s s',
  pstep1 uo bo i s = Some s' -> sets0 i = false -> cloc s' 0 = cloc s 0.
Proof.
  intros uo bo i s s' E Hs.
  destruct i as [ | x | x | x | g | g | z | z | op | op | op off | op off | | | | ]; cbn [pstep1] in E;
    cbn [sets0] in Hs.
  all: try (injection E as <-; reflexivity).
  all: destruct (cstk s) as [|v1 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; cbn [cloc]; unfold upd_loc; rewrite Hs; reflexivity).
  all: try (injection E as <-; reflexivity).
  all: destruct st as [|v2 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; reflexivity).
  all: destruct st as [|v3 st]; [discriminate E |]; injection E as <-; reflexivity.
Qed.

Section Returns.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* What local 0 held when the run started. *)
Variable v0 : Z.

Definition holds0 (s : cst) : Prop := cloc s 0 = v0.

(* It is on top of the stack. *)
Definition top0 (s : cst) : Prop := exists rest, cstk s = v0 :: rest.

Definition good (d : nat) (o : outcome) : Prop :=
  match o with
  | ORet sf => top0 sf
  | OBr l _ => (l < d)%nat
  | _ => True
  end.

Definition list_ret (f : nat) : Prop :=
  forall d pg ns s tr o, run uo bo O f ns s = (tr, o) ->
  exits d pg ns = true ->
  (forall q i, In (q, i) (plains ns) -> sets0 i = false) ->
  holds0 s -> (pg = true -> top0 s) ->
  good d o
  /\ (forall sf, outst o sf -> holds0 sf)
  /\ (forall sf, o = ONext sf -> last_is is_get0 pg ns = true -> top0 sf).

Definition node_ret (f : nat) : Prop :=
  forall d pg n s tr o, node_run uo bo O (run uo bo O f) n s = (tr, o) ->
  exits1 d pg n = true ->
  (forall q i, In (q, i) (plains1 n) -> sets0 i = false) ->
  holds0 s -> (pg = true -> top0 s) ->
  good d o
  /\ (forall sf, outst o sf -> holds0 sf)
  /\ (forall sf, o = ONext sf -> is_get0 n = true -> top0 sf).

Lemma good_leave : forall d res outer o, good (S d) o -> good d (leave res outer o).
Proof.
  intros d res outer o H. destruct o as [s1 | [|l] s1 | s1 | |]; cbn [leave good] in *.
  - unfold leave_at. destruct (_ <=? _)%nat; exact I.
  - unfold leave_at. destruct (_ <=? _)%nat; exact I.
  - lia.
  - exact H.
  - exact I.
  - exact I.
Qed.

Lemma holds_leave : forall res outer o,
  (forall sf, outst o sf -> holds0 sf) -> forall sf, outst (leave res outer o) sf -> holds0 sf.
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

Lemma node_ret_step : forall f, list_ret f -> node_ret f.
Proof.
  intros f IH d pg n s tr o E Hx Hm Hs Hpg.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                | pos ls dflt | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E; cbn [exits1] in Hx.
  - (* not control *)
    injection E as _ <-.
    destruct (pstep1 uo bo i s) as [s1|] eqn:Ei.
    + assert (H1 : holds0 s1).
      { unfold holds0. rewrite (pstep1_keeps0 uo bo i s s1 Ei (Hm pos i (or_introl eq_refl))). exact Hs. }
      split; [exact I |]. split.
      * intros sf Ho. cbn [outst] in Ho. subst sf. exact H1.
      * intros sf Ho Hg. injection Ho as <-. cbn [is_get0] in Hg.
        destruct i as [ | x | x | x | g | g | z | z | op | op | op off | op off | | | | ]; try discriminate Hg.
        apply Z.eqb_eq in Hg. subst x. cbn [pstep1] in Ei. injection Ei as <-.
        exists (cstk s). unfold holds0 in Hs. rewrite <- Hs. reflexivity.
    + split; [exact I |]. split; [intros sf Ho; cbn [outst] in Ho; contradiction | intros sf Ho; discriminate Ho].
  - (* a block *)
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb. injection E as _ <-.
    destruct (IH (S d) false body (with_stk s []) t ob Eb Hx Hm Hs
                (fun H => False_ind _ (Bool.diff_false_true H))) as [Hg [Hh _]].
    split; [exact (good_leave d res (cstk s) ob Hg) |]. split.
    + exact (holds_leave res (cstk s) ob Hh).
    + intros sf _ Hi. discriminate Hi.
  - (* a loop *)
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb.
    destruct (IH (S d) false body (with_stk s []) t ob Eb Hx Hm Hs
                (fun H => False_ind _ (Bool.diff_false_true H))) as [Hg [Hh _]].
    assert (Hrest : good d o /\ (forall sf, outst o sf -> holds0 sf)).
    { destruct ob as [s1 | [|l] s1 | s1 | |];
        try (injection E as _ <-;
             split; [exact (good_leave d res (cstk s) _ Hg) | exact (holds_leave res (cstk s) _ Hh)]).
      destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t' o'] eqn:E2.
      injection E as _ <-.
      assert (Hx2 : exits d false [NLoop pos res body] = true).
      { unfold exits. cbn [chain exits1]. rewrite Hx. reflexivity. }
      destruct (IH d false [NLoop pos res body] (with_stk s1 (cstk s)) t' o' E2 Hx2
                  (fun q i Hi => Hm q i (plains_one _ _ Hi)) (Hh s1 eq_refl)
                  (fun H => False_ind _ (Bool.diff_false_true H))) as [Hg2 [Hh2 _]].
      split; [exact Hg2 | exact Hh2]. }
    destruct Hrest as [H1 H2]. split; [exact H1 |]. split; [exact H2 | intros sf _ Hi; discriminate Hi].
  - (* an if *)
    apply andb_prop in Hx. destruct Hx as [Hxt Hxe].
    assert (Hmt : forall q i, In (q, i) (plains thn) -> sets0 i = false).
    { intros q i Hi. apply (Hm q i). cbn [plains1]. apply in_or_app. left. exact Hi. }
    assert (Hme : forall q i, In (q, i) (plains els) -> sets0 i = false).
    { intros q i Hi. apply (Hm q i). cbn [plains1]. apply in_or_app. right. exact Hi. }
    assert (Hrest : good d o /\ (forall sf, outst o sf -> holds0 sf)).
    { destruct (cstk s) as [|c st];
        [injection E as _ <-; split; [exact I | intros sf Ho; cbn [outst] in Ho; contradiction] |].
      match type of E with context [if ?b then _ else _] => destruct b end.
      - destruct (run uo bo O f els (with_stk s [])) as [t ob] eqn:Eb. injection E as _ <-.
        destruct (IH (S d) false els (with_stk s []) t ob Eb Hxe Hme Hs
                    (fun H => False_ind _ (Bool.diff_false_true H))) as [Hg [Hh _]].
        split; [exact (good_leave d res st ob Hg) | exact (holds_leave res st ob Hh)].
      - destruct (run uo bo O f thn (with_stk s [])) as [t ob] eqn:Eb. injection E as _ <-.
        destruct (IH (S d) false thn (with_stk s []) t ob Eb Hxt Hmt Hs
                    (fun H => False_ind _ (Bool.diff_false_true H))) as [Hg [Hh _]].
        split; [exact (good_leave d res st ob Hg) | exact (holds_leave res st ob Hh)]. }
    destruct Hrest as [H1 H2]. split; [exact H1 |]. split; [exact H2 | intros sf _ Hi; discriminate Hi].
  - (* br *)
    injection E as _ <-. split; [cbn [good]; apply Nat.ltb_lt; exact Hx |].
    split; [intros sf Ho; cbn [outst] in Ho; subst sf; exact Hs | intros sf Ho; discriminate Ho].
  - (* br_if *)
    assert (Hrest : good d o /\ (forall sf, outst o sf -> holds0 sf)).
    { destruct (cstk s) as [|c st];
        [injection E as _ <-; split; [exact I | intros sf Ho; cbn [outst] in Ho; contradiction] |].
      injection E as _ <-. destruct (u32 c =? 0).
      - split; [exact I | intros sf Ho; cbn [outst] in Ho; subst sf; exact Hs].
      - split; [cbn [good]; apply Nat.ltb_lt; exact Hx | intros sf Ho; cbn [outst] in Ho; subst sf; exact Hs]. }
    destruct Hrest as [H1 H2]. split; [exact H1 |]. split; [exact H2 | intros sf _ Hi; discriminate Hi].
  - (* br_table *)
    assert (Hrest : good d o /\ (forall sf, outst o sf -> holds0 sf)).
    { destruct (cstk s) as [|c st];
        [injection E as _ <-; split; [exact I | intros sf Ho; cbn [outst] in Ho; contradiction] |].
      injection E as _ <-. split.
      - cbn [good]. apply andb_prop in Hx. destruct Hx as [Hls Hd]. rewrite forallb_forall in Hls.
        destruct (nth_in_or_default (Z.to_nat (u32 c)) ls dflt) as [Hin | ->]; apply Nat.ltb_lt;
          [exact (Hls _ Hin) | exact Hd].
      - intros sf Ho. cbn [outst] in Ho. subst sf. exact Hs. }
    destruct Hrest as [H1 H2]. split; [exact H1 |]. split; [exact H2 | intros sf _ Hi; discriminate Hi].
  - (* return *)
    injection E as _ <-. split; [cbn [good]; exact (Hpg Hx) |].
    split; [intros sf Ho; cbn [outst] in Ho; subst sf; exact Hs | intros sf Ho; discriminate Ho].
  - (* unreachable *)
    injection E as _ <-. split; [exact I |].
    split; [intros sf Ho; cbn [outst] in Ho; contradiction | intros sf Ho; discriminate Ho].
  - (* a call *)
    injection E as _ <-. destruct (_ <=? _)%nat.
    + split; [exact I |].
      split; [intros sf Ho; cbn [outst] in Ho; subst sf; exact Hs | intros sf _ Hi; discriminate Hi].
    + split; [exact I |].
      split; [intros sf Ho; cbn [outst] in Ho; contradiction | intros sf _ Hi; discriminate Hi].
  - (* another instruction *)
    injection E as _ <-. destruct (_ <=? _)%nat.
    + split; [exact I |].
      split; [intros sf Ho; cbn [outst] in Ho; subst sf; exact Hs | intros sf _ Hi; discriminate Hi].
    + split; [exact I |].
      split; [intros sf Ho; cbn [outst] in Ho; contradiction | intros sf _ Hi; discriminate Hi].
Qed.

Theorem ret_fuel : forall f, list_ret f.
Proof.
  induction f as [|f IH]; intros d pg ns s tr o Hr Hx Hm Hs Hpg; cbn [run] in Hr.
  - injection Hr as _ <-. split; [exact I |].
    split; [intros sf Ho; cbn [outst] in Ho; contradiction | intros sf Ho; discriminate Ho].
  - destruct ns as [|n r].
    + injection Hr as _ <-. split; [exact I |]. split.
      * intros sf Ho. cbn [outst] in Ho. subst sf. exact Hs.
      * intros sf Ho Hl. injection Ho as <-. cbn [last_is] in Hl. exact (Hpg Hl).
    + unfold exits in Hx. cbn [chain] in Hx. apply andb_prop in Hx. destruct Hx as [Hx1 Hxr].
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct (node_ret_step f IH d pg n s t1 o1 E1 Hx1 (fun q i Hi => Hm q i (plains_first n r _ Hi)) Hs Hpg)
        as [Hg1 [Hh1 Hn1]].
      destruct o1 as [s2 | lb s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as _ <-.
        exact (IH d (is_get0 n) r s2 t2 o2 E2 Hxr (fun q i Hi => Hm q i (plains_rest n r _ Hi))
                 (Hh1 s2 eq_refl) (fun H => Hn1 s2 eq_refl H)).
      * injection Hr as _ <-. split; [exact Hg1 |]. split; [exact Hh1 | intros sf Ho; discriminate Ho].
      * injection Hr as _ <-. split; [exact Hg1 |]. split; [exact Hh1 | intros sf Ho; discriminate Ho].
      * injection Hr as _ <-. split; [exact I |]. split; [exact Hh1 | intros sf Ho; discriminate Ho].
      * injection Hr as _ <-. split; [exact I |]. split; [exact Hh1 | intros sf Ho; discriminate Ho].
Qed.

End Returns.

(* Every run of such a tree that ends leaves, on top of its stack, what
   local 0 held when the run started. *)
Theorem returns_first : forall uo bo O fuel tree s tr o sf,
  returns_first_ok tree = true ->
  run uo bo O fuel tree s = (tr, o) ->
  outst o sf ->
  exists rest, cstk sf = cloc s 0 :: rest.
Proof.
  intros uo bo O fuel tree s tr o sf Hok Hr Ho.
  unfold returns_first_ok in Hok. apply andb_prop in Hok. destruct Hok as [Hok Hlast].
  apply andb_prop in Hok. destruct Hok as [Hkeep Hex].
  assert (Hm : forall q i, In (q, i) (plains tree) -> sets0 i = false).
  { intros q i Hi. unfold keeps0 in Hkeep. rewrite forallb_forall in Hkeep.
    specialize (Hkeep (q, i) Hi). cbn [snd] in Hkeep. apply negb_true_iff in Hkeep. exact Hkeep. }
  destruct (ret_fuel uo bo O (cloc s 0) fuel 0%nat false tree s tr o Hr Hex Hm eq_refl
              (fun H => False_ind _ (Bool.diff_false_true H))) as [Hg [_ Hn]].
  destruct o as [s1 | l s1 | s1 | |]; cbn [outst] in Ho; try contradiction; subst s1.
  - exact (Hn sf eq_refl Hlast).
  - cbn [good] in Hg. lia.
  - exact Hg.
Qed.

Print Assumptions returns_first.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* `if (local 1) { local.get 0 ; return } ; local.get 0`. *)
Definition ex_callee : list node :=
  [ NPlain 0 (QGet 1);
    NIf 2 false false [ NPlain 4 (QGet 0); NReturn 6 ] [];
    NPlain 8 (QGet 0) ].

Example ex_callee_ok : returns_first_ok ex_callee = true.
Proof. vm_compute. reflexivity. Qed.

(* The same with the early return of another local: refused. *)
Example ex_callee_other : returns_first_ok
  [ NPlain 0 (QGet 1); NIf 2 false false [ NPlain 4 (QGet 1); NReturn 6 ] []; NPlain 8 (QGet 0) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Local 0 assigned on the way: refused. *)
Example ex_callee_set : returns_first_ok
  [ NPlain 0 (QGet 1); NPlain 2 (QSet 0); NPlain 4 (QGet 0) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A branch out of the body: refused. *)
Example ex_callee_br : returns_first_ok
  [ NPlain 0 (QGet 0); NBr 2 0; NPlain 4 (QGet 0) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The body ends in another local: refused. *)
Example ex_callee_last : returns_first_ok
  [ NPlain 0 (QGet 0); NPlain 2 QDrop; NPlain 4 (QGet 1) ] = false.
Proof. vm_compute. reflexivity. Qed.
