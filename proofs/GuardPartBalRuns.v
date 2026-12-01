(* Almide trust spine — the balancing routine HAS an execution that follows
   its two rotations.

   GuardPartBalExec.v's `bal_turns` is about EVERY execution that follows the
   routine's calls into the rotations' own runs. This file shows there is one,
   from every state the routine can be entered in.

   The reference run takes what a call leaves from an oracle. Here the oracle
   is written down: at the events the routine's calls stand at, it answers
   what the rotation called leaves (GuardPartRot.v's `rot_mem`, `rot_y`), the
   second call's answer computed from the memory the first one's leaves.

     bal_followed      from any locals, stack, memory, globals and count of
                       calls, the routine's tree -- its start bytes replaced
                       by a replacement that sends different instructions to
                       different bytes -- has an execution with that oracle in
                       which each call it comes to is a run of the rotation
                       called (entered with the call's operands, ending at its
                       end, its answer the oracle's), and it ends in a state.
     bal_runs_turned   ... and that state is the one `bal_turned` describes.
     bal_orc_run_followed
                       and ANY run of the tree with that oracle that ends in a
                       state is such an execution (the run GuardPartBalDiff.v
                       computes and puts against an engine).
     bals_all_run      of a function the kernel answers `true` for
                       (`bals_all`): in the module's own trees.

   No premise about the memory.

   NOT SAID: that the arguments are a keyed table and a node of it; that an
   execution of the whole module calls the routine in such a state. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartRepos
  GuardPartBal GuardPartBalExec.
Import ListNotations.
Open Scope Z_scope.

(* ── the states that stand at an instruction of a trace ── *)

Lemma in_calls_at : forall tr q y, In (q, y) tr -> In y (calls_at tr q).
Proof.
  intros tr q y H. unfold calls_at. apply in_map_iff. exists (q, y). split; [reflexivity |].
  apply filter_In. split; [exact H | cbn [fst]; apply Nat.eqb_refl].
Qed.

Lemma calls_at_only : forall tr q st M G k,
  map cstk (calls_at tr q) = [st] -> map cmem (calls_at tr q) = [M] -> map cglo (calls_at tr q) = [G] ->
  map cev (calls_at tr q) = [k] ->
  forall y, In (q, y) tr -> cstk y = st /\ cmem y = M /\ cglo y = G /\ cev y = k.
Proof.
  intros tr q st M G k H1 H2 H3 H4 y Hy. apply in_calls_at in Hy.
  destruct (calls_at tr q) as [|y0 [|z r]]; try discriminate H1.
  cbn [map] in H1, H2, H3, H4. injection H1 as H1. injection H2 as H2. injection H3 as H3. injection H4 as H4.
  destruct Hy as [<- | []]. repeat split; assumption.
Qed.

Lemma calls_at_none : forall tr q, calls_at tr q = [] -> forall y, ~ In (q, y) tr.
Proof. intros tr q H y Hy. apply in_calls_at in Hy. rewrite H in Hy. destruct Hy. Qed.

Section Runs.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* What an execution that follows its calls asks of a call it comes to
   (GuardCalleeExec.v's `exec_r`, its third part). *)
Definition followed (d : nat) (Or : orc) (x : Z) (np nr : nat) (y : cst) : Prop :=
  (np <= length (cstk y))%nat
  /\ ((0 <= x
       /\ exists O' fuel' s' tr' o' sf,
            exec_r uo bo trees tbl d x O' fuel' s' tr' o'
            /\ entered np y s' /\ outst o' sf /\ handed_back Or nr y sf)
      \/ (x < 0
          /\ exists t O' fuel' s' tr' o' sf,
               In t tbl /\ exec_r uo bo trees tbl d t O' fuel' s' tr' o'
               /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
               /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
      \/ (0 <= x /\ trees x = None /\ oglo Or (cev y) = cglo y)).

(* A call of a rotation on the stack `n :: t :: _`, where the oracle answers
   what the rotation leaves: the rotation HAS a run from the call's operands,
   and the call is followed into it. *)
Lemma rot_called : forall d a b Or c y n t rest,
  trees c = Some (rot_tree a b) -> 0 <= c ->
  cstk y = n :: t :: rest ->
  omem Or (cev y) = rot_mem a b (cmem y) t n -> oglo Or (cev y) = cglo y ->
  oval Or (cev y) 0%nat = rot_y a (cmem y) t n ->
  followed (S d) Or c 2 1 y.
Proof.
  intros d a b Or c y n t rest Hc Hc0 Hy Hm Hg Hv. unfold followed.
  split; [rewrite Hy; cbn [length]; lia |]. left. split; [exact Hc0 |].
  pose (s0 := mkC (fun i => if i =? 0 then t else n) [] (cmem y) (cglo y) (cev y)).
  destruct (rot_halts uo bo Or a b s0 eq_refl 104%nat ltac:(lia)) as (tr' & sf & E).
  destruct (rot_ends_on uo bo Or a b 104%nat s0 tr' (ONext sf) E sf eq_refl) as (Rs & Rm & Rg & _).
  assert (L0 : cloc s0 0 = t) by reflexivity. assert (L1 : cloc s0 1 = n) by reflexivity.
  assert (Lm : cmem s0 = cmem y) by reflexivity. assert (Lg : cglo s0 = cglo y) by reflexivity.
  assert (Ls : cstk s0 = []) by reflexivity.
  rewrite L0, L1, Lm in Rs, Rm. rewrite Ls in Rs. rewrite Lg in Rg.
  exists Or, 104%nat, s0, tr', (ONext sf), sf.
  split.
  { cbn [exec_r]. exists (rot_tree a b). split; [exact Hc |]. split; [exact E |].
    intros q x np nr y0 Hin. destruct Hin. }
  split.
  { split; [reflexivity |]. split; [reflexivity |]. intros i Hi. rewrite Hy.
    destruct i as [|[|i]]; [reflexivity | reflexivity | lia]. }
  split; [reflexivity |].
  split; [rewrite Rm; exact Hm |]. split; [rewrite Rg; exact Hg |].
  intros _. exists []. rewrite Rs, Hv. reflexivity.
Qed.

(* What the oracle is to answer on one side: at the first event what the
   child's rotation leaves (when the child leans the other way), at the next
   what the node's rotation leaves of the memory with the child's answer
   stored. *)
Definition side_says (Or : orc) (lean : bool) (a1 off : Z) (loc mem glo : Z -> Z) (ev : nat) : Prop :=
  let t := loc 0 in
  let x := loc 1 in
  let m1 := bal_m1 mem t x in
  let c := kid off mem t x in
  if lean then
    let M := mstore (rot_mem a1 (84 - a1) m1 t c) 4 (u32 (slot t x) + off) (rot_y a1 m1 t c) in
    omem Or ev = rot_mem a1 (84 - a1) m1 t c /\ oglo Or ev = glo /\ oval Or ev 0%nat = rot_y a1 m1 t c
    /\ omem Or (S ev) = rot_mem (84 - a1) a1 M t x /\ oglo Or (S ev) = glo
    /\ oval Or (S ev) 0%nat = rot_y (84 - a1) M t x
  else
    omem Or ev = rot_mem (84 - a1) a1 m1 t x /\ oglo Or ev = glo /\ oval Or ev 0%nat = rot_y (84 - a1) m1 t x.

(* One side: with such an oracle, each call the run comes to is followed. *)
Lemma turn_calls : forall d Or tr o s' lean off q1 q2 q3 q4 c1 c2 a1 loc mem glo ev,
  trees c1 = Some (rot_tree a1 (84 - a1)) -> trees c2 = Some (rot_tree (84 - a1) a1) -> 0 <= c1 -> 0 <= c2 ->
  turn Or lean off q1 q2 q3 q4 loc mem glo ev tr o s' ->
  side_says Or lean a1 off loc mem glo ev ->
  (forall y, In (q1, y) tr -> followed (S d) Or c1 2 1 y)
  /\ (forall y, In (q2, y) tr -> followed (S d) Or c2 2 1 y)
  /\ (forall y, ~ In (q3, y) tr) /\ (forall y, ~ In (q4, y) tr).
Proof.
  intros d Or tr o s' lean off q1 q2 q3 q4 c1 c2 a1 loc mem glo ev T1 T2 P1 P2 H Hs.
  unfold turn in H. unfold side_says in Hs. cbv zeta in H, Hs. destruct lean.
  - destruct H as (_ & _ & _ & _ & _ & S1 & M1 & G1 & E1 & S2 & M2 & G2 & E2 & N3 & N4).
    destruct Hs as (A1 & A2 & A3 & B1 & B2 & B3).
    split; [| split; [| split; [exact (calls_at_none tr q3 N3) | exact (calls_at_none tr q4 N4)]]].
    + intros y Hy. destruct (calls_at_only tr q1 _ _ _ _ S1 M1 G1 E1 y Hy) as (Ys & Ym & Yg & Ye).
      apply (rot_called d a1 (84 - a1) Or c1 y _ _ _ T1 P1 Ys).
      * rewrite Ye, Ym. exact A1.
      * rewrite Ye, Yg. exact A2.
      * rewrite Ye, Ym. exact A3.
    + intros y Hy. destruct (calls_at_only tr q2 _ _ _ _ S2 M2 G2 E2 y Hy) as (Ys & Ym & Yg & Ye).
      apply (rot_called d (84 - a1) a1 Or c2 y _ _ _ T2 P2 Ys).
      * rewrite Ye, Ym, A1, A3. exact B1.
      * rewrite Ye, Yg, A2. exact B2.
      * rewrite Ye, Ym, A1, A3. exact B3.
  - destruct H as (_ & _ & _ & _ & _ & S2 & M2 & G2 & E2 & N1 & N3 & N4).
    destruct Hs as (A1 & A2 & A3).
    split; [intros y Hy; destruct (calls_at_none tr q1 N1 y Hy) |].
    split; [| split; [exact (calls_at_none tr q3 N3) | exact (calls_at_none tr q4 N4)]].
    intros y Hy. destruct (calls_at_only tr q2 _ _ _ _ S2 M2 G2 E2 y Hy) as (Ys & Ym & Yg & Ye).
    apply (rot_called d (84 - a1) a1 Or c2 y _ _ _ T2 P2 Ys).
    + rewrite Ye, Ym. exact A1.
    + rewrite Ye, Yg. exact A2.
    + rewrite Ye, Ym. exact A3.
Qed.

(* ── the oracle, written down ── *)

Definition side_orc (lean : bool) (a1 off : Z) (loc mem glo : Z -> Z) (ev : nat) : orc :=
  let t := loc 0 in
  let x := loc 1 in
  let m1 := bal_m1 mem t x in
  let c := kid off mem t x in
  if lean then
    let M := mstore (rot_mem a1 (84 - a1) m1 t c) 4 (u32 (slot t x) + off) (rot_y a1 m1 t c) in
    mkO (fun k => if Nat.eqb k ev then rot_mem a1 (84 - a1) m1 t c else rot_mem (84 - a1) a1 M t x)
        (fun _ => glo)
        (fun k _ => if Nat.eqb k ev then rot_y a1 m1 t c else rot_y (84 - a1) M t x)
  else
    mkO (fun _ => rot_mem (84 - a1) a1 m1 t x) (fun _ => glo) (fun _ _ => rot_y (84 - a1) m1 t x).

Lemma side_orc_says : forall lean a1 off loc mem glo ev,
  side_says (side_orc lean a1 off loc mem glo ev) lean a1 off loc mem glo ev.
Proof.
  intros lean a1 off loc mem glo ev. unfold side_says, side_orc. cbv zeta. destruct lean; cbn [omem oglo oval].
  - rewrite Nat.eqb_refl. replace (Nat.eqb (S ev) ev) with false by (symmetry; apply Nat.eqb_neq; lia).
    repeat split.
  - repeat split.
Qed.

Definition bal_orc (loc mem glo : Z -> Z) (ev : nat) : orc :=
  if heavy_l mem (loc 0) (loc 1) then side_orc (lean_l mem (loc 0) (loc 1)) 44 40 loc mem glo ev
  else if heavy_r mem (loc 0) (loc 1) then side_orc (lean_r mem (loc 0) (loc 1)) 40 44 loc mem glo ev
  else mkO (fun _ => mem) (fun _ => glo) (fun _ _ => 0).

(* ── the execution ── *)

(* With ANY oracle that answers so on the side the node leans to: a run of
   the routine's tree that ends in a state IS an execution, following its
   calls, of the function whose tree is that tree with its start bytes
   replaced. *)
Lemma bal_run_followed : forall Or rho f ra rb d fuel loc st mem glo ev tr0 o s',
  trees f = Some (repos rho (bal_tree ra rb)) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  (forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) -> rho p = rho q -> p = q) ->
  (heavy_l mem (loc 0) (loc 1) = true -> side_says Or (lean_l mem (loc 0) (loc 1)) 44 40 loc mem glo ev) ->
  (heavy_l mem (loc 0) (loc 1) = false -> heavy_r mem (loc 0) (loc 1) = true ->
   side_says Or (lean_r mem (loc 0) (loc 1)) 40 44 loc mem glo ev) ->
  run uo bo Or fuel (bal_tree ra rb) (mkC loc st mem glo ev) = (tr0, o) -> outst o s' ->
  exec_r uo bo trees tbl (S (S d)) f Or fuel (mkC loc st mem glo ev) (map (rl rho) tr0) o.
Proof.
  intros Or rho f ra rb d fuel loc st mem glo ev tr0 o s' Hf Ha Hb Ha0 Hb0 Hinj HL HR Hrun Hs'.
  pose proof (bal_ends uo bo Or ra rb fuel _ tr0 o Hrun s' Hs') as P.
  cbn [cstk cloc cmem cglo cev] in P.
  apply (exec_r_repos_back uo bo trees tbl rho (bal_tree ra rb) (S d) f Or fuel _ tr0 o Hf eq_refl Hinj).
  - intros q x np nr Hin. rewrite bal_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y Hin Hy. rewrite bal_calls in Hin. cbn [In] in Hin.
    change (followed (S d) Or x np nr y).
    unfold bal_post in P. cbv zeta in P.
    destruct (heavy_l mem (loc 0) (loc 1)) eqn:Hl.
    + destruct (turn_calls d Or tr0 o s' _ 40 186%nat 196%nat 275%nat 285%nat ra rb 44 loc mem glo ev
                  Ha Hb Ha0 Hb0 P (HL eq_refl)) as (K1 & K2 & K3 & K4).
      destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- <- <- <-.
      * exact (K1 y Hy).
      * exact (K2 y Hy).
      * destruct (K3 y Hy).
      * destruct (K4 y Hy).
    + destruct (heavy_r mem (loc 0) (loc 1)) eqn:Hr.
      * destruct (turn_calls d Or tr0 o s' _ 44 275%nat 285%nat 186%nat 196%nat rb ra 40 loc mem glo ev
                    Hb Ha Hb0 Ha0 P (HR eq_refl eq_refl)) as (K1 & K2 & K3 & K4).
        destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- <- <- <-.
        -- destruct (K3 y Hy).
        -- destruct (K4 y Hy).
        -- exact (K1 y Hy).
        -- exact (K2 y Hy).
      * destruct P as (_ & _ & _ & _ & _ & N1 & N2 & N3 & N4).
        destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- _ _ _; exfalso.
        -- exact (calls_at_none tr0 _ N1 y Hy).
        -- exact (calls_at_none tr0 _ N2 y Hy).
        -- exact (calls_at_none tr0 _ N3 y Hy).
        -- exact (calls_at_none tr0 _ N4 y Hy).
Qed.

(* ... and the routine has such a run. *)
Lemma bal_followed_with : forall Or rho f ra rb d loc st mem glo ev,
  trees f = Some (repos rho (bal_tree ra rb)) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  (forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) -> rho p = rho q -> p = q) ->
  (heavy_l mem (loc 0) (loc 1) = true -> side_says Or (lean_l mem (loc 0) (loc 1)) 44 40 loc mem glo ev) ->
  (heavy_l mem (loc 0) (loc 1) = false -> heavy_r mem (loc 0) (loc 1) = true ->
   side_says Or (lean_r mem (loc 0) (loc 1)) 40 44 loc mem glo ev) ->
  exists tr o s',
    exec_r uo bo trees tbl (S (S d)) f Or 160 (mkC loc st mem glo ev) tr o /\ outst o s'.
Proof.
  intros Or rho f ra rb d loc st mem glo ev Hf Ha Hb Ha0 Hb0 Hinj HL HR.
  destruct (bal_halts uo bo Or ra rb (mkC loc st mem glo ev) 160%nat ltac:(lia)) as (tr0 & s' & E).
  assert (Ex : exists o, run uo bo Or 160 (bal_tree ra rb) (mkC loc st mem glo ev) = (tr0, o) /\ outst o s').
  { destruct E as [E | E]; eexists; (split; [exact E | reflexivity]). }
  destruct Ex as (o & Hrun & Hs').
  exists (map (rl rho) tr0), o, s'. split; [| exact Hs'].
  exact (bal_run_followed Or rho f ra rb d 160%nat loc st mem glo ev tr0 o s' Hf Ha Hb Ha0 Hb0 Hinj HL HR Hrun Hs').
Qed.

(* The oracle written down answers so. *)
Lemma bal_orc_says : forall loc mem glo ev,
  (heavy_l mem (loc 0) (loc 1) = true ->
   side_says (bal_orc loc mem glo ev) (lean_l mem (loc 0) (loc 1)) 44 40 loc mem glo ev)
  /\ (heavy_l mem (loc 0) (loc 1) = false -> heavy_r mem (loc 0) (loc 1) = true ->
      side_says (bal_orc loc mem glo ev) (lean_r mem (loc 0) (loc 1)) 40 44 loc mem glo ev).
Proof.
  intros loc mem glo ev. split.
  - intros Hl. unfold bal_orc. rewrite Hl. apply side_orc_says.
  - intros Hl Hr. unfold bal_orc. rewrite Hl, Hr. apply side_orc_says.
Qed.

(* So ANY run of the routine's tree with that oracle that ends in a state is
   such an execution (the run GuardPartBalDiff.v computes and puts against
   an engine is one). *)
Theorem bal_orc_run_followed : forall rho f ra rb d fuel loc st mem glo ev tr0 o s',
  trees f = Some (repos rho (bal_tree ra rb)) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  (forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) -> rho p = rho q -> p = q) ->
  run uo bo (bal_orc loc mem glo ev) fuel (bal_tree ra rb) (mkC loc st mem glo ev) = (tr0, o) -> outst o s' ->
  exec_r uo bo trees tbl (S (S d)) f (bal_orc loc mem glo ev) fuel (mkC loc st mem glo ev) (map (rl rho) tr0) o.
Proof.
  intros rho f ra rb d fuel loc st mem glo ev tr0 o s' Hf Ha Hb Ha0 Hb0 Hinj Hrun Hs'.
  destruct (bal_orc_says loc mem glo ev) as [HL HR].
  exact (bal_run_followed _ rho f ra rb d fuel loc st mem glo ev tr0 o s' Hf Ha Hb Ha0 Hb0 Hinj HL HR Hrun Hs').
Qed.

Theorem bal_followed : forall rho f ra rb d loc st mem glo ev,
  trees f = Some (repos rho (bal_tree ra rb)) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  (forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) -> rho p = rho q -> p = q) ->
  exists tr o s',
    exec_r uo bo trees tbl (S (S d)) f (bal_orc loc mem glo ev) 160 (mkC loc st mem glo ev) tr o
    /\ outst o s'.
Proof.
  intros rho f ra rb d loc st mem glo ev Hf Ha Hb Ha0 Hb0 Hinj.
  destruct (bal_orc_says loc mem glo ev) as [HL HR].
  exact (bal_followed_with (bal_orc loc mem glo ev) rho f ra rb d loc st mem glo ev Hf Ha Hb Ha0 Hb0 Hinj HL HR).
Qed.

Theorem bal_runs_turned : forall rho f ra rb d loc st mem glo ev,
  trees f = Some (repos rho (bal_tree ra rb)) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  (forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) -> rho p = rho q -> p = q) ->
  exists Or fuel tr o s',
    exec_r uo bo trees tbl (S (S d)) f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ bal_turned st loc mem glo o s'.
Proof.
  intros rho f ra rb d loc st mem glo ev Hf Ha Hb Ha0 Hb0 Hinj.
  destruct (bal_followed rho f ra rb d loc st mem glo ev Hf Ha Hb Ha0 Hb0 Hinj) as (tr & o & s' & He & Hs').
  exists (bal_orc loc mem glo ev), 160%nat, tr, o, s'. split; [exact He |]. split; [exact Hs' |].
  exact (bal_turns uo bo trees tbl rho f ra rb (S d) _ 160%nat _ tr o Hf Ha Hb Ha0 Hb0 He s' Hs').
Qed.

End Runs.

Print Assumptions bal_runs_turned.
Print Assumptions bal_orc_run_followed.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Of a function the list `bals_all` answers `true` for: from any state, the
   module's own trees have an execution of it that follows the two rotations,
   and it ends as `bal_turned` says. *)
Theorem bals_all_run : forall wasm fs f ra rb,
  In (f, ra, rb, true) (bals_all wasm fs) ->
  forall uo bo tbl d loc st mem glo ev,
  exists Or fuel tr o s',
    exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ bal_turned st loc mem glo o s'.
Proof.
  intros wasm fs f ra rb H uo bo tbl d loc st mem glo ev.
  unfold bals_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[f' ra'] rb'] & E & _). cbn [fst snd] in E. injection E as -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_inj wasm _ f E1) as (_ & rho & T1 & Hinj). destruct (tab_at wasm ra _ E2) as [Ha0 T2].
  destruct (tab_at wasm rb _ E3) as [Hb0 T3].
  exact (bal_runs_turned uo bo (tab (module_trees wasm)) tbl rho f ra rb d loc st mem glo ev T1 T2 T3 Ha0 Hb0 Hinj).
Qed.

Print Assumptions bals_all_run.
