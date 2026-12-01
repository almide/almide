(* Almide trust spine — the insert routine, entered in frames: THE MODULE'S
   OWN EXECUTION of it is there.

   GuardPartInsRuns.v exhibits, from any node of a table whose child words
   come to no cycle, an execution of the insert routine that follows its
   calls (the comparison, itself, the balancing routine) -- each entered
   with its operands in its first locals and whatever else. Here each is
   entered in its FRAME (the operands, zeros, an empty stack), so the
   execution is an `exec_s` (GuardPartModBack.v): the kind that is the
   module's own.

     ins_leaf_strict   on a node of 0 (no call).
     ins_strict_at, ins_strict
                       from any node no greater than the count, under the
                       premises of GuardPartInsRuns.v.
     inss_string_strict
                       of an insert routine the kernel's lists answer
                       `true` for, the comparison the strings' order.

   NOT SAID: more than GuardPartInsRuns.v says of the routine. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartModExec GuardPartModBack
  GuardPartStrictBal.
Import ListNotations.
Open Scope Z_scope.

Section Strict.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable Env : list nat -> orc.

Variable f cmp bal ra rb : Z.
Variable tc : list node.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some tc.
Hypothesis Hcc : calls tc = [].
Hypothesis Hco : oposs tc = [].
Hypothesis Hcr : forall O loc m glo ev, exists F tr o s' v rest,
  run uo bo O F tc (mkC loc [] m glo ev) = (tr, o) /\ outst o s' /\ cmem s' = m /\ cglo s' = glo
  /\ cstk s' = v :: rest.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.
Hypothesis Hif : forall p q, In p (poss (ins_tree cmp f bal)) -> In q (poss (ins_tree cmp f bal)) ->
  rhof p = rhof q -> p = q.
Hypothesis Hib : forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) ->
  rhob p = rhob q -> p = q.

(* The insert routine on a node of 0: no call. *)
Lemma ins_leaf_strict : forall Or rho g cmp0 bal0 d path loc st mem0 glo ev,
  trees g = Some (repos rho (ins_tree cmp0 g bal0)) ->
  (forall p q, In p (poss (ins_tree cmp0 g bal0)) -> In q (poss (ins_tree cmp0 g bal0)) -> rho p = rho q -> p = q) ->
  u32 (loc 1) = 0 ->
  exists tr s',
    exec_s uo bo trees Env (S d) path g Or 105 (mkC loc st mem0 glo ev) tr (ORet s')
    /\ cstk s' = [ins_n mem0 (loc 0)] /\ cmem s' = ins_leaf mem0 (loc 0) (loc 5) /\ cglo s' = glo /\ cev s' = ev.
Proof using.
  intros Or rho g cmp0 bal0 d path loc st mem0 glo ev Hg Hinj H0.
  destruct (ins_halts uo bo Or cmp0 g bal0 (mkC loc st mem0 glo ev) 105%nat ltac:(lia)) as (tr0 & s' & E).
  assert (Ex : exists o, run uo bo Or 105 (ins_tree cmp0 g bal0) (mkC loc st mem0 glo ev) = (tr0, o) /\ outst o s').
  { destruct E as [E | E]; eexists; (split; [exact E | reflexivity]). }
  destruct Ex as (o & Hrun & Hs').
  pose proof (ins_ends uo bo Or cmp0 g bal0 105%nat _ tr0 o Hrun s' Hs') as P.
  cbn [cstk cloc cmem cglo cev] in P. unfold ins_post in P. cbv zeta in P.
  assert (Eq0 : (u32 (loc 1) =? 0) = true) by (apply Z.eqb_eq; exact H0).
  rewrite Eq0 in P.
  destruct P as (Ho & Hst & Hm & Hgl & He & N1 & N2 & N3 & N4). subst o.
  exists (map (rl rho) tr0), s'.
  split; [| split; [exact Hst | split; [exact Hm | split; [exact Hgl | exact He]]]].
  apply (exec_s_back uo bo trees Env rho (ins_tree cmp0 g bal0) d path g Or 105%nat _ tr0 (ORet s') Hg eq_refl eq_refl Hinj).
  - intros q x np nr Hin. rewrite ins_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y Hin Hy. rewrite ins_calls in Hin. cbn [In] in Hin. exfalso.
    destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- _ _ _.
    + exact (calls_at_none tr0 _ N1 y Hy).
    + exact (calls_at_none tr0 _ N2 y Hy).
    + exact (calls_at_none tr0 _ N3 y Hy).
    + exact (calls_at_none tr0 _ N4 y Hy).
Qed.

(* The table, the memory it lies in, its count, and the number of a slot. *)
Variable t : Z.
Variable mem : Z -> Z.
Variable c : Z.
Variable rk : Z -> nat.
Hypothesis HB : arr_fits c t.
Hypothesis HK : kids_ok c t mem.
Hypothesis Hrk : forall i, 1 <= i <= c ->
  (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat.

Lemma ins_strict_at : forall n path loc st glo ev,
  loc 0 = t -> u32 (loc 1) <= c -> (rk (u32 (loc 1%Z)) < n)%nat ->
  exists Or fuel tr o s',
    exec_s uo bo trees Env (S (S n)) path f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof using tbl Hf Hb Hra Hrb Hc Hcc Hco Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Hif Hib HB HK Hrk.
  induction n as [| n IH]; intros path loc st glo ev Ht Hx Hr; [lia |].
  set (O0 := mkO (fun _ => mem) (fun _ => glo) (fun _ _ => 0)).
  destruct (Z.eq_dec (u32 (loc 1)) 0) as [E0 | N0].
  - (* a node of 0: no call *)
    destruct (ins_leaf_strict O0 rhof f cmp bal (S (S n)) path loc st mem glo ev Hf Hif E0)
      as (tr & s' & He & Hs & _ & Hg & _).
    exists O0, 105%nat, tr, (ORet s'), s'.
    split; [exact He |]. split; [reflexivity |]. split; [exact Hg |]. eexists; eexists; exact Hs.
  - pose proof (u32_range (loc 1)) as Bx.
    assert (X1 : 1 <= u32 (loc 1) <= c) by lia.
    assert (Es : u32 (slot t (loc 1)) = u32 t + 16 * u32 (loc 1)) by (apply (slot_at c t HB); exact Hx).
    (* the comparison's run *)
    set (kx := ins_key mem t (loc 1) (loc 2) (loc 3) (loc 4)).
    set (locc := floc 2 (kx :: loc 6 :: st)).
    destruct (Hcr O0 locc mem glo 0%nat) as (Fc & trc & oc & sc & v & restc & Rc & Oc & Mc & Gc & Sc).
    (* the side its answer sends the routine to *)
    assert (Hsel : exists fld q q', (fld = 40 \/ fld = 44)
              /\ ((q = 147%nat /\ q' = 184%nat) \/ (q = 184%nat /\ q' = 147%nat))
              /\ (forall O' tr o s', oval O' ev 0%nat = v ->
                    (if s32 (oval O' ev 0%nat) <? s32 0 then ins_side O' st 40 147 184 loc ev tr o s'
                     else ins_side O' st 44 184 147 loc ev tr o s') -> ins_side O' st fld q q' loc ev tr o s')
              /\ (forall O' tr, oval O' ev 0%nat = v ->
                    (if s32 (oval O' ev 0%nat) <? s32 0 then map cglo (calls_at tr 147) = [oglo O' ev]
                     else map cglo (calls_at tr 184) = [oglo O' ev]) -> map cglo (calls_at tr q) = [oglo O' ev])).
    { destruct (s32 v <? s32 0) eqn:Sg.
      - exists 40, 147%nat, 184%nat. split; [left; reflexivity |]. split; [left; split; reflexivity |]. split.
        + intros O' tr o s' Hv H. rewrite Hv, Sg in H. exact H.
        + intros O' tr Hv H. rewrite Hv, Sg in H. exact H.
      - exists 44, 184%nat, 147%nat. split; [right; reflexivity |]. split; [right; split; reflexivity |]. split.
        + intros O' tr o s' Hv H. rewrite Hv, Sg in H. exact H.
        + intros O' tr Hv H. rewrite Hv, Sg in H. exact H. }
    destruct Hsel as (fld & q & q' & Hfld & Hq & Sel1 & Sel2).
    (* the child on that side: a slot of a smaller number *)
    remember (word mem (u32 (slot t (loc 1)) + fld)) as w eqn:Dw.
    assert (Ew : w = word mem (u32 t + 16 * u32 (loc 1) + fld)) by (rewrite Dw, Es; reflexivity).
    assert (Hw : w <= c /\ (rk w < rk (u32 (loc 1%Z)))%nat).
    { rewrite Ew. destruct (HK (u32 (loc 1)) ltac:(lia)) as [K1 K2]. destruct (Hrk (u32 (loc 1%Z)) X1) as [R1 R2].
      destruct Hfld as [Ef | Ef]; rewrite Ef; split; assumption. }
    destruct Hw as [Hwc Hwr].
    assert (Uw : u32 w = w) by (rewrite Dw; apply word_u32).
    set (loc2 := floc 7 [loc 6; loc 5; loc 4; loc 3; loc 2; w; t; slot t (loc 1)]).
    destruct (IH (S ev :: path) loc2 [] glo 0%nat eq_refl ltac:(change (loc2 1) with w; rewrite Uw; exact Hwc)
                ltac:(change (loc2 1) with w; rewrite Uw; lia))
      as (O2 & F2 & tr2 & o2 & s2 & E2 & Out2 & G2 & r2 & rest2 & St2).
    (* the balancing routine's run, in the memory with the child stored *)
    set (M1 := mstore (cmem s2) 4 (u32 (slot t (loc 1)) + fld) r2).
    set (locb := floc 2 (loc 1 :: t :: st)).
    destruct (bal_runs_strict uo bo trees tbl Env rhob bal ra rb n (S (S ev) :: path) locb [] M1 glo 0%nat
                Hb Hra Hrb Hra0 Hrb0 Hib)
      as (Ob & Fb & trb & ob & sb & Eb & Outb & Tb).
    destruct (bal_turned_top _ _ _ _ _ _ Tb) as (Gb & rbv & restb & Stb).
    (* the oracle: what those three runs end in *)
    set (Or := mkO (fun k => if Nat.eqb k ev then mem else if Nat.eqb k (S ev) then cmem s2 else cmem sb)
                   (fun _ => glo)
                   (fun k _ => if Nat.eqb k ev then v else if Nat.eqb k (S ev) then r2 else rbv)).
    assert (F1 : Nat.eqb (S ev) ev = false) by (apply Nat.eqb_neq; lia).
    assert (F2' : Nat.eqb (S (S ev)) ev = false) by (apply Nat.eqb_neq; lia).
    assert (F3 : Nat.eqb (S (S ev)) (S ev) = false) by (apply Nat.eqb_neq; lia).
    assert (Om0 : omem Or ev = mem) by (unfold Or; cbn [omem]; rewrite Nat.eqb_refl; reflexivity).
    assert (Om1 : omem Or (S ev) = cmem s2) by (unfold Or; cbn [omem]; rewrite F1, Nat.eqb_refl; reflexivity).
    assert (Om2 : omem Or (S (S ev)) = cmem sb) by (unfold Or; cbn [omem]; rewrite F2', F3; reflexivity).
    assert (Ov0 : oval Or ev 0%nat = v) by (unfold Or; cbn [oval]; rewrite Nat.eqb_refl; reflexivity).
    assert (Ov1 : oval Or (S ev) 0%nat = r2) by (unfold Or; cbn [oval]; rewrite F1, Nat.eqb_refl; reflexivity).
    assert (Ov2 : oval Or (S (S ev)) 0%nat = rbv) by (unfold Or; cbn [oval]; rewrite F2', F3; reflexivity).
    assert (Og : forall k, oglo Or k = glo) by (intros k; reflexivity).
    (* the routine's own run with that oracle *)
    destruct (ins_halts uo bo Or cmp f bal (mkC loc st mem glo ev) 105%nat ltac:(lia)) as (tr0 & s' & E).
    assert (Ex : exists o, run uo bo Or 105 (ins_tree cmp f bal) (mkC loc st mem glo ev) = (tr0, o) /\ outst o s').
    { destruct E as [E | E]; eexists; (split; [exact E | reflexivity]). }
    destruct Ex as (o & Hrun & Hs').
    assert (Ho : o <> OFuel) by (intros ->; exact Hs').
    pose proof (ins_ends uo bo Or cmp f bal 105%nat _ tr0 o Hrun s' Hs') as P.
    pose proof (ins_glo uo bo Or cmp f bal 105%nat _ tr0 o Hrun Ho) as G.
    cbn [cstk cloc cmem cglo cev] in P, G. unfold ins_post in P. unfold ins_glo_post in G. cbv zeta in P.
    assert (Eq0 : (u32 (loc 1) =? 0) = false) by (apply Z.eqb_neq; exact N0).
    rewrite Eq0 in P, G. rewrite Ht in P.
    destruct P as (C1s & C1m & C1e & P). destruct G as (C1g & G2' & C3g).
    pose proof (Sel1 Or tr0 o s' Ov0 P) as Sd. pose proof (Sel2 Or tr0 Ov0 G2') as C2g.
    unfold ins_side in Sd. cbv zeta in Sd. rewrite Ht in Sd.
    destruct Sd as (C2s & C2m & C2e & N2 & C3s & C3m & C3e & Hoo & Sst & Sm & Sg' & Sev).
    rewrite Om0 in C2s, C2m. rewrite Om1, Ov1 in C3m. rewrite Og in C2g, C3g.
    (* each call it comes to is followed *)
    assert (K1 : forall y, In (109%nat, y) tr0 -> followed_s uo bo trees Env (S (S n)) path Or cmp 2%nat 1%nat y).
    { intros y Hy. pose proof (in_calls_at tr0 109%nat y Hy) as Iy.
      destruct (one_call _ _ _ _ _ C1s C1m C1e C1g) as (y1 & L1 & Y1s & Y1m & Y1e & Y1g).
      rewrite L1 in Iy. cbn [In] in Iy. destruct Iy as [<- | []].
      split; [rewrite Y1s; cbn [length]; lia |]. split; [lia |]. split; [exact Hc0 |].
      exists O0, Fc, trc, oc, sc.
      split; [unfold frame; rewrite Y1s, Y1m, Y1g, Y1e;
              exact (leaf_exec_s uo bo trees Env (S n) (ev :: path) cmp tc O0 Fc _ trc oc Hc Hcc Hco Rc) |].
      split; [exact Oc |]. split; [rewrite Sc; cbn [length]; lia |].
      rewrite Y1e, Om0, Og, Ov0.
      split; [symmetry; exact Mc |]. split; [symmetry; exact Gc |]. intros _. rewrite Sc. reflexivity. }
    assert (K2 : forall y, In (q, y) tr0 -> followed_s uo bo trees Env (S (S n)) path Or f 7%nat 1%nat y).
    { intros y Hy. pose proof (in_calls_at tr0 q y Hy) as Iy.
      destruct (one_call _ _ _ _ _ C2s C2m C2e C2g) as (y2 & L2 & Y2s & Y2m & Y2e & Y2g).
      rewrite L2 in Iy. cbn [In] in Iy. destruct Iy as [<- | []].
      split; [rewrite Y2s; cbn [length]; lia |]. split; [lia |]. split; [exact Hf0 |].
      exists O2, F2, tr2, o2, s2.
      split; [unfold frame; rewrite Y2s, Y2m, Y2g, Y2e; rewrite <- Dw; exact E2 |].
      split; [exact Out2 |]. split; [rewrite St2; cbn [length]; lia |].
      rewrite Y2e, Om1, Og, Ov1.
      split; [reflexivity |]. split; [symmetry; exact G2 |]. intros _. rewrite St2. reflexivity. }
    assert (K3 : forall y, In (194%nat, y) tr0 -> followed_s uo bo trees Env (S (S n)) path Or bal 2%nat 1%nat y).
    { intros y Hy. pose proof (in_calls_at tr0 194%nat y Hy) as Iy.
      destruct (one_call _ _ _ _ _ C3s C3m C3e C3g) as (y3 & L3 & Y3s & Y3m & Y3e & Y3g).
      rewrite L3 in Iy. cbn [In] in Iy. destruct Iy as [<- | []].
      split; [rewrite Y3s; cbn [length]; lia |]. split; [lia |]. split; [exact Hb0 |].
      exists Ob, Fb, trb, ob, sb.
      split; [unfold frame; rewrite Y3s, Y3m, Y3g, Y3e; exact Eb |].
      split; [exact Outb |]. split; [rewrite Stb; cbn [length]; lia |].
      rewrite Y3e, Om2, Og, Ov2.
      split; [reflexivity |]. split; [symmetry; exact Gb |]. intros _. rewrite Stb. reflexivity. }
    exists Or, 105%nat, (map (rl rhof) tr0), o, s'.
    split; [| split; [exact Hs' | split; [rewrite Sg'; apply Og | rewrite Sst; eexists; eexists; reflexivity]]].
    apply (exec_s_back uo bo trees Env rhof (ins_tree cmp f bal) (S (S n)) path f Or 105%nat _ tr0 o Hf eq_refl eq_refl Hif).
    + intros q0 x np nr Hin. rewrite ins_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- _ _ _; apply has_in; reflexivity.
    + exact Hrun.
    + intros q0 x np nr y Hin Hy. rewrite ins_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- <- <- <-.
      * exact (K1 y Hy).
      * destruct Hq as [[Q1 Q2] | [Q1 Q2]]; subst q q'; [exact (K2 y Hy) | exfalso; exact (calls_at_none tr0 _ N2 y Hy)].
      * destruct Hq as [[Q1 Q2] | [Q1 Q2]]; subst q q'; [exfalso; exact (calls_at_none tr0 _ N2 y Hy) | exact (K2 y Hy)].
      * exact (K3 y Hy).
Qed.

(* From any state with the table and a node no greater than the count. *)
Theorem ins_strict : forall path loc st glo ev,
  loc 0 = t -> u32 (loc 1) <= c ->
  exists d Or fuel tr o s',
    exec_s uo bo trees Env d path f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof using tbl Hf Hb Hra Hrb Hc Hcc Hco Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Hif Hib HB HK Hrk.
  intros path loc st glo ev Ht Hx.
  destruct (ins_strict_at (S (rk (u32 (loc 1%Z)))) path loc st glo ev Ht Hx ltac:(lia))
    as (Or & fuel & tr & o & s' & H).
  exists (S (S (S (rk (u32 (loc 1%Z)))))), Or, fuel, tr, o, s'. exact H.
Qed.

End Strict.

Print Assumptions ins_strict.

Theorem inss_string_strict : forall wasm cs fs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo Env t mem c (rk : Z -> nat),
    arr_fits c t -> kids_ok c t mem ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    forall path loc st glo ev, loc 0 = t -> u32 (loc 1) <= c ->
    exists d Or fuel tr o s',
      exec_s uo bo (tab (module_trees wasm)) Env d path f Or fuel (mkC loc st mem glo ev) tr o
      /\ outst o s' /\ cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof.
  intros wasm cs fs f cmp bal ra rb H Hcm uo bo Env t mem c rk HB HK Hrk path loc st glo ev Ht Hx.
  unfold inss_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[f' cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E4]. apply andb_true_iff in E. destruct E as [E E3].
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_inj wasm _ f E1) as (F0 & rhof & T1 & Hif).
  destruct (same_upto_inj wasm _ bal E2) as (B0 & rhob & T2 & Hib).
  destruct (tab_at wasm ra _ E3) as [Ra0 T3]. destruct (tab_at wasm rb _ E4) as [Rb0 T4].
  unfold cmps_all in Hcm. cbv zeta in Hcm.
  apply in_map_iff in Hcm. destruct Hcm as (c' & Ec & _). injection Ec as -> Ec.
  destruct (tab_at wasm cmp _ Ec) as [C0 T5].
  exact (ins_strict uo bo (tab (module_trees wasm)) [] Env f cmp bal ra rb cmp_tree rhof rhob T1 T2 T3 T4 T5
           eq_refl eq_refl (cmp_tree_runs uo bo) F0 B0 Ra0 Rb0 C0 Hif Hib t mem c rk HB HK Hrk path loc st glo ev Ht Hx).
Qed.

Print Assumptions inss_string_strict.
