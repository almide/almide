(* Almide trust spine — of the whole insertion into the keyed table's tree,
   and of the routine that puts an entry's key in a table: THE ENTRY WORDS.

   A part of a frame, not the insertion's specification: of the bytes named
   below it says which are written and with what. It does not say what the
   insertion returns, nor what it writes elsewhere.

   GuardPartIns.v says of the insert routine one level: what it writes and
   which calls it makes, each call answering anything. Here its calls are
   followed (GuardCalleeExec.v's `exec_r`): the call of ITSELF by induction
   on how deep the execution follows calls, the balancing routine through
   GuardPartBalExec.v's `bal_turns` (and so the rotations' own runs), the
   comparison through GuardWasmFrame.v's `frame` -- a tree that holds no
   store, no copy and no call (`quiet`) leaves memory as it was.

   A slot of the table is its address and a multiple of sixteen (as 32 bits
   hold it); the slot's entry word is at +36, its children at +40 and +44,
   its height at +48. `entc t a` says address `a` is four to seven past a
   multiple of sixteen from the table (as 32 bits hold it): every slot's
   entry word is such bytes -- and so are bytes that are no slot's, in the
   table's own head and outside the table.

     ins_keeps     the whole insertion, however deep it calls itself and
                   whatever the comparisons answer, writes of those bytes the
                   entry word of ONE slot -- the slot the table's count names
                   once it is one more -- with the entry it was called with.
                   Every other byte of every slot's entry word is as it was.
     mset_keeps    the routine that puts an entry's key in a table: the same
                   of the table it goes on with -- `t` when there was room;
                   else the block the allocator answered, in the memory the
                   call that gives `t` up left.

   No premise on the state: nothing is assumed of the table, the slots or
   the tree (the statement is by the addresses' remainders, which the 32-bit
   arithmetic of the slots keeps).

   NOT SAID: WHAT THE INSERTION RETURNS (the routine above it writes that
   to the table's root); that its writes stay inside the table -- a child
   word that names no slot of the table sends the next level's writes of the
   child and height words wherever that number points, and nothing here
   speaks of them; that the tree is balanced or ordered after, or that the
   new slot is reachable from the root; what is written of the child and
   height words and of the count (GuardPartIns.v says one level of it); that
   an execution of a module is an `exec_r`; that an insertion ends, or that
   there is such an execution at all (a tree that loops back on itself has
   none). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv GuardPartFuel
  GuardPartCopyRuns GuardPartGrow.
Import ListNotations.
Open Scope Z_scope.

(* ── the bytes of the slots' entry words ── *)

(* An address four to seven past a multiple of sixteen from the table: where
   the entry word of a slot lies (a slot is the table's address and a multiple
   of sixteen, as 32 bits hold it; its entry word is at +36). *)
Definition entc (t a : Z) : Prop := 4 <= (a - u32 t) mod 16 < 8.

Lemma slot_res : forall t i, exists q, u32 (slot t i) = u32 t + 16 * q.
Proof.
  intros t i. destruct (slot_form t i) as (q & E).
  assert (B : 0 <= slot t i < M32) by (unfold slot; apply Z.mod_pos_bound; unfold M32; lia).
  assert (U : u32 (slot t i) = slot t i) by (unfold u32; apply Z.mod_small; exact B).
  pose proof (Z.div_mod (u32 t) 16 ltac:(lia)) as D.
  exists (q - u32 t / 16). rewrite U, E. lia.
Qed.

(* A word at +40, +44 or +48 of a slot holds no such byte. *)
Lemma entc_out : forall t a i off, entc t a -> off = 40 \/ off = 44 \/ off = 48 ->
  ~ (u32 (slot t i) + off <= a < u32 (slot t i) + off + 4).
Proof.
  intros t a i off Ha Hoff H. destruct (slot_res t i) as (q & E). rewrite E in H.
  unfold entc in Ha. pose proof (Z.div_mod (a - u32 t) 16 ltac:(lia)) as D.
  remember ((a - u32 t) / 16) as k. remember ((a - u32 t) mod 16) as r. lia.
Qed.

(* Nor does the table's count word, at +28. *)
Lemma entc_count : forall t a, entc t a -> ~ (u32 t + 28 <= a < u32 t + 28 + 4).
Proof.
  intros t a Ha H. unfold entc in Ha. pose proof (Z.div_mod (a - u32 t) 16 ltac:(lia)) as D.
  remember ((a - u32 t) / 16) as k. remember ((a - u32 t) mod 16) as r. lia.
Qed.

Lemma rot_mem_entc : forall a0 b0 m t x a, entc t a ->
  (a0 = 44 /\ b0 = 40) \/ (a0 = 40 /\ b0 = 44) -> rot_mem a0 b0 m t x a = m a.
Proof.
  intros a0 b0 m t x a Ha Hab. apply rot_frame; apply entc_out; try exact Ha; lia.
Qed.

Lemma bal_m1_entc : forall m t x a, entc t a -> bal_m1 m t x a = m a.
Proof.
  intros m t x a Ha. unfold bal_m1. apply stored_out. apply entc_out; [exact Ha | lia].
Qed.

(* The balancing routine with its rotations followed writes no such byte. *)
Lemma bal_turned_entc : forall st loc mem glo o s',
  bal_turned st loc mem glo o s' -> forall a, entc (loc 0) a -> cmem s' a = mem a.
Proof.
  intros st loc mem glo o s' H a Ha. unfold bal_turned in H. cbv zeta in H.
  destruct (heavy_l mem (loc 0) (loc 1)).
  - destruct (lean_l mem (loc 0) (loc 1)); destruct H as (_ & _ & Hm & _); rewrite Hm.
    + rewrite rot_mem_entc by (try exact Ha; lia). rewrite stored_out by (apply entc_out; [exact Ha | lia]).
      rewrite rot_mem_entc by (try exact Ha; lia). apply bal_m1_entc. exact Ha.
    + rewrite rot_mem_entc by (try exact Ha; lia). apply bal_m1_entc. exact Ha.
  - destruct (heavy_r mem (loc 0) (loc 1)).
    + destruct (lean_r mem (loc 0) (loc 1)); destruct H as (_ & _ & Hm & _); rewrite Hm.
      * rewrite rot_mem_entc by (try exact Ha; lia). rewrite stored_out by (apply entc_out; [exact Ha | lia]).
        rewrite rot_mem_entc by (try exact Ha; lia). apply bal_m1_entc. exact Ha.
      * rewrite rot_mem_entc by (try exact Ha; lia). apply bal_m1_entc. exact Ha.
    + destruct H as (_ & _ & Hm & _). rewrite Hm. apply bal_m1_entc. exact Ha.
Qed.

(* The new node: of those bytes it writes the entry word of its slot only. *)
Lemma ins_leaf_entc : forall m t e a, entc t a ->
  ins_leaf m t e a = mstore m 4 (u32 (slot t (ins_n m t)) + 36) e a.
Proof.
  intros m t e a Ha. unfold ins_leaf. cbv zeta.
  rewrite stored_out by (apply entc_out; [exact Ha | lia]).
  rewrite stored_out by (apply entc_out; [exact Ha | lia]).
  rewrite stored_out by (apply entc_out; [exact Ha | lia]).
  unfold mstore at 1 3.
  destruct ((u32 (slot t (ins_n m t)) + 36 <=? a) && (a <? u32 (slot t (ins_n m t)) + 36 + 4)); [reflexivity |].
  apply stored_out. apply entc_count. exact Ha.
Qed.

Lemma ins_calls : forall cmp self bal,
  calls (ins_tree cmp self bal)
  = [(109%nat, cmp, 2%nat, 1%nat); (147%nat, self, 7%nat, 1%nat); (184%nat, self, 7%nat, 1%nat);
     (194%nat, bal, 2%nat, 1%nat)].
Proof. reflexivity. Qed.

(* A tree that holds no store, no copy and no call. *)
Definition quiet (t : list node) : bool :=
  match wsum (S (S (wts t))) t ([], false, false) with
  | Some (_, false, _) => true
  | _ => false
  end.

Section Whole.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* A call of a function whose tree is quiet, in an execution that follows
   its calls, leaves the memory it was come to (GuardWasmFrame.v's `frame`). *)
Lemma call_quiet : forall d Or c tc y np nr,
  trees c = Some tc -> 0 <= c -> quiet tc = true ->
  ((np <= length (cstk y))%nat
   /\ ((0 <= c
        /\ exists O' fuel' s' tr' o' sf,
             exec_r uo bo trees tbl d c O' fuel' s' tr' o'
             /\ entered np y s' /\ outst o' sf /\ handed_back Or nr y sf)
       \/ (c < 0
           /\ exists t0 O' fuel' s' tr' o' sf,
                In t0 tbl /\ exec_r uo bo trees tbl d t0 O' fuel' s' tr' o'
                /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
       \/ (0 <= c /\ trees c = None /\ oglo Or (cev y) = cglo y))) ->
  omem Or (cev y) = cmem y.
Proof.
  intros d Or c tc y np nr Hc Hc0 Hq [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s' & tr' & o' & sf & He & (Em & _) & Hsf & (Bm & _)).
    destruct d as [|d]; [destruct He |].
    cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & _). rewrite Hc in Ht. injection Ht as <-.
    unfold quiet in Hq.
    destruct (wsum (S (S (wts tc))) tc ([], false, false)) as [[[xs m] g]|] eqn:W; [| discriminate Hq].
    destruct m; [discriminate Hq |].
    pose proof (frame uo bo O' fuel' tc s' tr' o' Hrun _ _ _ W sf Hsf) as F.
    destruct F as (_ & Fm & _). rewrite Bm, (Fm eq_refl). exact Em.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hc in Hn. discriminate Hn.
Qed.

Variable f cmp bal ra rb : Z.
Variable tc : list node.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some tc.
Hypothesis Hq : quiet tc = true.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.

(* A call of the balancing routine on the stack `x :: t :: _`, its rotations
   followed: no byte of an entry word of table `t` is written. *)
Lemma call_bal_keeps : forall d Or y x t rest,
  cstk y = x :: t :: rest ->
  ((2 <= length (cstk y))%nat
   /\ ((0 <= bal
        /\ exists O' fuel' s' tr' o' sf,
             exec_r uo bo trees tbl d bal O' fuel' s' tr' o'
             /\ entered 2 y s' /\ outst o' sf /\ handed_back Or 1 y sf)
       \/ (bal < 0
           /\ exists t0 O' fuel' s' tr' o' sf,
                In t0 tbl /\ exec_r uo bo trees tbl d t0 O' fuel' s' tr' o'
                /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
       \/ (0 <= bal /\ trees bal = None /\ oglo Or (cev y) = cglo y))) ->
  forall a, entc t a -> omem Or (cev y) a = cmem y a.
Proof.
  intros d Or y x t rest Hy [_ [H | [H | H]]] a Ha.
  - destruct H as (_ & O' & fuel' & s' & tr' & o' & sf & He & (Em & _ & El) & Hsf & (Bm & _)).
    destruct d as [|d]; [destruct He |].
    pose proof (bal_turns uo bo trees tbl rhob bal ra rb d O' fuel' s' tr' o' Hb Hra Hrb Hra0 Hrb0 He sf Hsf) as T.
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Hy in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0.
    rewrite Bm, <- Em. apply (bal_turned_entc _ _ _ _ _ _ T). rewrite L0. exact Ha.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hb in Hn. discriminate Hn.
Qed.

(* THE WHOLE INSERTION, however deep it calls itself: of the bytes of the
   table's entry words, it writes the entry word of ONE slot -- the one the
   count names, one more than it was on entry -- with the entry it was called
   with; every other such byte is as it was. *)
Theorem ins_keeps : forall d Or fuel s tr o,
  exec_r uo bo trees tbl d f Or fuel s tr o ->
  forall s', outst o s' ->
  forall a, entc (cloc s 0) a ->
    cmem s' a = mstore (cmem s) 4 (u32 (slot (cloc s 0) (ins_n (cmem s) (cloc s 0))) + 36) (cloc s 5) a.
Proof.
  induction d as [|d IH]; intros Or fuel s tr1 o He s' Hs' a Ha; [destruct He |].
  destruct (exec_r_repos uo bo trees tbl rhof (ins_tree cmp f bal) d f Or fuel s tr1 o Hf eq_refl He)
    as (tr & Hrun & Hcalls).
  pose proof (ins_ends uo bo Or cmp f bal fuel s tr o Hrun s' Hs') as P.
  unfold ins_post in P. cbv zeta in P.
  destruct (u32 (cloc s 1) =? 0).
  - destruct P as (_ & _ & Hm & _). rewrite Hm. apply ins_leaf_entc. exact Ha.
  - destruct P as (S1 & M1 & E1 & P).
    destruct (calls_at_one3 tr 109 _ _ _ S1 M1 E1) as (y1 & I1 & Y1s & Y1m & Y1e).
    pose proof (call_quiet d Or cmp tc y1 2%nat 1%nat Hc Hc0 Hq
                  (Hcalls 109%nat cmp 2%nat 1%nat y1 ltac:(rewrite ins_calls; cbn [In]; tauto) I1)) as Q.
    rewrite Y1e, Y1m in Q.
    assert (Side : forall fld q q', (fld = 40 \/ fld = 44) ->
              In (q, f, 7%nat, 1%nat) (calls (ins_tree cmp f bal)) ->
              ins_side Or (cstk s) fld q q' (cloc s) (cev s) tr o s' ->
              cmem s' a = mstore (cmem s) 4 (u32 (slot (cloc s 0) (ins_n (cmem s) (cloc s 0))) + 36) (cloc s 5) a).
    { intros fld q q' Hfld Hin PS. unfold ins_side in PS. cbv zeta in PS.
      destruct PS as (S2 & M2 & E2 & _ & S3 & M3 & E3 & _ & _ & Hm & _).
      destruct (calls_at_one3 tr q _ _ _ S2 M2 E2) as (y2 & I2 & Y2s & Y2m & Y2e).
      destruct (calls_at_one3 tr 194 _ _ _ S3 M3 E3) as (y3 & I3 & Y3s & Y3m & Y3e).
      (* the call of itself: the induction hypothesis *)
      assert (R2 : omem Or (S (cev s)) a
                   = mstore (cmem s) 4 (u32 (slot (cloc s 0) (ins_n (cmem s) (cloc s 0))) + 36) (cloc s 5) a).
      { destruct (Hcalls q f 7%nat 1%nat y2 Hin I2) as [_ [H | [H | H]]].
        - destruct H as (_ & O' & fuel' & s'' & tr' & o' & sf & He' & (Em & _ & El) & Hsf & (Bm & _)).
          pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 5%nat ltac:(lia)) as L5.
          rewrite Y2s in L0, L5. cbn [nth Nat.sub] in L0, L5.
          change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 5) with 5 in L5.
          pose proof (IH O' fuel' s'' tr' o' He' sf Hsf a ltac:(rewrite L0; exact Ha)) as K.
          rewrite L0, L5, Em, Y2m, Q in K. rewrite <- Y2e, Bm. exact K.
        - destruct H as (Hneg & _). lia.
        - destruct H as (_ & Hn & _). rewrite Hf in Hn. discriminate Hn. }
      (* the balancing routine *)
      pose proof (call_bal_keeps d Or y3 _ _ _ Y3s
                    (Hcalls 194%nat bal 2%nat 1%nat y3 ltac:(rewrite ins_calls; cbn [In]; tauto) I3) a Ha) as R3.
      rewrite Y3e, Y3m in R3. rewrite Hm, R3.
      rewrite stored_out by (apply entc_out; [exact Ha | lia]). exact R2. }
    destruct (s32 (oval Or (cev s) 0%nat) <? s32 0).
    + exact (Side 40 147%nat 184%nat ltac:(lia) ltac:(rewrite ins_calls; cbn [In]; tauto) P).
    + exact (Side 44 184%nat 147%nat ltac:(lia) ltac:(rewrite ins_calls; cbn [In]; tauto) P).
Qed.

(* Nor is the table's root word, at +24, such a byte. *)
Lemma entc_root : forall t a, entc t a -> ~ (u32 t + 24 <= a < u32 t + 24 + 4).
Proof.
  intros t a Ha H. unfold entc in Ha. pose proof (Z.div_mod (a - u32 t) 16 ltac:(lia)) as D.
  remember ((a - u32 t) / 16) as k. remember ((a - u32 t) mod 16) as r. lia.
Qed.

(* The routine that puts an entry's key in a table, its call of the insert
   routine followed: `T` the table it goes on with, `M` the memory it calls
   the insert routine in. *)
Theorem mset_keeps : forall rhom fm al dc d Or fuel s tr o,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  let T := if ms_room (cmem s) (cloc s 0) then cloc s 0 else oval Or (cev s) 0%nat in
  let M := if ms_room (cmem s) (cloc s 0) then cmem s else omem Or (S (cev s)) in
  forall a, entc T a ->
    cmem s' a = mstore M 4 (u32 (slot T (ins_n M T)) + 36) (cloc s 4) a.
Proof.
  intros rhom fm al dc d Or fuel s tr1 o Hm He Hs s' Hs' T M a Ha.
  destruct (exec_r_repos uo bo trees tbl rhom (mset_tree al dc f) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & Hcalls).
  pose proof (mset_ends uo bo Or al dc f fuel s tr o Hrun Hs s' Hs') as P.
  unfold mset_post in P. cbv zeta in P.
  assert (Tail : forall k, ms_tail Or T M k (cloc s) tr o s' ->
            cmem s' a = mstore M 4 (u32 (slot T (ins_n M T)) + 36) (cloc s 4) a).
  { intros k PT. unfold ms_tail in PT. destruct PT as (S1 & M1 & E1 & _ & _ & Hmem & _).
    destruct (calls_at_one3 tr 123 _ _ _ S1 M1 E1) as (y & Iy & Ys & Ym & Ye).
    destruct (Hcalls 123%nat f 7%nat 1%nat y ltac:(cbn [calls flat_map calls1 mset_tree app In]; tauto) Iy)
      as [_ [H | [H | H]]].
    - destruct H as (_ & O' & fuel' & s'' & tr' & o' & sf & He' & (Em & _ & El) & Hsf & (Bm & _)).
      pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 5%nat ltac:(lia)) as L5.
      rewrite Ys in L0, L5. cbn [nth Nat.sub] in L0, L5.
      change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 5) with 5 in L5.
      pose proof (ins_keeps d O' fuel' s'' tr' o' He' sf Hsf a ltac:(rewrite L0; exact Ha)) as K.
      rewrite L0, L5, Em, Ym in K.
      rewrite Hmem. rewrite stored_out by (apply entc_root; exact Ha).
      rewrite <- Ye, Bm. exact K.
    - destruct H as (Hneg & _). lia.
    - destruct H as (_ & Hn & _). rewrite Hf in Hn. discriminate Hn. }
  subst T M. destruct (ms_room (cmem s) (cloc s 0)).
  - destruct P as (_ & _ & PT). exact (Tail _ PT).
  - destruct P as (_ & _ & _ & _ & _ & _ & PT). exact (Tail _ PT).
Qed.

End Whole.

Print Assumptions ins_keeps.
Print Assumptions mset_keeps.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Which of the listed functions of a module are the insert routine WITH
   what the whole-insertion theorem stands on: the trees of `inss_all`
   (itself, the balancing routine, the two rotations), every index a direct
   call's, and the comparison a function of the module whose tree is quiet. *)
Definition inss_whole (wasm : list Z) (cs : list icand) : list (icand * bool) :=
  let MT := module_trees wasm in
  let same := fun (t0 : list node) (g : Z) =>
              (0 <=? g) && match tab MT g with Some t => tree_eqb t t0 | None => false end in
  map (fun c => match c with
                | (f, cmp, bal, ra, rb) =>
                    (c, same_upto MT (ins_tree cmp f bal) f && same_upto MT (bal_tree ra rb) bal
                        && same (rot_tree 44 40) ra && same (rot_tree 40 44) rb
                        && ((0 <=? cmp) && match tab MT cmp with Some t => quiet t | None => false end))
                end) cs.

Lemma quiet_at : forall wasm c,
  (0 <=? c) && match tab (module_trees wasm) c with Some t => quiet t | None => false end = true ->
  0 <= c /\ exists tc, tab (module_trees wasm) c = Some tc /\ quiet tc = true.
Proof.
  intros wasm c H. apply andb_true_iff in H. destruct H as [H0 H]. apply Z.leb_le in H0.
  split; [exact H0 |]. destruct (tab (module_trees wasm) c) as [t|]; [| discriminate H].
  exists t. split; [reflexivity | exact H].
Qed.

Theorem inss_whole_sound : forall wasm cs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_whole wasm cs) -> module_inss wasm f cmp bal ra rb.
Proof.
  intros wasm cs f cmp bal ra rb H. unfold inss_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[f' cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E4]. apply andb_true_iff in E. destruct E as [E E3].
  apply andb_true_iff in E. destruct E as [E1 E2].
  split; [exact (same_upto_is wasm _ f E1) |]. split; [exact (same_upto_is wasm _ bal E2) |]. split.
  - split; [left; reflexivity | exact (tab_is wasm ra _ E3)].
  - split; [right; reflexivity | exact (tab_is wasm rb _ E4)].
Qed.

(* Of a function `inss_whole` answers `true` for: in an execution of the
   module -- its trees the ones the kernel reads from its bytes -- that
   follows its calls, however deep. *)
Theorem inss_whole_keeps : forall wasm cs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_whole wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel s tr o ->
    forall s', outst o s' ->
    forall a, entc (cloc s 0) a ->
      cmem s' a = mstore (cmem s) 4 (u32 (slot (cloc s 0) (ins_n (cmem s) (cloc s 0))) + 36) (cloc s 5) a.
Proof.
  intros wasm cs f cmp bal ra rb H uo bo tbl d Or fuel s tr o He s' Hs' a Ha.
  unfold inss_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[f' cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E5].
  apply andb_true_iff in E. destruct E as [E E4]. apply andb_true_iff in E. destruct E as [E E3].
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_at wasm _ f E1) as (F0 & rhof & T1). destruct (same_upto_at wasm _ bal E2) as (B0 & rhob & T2).
  destruct (tab_at wasm ra _ E3) as [Ra0 T3]. destruct (tab_at wasm rb _ E4) as [Rb0 T4].
  destruct (quiet_at wasm cmp E5) as (C0 & tc & T5 & Q).
  exact (ins_keeps uo bo (tab (module_trees wasm)) tbl f cmp bal ra rb tc rhof rhob T1 T2 T3 T4 T5 Q F0 B0 Ra0 Rb0 C0
           d Or fuel s tr o He s' Hs' a Ha).
Qed.

(* The same list for the routine that puts an entry's key in a table. *)
Definition msets_whole (wasm : list Z) (cs : list mcand) : list (mcand * bool) :=
  let MT := module_trees wasm in
  let same := fun (t0 : list node) (g : Z) =>
              (0 <=? g) && match tab MT g with Some t => tree_eqb t t0 | None => false end in
  map (fun c => match c with
                | (f, al, dc, ins, cmp, bal, ra, rb) =>
                    (c, same_upto MT (mset_tree al dc ins) f && same_upto MT (ins_tree cmp ins bal) ins
                        && same_upto MT (bal_tree ra rb) bal
                        && same (rot_tree 44 40) ra && same (rot_tree 40 44) rb
                        && ((0 <=? cmp) && match tab MT cmp with Some t => quiet t | None => false end))
                end) cs.

Theorem msets_whole_sound : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> module_msets wasm f al dc ins cmp bal ra rb.
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H. unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  split; [exact (same_upto_is wasm _ f E1) |]. split; [exact (same_upto_is wasm _ ins E2) |].
  split; [exact (same_upto_is wasm _ bal E3) |]. split.
  - split; [left; reflexivity | exact (tab_is wasm ra _ E4)].
  - split; [right; reflexivity | exact (tab_is wasm rb _ E5)].
Qed.

Theorem msets_whole_keeps : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let T := if ms_room (cmem s) (cloc s 0) then cloc s 0 else oval Or (cev s) 0%nat in
    let M := if ms_room (cmem s) (cloc s 0) then cmem s else omem Or (S (cev s)) in
    forall a, entc T a ->
      cmem s' a = mstore M 4 (u32 (slot T (ins_n M T)) + 36) (cloc s 4) a.
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H uo bo tbl d Or fuel s tr o He Hs s' Hs'.
  unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E6].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_at wasm _ f E1) as (_ & rhom & T1). destruct (same_upto_at wasm _ ins E2) as (I0 & rhof & T2).
  destruct (same_upto_at wasm _ bal E3) as (B0 & rhob & T3).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  destruct (quiet_at wasm cmp E6) as (C0 & tc & T6 & Q).
  exact (mset_keeps uo bo (tab (module_trees wasm)) tbl ins cmp bal ra rb tc rhof rhob T2 T3 T4 T5 T6 Q I0 B0 Ra0 Rb0 C0
           rhom f al dc d Or fuel s tr o T1 He Hs s' Hs').
Qed.

Print Assumptions inss_whole_sound.
Print Assumptions inss_whole_keeps.
Print Assumptions msets_whole_sound.
Print Assumptions msets_whole_keeps.
