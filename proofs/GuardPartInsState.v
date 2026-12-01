(* Almide trust spine — the STATE the insertion into a keyed table's tree
   ends in, said whole: a function of the state it was entered in.

   GuardPartInsFrame.v says where an insertion writes and what it keeps: a
   frame and an invariant. Here, for a table whose keys are compared by the
   strings' order (GuardPartCmp.v), the memory the insertion ends in and the
   slot it returns are WRITTEN DOWN -- `ins_fun`, a function of the memory,
   the table, the node and the routine's other operands -- and every
   execution that follows its calls ends in exactly that.

     bal_end          the memory the balancing routine leaves and the slot
                      it returns, its rotations followed: GuardPartBalExec.v's
                      `bal_turned`, as a pair.
     ins_fun n ...    on a node of 0: the memory with the new slot (the
                      count one more, the entry, no children, the height 1)
                      and that slot. Else: the strings' order of the key and
                      the node's key (`cmp_val`, of the memory) picks the
                      child; `ins_fun` of that child, one step less; its
                      slot stored in the node's child word; `bal_end` of
                      that memory and the node. `n` counts the steps down:
                      with none left there is no value.
     ins_state_at     an execution of the insert routine that follows its
                      calls -- the comparison into its own run, itself, the
                      balancing routine and its rotations into theirs -- of
                      depth `d`, from the state `s`: `ins_fun d` of `s` HAS
                      a value, the memory at the end is its memory, the top
                      of the stack its slot, the globals those of `s`.
     ins_fun_more     with more steps the value is the same.
     ins_same         so two executions that follow their calls from the
                      same state -- whatever their oracles, fuel and depth --
                      end in the same memory, with the same slot on top and
                      the same globals.
     mset_state       the routine that puts an entry's key, its call of the
                      insert routine followed: the memory at the end is
                      `ins_fun`'s -- of the table and memory it goes on with
                      (GuardPartInsFrame.v's `T` and `M`), from the root --
                      with its slot stored as the root; the table returned.

   With GuardPartInsRuns.v (there IS such an execution when the tree has no
   cycle) the insertion is a function: one end, and it is this.

   NOT SAID: that `ins_fun` leaves a tree that is ordered or balanced (it
   is what the routine does, not what a tree should be). It ALWAYS adds a
   slot: called with a key the tree already holds it goes right at the equal
   node and adds a second node of that key -- that the routine is called
   only for a key not there is the caller's, and no statement here. And it
   says nothing of safety: of a state whose node is past the count, or
   whose child words point outside the table, the end is `ins_fun` still,
   and `ins_fun` then writes outside the table (where an insertion writes is
   GuardPartInsFrame.v's and GuardPartTabRoom.v's). Nor: a comparison other
   than the strings' order; the put into a full table beyond "of the block
   the allocator answered and the memory the call that gives the old table
   up left" (those two are the oracle's); that an execution of a module is
   an execution that follows its calls. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns.
Import ListNotations.
Open Scope Z_scope.

(* ── what the balancing routine leaves, as a pair ── *)

Definition bal_end (m : Z -> Z) (t x : Z) : (Z -> Z) * Z :=
  let m1 := bal_m1 m t x in
  if heavy_l m t x then
    let l := kid 40 m t x in
    let M := if lean_l m t x
             then mstore (rot_mem 44 40 m1 t l) 4 (u32 (slot t x) + 40) (rot_y 44 m1 t l)
             else m1 in
    (rot_mem 40 44 M t x, rot_y 40 M t x)
  else if heavy_r m t x then
    let r := kid 44 m t x in
    let M := if lean_r m t x
             then mstore (rot_mem 40 44 m1 t r) 4 (u32 (slot t x) + 44) (rot_y 40 m1 t r)
             else m1 in
    (rot_mem 44 40 M t x, rot_y 44 M t x)
  else (m1, x).

Lemma bal_turned_end : forall st loc mem glo o s',
  bal_turned st loc mem glo o s' ->
  cmem s' = fst (bal_end mem (loc 0) (loc 1)) /\ cglo s' = glo
  /\ exists rest, cstk s' = snd (bal_end mem (loc 0) (loc 1)) :: rest.
Proof.
  intros st loc mem glo o s' H. unfold bal_turned in H. unfold bal_end. cbv zeta in H |- *.
  destruct (heavy_l mem (loc 0) (loc 1)); [| destruct (heavy_r mem (loc 0) (loc 1))];
    destruct H as (_ & Hs & Hm & Hg); cbn [fst snd];
    (split; [exact Hm |]); (split; [exact Hg |]); eexists; exact Hs.
Qed.

(* ── the insertion, written down ── *)

Fixpoint ins_fun (n : nat) (m : Z -> Z) (t x k2 k3 k4 e key : Z) : option ((Z -> Z) * Z) :=
  match n with
  | O => None
  | S n' =>
      if u32 x =? 0 then Some (ins_leaf m t e, ins_n m t)
      else
        match ins_fun n' m t
                (word m (u32 (slot t x)
                         + (if s32 (cmp_val m key (ins_key m t x k2 k3 k4)) <? s32 0 then 40 else 44)))
                k2 k3 k4 e key with
        | None => None
        | Some (m2, r2) =>
            Some (bal_end (mstore m2 4 (u32 (slot t x)
                                       + (if s32 (cmp_val m key (ins_key m t x k2 k3 k4)) <? s32 0 then 40 else 44))
                                  r2) t x)
        end
  end.

Lemma ins_fun_mono : forall n m t x k2 k3 k4 e key r,
  ins_fun n m t x k2 k3 k4 e key = Some r -> ins_fun (S n) m t x k2 k3 k4 e key = Some r.
Proof.
  induction n as [|n IH]; intros m t x k2 k3 k4 e key r H; [discriminate H |].
  remember (S n) as n1 eqn:En. cbn [ins_fun]. subst n1. cbn [ins_fun] in H.
  destruct (u32 x =? 0); [exact H |].
  match type of H with
  | context [ins_fun n ?a ?b ?c ?d ?e' ?f' ?g ?h] =>
      destruct (ins_fun n a b c d e' f' g h) as [[m2 r2]|] eqn:E; [| discriminate H]
  end.
  rewrite (IH _ _ _ _ _ _ _ _ _ E). exact H.
Qed.

Lemma ins_fun_more : forall k n m t x k2 k3 k4 e key r,
  ins_fun n m t x k2 k3 k4 e key = Some r -> ins_fun (k + n) m t x k2 k3 k4 e key = Some r.
Proof.
  induction k as [|k IH]; intros n m t x k2 k3 k4 e key r H; [exact H |].
  change (S k + n)%nat with (S (k + n)). apply ins_fun_mono. apply IH. exact H.
Qed.

Section State.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable f cmp bal ra rb : Z.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some cmp_tree.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.

Lemma ins_state_at : forall d Or fuel s tr o,
  exec_r uo bo trees tbl d f Or fuel s tr o ->
  forall s', outst o s' ->
  exists m' r rest,
    ins_fun d (cmem s) (cloc s 0) (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4) (cloc s 5) (cloc s 6) = Some (m', r)
    /\ cmem s' = m' /\ cstk s' = r :: rest /\ cglo s' = cglo s.
Proof using Hf Hb Hra Hrb Hc Hf0 Hb0 Hra0 Hrb0 Hc0.
  induction d as [|d IH]; intros Or fuel s tr1 o He s' Hs'; [destruct He |].
  destruct (exec_r_repos uo bo trees tbl rhof (ins_tree cmp f bal) d f Or fuel s tr1 o Hf eq_refl He)
    as (tr & Hrun & Hcalls).
  pose proof (ins_ends uo bo Or cmp f bal fuel s tr o Hrun s' Hs') as P.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (ins_glo uo bo Or cmp f bal fuel s tr o Hrun Ho) as G.
  unfold ins_post in P. unfold ins_glo_post in G. cbv zeta in P.
  cbn [ins_fun].
  destruct (u32 (cloc s 1) =? 0).
  - destruct P as (_ & Hs & Hm & Hg & _).
    exists (ins_leaf (cmem s) (cloc s 0) (cloc s 5)), (ins_n (cmem s) (cloc s 0)), [].
    split; [reflexivity |]. split; [exact Hm |]. split; [exact Hs | exact Hg].
  - destruct P as (S1 & M1 & E1 & P). destruct G as (G1 & G2 & G3).
    destruct (calls_at_one tr 109 _ _ _ _ S1 M1 G1 E1) as (y1 & I1 & Y1s & Y1m & Y1g & Y1e).
    (* the comparison: memory and globals as they were, the answer `cmp_val` *)
    destruct (call_cmp uo bo trees tbl d Or cmp y1 _ _ _ Hc Hc0 Y1s
                (Hcalls 109%nat cmp 2%nat 1%nat y1 ltac:(rewrite ins_calls; cbn [In]; tauto) I1))
      as (Qm & Qg & Qv).
    rewrite Y1e, Y1m in Qm, Qv. rewrite Y1e, Y1g in Qg.
    rewrite <- Qv.
    assert (Side : forall fld q q', (fld = 40 \/ fld = 44) ->
              In (q, f, 7%nat, 1%nat) (calls (ins_tree cmp f bal)) ->
              ins_side Or (cstk s) fld q q' (cloc s) (cev s) tr o s' ->
              map cglo (calls_at tr q) = [oglo Or (cev s)] ->
              exists m' r rest,
                match ins_fun d (cmem s) (cloc s 0) (word (cmem s) (u32 (slot (cloc s 0) (cloc s 1)) + fld))
                        (cloc s 2) (cloc s 3) (cloc s 4) (cloc s 5) (cloc s 6) with
                | None => None
                | Some (m2, r2) =>
                    Some (bal_end (mstore m2 4 (u32 (slot (cloc s 0) (cloc s 1)) + fld) r2) (cloc s 0) (cloc s 1))
                end = Some (m', r)
                /\ cmem s' = m' /\ cstk s' = r :: rest /\ cglo s' = cglo s).
    { intros fld q q' Hfld Hin PS G2q. unfold ins_side in PS. cbv zeta in PS.
      destruct PS as (S2 & M2 & E2 & _ & S3 & M3 & E3 & _ & Hstk & Hm & Hgl & _).
      destruct (calls_at_one tr q _ _ _ _ S2 M2 G2q E2) as (y2 & I2 & Y2s & Y2m & Y2g & Y2e).
      destruct (calls_at_one tr 194 _ _ _ _ S3 M3 G3 E3) as (y3 & I3 & Y3s & Y3m & Y3g & Y3e).
      (* the call of itself: the induction hypothesis *)
      destruct (Hcalls q f 7%nat 1%nat y2 Hin I2) as [_ [H | [H | H]]];
        [| destruct H as (Hneg & _); lia | destruct H as (_ & Hn & _); rewrite Hf in Hn; discriminate Hn].
      destruct H as (_ & O' & fuel' & s2 & tr' & o' & sf & He' & (Em & Eg & El) & Hsf & (Bm & Bg & Bv)).
      pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
      pose proof (El 2%nat ltac:(lia)) as L2. pose proof (El 3%nat ltac:(lia)) as L3.
      pose proof (El 4%nat ltac:(lia)) as L4. pose proof (El 5%nat ltac:(lia)) as L5.
      pose proof (El 6%nat ltac:(lia)) as L6.
      rewrite Y2s in L0, L1, L2, L3, L4, L5, L6. cbn [nth Nat.sub] in L0, L1, L2, L3, L4, L5, L6.
      change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1. change (Z.of_nat 2) with 2 in L2.
      change (Z.of_nat 3) with 3 in L3. change (Z.of_nat 4) with 4 in L4. change (Z.of_nat 5) with 5 in L5.
      change (Z.of_nat 6) with 6 in L6.
      destruct (IH O' fuel' s2 tr' o' He' sf Hsf) as (m2 & r2 & rest2 & F2 & Sm2 & Ss2 & Sg2).
      rewrite L0, L1, L2, L3, L4, L5, L6, Em, Y2m, Qm in F2.
      destruct (Bv eq_refl) as (rest2' & Bs). rewrite Ss2 in Bs. injection Bs as Bs _.
      rewrite Y2e in Bm, Bg, Bs.
      assert (Em2 : omem Or (S (cev s)) = m2) by (rewrite Bm; exact Sm2).
      assert (Ev2 : oval Or (S (cev s)) 0%nat = r2) by (symmetry; exact Bs).
      assert (Eg2 : oglo Or (S (cev s)) = cglo s) by (rewrite Bg, Sg2, Eg, Y2g; exact Qg).
      rewrite Em2, Ev2 in Y3m. rewrite Eg2 in Y3g.
      rewrite F2. cbv beta iota.
      (* the balancing routine, its rotations followed *)
      destruct (Hcalls 194%nat bal 2%nat 1%nat y3 ltac:(rewrite ins_calls; cbn [In]; tauto) I3) as [_ [H | [H | H]]];
        [| destruct H as (Hneg & _); lia | destruct H as (_ & Hn & _); rewrite Hb in Hn; discriminate Hn].
      destruct H as (_ & Ob & fuelb & sb & trb & ob & sfb & Heb & (Emb & Egb & Elb) & Hsfb & (Bmb & Bgb & Bvb)).
      pose proof (Elb 0%nat ltac:(lia)) as B0. pose proof (Elb 1%nat ltac:(lia)) as B1.
      rewrite Y3s in B0, B1. cbn [nth Nat.sub] in B0, B1.
      change (Z.of_nat 0) with 0 in B0. change (Z.of_nat 1) with 1 in B1.
      destruct d as [| d']; [destruct Heb |].
      pose proof (bal_turns uo bo trees tbl rhob bal ra rb d' Ob fuelb sb trb ob Hb Hra Hrb Hra0 Hrb0 Heb sfb Hsfb)
        as Tb.
      destruct (bal_turned_end _ _ _ _ _ _ Tb) as (Tm & Tg & restb & Ts).
      rewrite B0, B1, Emb, Y3m in Tm, Ts.
      destruct (Bvb eq_refl) as (restb' & Bsb). rewrite Ts in Bsb. injection Bsb as Bsb _.
      rewrite Y3e in Bmb, Bgb, Bsb.
      remember (bal_end (mstore m2 4 (u32 (slot (cloc s 0) (cloc s 1)) + fld) r2) (cloc s 0) (cloc s 1)) as BE eqn:DBE.
      exists (fst BE), (snd BE), (cstk s).
      split; [rewrite <- surjective_pairing; reflexivity |].
      split; [rewrite Hm, Bmb; exact Tm |].
      split; [rewrite Hstk, <- Bsb; reflexivity |].
      rewrite Hgl, Bgb, Tg, Egb. exact Y3g. }
    destruct (s32 (oval Or (cev s) 0%nat) <? s32 0).
    + exact (Side 40 147%nat 184%nat ltac:(lia) ltac:(rewrite ins_calls; cbn [In]; tauto) P G2).
    + exact (Side 44 184%nat 147%nat ltac:(lia) ltac:(rewrite ins_calls; cbn [In]; tauto) P G2).
Qed.

(* Two executions from the same state end the same. *)
Theorem ins_same : forall s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2,
  exec_r uo bo trees tbl d1 f Or1 fuel1 s tr1 o1 -> outst o1 s1 ->
  exec_r uo bo trees tbl d2 f Or2 fuel2 s tr2 o2 -> outst o2 s2 ->
  cmem s1 = cmem s2 /\ cglo s1 = cglo s2
  /\ exists r rest1 rest2, cstk s1 = r :: rest1 /\ cstk s2 = r :: rest2.
Proof using Hf Hb Hra Hrb Hc Hf0 Hb0 Hra0 Hrb0 Hc0.
  intros s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2 E1 H1 E2 H2.
  destruct (ins_state_at d1 Or1 fuel1 s tr1 o1 E1 s1 H1) as (m1 & r1 & rest1 & F1 & M1 & S1 & G1).
  destruct (ins_state_at d2 Or2 fuel2 s tr2 o2 E2 s2 H2) as (m2 & r2 & rest2 & F2 & M2 & S2 & G2).
  pose proof (ins_fun_more d2 d1 _ _ _ _ _ _ _ _ _ F1) as F1'.
  pose proof (ins_fun_more d1 d2 _ _ _ _ _ _ _ _ _ F2) as F2'.
  rewrite (Nat.add_comm d2 d1) in F1'. rewrite F1' in F2'. injection F2' as Em Er.
  split; [rewrite M1, M2; exact Em |]. split; [rewrite G1, G2; reflexivity |].
  exists r1, rest1, rest2. split; [exact S1 | rewrite S2, Er; reflexivity].
Qed.

(* The routine that puts an entry's key, its call of the insert routine
   followed: `T` the table it goes on with, `M` the memory it calls the
   insert routine in. *)
Theorem mset_state : forall rhom fm al dc d Or fuel s tr o,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  let T := if ms_room (cmem s) (cloc s 0) then cloc s 0 else oval Or (cev s) 0%nat in
  let M := if ms_room (cmem s) (cloc s 0) then cmem s else omem Or (S (cev s)) in
  exists m2 r2,
    ins_fun d M T (word M (u32 T + 24)) (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)
            (ms_key M (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)) = Some (m2, r2)
    /\ cmem s' = mstore m2 4 (u32 T + 24) r2 /\ cstk s' = [T].
Proof using Hf Hb Hra Hrb Hc Hf0 Hb0 Hra0 Hrb0 Hc0.
  intros rhom fm al dc d Or fuel s tr1 o Hm He Hs s' Hs' T M.
  destruct (exec_r_repos uo bo trees tbl rhom (mset_tree al dc f) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & Hcalls).
  pose proof (mset_ends uo bo Or al dc f fuel s tr o Hrun Hs s' Hs') as P.
  unfold mset_post in P. cbv zeta in P.
  assert (Tail : forall k, ms_tail Or T M k (cloc s) tr o s' ->
            exists m2 r2,
              ins_fun d M T (word M (u32 T + 24)) (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)
                      (ms_key M (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)) = Some (m2, r2)
              /\ cmem s' = mstore m2 4 (u32 T + 24) r2 /\ cstk s' = [T]).
  { intros k PT. unfold ms_tail in PT. destruct PT as (S1 & M1 & E1 & _ & Hstk & Hmem & _).
    destruct (calls_at_one3 tr 123 _ _ _ S1 M1 E1) as (y & Iy & Ys & Ym & Ye).
    destruct (Hcalls 123%nat f 7%nat 1%nat y ltac:(cbn [calls flat_map calls1 mset_tree app In]; tauto) Iy)
      as [_ [H | [H | H]]];
      [| destruct H as (Hneg & _); lia | destruct H as (_ & Hn & _); rewrite Hf in Hn; discriminate Hn].
    destruct H as (_ & O' & fuel' & s2 & tr' & o' & sf & He' & (Em & _ & El) & Hsf & (Bm & _ & Bv)).
    pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
    pose proof (El 2%nat ltac:(lia)) as L2. pose proof (El 3%nat ltac:(lia)) as L3.
    pose proof (El 4%nat ltac:(lia)) as L4. pose proof (El 5%nat ltac:(lia)) as L5.
    pose proof (El 6%nat ltac:(lia)) as L6.
    rewrite Ys in L0, L1, L2, L3, L4, L5, L6. cbn [nth Nat.sub] in L0, L1, L2, L3, L4, L5, L6.
    change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1. change (Z.of_nat 2) with 2 in L2.
    change (Z.of_nat 3) with 3 in L3. change (Z.of_nat 4) with 4 in L4. change (Z.of_nat 5) with 5 in L5.
    change (Z.of_nat 6) with 6 in L6.
    destruct (ins_state_at d O' fuel' s2 tr' o' He' sf Hsf) as (m2 & r2 & rest2 & F2 & Sm2 & Ss2 & _).
    rewrite L0, L1, L2, L3, L4, L5, L6, Em, Ym in F2.
    destruct (Bv eq_refl) as (rest' & Bs). rewrite Ss2 in Bs. injection Bs as Bs _.
    rewrite Ye in Bm, Bs.
    exists m2, r2. split; [exact F2 |]. split; [rewrite Hmem, Bm, Sm2, <- Bs; reflexivity | exact Hstk]. }
  subst T M. destruct (ms_room (cmem s) (cloc s 0)).
  - destruct P as (_ & _ & PT). exact (Tail _ PT).
  - destruct P as (_ & _ & _ & _ & _ & _ & PT). exact (Tail _ PT).
Qed.

End State.

Print Assumptions ins_state_at.
Print Assumptions ins_same.
Print Assumptions mset_state.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Of an insert routine `inss_whole` answers `true` for whose comparison
   `cmps_all` answers `true` for. *)
Theorem inss_string_state : forall wasm cs fs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel s tr o ->
    forall s', outst o s' ->
    exists m' r rest,
      ins_fun d (cmem s) (cloc s 0) (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4) (cloc s 5) (cloc s 6) = Some (m', r)
      /\ cmem s' = m' /\ cstk s' = r :: rest /\ cglo s' = cglo s.
Proof.
  intros wasm cs fs f cmp bal ra rb H Hcm uo bo tbl d Or fuel s tr o He s' Hs'.
  unfold inss_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[f' cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E4]. apply andb_true_iff in E. destruct E as [E E3].
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_at wasm _ f E1) as (F0 & rhof & T1). destruct (same_upto_at wasm _ bal E2) as (B0 & rhob & T2).
  destruct (tab_at wasm ra _ E3) as [Ra0 T3]. destruct (tab_at wasm rb _ E4) as [Rb0 T4].
  unfold cmps_all in Hcm. cbv zeta in Hcm.
  apply in_map_iff in Hcm. destruct Hcm as (c' & Ec & _). injection Ec as -> Ec.
  destruct (tab_at wasm cmp _ Ec) as [C0 T5].
  exact (ins_state_at uo bo (tab (module_trees wasm)) tbl f cmp bal ra rb rhof rhob T1 T2 T3 T4 T5 F0 B0 Ra0 Rb0 C0
           d Or fuel s tr o He s' Hs').
Qed.

(* Of a put `msets_whole` answers `true` for whose comparison `cmps_all`
   answers `true` for. *)
Theorem msets_string_state : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let T := if ms_room (cmem s) (cloc s 0) then cloc s 0 else oval Or (cev s) 0%nat in
    let M := if ms_room (cmem s) (cloc s 0) then cmem s else omem Or (S (cev s)) in
    exists m2 r2,
      ins_fun d M T (word M (u32 T + 24)) (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)
              (ms_key M (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)) = Some (m2, r2)
      /\ cmem s' = mstore m2 4 (u32 T + 24) r2 /\ cstk s' = [T].
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d Or fuel s tr o He Hs s' Hs'.
  unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_at wasm _ f E1) as (_ & rhom & T1). destruct (same_upto_at wasm _ ins E2) as (I0 & rhof & T2).
  destruct (same_upto_at wasm _ bal E3) as (B0 & rhob & T3).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  unfold cmps_all in Hcm. cbv zeta in Hcm.
  apply in_map_iff in Hcm. destruct Hcm as (c' & Ec & _). injection Ec as -> Ec.
  destruct (tab_at wasm cmp _ Ec) as [C0 T6].
  exact (mset_state uo bo (tab (module_trees wasm)) tbl ins cmp bal ra rb rhof rhob T2 T3 T4 T5 T6 I0 B0 Ra0 Rb0 C0
           rhom f al dc d Or fuel s tr o T1 He Hs s' Hs').
Qed.

Print Assumptions inss_string_state.
Print Assumptions msets_string_state.
