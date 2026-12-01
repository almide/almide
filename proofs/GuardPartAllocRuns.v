(* Almide trust spine — the allocator takes a block from the frontier: THERE
   IS such a run, and what it ends in.

   GuardAllocRun.v says where a run of the allocator's tree writes IF it
   comes to no call, no growing of memory and no loop. That there is such a
   run was not said. Here the path that takes a block of a size class from
   the heap's frontier is followed forwards, from a state given by what the
   tree tests:

     al_over n            the size asked, rounded up, wrapped past 32 bits
                          (the first exit);
     al_classed uo sz     the rounded size has a class (under 13);
     al_head uo mem sz    the head of that class's free list, in memory;
     al_wrap uo p sz      the frontier `p` and the class's block wrap past 32
                          bits (the second exit);
     al_short uo msz p sz the block's end lies past memory of `msz` pages.

     alloc_bump_evals     when the size does not wrap, has a class, the
                          class's list is EMPTY, the block does not wrap and
                          memory's size -- as the run is told it -- reaches
                          the block's end: GuardPartEval.v's `evals` of
                          `alloc_tree` ends, at the tree's end, with the
                          frontier on the stack, the three words of the
                          header written there (count 1, the length asked,
                          the capacity the class's block less twelve), the
                          frontier's global the block's end, one answer taken
                          (the size of memory) -- and every instruction it
                          stood at is one of the tree's own below byte 477,
                          not the loop's (151), not the growing of memory's
                          (428).
     alloc_bump_runs      so with more fuel than the tree has instructions
                          the RUN of the tree is that (GuardPartEvalTame.v),
                          and it comes to none of the tree's wild bytes when
                          the exits' own lie at 477 or above.
     alloc_shape_bump     of a module's function `alloc_shape` answers `true`
                          for: its own tree has such a run.

   NOT SAID: the path that takes a block off a class's list (the list not
   empty), the large list's, the growing of memory's; that the frontier is
   where no live block lies (the heap's invariant); that memory is in fact as
   large as the run is told. `i32.clz` is whatever the reference run is given
   for it: the class is written with it. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartEvalTame GuardPartAllocTree.
Import ListNotations.
Open Scope Z_scope.

(* ── what the tree tests, and what it writes ── *)

Definition al_round (n : Z) : Z := Z.land (u32 (add32 n 15)) (u32 4294967292).
Definition al_over (n : Z) : bool := u32 (al_round n) <? u32 n.
Definition al_tiny (n : Z) : bool := u32 (al_round n) <? u32 16.
Definition al_sz (n : Z) : Z := if al_tiny n then 16 else al_round n.

Definition al_cls (uo : Z -> Z -> Z) (sz : Z) : Z := sub32 28 (uo 103 (sub32 sz 1)).
Definition al_classed (uo : Z -> Z -> Z) (sz : Z) : bool := u32 (al_cls uo sz) <? u32 13.
Definition al_slot (uo : Z -> Z -> Z) (sz : Z) : Z := add32 (shl32 (al_cls uo sz) 2) 48.
Definition al_head (uo : Z -> Z -> Z) (m : Z -> Z) (sz : Z) : Z := mle m 4 (u32 (al_slot uo sz) + 0).
Definition al_blk (uo : Z -> Z -> Z) (sz : Z) : Z := shl32 16 (al_cls uo sz).
Definition al_big (uo : Z -> Z -> Z) (sz : Z) : bool := u32 65536 <? u32 (al_blk uo sz).
Definition al_end (uo : Z -> Z -> Z) (p sz : Z) : Z := add32 p (al_blk uo sz).
Definition al_wrap (uo : Z -> Z -> Z) (p sz : Z) : bool := u32 (al_end uo p sz) <? u32 p.
Definition al_short (uo : Z -> Z -> Z) (msz p sz : Z) : bool := u32 (shl32 msz 16) <? u32 (al_end uo p sz).

(* The header: count 1, the length asked, the capacity. *)
Definition al_mem (uo : Z -> Z -> Z) (m : Z -> Z) (p n sz : Z) : Z -> Z :=
  mstore (mstore (mstore m 4 (u32 p + 0) 1) 4 (u32 p + 4) n) 4 (u32 p + 8) (sub32 (al_blk uo sz) 12).

(* A class's block is at most 65536 bytes. *)
Lemma classed_small : forall uo sz, al_classed uo sz = true -> al_big uo sz = false.
Proof.
  intros uo sz H. unfold al_classed in H. apply Z.ltb_lt in H. change (u32 13) with 13 in H.
  unfold al_big, al_blk, shl32.
  assert (B : 0 <= u32 (al_cls uo sz)) by (unfold u32; apply Z.mod_pos_bound; unfold M32; lia).
  set (k := u32 (al_cls uo sz)) in *.
  rewrite (Z.mod_small k 32) by lia.
  assert (P : 1 <= 2 ^ k <= 4096).
  { split; [change 1 with (2 ^ 0); apply Z.pow_le_mono_r; lia |].
    change 4096 with (2 ^ 12). apply Z.pow_le_mono_r; lia. }
  change (u32 16) with 16. change (u32 65536) with 65536.
  apply Z.ltb_ge. unfold u32. rewrite Z.mod_mod by (unfold M32; lia).
  rewrite Z.mod_small by (unfold M32; lia). lia.
Qed.

(* The events of a trace all stand below byte 477, at neither the loop's
   byte nor the growing of memory's. *)
Definition calm (tr : trace) : bool :=
  forallb (fun e => (fst e <? 477)%nat && negb (Nat.eqb (fst e) 151) && negb (Nat.eqb (fst e) 428)) tr.

Section Bump.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac al_norm :=
  cbv beta iota zeta delta [evals eval1 alloc_tree exit_of node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst].

Ltac al_nf c :=
  eval cbv beta iota zeta delta [evals eval1 alloc_tree exit_of node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst
    al_round al_over al_tiny al_cls al_classed al_slot al_head al_blk al_big al_end al_wrap al_short
    add32 sub32 mul32 shl32] in c.

(* The test the evaluation has come to is `c`, and `H` says which way it
   goes: the other way is closed. *)
Ltac al_pick c H :=
  let c' := al_nf c in
  match goal with
  | |- context [is0 (if c' then _ else _)] =>
      let E := fresh "E" in
      destruct c' eqn:E;
      [ try (exfalso; assert (X : c = true) by exact E; rewrite X in H; discriminate H)
      | try (exfalso; assert (X : c = false) by exact E; rewrite X in H; discriminate H) ]
  end;
  try change (is0 1) with false; try change (is0 0) with true; al_norm.

(* The list's head, tested as it was read: `H` says it is 0. *)
Ltac al_empty h H :=
  let h' := al_nf h in
  let E := fresh "E" in
  destruct (is0 h') eqn:E;
  [ | exfalso; assert (X : is0 h = false) by exact E; rewrite H in X; change (is0 0) with true in X;
      discriminate X ];
  al_norm.

Theorem alloc_bump_evals :
  forall p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev,
  let n := loc 0 in
  let sz := al_sz n in
  let p := glo gl in
  al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
  al_wrap uo p sz = false -> al_short uo (oval O ev 0%nat) p sz = false ->
  exists tr s',
    evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                              (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
          (mkC loc stk mem glo ev) = (tr, ONext s')
    /\ calm tr = true
    /\ cstk s' = p :: stk /\ cmem s' = al_mem uo mem p n sz
    /\ cglo s' = upd_loc glo gl (al_end uo p sz) /\ cev s' = S ev.
Proof.
  intros p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev
         n sz p Hov Hcl Hh Hwr Hsh.
  pose proof (classed_small uo sz Hcl) as Hbig.
  destruct (al_tiny n) eqn:Et.
  - (* under 16: made 16 *)
    assert (Esz : sz = 16) by (unfold sz, al_sz; rewrite Et; reflexivity).
    clearbody sz. subst sz. subst n p.
    set (P := fun (tr : trace) (s' : cst) =>
                calm tr = true
                /\ cstk s' = glo gl :: stk /\ cmem s' = al_mem uo mem (glo gl) (loc 0) 16
                /\ cglo s' = upd_loc glo gl (al_end uo (glo gl) 16) /\ cev s' = S ev).
    change (exists tr s',
              evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                        (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
                    (mkC loc stk mem glo ev) = (tr, ONext s') /\ P tr s').
    al_norm.
    al_pick (al_over (loc 0)) Hov.
    al_pick (al_tiny (loc 0)) Et.
    al_pick (al_classed uo 16) Hcl.
    al_empty (al_head uo mem 16) Hh.
    al_pick (al_big uo 16) Hbig.
    al_pick (al_wrap uo (glo gl) 16) Hwr.
    al_pick (al_short uo (oval O ev 0%nat) (glo gl) 16) Hsh.
    eexists. eexists. split; [reflexivity |].
    unfold P. cbn [cstk cmem cglo cev]. repeat split; reflexivity.
  - assert (Esz : sz = al_round n) by (unfold sz, al_sz; rewrite Et; reflexivity).
    clearbody sz. subst sz. subst n p.
    set (P := fun (tr : trace) (s' : cst) =>
                calm tr = true
                /\ cstk s' = glo gl :: stk /\ cmem s' = al_mem uo mem (glo gl) (loc 0) (al_round (loc 0))
                /\ cglo s' = upd_loc glo gl (al_end uo (glo gl) (al_round (loc 0))) /\ cev s' = S ev).
    change (exists tr s',
              evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                        (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
                    (mkC loc stk mem glo ev) = (tr, ONext s') /\ P tr s').
    al_norm.
    al_pick (al_over (loc 0)) Hov.
    al_pick (al_tiny (loc 0)) Et.
    al_pick (al_classed uo (al_round (loc 0))) Hcl.
    al_empty (al_head uo mem (al_round (loc 0))) Hh.
    al_pick (al_big uo (al_round (loc 0))) Hbig.
    al_pick (al_wrap uo (glo gl) (al_round (loc 0))) Hwr.
    al_pick (al_short uo (oval O ev 0%nat) (glo gl) (al_round (loc 0))) Hsh.
    eexists. eexists. split; [reflexivity |].
    unfold P. cbn [cstk cmem cglo cev]. repeat split; reflexivity.
Qed.

End Bump.

Print Assumptions classed_small.
Print Assumptions alloc_bump_evals.

(* ══ THE RUN ═══════════════════════════════════════════════════════════ *)

(* An exit's wild bytes lie at 477 or above: off the tree's own. *)
Definition high (X : list node) : Prop := forall q, In q (wild X) -> (477 <= q)%nat.

Lemma wild_alloc_tree : forall X1 X2 X3 gl q,
  In q (wild (alloc_tree X1 X2 X3 gl)) ->
  q = 151%nat \/ q = 428%nat \/ In q (wild X1) \/ In q (wild X2) \/ In q (wild X3).
Proof.
  intros X1 X2 X3 gl q H. unfold wild, alloc_tree in H. cbn [flat_map wild1 app] in H. unfold wild.
  repeat (rewrite in_app_iff in H || cbn [In] in H).
  intuition (subst; auto).
Qed.

Lemma calm_tame : forall X1 X2 X3 gl tr,
  high X1 -> high X2 -> high X3 -> calm tr = true ->
  forall q y, In (q, y) tr -> ~ In q (wild (alloc_tree X1 X2 X3 gl)).
Proof.
  intros X1 X2 X3 gl tr H1 H2 H3 Hc q y Hin Hw.
  unfold calm in Hc. rewrite forallb_forall in Hc. specialize (Hc (q, y) Hin). cbn [fst] in Hc.
  apply andb_true_iff in Hc. destruct Hc as [Hc Hc3]. apply andb_true_iff in Hc. destruct Hc as [Hc1 Hc2].
  apply Nat.ltb_lt in Hc1. apply negb_true_iff in Hc2. apply negb_true_iff in Hc3.
  apply Nat.eqb_neq in Hc2. apply Nat.eqb_neq in Hc3.
  destruct (wild_alloc_tree X1 X2 X3 gl q Hw) as [E | [E | [E | [E | E]]]];
    [contradiction | contradiction | pose proof (H1 q E); lia | pose proof (H2 q E); lia | pose proof (H3 q E); lia].
Qed.

Theorem alloc_bump_runs :
  forall uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev,
  high (exit_of p1 q1 m1 x1 np1 nr1 r1) -> high (exit_of p2 q2 m2 x2 np2 nr2 r2) ->
  high (exit_of p3 q3 m3 x3 np3 nr3 r3) ->
  let n := loc 0 in
  let sz := al_sz n in
  let p := glo gl in
  al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
  al_wrap uo p sz = false -> al_short uo (oval O ev 0%nat) p sz = false ->
  forall f,
    (wts (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                     (exit_of p3 q3 m3 x3 np3 nr3 r3) gl) < f)%nat ->
    exists tr s',
      run uo bo O f (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
          (mkC loc stk mem glo ev) = (tr, ONext s')
      /\ (forall q y, In (q, y) tr ->
            ~ In q (wild (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                     (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)))
      /\ cstk s' = p :: stk /\ cmem s' = al_mem uo mem p n sz
      /\ cglo s' = upd_loc glo gl (al_end uo p sz) /\ cev s' = S ev.
Proof.
  intros uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev
         H1 H2 H3 n sz p Hov Hcl Hh Hwr Hsh f Hf.
  destruct (alloc_bump_evals uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3
              gl loc stk mem glo ev Hov Hcl Hh Hwr Hsh) as (tr & s' & E & Hc & Props).
  pose proof (calm_tame _ _ _ gl tr H1 H2 H3 Hc) as Tm.
  exists tr, s'. split; [| split; [exact Tm | exact Props]].
  apply evals_run_tame; [exact Hf | exact E |].
  intros q y Hq Hl. apply (Tm q y Hq). apply loops_wild. exact Hl.
Qed.

Print Assumptions alloc_bump_runs.

(* ══ OF A MODULE'S OWN ALLOCATOR ═══════════════════════════════════════ *)

Lemma wild_poss_all : forall b,
  Forall (fun n => forall q, In q (wild1 n) -> In q (poss1 n)) b ->
  forall q, In q (flat_map wild1 b) -> In q (flat_map poss1 b).
Proof.
  intros b H. induction H as [|n r Hn _ IH]; intros q Hq; [destruct Hq |].
  cbn [flat_map] in *. apply in_app_or in Hq. apply in_or_app.
  destruct Hq as [Hq | Hq]; [left; exact (Hn q Hq) | right; exact (IH q Hq)].
Qed.

Lemma wild1_poss : forall n q, In q (wild1 n) -> In q (poss1 n).
Proof.
  apply (each_node (fun n => forall q, In q (wild1 n) -> In q (poss1 n))).
  - intros p res body H q Hq. cbn [wild1] in Hq. cbn [poss1]. right. exact (wild_poss_all body H q Hq).
  - intros p res body H q Hq. cbn [wild1] in Hq. cbn [poss1].
    destruct Hq as [<- | Hq]; [left; reflexivity | right; exact (wild_poss_all body H q Hq)].
  - intros p res he thn els Ht He q Hq. cbn [wild1] in Hq. cbn [poss1]. right.
    apply in_app_or in Hq. apply in_or_app.
    destruct Hq as [Hq | Hq]; [left; exact (wild_poss_all thn Ht q Hq) | right; exact (wild_poss_all els He q Hq)].
  - intros n. destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                             | p | p | p x np nr | p np nr wm]; try exact I;
      intros q Hq; cbn [wild1] in Hq; try (destruct Hq; fail).
    + destruct Hq as [<- | []]. left. reflexivity.
    + destruct wm; [destruct Hq as [<- | []]; left; reflexivity | destruct Hq].
Qed.

Lemma wild_poss : forall T q, In q (wild T) -> In q (poss T).
Proof.
  intros T q Hq. unfold wild in Hq. unfold poss. apply wild_poss_all; [| exact Hq].
  apply Forall_forall. intros n _. exact (wild1_poss n).
Qed.

(* A run that keeps off a tree's wild bytes keeps off them when the start
   bytes are replaced, the replacement sending different instructions to
   different bytes. *)
Lemma tame_repos : forall rho T (tr : trace),
  (forall p q, In p (poss T) -> In q (poss T) -> rho p = rho q -> p = q) ->
  (forall q y, In (q, y) tr -> In q (poss T)) ->
  (forall q y, In (q, y) tr -> ~ In q (wild T)) ->
  forall q y, In (q, y) (map (rl rho) tr) -> ~ In q (wild (repos rho T)).
Proof.
  intros rho T tr Hinj Hp Ht q y Hin Hw.
  apply in_map_iff in Hin. destruct Hin as ([q0 y0] & E & Hin0). unfold rl in E. cbn [fst snd] in E.
  injection E as <- <-.
  rewrite wild_repos in Hw. apply in_map_iff in Hw. destruct Hw as (w & Ew & Hw).
  assert (Eq : w = q0) by (apply Hinj; [apply wild_poss; exact Hw | exact (Hp q0 y0 Hin0) | exact Ew]).
  subst w. exact (Ht q0 y0 Hin0 Hw).
Qed.

Lemma exit_up_high : forall X Y,
  exit_up X = Some Y -> (exists p q m x np nr rest, Y = exit_of p q m x np nr rest) /\ high Y.
Proof.
  intros X Y H. split; [exact (exit_up_is X Y H) |].
  unfold exit_up in H.
  repeat match type of H with
         | match ?v with _ => _ end = Some _ => destruct v; try discriminate H
         end.
  injection H as <-.
  intros q Hq. unfold exit_of, wild in Hq. cbn [flat_map wild1 app] in Hq.
  destruct Hq as [<- | Hq]; [unfold up; lia |].
  match type of Hq with
  | In _ (flat_map wild1 (repos up ?l)) => change (flat_map wild1 (repos up l)) with (wild (repos up l)) in Hq
  end.
  rewrite wild_repos in Hq. apply in_map_iff in Hq. destruct Hq as (w & <- & _). unfold up. lia.
Qed.

Lemma alloc_base_parts : forall t T0, alloc_base t = Some T0 ->
  exists p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl,
    T0 = alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                    (exit_of p3 q3 m3 x3 np3 nr3 r3) gl
    /\ high (exit_of p1 q1 m1 x1 np1 nr1 r1) /\ high (exit_of p2 q2 m2 x2 np2 nr2 r2)
    /\ high (exit_of p3 q3 m3 x3 np3 nr3 r3).
Proof.
  intros t T0 H. unfold alloc_base in H.
  destruct (then_of (nth_error t 9)) as [X1|]; [| discriminate H].
  destruct (then_of (nth_error t 44)) as [X2|]; [| discriminate H].
  destruct (then_of (nth_error t 50)) as [B|]; [| discriminate H].
  destruct (first_gget t) as [gl|]; [| discriminate H].
  destruct (exit_up X1) as [Y1|] eqn:E1; [| discriminate H].
  destruct (exit_up X2) as [Y2|] eqn:E2; [| discriminate H].
  destruct (then_of (nth_error B 25)) as [X3|]; [| discriminate H].
  destruct (exit_up X3) as [Y3|] eqn:E3; [| discriminate H].
  injection H as <-.
  destruct (exit_up_high X1 Y1 E1) as ((p1 & q1 & m1 & x1 & np1 & nr1 & r1 & ->) & H1).
  destruct (exit_up_high X2 Y2 E2) as ((p2 & q2 & m2 & x2 & np2 & nr2 & r2 & ->) & H2).
  destruct (exit_up_high X3 Y3 E3) as ((p3 & q3 & m3 & x3 & np3 & nr3 & r3 & ->) & H3).
  exists p1, q1, m1, x1, np1, nr1, r1, p2, q2, m2, x2, np2, nr2, r2, p3, q3, m3, x3, np3, nr3, r3, gl.
  split; [reflexivity |]. split; [exact H1 |]. split; [exact H2 | exact H3].
Qed.

(* A function `alloc_shape` answers `true` for: its own tree has the run
   that takes a class's block from the frontier, for every fuel past a
   number of the tree's own. *)
Theorem alloc_shape_bump : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl F,
    tab (module_trees wasm) al = Some ta
    /\ forall uo bo O loc stk mem glo ev,
       let n := loc 0 in
       let sz := al_sz n in
       let p := glo gl in
       al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
       al_wrap uo p sz = false -> al_short uo (oval O ev 0%nat) p sz = false ->
       forall f, (F < f)%nat ->
       exists tr s',
         run uo bo O f ta (mkC loc stk mem glo ev) = (tr, ONext s')
         /\ (forall q y, In (q, y) tr -> ~ In q (wild ta))
         /\ cstk s' = p :: stk /\ cmem s' = al_mem uo mem p n sz
         /\ cglo s' = upd_loc glo gl (al_end uo p sz) /\ cev s' = S ev.
Proof.
  intros wasm al H. unfold alloc_shape in H.
  destruct (tab (module_trees wasm) al) as [t|] eqn:Et; [| discriminate H].
  destruct (alloc_base t) as [T0|] eqn:Eb; [| discriminate H].
  destruct (same_upto_inj wasm T0 al H) as (_ & rho & Er & Hinj). rewrite Et in Er.
  destruct (alloc_base_parts t T0 Eb)
    as (p1 & q1 & m1 & x1 & np1 & nr1 & r1 & p2 & q2 & m2 & x2 & np2 & nr2 & r2 & p3 & q3 & m3 & x3 & np3 & nr3 & r3
        & gl & ET & H1 & H2 & H3).
  exists (repos rho T0), gl, (wts T0). split; [exact Er |].
  intros uo bo O loc stk mem glo ev n sz p Hov Hcl Hh Hwr Hsh f Hf.
  subst T0.
  destruct (alloc_bump_runs uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3
              gl loc stk mem glo ev H1 H2 H3 Hov Hcl Hh Hwr Hsh f Hf) as (tr & s' & Hrun & Tm & Props).
  exists (map (rl rho) tr), s'. split; [rewrite run_repos; rewrite Hrun; reflexivity |].
  split; [| exact Props].
  exact (tame_repos rho _ tr Hinj (fun q y Hq => trace_poss uo bo O f _ _ tr _ Hrun q y Hq) Tm).
Qed.

Print Assumptions alloc_shape_bump.
