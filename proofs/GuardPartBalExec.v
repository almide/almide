(* Almide trust spine — the balancing routine with its two rotations
   FOLLOWED.

   GuardPartBal.v's `bal_ends` is about the reference run, where a call
   returns anything and leaves any memory. GuardCalleeExec.v's `exec_r` is an
   execution in which a call IS a run of the function called: the callee is
   entered with the caller's memory and globals and the call's operands in
   its first locals, and the caller goes on with what the callee ended in.

   Of such an execution of the balancing routine, its two callees being the
   two rotations of GuardPartRot.v (their trees, and so their theorem
   `rot_ends_on`):

     bal_turns    from an empty stack, a state it ends in holds a memory
                  that no call's answer is left in: the node's height
                  written; and, when the node leans by more than one, the
                  one rotation applied to the child that leans the other way
                  (its answer in the node's field), then the other rotation
                  applied to the node -- `rot_mem` of `rot_mem`, as
                  GuardPartRot.v defines it -- and what is returned is the
                  slot that last rotation brings up. The globals are as they
                  were.

   NOT SAID: that the slots are a tree's (`rot_words` says what the two
   rotations do to the fields when the slots are distinct); the callers. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal.
Import ListNotations.
Open Scope Z_scope.

(* ── a state that stands at an instruction of a trace ── *)

Lemma calls_at_in : forall tr q y, In y (calls_at tr q) -> In (q, y) tr.
Proof.
  intros tr q y H. unfold calls_at in H. apply in_map_iff in H. destruct H as ([q' y'] & E & H).
  cbn [snd] in E. subst y'. apply filter_In in H. destruct H as [H Hq]. cbn [fst] in Hq.
  apply Nat.eqb_eq in Hq. subst q'. exact H.
Qed.

Lemma calls_at_one : forall tr q st M G k,
  map cstk (calls_at tr q) = [st] -> map cmem (calls_at tr q) = [M] -> map cglo (calls_at tr q) = [G] ->
  map cev (calls_at tr q) = [k] ->
  exists y, In (q, y) tr /\ cstk y = st /\ cmem y = M /\ cglo y = G /\ cev y = k.
Proof.
  intros tr q st M G k H1 H2 H3 H4. pose proof (calls_at_in tr q) as Hin.
  destruct (calls_at tr q) as [|y [|z r]]; try discriminate H1.
  cbn [map] in H1, H2, H3, H4. injection H1 as H1. injection H2 as H2. injection H3 as H3. injection H4 as H4.
  exists y. split; [apply Hin; left; reflexivity | repeat split; assumption].
Qed.

Lemma bal_calls : forall ra rb,
  calls (bal_tree ra rb)
  = [(186%nat, ra, 2%nat, 1%nat); (196%nat, rb, 2%nat, 1%nat); (275%nat, rb, 2%nat, 1%nat);
     (285%nat, ra, 2%nat, 1%nat)].
Proof. reflexivity. Qed.

Section Turned.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* A call of a rotation, in an execution that follows its calls, on the
   stack `n :: t :: _` (the node on top, the table under it): what the call
   leaves is what the rotation's theorem says of the memory the call was come
   to. *)
Lemma call_rot : forall d a b Or c y n t rest,
  trees c = Some (rot_tree a b) -> 0 <= c ->
  cstk y = n :: t :: rest ->
  ((2 <= length (cstk y))%nat
   /\ ((0 <= c
        /\ exists O' fuel' s' tr' o' sf,
             exec_r uo bo trees tbl (S d) c O' fuel' s' tr' o'
             /\ entered 2 y s' /\ outst o' sf /\ handed_back Or 1 y sf)
       \/ (c < 0
           /\ exists t0 O' fuel' s' tr' o' sf,
                In t0 tbl /\ exec_r uo bo trees tbl (S d) t0 O' fuel' s' tr' o'
                /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
       \/ (0 <= c /\ trees c = None /\ oglo Or (cev y) = cglo y))) ->
  omem Or (cev y) = rot_mem a b (cmem y) t n
  /\ oglo Or (cev y) = cglo y
  /\ oval Or (cev y) 0%nat = rot_y a (cmem y) t n.
Proof.
  intros d a b Or c y n t rest Hc Hc0 Hy [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s' & tr' & o' & sf & He & Hent & Hsf & Hback).
    cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & _). rewrite Hc in Ht. injection Ht as <-.
    destruct Hent as (Em & Eg & El). destruct Hback as (Bm & Bg & Bv).
    destruct (rot_ends_on uo bo O' a b fuel' s' tr' o' Hrun sf Hsf) as (Rs & Rm & Rg & _).
    pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
    rewrite Hy in L0, L1. cbn [nth Nat.sub] in L0, L1.
    change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1.
    rewrite L0, L1, Em in Rs, Rm.
    split; [rewrite Bm; exact Rm |]. split; [rewrite Bg, Rg; exact Eg |].
    destruct (Bv eq_refl) as (rest' & Bs). rewrite Bs in Rs. injection Rs as Rv _. exact Rv.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hc in Hn. discriminate Hn.
Qed.

(* What an execution that follows the two rotations leaves. *)
Definition bal_turned (loc mem glo : Z -> Z) (o : outcome) (s' : cst) : Prop :=
  let t := loc 0 in
  let x := loc 1 in
  let m1 := bal_m1 mem t x in
  if heavy_l mem t x then
    let l := kid 40 mem t x in
    let M := if lean_l mem t x
             then mstore (rot_mem 44 40 m1 t l) 4 (u32 (slot t x) + 40) (rot_y 44 m1 t l)
             else m1 in
    o = ORet s' /\ cstk s' = [rot_y 40 M t x] /\ cmem s' = rot_mem 40 44 M t x /\ cglo s' = glo
  else if heavy_r mem t x then
    let r := kid 44 mem t x in
    let M := if lean_r mem t x
             then mstore (rot_mem 40 44 m1 t r) 4 (u32 (slot t x) + 44) (rot_y 40 m1 t r)
             else m1 in
    o = ORet s' /\ cstk s' = [rot_y 44 M t x] /\ cmem s' = rot_mem 44 40 M t x /\ cglo s' = glo
  else
    o = ONext s' /\ cstk s' = [x] /\ cmem s' = m1 /\ cglo s' = glo.

(* One side, both ways: `c1` the rotation called on the child (bringing up
   the child's child at `a1`), `c2` the one called on the node. *)
Lemma turn_followed : forall d Or ra rb tr o s' lean off q1 q2 q3 q4 c1 c2 a1 loc mem glo ev,
  (forall q x np nr y, In (q, x, np, nr) (calls (bal_tree ra rb)) -> In (q, y) tr ->
     (np <= length (cstk y))%nat
     /\ ((0 <= x
          /\ exists O' fuel' s'' tr' o' sf,
               exec_r uo bo trees tbl (S d) x O' fuel' s'' tr' o'
               /\ entered np y s'' /\ outst o' sf /\ handed_back Or nr y sf)
         \/ (x < 0
             /\ exists t0 O' fuel' s'' tr' o' sf,
                  In t0 tbl /\ exec_r uo bo trees tbl (S d) t0 O' fuel' s'' tr' o'
                  /\ cmem s'' = cmem y /\ cglo s'' = cglo y /\ outst o' sf
                  /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
         \/ (0 <= x /\ trees x = None /\ oglo Or (cev y) = cglo y))) ->
  In (q1, c1, 2%nat, 1%nat) (calls (bal_tree ra rb)) -> In (q2, c2, 2%nat, 1%nat) (calls (bal_tree ra rb)) ->
  trees c1 = Some (rot_tree a1 (84 - a1)) -> trees c2 = Some (rot_tree (84 - a1) a1) -> 0 <= c1 -> 0 <= c2 ->
  turn Or lean off q1 q2 q3 q4 loc mem glo ev tr o s' ->
  let t := loc 0 in
  let x := loc 1 in
  let m1 := bal_m1 mem t x in
  let M := if lean
           then mstore (rot_mem a1 (84 - a1) m1 t (kid off mem t x)) 4 (u32 (slot t x) + off)
                       (rot_y a1 m1 t (kid off mem t x))
           else m1 in
  o = ORet s' /\ cstk s' = [rot_y (84 - a1) M t x] /\ cmem s' = rot_mem (84 - a1) a1 M t x /\ cglo s' = glo.
Proof.
  intros d Or ra rb tr o s' lean off q1 q2 q3 q4 c1 c2 a1 loc mem glo ev Hcalls C1 C2 T1 T2 P1 P2 H.
  unfold turn in H. cbv zeta in H |- *. destruct lean.
  - destruct H as (Ho & Hst & Hm & Hg & _ & S1 & M1 & G1 & E1 & S2 & M2 & G2 & E2 & _).
    destruct (calls_at_one tr q1 _ _ _ _ S1 M1 G1 E1) as (y1 & I1 & Y1s & Y1m & Y1g & Y1e).
    destruct (calls_at_one tr q2 _ _ _ _ S2 M2 G2 E2) as (y2 & I2 & Y2s & Y2m & Y2g & Y2e).
    destruct (call_rot d a1 (84 - a1) Or c1 y1 _ _ _ T1 P1 Y1s (Hcalls q1 c1 2%nat 1%nat y1 C1 I1)) as (A1 & A2 & A3).
    destruct (call_rot d (84 - a1) a1 Or c2 y2 _ _ _ T2 P2 Y2s (Hcalls q2 c2 2%nat 1%nat y2 C2 I2)) as (B1 & B2 & B3).
    rewrite Y1e, Y1m in A1, A3. rewrite Y1e, Y1g in A2.
    rewrite Y2e, Y2m in B1, B3. rewrite Y2e, Y2g in B2.
    rewrite A1, A3 in B1, B3.
    split; [exact Ho |]. split; [rewrite Hst, B3; reflexivity |]. split; [rewrite Hm; exact B1 |].
    rewrite Hg, B2. exact A2.
  - destruct H as (Ho & Hst & Hm & Hg & _ & S2 & M2 & G2 & E2 & _).
    destruct (calls_at_one tr q2 _ _ _ _ S2 M2 G2 E2) as (y2 & I2 & Y2s & Y2m & Y2g & Y2e).
    destruct (call_rot d (84 - a1) a1 Or c2 y2 _ _ _ T2 P2 Y2s (Hcalls q2 c2 2%nat 1%nat y2 C2 I2)) as (B1 & B2 & B3).
    rewrite Y2e, Y2m in B1, B3. rewrite Y2e, Y2g in B2.
    split; [exact Ho |]. split; [rewrite Hst, B3; reflexivity |]. split; [rewrite Hm; exact B1 |].
    rewrite Hg. exact B2.
Qed.

Theorem bal_turns : forall f ra rb d Or fuel s tr o,
  trees f = Some (bal_tree ra rb) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  exec_r uo bo trees tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' -> bal_turned (cloc s) (cmem s) (cglo s) o s'.
Proof.
  intros f ra rb d Or fuel s tr o Hf Ha Hb Ha0 Hb0 He Hs s' Hs'.
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & Hcalls). rewrite Hf in Ht. injection Ht as <-.
  pose proof (bal_ends uo bo Or ra rb fuel s tr o Hrun Hs s' Hs') as P.
  unfold bal_post in P. unfold bal_turned. cbv zeta in P |- *.
  destruct (heavy_l (cmem s) (cloc s 0) (cloc s 1)).
  - exact (turn_followed d Or ra rb tr o s' _ 40 186%nat 196%nat 275%nat 285%nat ra rb 44 _ _ _ _ Hcalls
             ltac:(rewrite bal_calls; cbn [In]; tauto) ltac:(rewrite bal_calls; cbn [In]; tauto)
             Ha Hb Ha0 Hb0 P).
  - destruct (heavy_r (cmem s) (cloc s 0) (cloc s 1)).
    + exact (turn_followed d Or ra rb tr o s' _ 44 275%nat 285%nat 186%nat 196%nat rb ra 40 _ _ _ _ Hcalls
               ltac:(rewrite bal_calls; cbn [In]; tauto) ltac:(rewrite bal_calls; cbn [In]; tauto)
               Hb Ha Hb0 Ha0 P).
    + destruct P as (Ho & Hst & Hm & Hg & _). repeat split; assumption.
Qed.

End Turned.

Print Assumptions bal_turns.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Of a function the list `bals_all` answers `true` for: in an execution of
   the module -- its trees the ones the kernel reads from its bytes -- that
   follows calls two deep. *)
Theorem bals_all_turns : forall wasm fs f ra rb,
  In (f, ra, rb, true) (bals_all wasm fs) -> 0 <= ra -> 0 <= rb ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' -> bal_turned (cloc s) (cmem s) (cglo s) o s'.
Proof.
  intros wasm fs f ra rb H Ha0 Hb0 uo bo tbl d Or fuel s tr o He Hs s' Hs'.
  unfold bals_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[f' ra'] rb'] & E & _). cbn [fst snd] in E. injection E as -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  assert (T : forall g t0, match tab (module_trees wasm) g with Some t => tree_eqb t t0 | None => false end = true ->
                           tab (module_trees wasm) g = Some t0).
  { intros g t0 Hg. destruct (tab (module_trees wasm) g) as [t|]; [| discriminate Hg].
    apply tree_eqb_eq in Hg. subst t. reflexivity. }
  exact (bal_turns uo bo (tab (module_trees wasm)) tbl f ra rb d Or fuel s tr o
           (T f _ E1) (T ra _ E2) (T rb _ E3) Ha0 Hb0 He Hs s' Hs').
Qed.

Print Assumptions bals_all_turns.
