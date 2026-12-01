(* Almide trust spine — the insertion into a keyed table's tree HAS an
   execution that follows its calls, when the tree has no cycle.

   GuardPartInsFrame.v speaks of every execution of the insert routine that
   follows its calls: where it writes, what it keeps. It does not say there
   is one, and of a table whose child words lead round in a cycle there is
   none. GuardPartFirstPut.v says there is one for a node of 0. Here, for
   any node:

     the premise    a number `rk` for every slot such that, for the slots 1
                    to the count, each child word holds a slot of a smaller
                    number (so no walk down the child words comes back);
                    the child words of slots 0 to the count hold numbers no
                    greater than the count (`kids_ok`); the slots lie in the
                    address space; and the comparison the routine calls is a
                    tree that makes no call and has, from any locals, memory
                    and globals, a run ending in a state with that memory,
                    those globals and a value.

     ins_glo        the globals at the routine's three calls: at the
                    comparison those it was entered with, at the call of
                    itself those the oracle gave after the comparison, at
                    the balancing routine those it gave after that.
     ins_runs_at    then from any locals with the table and a node no
                    greater than the count, any stack, any globals: an
                    execution that follows the comparison into its run,
                    the call of itself into an execution of the same kind
                    on the child (by induction on `rk`), and the balancing
                    routine into its run with its rotations followed
                    (GuardPartBalRuns.v) is THERE, and it ends in a state
                    with a value on the stack and the globals as they were.
     inss_string_runs
                    of a module's functions: `inss_whole` answers `true`
                    for the insert routine and `cmps_all` for its
                    comparison (the strings' order of GuardPartCmp.v, whose
                    run from any stack is GuardPartCmpOn.v's): under the
                    premise on the table, the execution is there.

   With GuardPartInsFrame.v's `ins_frame` -- said of every such execution --
   the one that is there writes only the count word and slots 0 to the count
   and one, and keeps `kids_ok`.

   NOT SAID: that the premise holds of a table the compiler's code built, or
   that the insertion keeps it. It does NOT always: a table may meet every premise here -- no cycle among them -- and the put leave one with a cycle: when a
   node is the child of two nodes and a height word is stale, a rotation makes one. What would keep the
   premise is that the nodes are a TREE (no node the child of two) and that every height word is one more
   than the taller child's; neither is proved;
   that the callees of the execution shown start with their other locals 0
   (GuardCalleeExec.v's `entered` asks only the operands of them; the five
   trees write those locals before they read them); the
   routine that puts a key when the table is full (its calls of the
   allocator and of the routine that gives a block up are not followed
   here); a comparison other than the strings' order at the level of a
   module (the section takes any tree with the run described). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut.
Import ListNotations.
Open Scope Z_scope.

Lemma one_call : forall (l : list cst) a b c d,
  map cstk l = [a] -> map cmem l = [b] -> map cev l = [c] -> map cglo l = [d] ->
  exists y, l = [y] /\ cstk y = a /\ cmem y = b /\ cev y = c /\ cglo y = d.
Proof.
  intros l a b c d Hs Hm He Hg.
  destruct l as [| y [| y' l']]; cbn [map] in Hs, Hm, He, Hg; try discriminate.
  injection Hs as Hs. injection Hm as Hm. injection He as He. injection Hg as Hg.
  exists y. split; [reflexivity |]. split; [exact Hs |]. split; [exact Hm |]. split; [exact He | exact Hg].
Qed.

Lemma bal_turned_top : forall st loc mem glo o s',
  bal_turned st loc mem glo o s' -> cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof.
  intros st loc mem glo o s' H. unfold bal_turned in H. cbv zeta in H.
  destruct (heavy_l mem (loc 0) (loc 1)); [| destruct (heavy_r mem (loc 0) (loc 1))];
    destruct H as (_ & Hs & _ & Hg); (split; [exact Hg |]); eexists; eexists; exact Hs.
Qed.

(* ── the globals at the routine's calls ── *)

Section Glo.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition ins_glo_post (loc glo : Z -> Z) (ev : nat) (tr : trace) : Prop :=
  if u32 (loc 1) =? 0 then True
  else map cglo (calls_at tr 109) = [glo]
       /\ (if s32 (oval O ev 0%nat) <? s32 0
           then map cglo (calls_at tr 147) = [oglo O ev]
           else map cglo (calls_at tr 184) = [oglo O ev])
       /\ map cglo (calls_at tr 194) = [oglo O (S ev)].

Ltac in_norm :=
  cbv beta iota zeta delta [evals eval1 ins_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    ins_post ins_side ins_n ins_leaf ins_key word slot ins_glo_post].

Ltac in_nf c :=
  eval cbv beta iota zeta delta [evals eval1 ins_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    ins_post ins_side ins_n ins_leaf ins_key word slot ins_glo_post] in c.

Ltac in_split c :=
  let c' := in_nf c in
  match goal with
  | |- context [is0 (if c' then 1 else 0)] => destruct c' eqn:?
  end;
  [change (is0 1) with false | change (is0 0) with true]; in_norm.

Lemma ins_glo : forall cmp self bal f s tr o,
  run uo bo O f (ins_tree cmp self bal) s = (tr, o) -> o <> OFuel ->
  ins_glo_post (cloc s) (cglo s) (cev s) tr.
Proof.
  intros cmp self bal f [loc stk mem glo ev] tr o E Ho.
  pose proof (run_evals uo bo O f (ins_tree cmp self bal) _ tr o
                (eq_refl : loopfree (ins_tree cmp self bal) = true) E Ho) as Ev.
  clear E Ho. cbn [cstk cloc cmem cglo cev]. revert Ev. in_norm.
  in_split (u32 (loc 1) =? 0).
  - intros _. exact I.
  - in_split (s32 (oval O ev 0%nat) <? s32 0);
      (intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- _]; in_norm; repeat split).
Qed.

End Glo.

(* ── the execution ── *)

Section Runs.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable f cmp bal ra rb : Z.
Variable tc : list node.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some tc.
Hypothesis Hcc : calls tc = [].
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

(* The table, the memory it lies in, its count, and the number of a slot. *)
Variable t : Z.
Variable mem : Z -> Z.
Variable c : Z.
Variable rk : Z -> nat.
Hypothesis HB : arr_fits c t.
Hypothesis HK : kids_ok c t mem.
Hypothesis Hrk : forall i, 1 <= i <= c ->
  (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat.

Lemma ins_runs_at : forall n loc st glo ev,
  loc 0 = t -> u32 (loc 1) <= c -> (rk (u32 (loc 1%Z)) < n)%nat ->
  exists Or fuel tr o s',
    exec_r uo bo trees tbl (S (S n)) f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof using Hf Hb Hra Hrb Hc Hcc Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Hif Hib HB HK Hrk.
  induction n as [| n IH]; intros loc st glo ev Ht Hx Hr; [lia |].
  set (O0 := mkO (fun _ => mem) (fun _ => glo) (fun _ _ => 0)).
  destruct (Z.eq_dec (u32 (loc 1)) 0) as [E0 | N0].
  - (* a node of 0: no call *)
    destruct (ins_leaf_exec uo bo trees tbl O0 rhof f cmp bal (S (S n)) loc st mem glo ev Hf Hif E0)
      as (tr & s' & He & Hs & _ & Hg & _).
    exists O0, 105%nat, tr, (ORet s'), s'.
    split; [exact He |]. split; [reflexivity |]. split; [exact Hg |]. eexists; eexists; exact Hs.
  - pose proof (u32_range (loc 1)) as Bx.
    assert (X1 : 1 <= u32 (loc 1) <= c) by lia.
    assert (Es : u32 (slot t (loc 1)) = u32 t + 16 * u32 (loc 1)) by (apply (slot_at c t HB); exact Hx).
    (* the comparison's run *)
    set (kx := ins_key mem t (loc 1) (loc 2) (loc 3) (loc 4)).
    set (locc := fun i : Z => if i =? 0 then loc 6 else kx).
    destruct (Hcr O0 locc mem glo ev) as (Fc & trc & oc & sc & v & restc & Rc & Oc & Mc & Gc & Sc).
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
    set (loc2 := fun i : Z => if i =? 0 then t else if i =? 1 then w else if i =? 2 then loc 2
                   else if i =? 3 then loc 3 else if i =? 4 then loc 4 else if i =? 5 then loc 5 else loc 6).
    destruct (IH loc2 [] glo ev eq_refl ltac:(change (loc2 1) with w; rewrite Uw; exact Hwc)
                ltac:(change (loc2 1) with w; rewrite Uw; lia))
      as (O2 & F2 & tr2 & o2 & s2 & E2 & Out2 & G2 & r2 & rest2 & St2).
    (* the balancing routine's run, in the memory with the child stored *)
    set (M1 := mstore (cmem s2) 4 (u32 (slot t (loc 1)) + fld) r2).
    set (locb := fun i : Z => if i =? 0 then t else loc 1).
    destruct (bal_runs_turned uo bo trees tbl rhob bal ra rb n locb [] M1 glo ev Hb Hra Hrb Hra0 Hrb0 Hib)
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
    assert (K1 : forall y, In (109%nat, y) tr0 -> followed uo bo trees tbl (S (S n)) Or cmp 2%nat 1%nat y).
    { intros y Hy. pose proof (in_calls_at tr0 109%nat y Hy) as Iy.
      destruct (one_call _ _ _ _ _ C1s C1m C1e C1g) as (y1 & L1 & Y1s & Y1m & Y1e & Y1g).
      rewrite L1 in Iy. cbn [In] in Iy. destruct Iy as [<- | []].
      split; [rewrite Y1s; cbn [length]; lia |].
      left. split; [exact Hc0 |].
      exists O0, Fc, (mkC locc [] mem glo ev), trc, oc, sc.
      split; [cbn [exec_r]; exists tc; split; [exact Hc | split; [exact Rc | rewrite Hcc; intros ? ? ? ? ? []]] |].
      split.
      { unfold entered. cbn [cmem cglo cloc]. rewrite Y1m, Y1g, Y1s.
        split; [reflexivity | split; [reflexivity |]].
        intros i Hi. destruct i as [| [| i]]; try lia; reflexivity. }
      split; [exact Oc |].
      unfold handed_back. rewrite Y1e, Om0, Og, Ov0.
      split; [symmetry; exact Mc |]. split; [symmetry; exact Gc |]. intros _. exists restc. exact Sc. }
    assert (K2 : forall y, In (q, y) tr0 -> followed uo bo trees tbl (S (S n)) Or f 7%nat 1%nat y).
    { intros y Hy. pose proof (in_calls_at tr0 q y Hy) as Iy.
      destruct (one_call _ _ _ _ _ C2s C2m C2e C2g) as (y2 & L2 & Y2s & Y2m & Y2e & Y2g).
      rewrite L2 in Iy. cbn [In] in Iy. destruct Iy as [<- | []].
      split; [rewrite Y2s; cbn [length]; lia |].
      left. split; [exact Hf0 |].
      exists O2, F2, (mkC loc2 [] mem glo ev), tr2, o2, s2.
      split; [exact E2 |].
      split.
      { unfold entered. cbn [cmem cglo cloc]. rewrite Y2m, Y2g, Y2s. rewrite <- Dw.
        split; [reflexivity | split; [reflexivity |]].
        intros i Hi. destruct i as [| [| [| [| [| [| [| i]]]]]]]; try lia; reflexivity. }
      split; [exact Out2 |].
      unfold handed_back. rewrite Y2e, Om1, Og, Ov1.
      split; [reflexivity |]. split; [symmetry; exact G2 |]. intros _. exists rest2. exact St2. }
    assert (K3 : forall y, In (194%nat, y) tr0 -> followed uo bo trees tbl (S (S n)) Or bal 2%nat 1%nat y).
    { intros y Hy. pose proof (in_calls_at tr0 194%nat y Hy) as Iy.
      destruct (one_call _ _ _ _ _ C3s C3m C3e C3g) as (y3 & L3 & Y3s & Y3m & Y3e & Y3g).
      rewrite L3 in Iy. cbn [In] in Iy. destruct Iy as [<- | []].
      split; [rewrite Y3s; cbn [length]; lia |].
      left. split; [exact Hb0 |].
      exists Ob, Fb, (mkC locb [] M1 glo ev), trb, ob, sb.
      split; [exact Eb |].
      split.
      { unfold entered. cbn [cmem cglo cloc]. rewrite Y3m, Y3g, Y3s.
        split; [reflexivity | split; [reflexivity |]].
        intros i Hi. destruct i as [| [| i]]; try lia; reflexivity. }
      split; [exact Outb |].
      unfold handed_back. rewrite Y3e, Om2, Og, Ov2.
      split; [reflexivity |]. split; [symmetry; exact Gb |]. intros _. exists restb. exact Stb. }
    exists Or, 105%nat, (map (rl rhof) tr0), o, s'.
    split; [| split; [exact Hs' | split; [rewrite Sg'; apply Og | rewrite Sst; eexists; eexists; reflexivity]]].
    apply (exec_r_repos_back uo bo trees tbl rhof (ins_tree cmp f bal) (S (S n)) f Or 105%nat _ tr0 o Hf eq_refl Hif).
    + intros q0 x np nr Hin. rewrite ins_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- _ _ _; apply has_in; reflexivity.
    + exact Hrun.
    + intros q0 x np nr y Hin Hy. rewrite ins_calls in Hin. cbn [In] in Hin.
      change (followed uo bo trees tbl (S (S n)) Or x np nr y).
      destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- <- <- <-.
      * exact (K1 y Hy).
      * destruct Hq as [[Q1 Q2] | [Q1 Q2]]; subst q q'; [exact (K2 y Hy) | exfalso; exact (calls_at_none tr0 _ N2 y Hy)].
      * destruct Hq as [[Q1 Q2] | [Q1 Q2]]; subst q q'; [exfalso; exact (calls_at_none tr0 _ N2 y Hy) | exact (K2 y Hy)].
      * exact (K3 y Hy).
Qed.

(* From any state with the table and a node no greater than the count. *)
Theorem ins_runs : forall loc st glo ev,
  loc 0 = t -> u32 (loc 1) <= c ->
  exists d Or fuel tr o s',
    exec_r uo bo trees tbl d f Or fuel (mkC loc st mem glo ev) tr o
    /\ outst o s' /\ cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof using Hf Hb Hra Hrb Hc Hcc Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Hif Hib HB HK Hrk.
  intros loc st glo ev Ht Hx.
  destruct (ins_runs_at (S (rk (u32 (loc 1%Z)))) loc st glo ev Ht Hx ltac:(lia))
    as (Or & fuel & tr & o & s' & H).
  exists (S (S (S (rk (u32 (loc 1%Z)))))), Or, fuel, tr, o, s'. exact H.
Qed.

End Runs.

Print Assumptions ins_glo.
Print Assumptions ins_runs.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* The strings' order has, from any locals, memory and globals, the run the
   section asks of the comparison. *)
Lemma cmp_tree_runs : forall uo bo O loc m glo ev, exists F tr o s' v rest,
  run uo bo O F cmp_tree (mkC loc [] m glo ev) = (tr, o) /\ outst o s' /\ cmem s' = m /\ cglo s' = glo
  /\ cstk s' = v :: rest.
Proof.
  intros uo bo O loc m glo ev.
  destruct (cmp_runs_on uo bo O loc [] m glo ev) as (F & tr & o & E & s' & Hs & Hm & Hg & _).
  exists F, tr, o, s'.
  destruct Hs as [[-> Hs] | [-> Hs]]; eexists; eexists;
    (split; [exact E |]); (split; [reflexivity |]); (split; [exact Hm |]); (split; [exact Hg | exact Hs]).
Qed.

(* Of an insert routine `inss_whole` answers `true` for whose comparison
   `cmps_all` answers `true` for. *)
Theorem inss_string_runs : forall wasm cs fs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl t mem c (rk : Z -> nat),
    arr_fits c t -> kids_ok c t mem ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    forall loc st glo ev, loc 0 = t -> u32 (loc 1) <= c ->
    exists d Or fuel tr o s',
      exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel (mkC loc st mem glo ev) tr o
      /\ outst o s' /\ cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof.
  intros wasm cs fs f cmp bal ra rb H Hcm uo bo tbl t mem c rk HB HK Hrk loc st glo ev Ht Hx.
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
  exact (ins_runs uo bo (tab (module_trees wasm)) tbl f cmp bal ra rb cmp_tree rhof rhob T1 T2 T3 T4 T5
           eq_refl (cmp_tree_runs uo bo) F0 B0 Ra0 Rb0 C0 Hif Hib t mem c rk HB HK Hrk loc st glo ev Ht Hx).
Qed.

Print Assumptions inss_string_runs.
