(* Almide trust spine — the balancing routine, entered in frames: THE
   MODULE'S OWN EXECUTION of it is there.

   GuardPartBalRuns.v exhibits an execution of the balancing routine that
   follows its calls of the two rotations, each rotation entered with the
   node and the table in its two locals and whatever else. Here each is
   entered in its FRAME (GuardPartModExec.v: the operands, zeros, an empty
   stack), so the execution is an `exec_s` (GuardPartModBack.v) -- the kind
   that is the module's own.

     followed_s      what an `exec_s` asks of a call it comes to.
     leaf_exec_s     a run of a tree with no call and no `memory.size` or
                     `memory.grow` is an `exec_s`.
     rot_called_s    a rotation called, from its frame.
     bal_runs_strict from any state the routine has an `exec_s`, and it
                     ends as GuardPartBalExec.v's `bal_turned` says.
     bals_all_strict of a function the kernel's list `bals_all` answers
                     `true` for.

   NOT SAID: more than GuardPartBalRuns.v says of the routine. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModBack.
Import ListNotations.
Open Scope Z_scope.

Section Strict.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable Env : list nat -> orc.

Definition followed_s (d : nat) (path : list nat) (Or : orc) (x : Z) (np nr : nat) (y : cst) : Prop :=
  (np <= length (cstk y))%nat /\ (nr <= 1)%nat /\ 0 <= x
  /\ exists O' fuel' tr' o' sf,
       exec_s uo bo trees Env d (cev y :: path) x O' fuel' (frame np y) tr' o'
       /\ outst o' sf /\ (nr <= length (cstk sf))%nat
       /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf
       /\ (nr = 1%nat -> oval Or (cev y) 0%nat = nth 0 (cstk sf) 0).

Lemma leaf_exec_s : forall d path g t O fuel s tr o,
  trees g = Some t -> calls t = [] -> oposs t = [] ->
  run uo bo O fuel t s = (tr, o) ->
  exec_s uo bo trees Env (S d) path g O fuel s tr o.
Proof.
  intros d path g t O fuel s tr o Ht Hc Ho Hrun.
  cbn [exec_s]. exists t. split; [exact Ht |]. split; [exact Hrun |].
  split; [intros q y _ Hq; rewrite Ho in Hq; destruct Hq |].
  intros q x np nr y Hin. rewrite Hc in Hin. destruct Hin.
Qed.

(* The same, of a tree with its start bytes replaced. *)
Theorem exec_s_back : forall rho T0 d path f Or fuel s tr0 o,
  trees f = Some (repos rho T0) ->
  calls (repos rho T0) = map (rc rho) (calls T0) ->
  oposs (repos rho T0) = [] ->
  (forall p q, In p (poss T0) -> In q (poss T0) -> rho p = rho q -> p = q) ->
  (forall q x np nr, In (q, x, np, nr) (calls T0) -> In q (poss T0)) ->
  run uo bo Or fuel T0 s = (tr0, o) ->
  (forall q x np nr y, In (q, x, np, nr) (calls T0) -> In (q, y) tr0 -> followed_s d path Or x np nr y) ->
  exec_s uo bo trees Env (S d) path f Or fuel s (map (rl rho) tr0) o.
Proof.
  intros rho T0 d path f Or fuel s tr0 o Hf Hc Hoth Hinj Hcp Hrun Hcalls.
  cbn [exec_s]. exists (repos rho T0). split; [exact Hf |].
  split; [rewrite run_repos, Hrun; reflexivity |].
  split; [intros q y _ Hq; rewrite Hoth in Hq; destruct Hq |].
  intros q x np nr y Hin Hy.
  rewrite Hc in Hin. apply in_map_iff in Hin. destruct Hin as ([[[q0 x0] np0] nr0] & E & Hin).
  cbn [rc] in E. injection E as <- <- <- <-.
  apply in_map_iff in Hy. destruct Hy as ([q1 y1] & E & Hy). unfold rl in E. cbn [fst snd] in E.
  injection E as E1 E2. subst y1.
  assert (Eq : q1 = q0).
  { apply Hinj; [exact (trace_poss uo bo Or fuel T0 s tr0 o Hrun q1 y Hy) | exact (Hcp q0 x0 np0 nr0 Hin) | exact E1]. }
  subst q1. exact (Hcalls q0 x0 np0 nr0 y Hin Hy).
Qed.

Lemma rot_called_s : forall d path a b Or c y n t rest,
  trees c = Some (rot_tree a b) -> 0 <= c ->
  cstk y = n :: t :: rest ->
  omem Or (cev y) = rot_mem a b (cmem y) t n -> oglo Or (cev y) = cglo y ->
  oval Or (cev y) 0%nat = rot_y a (cmem y) t n ->
  followed_s (S d) path Or c 2 1 y.
Proof.
  intros d path a b Or c y n t rest Hc Hc0 Hy Hm Hg Hv. unfold followed_s.
  split; [rewrite Hy; cbn [length]; lia |]. split; [lia |]. split; [exact Hc0 |].
  destruct (rot_halts uo bo Or a b (frame 2 y) eq_refl 104%nat ltac:(lia)) as (tr' & sf & E).
  destruct (rot_ends_on uo bo Or a b 104%nat (frame 2 y) tr' (ONext sf) E sf eq_refl) as (Rs & Rm & Rg & _).
  assert (L0 : cloc (frame 2 y) 0 = t) by (unfold frame; cbn [cloc]; rewrite Hy; reflexivity).
  assert (L1 : cloc (frame 2 y) 1 = n) by (unfold frame; cbn [cloc]; rewrite Hy; reflexivity).
  assert (Lm : cmem (frame 2 y) = cmem y) by reflexivity.
  assert (Lg : cglo (frame 2 y) = cglo y) by reflexivity.
  assert (Ls : cstk (frame 2 y) = []) by reflexivity.
  rewrite L0, L1, Lm in Rs, Rm. rewrite Ls in Rs. rewrite Lg in Rg.
  exists Or, 104%nat, tr', (ONext sf), sf.
  split; [exact (leaf_exec_s d (cev y :: path) c (rot_tree a b) Or 104%nat _ tr' _ Hc eq_refl eq_refl E) |].
  split; [reflexivity |]. split; [rewrite Rs; cbn [length]; lia |].
  split; [rewrite Rm; exact Hm |]. split; [rewrite Rg; exact Hg |].
  intros _. rewrite Rs, Hv. reflexivity.
Qed.

Lemma turn_calls_s : forall d path Or tr o s' lean off q1 q2 q3 q4 c1 c2 a1 loc mem glo ev,
  trees c1 = Some (rot_tree a1 (84 - a1)) -> trees c2 = Some (rot_tree (84 - a1) a1) -> 0 <= c1 -> 0 <= c2 ->
  turn Or lean off q1 q2 q3 q4 loc mem glo ev tr o s' ->
  side_says Or lean a1 off loc mem glo ev ->
  (forall y, In (q1, y) tr -> followed_s (S d) path Or c1 2 1 y)
  /\ (forall y, In (q2, y) tr -> followed_s (S d) path Or c2 2 1 y)
  /\ (forall y, ~ In (q3, y) tr) /\ (forall y, ~ In (q4, y) tr).
Proof.
  intros d path Or tr o s' lean off q1 q2 q3 q4 c1 c2 a1 loc mem glo ev T1 T2 P1 P2 H Hs.
  unfold turn in H. unfold side_says in Hs. cbv zeta in H, Hs. destruct lean.
  - destruct H as (_ & _ & _ & _ & _ & S1 & M1 & G1 & E1 & S2 & M2 & G2 & E2 & N3 & N4).
    destruct Hs as (A1 & A2 & A3 & B1 & B2 & B3).
    split; [| split; [| split; [exact (calls_at_none tr q3 N3) | exact (calls_at_none tr q4 N4)]]].
    + intros y Hy. destruct (calls_at_only tr q1 _ _ _ _ S1 M1 G1 E1 y Hy) as (Ys & Ym & Yg & Ye).
      apply (rot_called_s d path a1 (84 - a1) Or c1 y _ _ _ T1 P1 Ys).
      * rewrite Ye, Ym. exact A1.
      * rewrite Ye, Yg. exact A2.
      * rewrite Ye, Ym. exact A3.
    + intros y Hy. destruct (calls_at_only tr q2 _ _ _ _ S2 M2 G2 E2 y Hy) as (Ys & Ym & Yg & Ye).
      apply (rot_called_s d path (84 - a1) a1 Or c2 y _ _ _ T2 P2 Ys).
      * rewrite Ye, Ym, A1, A3. exact B1.
      * rewrite Ye, Yg, A2. exact B2.
      * rewrite Ye, Ym, A1, A3. exact B3.
  - destruct H as (_ & _ & _ & _ & _ & S2 & M2 & G2 & E2 & N1 & N3 & N4).
    destruct Hs as (A1 & A2 & A3).
    split; [intros y Hy; destruct (calls_at_none tr q1 N1 y Hy) |].
    split; [| split; [exact (calls_at_none tr q3 N3) | exact (calls_at_none tr q4 N4)]].
    intros y Hy. destruct (calls_at_only tr q2 _ _ _ _ S2 M2 G2 E2 y Hy) as (Ys & Ym & Yg & Ye).
    apply (rot_called_s d path (84 - a1) a1 Or c2 y _ _ _ T2 P2 Ys).
    + rewrite Ye, Ym. exact A1.
    + rewrite Ye, Yg. exact A2.
    + rewrite Ye, Ym. exact A3.
Qed.

Lemma bal_run_strict : forall Or rho f ra rb d path fuel loc st mem glo ev tr0 o s',
  trees f = Some (repos rho (bal_tree ra rb)) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  (forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) -> rho p = rho q -> p = q) ->
  (heavy_l mem (loc 0) (loc 1) = true -> side_says Or (lean_l mem (loc 0) (loc 1)) 44 40 loc mem glo ev) ->
  (heavy_l mem (loc 0) (loc 1) = false -> heavy_r mem (loc 0) (loc 1) = true ->
   side_says Or (lean_r mem (loc 0) (loc 1)) 40 44 loc mem glo ev) ->
  run uo bo Or fuel (bal_tree ra rb) (mkC loc st mem glo ev) = (tr0, o) -> outst o s' ->
  exec_s uo bo trees Env (S (S d)) path f Or fuel (mkC loc st mem glo ev) (map (rl rho) tr0) o.
Proof.
  intros Or rho f ra rb d path fuel loc st mem glo ev tr0 o s' Hf Ha Hb Ha0 Hb0 Hinj HL HR Hrun Hs'.
  pose proof (bal_ends uo bo Or ra rb fuel _ tr0 o Hrun s' Hs') as P.
  cbn [cstk cloc cmem cglo cev] in P.
  apply (exec_s_back rho (bal_tree ra rb) (S d) path f Or fuel _ tr0 o Hf eq_refl eq_refl Hinj).
  - intros q x np nr Hin. rewrite bal_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y Hin Hy. rewrite bal_calls in Hin. cbn [In] in Hin.
    unfold bal_post in P. cbv zeta in P.
    destruct (heavy_l mem (loc 0) (loc 1)) eqn:Hl.
    + destruct (turn_calls_s d path Or tr0 o s' _ 40 186%nat 196%nat 275%nat 285%nat ra rb 44 loc mem glo ev
                  Ha Hb Ha0 Hb0 P (HL eq_refl)) as (K1 & K2 & K3 & K4).
      destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- <- <- <-.
      * exact (K1 y Hy).
      * exact (K2 y Hy).
      * destruct (K3 y Hy).
      * destruct (K4 y Hy).
    + destruct (heavy_r mem (loc 0) (loc 1)) eqn:Hr.
      * destruct (turn_calls_s d path Or tr0 o s' _ 44 275%nat 285%nat 186%nat 196%nat rb ra 40 loc mem glo ev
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

Theorem bal_runs_strict : forall rho f ra rb d path loc st mem glo ev,
  trees f = Some (repos rho (bal_tree ra rb)) -> trees ra = Some (rot_tree 44 40) -> trees rb = Some (rot_tree 40 44) ->
  0 <= ra -> 0 <= rb ->
  (forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) -> rho p = rho q -> p = q) ->
  exists Or fuel tr o s',
    exec_s uo bo trees Env (S (S d)) path f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ bal_turned st loc mem glo o s'.
Proof.
  intros rho f ra rb d path loc st mem glo ev Hf Ha Hb Ha0 Hb0 Hinj.
  destruct (bal_orc_says loc mem glo ev) as [HL HR].
  destruct (bal_halts uo bo (bal_orc loc mem glo ev) ra rb (mkC loc st mem glo ev) 160%nat ltac:(lia)) as (tr0 & s' & E).
  assert (Ex : exists o, run uo bo (bal_orc loc mem glo ev) 160 (bal_tree ra rb) (mkC loc st mem glo ev) = (tr0, o)
                         /\ outst o s').
  { destruct E as [E | E]; eexists; (split; [exact E | reflexivity]). }
  destruct Ex as (o & Hrun & Hs').
  pose proof (bal_run_strict (bal_orc loc mem glo ev) rho f ra rb d path 160%nat loc st mem glo ev tr0 o s'
                Hf Ha Hb Ha0 Hb0 Hinj HL HR Hrun Hs') as He.
  exists (bal_orc loc mem glo ev), 160%nat, (map (rl rho) tr0), o, s'.
  split; [exact He |]. split; [exact Hs' |].
  exact (bal_turns uo bo trees tbl rho f ra rb (S d) _ 160%nat _ _ o Hf Ha Hb Ha0 Hb0
           (exec_s_exec_r uo bo trees tbl Env _ _ _ _ _ _ _ _ He) s' Hs').
Qed.

End Strict.

Print Assumptions bal_runs_strict.

Theorem bals_all_strict : forall wasm fs f ra rb,
  In (f, ra, rb, true) (bals_all wasm fs) ->
  forall uo bo Env d path loc st mem glo ev,
  exists Or fuel tr o s',
    exec_s uo bo (tab (module_trees wasm)) Env (S (S d)) path f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ bal_turned st loc mem glo o s'.
Proof.
  intros wasm fs f ra rb H uo bo Env d path loc st mem glo ev.
  unfold bals_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[f' ra'] rb'] & E & _). cbn [fst snd] in E. injection E as -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_inj wasm _ f E1) as (_ & rho & T1 & Hinj). destruct (tab_at wasm ra _ E2) as [Ha0 T2].
  destruct (tab_at wasm rb _ E3) as [Hb0 T3].
  exact (bal_runs_strict uo bo (tab (module_trees wasm)) [] Env rho f ra rb d path loc st mem glo ev
           T1 T2 T3 Ha0 Hb0 Hinj).
Qed.

Print Assumptions bals_all_strict.
